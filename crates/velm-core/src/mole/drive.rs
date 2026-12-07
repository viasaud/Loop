//! Running Mole for real, inside Velm: on a pseudo-terminal, with each of its questions answered
//! as Velm's page and dialogs decided beforehand (`Job`), its progress handed back line by line,
//! and a run that asks something unexpected stopped before it changes anything.

use super::{end, environment, homebrew, spawn, plain, strip_escapes, App, Task, INSTALL_SCRIPT, OUTPUT_CAP};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What Velm answers when Mole stops to ask.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// Keys to press, one after another, with a pause between so Mole reads each.
    Keys(Vec<String>),
    /// Enter, only when the prompt's line names what was approved ("Delete 3 installers").
    /// Anything else stops the run before it changes a thing.
    ConfirmIf(String),
    /// sudo's password prompt: the password, asked for in Velm's own window.
    Password,
}

impl Reply {
    pub fn key(k: &str) -> Reply {
        Reply::Keys(vec![k.to_string()])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub prompt: String,
    pub reply: Reply,
}

impl Rule {
    pub fn new(prompt: &str, reply: Reply) -> Rule {
        Rule { prompt: prompt.to_string(), reply }
    }
}

/// What to run and how to answer it: `steps` in their order, each once; `always` whenever
/// their prompt comes up.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub program: String,
    pub args: Vec<String>,
    pub steps: Vec<Rule>,
    pub always: Vec<Rule>,
    pub timeout: Duration,
}

const DOWN: &str = "\u{1b}[B";
const ENTER: &str = "\r";
const ESCAPE: &str = "\u{1b}";

impl Job {
    fn new(program: &str, args: &[&str], minutes: u64) -> Job {
        Job {
            program: program.to_string(),
            args: args.iter().map(std::string::ToString::to_string).collect(),
            steps: Vec::new(),
            // sudo's own prompt, when Touch ID isn't used or is cancelled.
            always: vec![Rule::new("Password:", Reply::Password)],
            timeout: Duration::from_secs(minutes * 60),
        }
    }

    /// A Mole picker: each of the `count` rows ticked, then Enter, then Mole's own confirmation,
    /// pressed only when it names `confirm`.
    fn pick_all(mut self, count: usize, confirm: String) -> Job {
        let mut keys = Vec::new();
        for _ in 0..count {
            keys.push(" ".to_string());
            keys.push(DOWN.to_string());
        }
        keys.push(ENTER.to_string());
        self.steps.push(Rule::new("Enter Confirm", Reply::Keys(keys)));
        self.steps.push(Rule::new("Enter confirm, ESC cancel", Reply::ConfirmIf(confirm)));
        self
    }

    /// A job run for real. `found` is how many things its dry run listed, for the pickers.
    pub fn task(task: Task, path: &str, found: usize) -> Job {
        match task {
            // System caches need an administrator; Velm cleans what is yours and skips them.
            Task::Clean => {
                let mut j = Job::new(path, &["clean"], 30);
                j.always.push(Rule::new("System caches need sudo", Reply::key(" ")));
                j
            }
            Task::Optimize => Job::new(path, &["optimize"], 30),
            Task::Purge => Job::new(path, &["purge", "--yes"], 30),
            Task::Installer => Job::new(path, &["installer"], 15).pick_all(found, format!("Delete {found} installer")),
            Task::Slim => Job::new(path, &["slim"], 30).pick_all(found, format!("Slim {found} app")),
        }
    }

    /// Mole updating itself. It asks for an administrator when its folder belongs to one.
    pub fn update(path: &str) -> Job {
        Job::new(path, &["update"], 15)
    }

    /// Removing apps after they were reviewed in Velm: Enter only once Mole's own prompt names
    /// the number of apps that was approved.
    pub fn uninstall(apps: &[App], path: &str) -> Job {
        let mut j = Job::new(path, &["uninstall"], 10);
        j.args.extend(apps.iter().map(|a| a.uninstall_name.clone()));
        j.steps.push(Rule::new("Enter confirm, ESC cancel", Reply::ConfirmIf(format!("Remove {} app", apps.len()))));
        j
    }

    /// Installing Mole: with Homebrew when it is there, with Mole's own installer otherwise.
    pub fn install() -> Job {
        homebrew().map_or_else(|| Job::new("/bin/bash", &["-c", INSTALL_SCRIPT], 15), |brew| Job::new(&brew, &["install", "mole"], 15))
    }
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// Mole finished, with its exit status.
    Finished(i32),
    /// The password wasn't given.
    Cancelled,
    /// Stopped from Velm.
    Stopped,
    /// Mole asked for something other than what was approved, and was stopped.
    Refused(String),
    /// Mole sat at a question Velm has no answer for.
    Stuck,
    TimedOut,
    NotStarted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ended: Ended,
    /// What Mole printed, as it finally reads.
    pub text: String,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.ended == Ended::Finished(0)
    }
    /// The last `n` lines Mole printed that say something, without the rules it draws.
    pub fn last_lines(&self, n: usize) -> String {
        last_lines(&self.text, n)
    }
    /// One sentence on how it went, for the page.
    pub fn summary(&self) -> String {
        match &self.ended {
            Ended::Finished(0) => self.last_lines(2),
            Ended::Finished(_) => {
                let l = self.last_lines(3);
                if l.is_empty() { "Mole stopped with an error".into() } else { l }
            }
            Ended::Cancelled => "Cancelled because no password was entered".into(),
            Ended::Stopped => "Stopped".into(),
            Ended::Refused(why) => why.clone(),
            Ended::Stuck => "Mole asked a question Velm can't answer, so Velm stopped it".into(),
            Ended::TimedOut => "Mole took too long and was stopped".into(),
            Ended::NotStarted => "Mole couldn't be started".into(),
        }
    }
}

pub fn last_lines(text: &str, n: usize) -> String {
    // Without spinner frames (Braille dots) or the dots that trail a step still under way.
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim().trim_start_matches(|c: char| ('\u{2800}'..='\u{28FF}').contains(&c)).trim())
        .map(|l| l.trim_end_matches("...").trim_end_matches('…').trim_end())
        .filter(|l| l.chars().any(char::is_alphanumeric) && !l.starts_with("Password:"))
        .collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// The line a transcript is on, found from its last few kilobytes: the transcript can be megabytes
/// long and this is asked every time it changes. Only the whole text is read when the tail holds
/// no complete line to say.
fn last_line(text: &str) -> String {
    const TAIL: usize = 8 * 1024;
    let mut start = text.len().saturating_sub(TAIL);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    if start > 0 {
        let tail = plain(&text[start..]);
        // The first line of a tail may be cut short.
        if let Some((_, whole)) = tail.split_once('\n') {
            let line = last_lines(whole, 1);
            if !line.is_empty() {
                return line;
            }
        }
    }
    last_lines(&plain(text), 1)
}

/// Stops a run from another thread.
#[derive(Clone, Default, Debug)]
pub struct StopFlag(Arc<std::sync::atomic::AtomicBool>);

impl StopFlag {
    pub fn stop(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The line a prompt is on: what comes before it, back to the last line break.
fn prompt_line(text: &str) -> &str {
    text.rsplit('\n').next().unwrap_or("")
}

/// The earliest prompt in `fresh` among the next step and the standing rules.
fn next_prompt<'a>(fresh: &str, step: Option<&'a Rule>, always: &'a [Rule]) -> Option<(usize, &'a Rule, bool)> {
    let mut best: Option<(usize, &Rule, bool)> = None;
    for (rule, is_step) in step.into_iter().map(|r| (r, true)).chain(always.iter().map(|r| (r, false))) {
        if let Some(at) = fresh.find(&rule.prompt)
            && best.is_none_or(|b| at < b.0)
        {
            best = Some((at, rule, is_step));
        }
    }
    best
}

type Captured = Arc<Mutex<Vec<u8>>>;

/// Starts the job under `script` with its input piped, and everything it prints (both streams)
/// gathered into one buffer by reader threads. None when it can't be started.
// Its own child process: Mole is driven on a pseudo-terminal, answered as it asks, for as long
// as the person's job takes, which `sys::run_tool`'s timeout would cut short.
#[allow(clippy::disallowed_methods)]
fn spawn_captured(job: &Job) -> Option<(std::process::Child, std::process::ChildStdin, Captured)> {
    let mut command = Command::new("/usr/bin/script");
    command.args(["-q", "/dev/null", &job.program]).args(&job.args);
    environment(&mut command, "xterm-256color");
    // sudo's prompt in English, whatever the Mac's language, so Velm can recognise it.
    command.env("LANG", "en_US.UTF-8").env("LC_ALL", "en_US.UTF-8");
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(&mut command)?;
    let (Some(input), Some(out), Some(err)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        end(&mut child);
        return None;
    };
    let buffer = Captured::default();
    super::collect("velm.mole.output", out, buffer.clone());
    super::collect("velm.mole.output", err, buffer.clone());
    Some((child, input, buffer))
}

/// Mole's output so far: escape codes removed, carriage returns kept as line breaks. Built
/// from the new bytes only; an escape code or character cut off at the end of them waits in
/// `carry` for the rest.
#[derive(Default)]
struct Transcript {
    text: String,
    carry: Vec<u8>,
}

impl Transcript {
    /// Takes in `bytes`; returns how many bytes were dropped from the front of `text` to hold it
    /// to [`OUTPUT_CAP`].
    fn feed(&mut self, bytes: &[u8]) -> usize {
        self.carry.extend_from_slice(bytes);
        let mut end = match std::str::from_utf8(&self.carry) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => self.carry.len(),
        };
        if let Some(esc) = self.carry[..end].iter().rposition(|b| *b == 0x1B)
            && end - esc < 256
            && strip_escapes(&String::from_utf8_lossy(&self.carry[esc..end])).starts_with('\u{1B}')
        {
            end = esc;
        }
        let done: Vec<u8> = self.carry.drain(..end).collect();
        self.text.push_str(&strip_escapes(&String::from_utf8_lossy(&done)).replace('\r', "\n"));
        if self.text.len() <= OUTPUT_CAP {
            return 0;
        }
        let mut cut = self.text.len() - OUTPUT_CAP;
        while !self.text.is_char_boundary(cut) {
            cut += 1;
        }
        self.text.drain(..cut);
        cut
    }
}

fn running(child: &mut std::process::Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}

/// Mole clears typed-ahead keys just before it reads, so each key waits for it to.
fn press(input: &mut std::process::ChildStdin, key: &str) {
    std::thread::sleep(Duration::from_millis(400));
    input.write_all(key.as_bytes()).ok();
    input.flush().ok();
}

/// Answers one prompt; `before` is the output ahead of it. Err is how the job ends instead.
fn answer(input: &mut std::process::ChildStdin, reply: &Reply, before: &str, password: &mut dyn FnMut(bool) -> Option<String>) -> Result<(), Ended> {
    match reply {
        Reply::Keys(keys) => {
            for k in keys {
                press(input, k);
            }
        }
        Reply::ConfirmIf(expected) => {
            if !prompt_line(before).contains(expected.as_str()) {
                return Err(Ended::Refused("Mole's plan didn't match what you approved, so nothing was changed".into()));
            }
            press(input, ENTER);
        }
        Reply::Password => {
            let p = password(before.contains("Sorry, try again")).ok_or(Ended::Cancelled)?;
            input.write_all(format!("{p}\n").as_bytes()).ok();
            input.flush().ok();
        }
    }
    Ok(())
}

/// Asks a job still running to stop: Escape, then a hang-up (Mole cancels cleanly on either),
/// then SIGTERM if it is still there. Returns its exit code, or -1.
fn stop_child(child: &mut std::process::Child, input: &mut std::process::ChildStdin) -> i32 {
    if running(child) {
        input.write_all(ESCAPE.as_bytes()).ok();
        input.write_all(&[0x03]).ok();
        std::thread::sleep(Duration::from_millis(400));
        if running(child) {
            end(child);
        }
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    end(child);
    code
}

/// Runs a job on a pseudo-terminal (through `script`), so Mole behaves as it does for a person,
/// and answers its prompts as the job says: keys, a checked Enter, or a password asked for in
/// Velm's window. `progress` hears the line Mole is on; `password` gets whether the last one was
/// wrong, and returns None to cancel.
pub fn drive(job: &Job, stop: &StopFlag, progress: &mut dyn FnMut(&str), password: &mut dyn FnMut(bool) -> Option<String>) -> Outcome {
    let Some((mut child, mut input, buffer)) = spawn_captured(job) else { return Outcome { ended: Ended::NotStarted, text: String::new() } };
    let started = Instant::now();
    let mut scanned = 0usize;
    let mut step = 0usize;
    let mut ended = None;
    let mut transcript = Transcript::default();
    let mut last_change = Instant::now();
    let mut said = String::new();
    while running(&mut child) {
        std::thread::sleep(Duration::from_millis(150));
        let new = std::mem::take(&mut *buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let before = transcript.text.len();
        let dropped = transcript.feed(&new);
        scanned = scanned.saturating_sub(dropped);
        let t = transcript.text.as_str();
        if t.len() + dropped != before {
            last_change = Instant::now();
            let line = last_line(t);
            if line != said {
                progress(&line);
                said = line;
            }
        }
        if stop.stopped() {
            ended = Some(Ended::Stopped);
            break;
        }
        if started.elapsed() > job.timeout {
            ended = Some(Ended::TimedOut);
            break;
        }
        while scanned > t.len() || !t.is_char_boundary(scanned) {
            scanned = scanned.saturating_sub(1);
        }
        let fresh = &t[scanned..];
        if let Some((at, rule, is_step)) = next_prompt(fresh, job.steps.get(step), &job.always) {
            if let Err(why) = answer(&mut input, &rule.reply, &fresh[..at], password) {
                ended = Some(why);
                break;
            }
            if is_step {
                step += 1;
            }
            scanned += at + rule.prompt.len();
            last_change = Instant::now();
            continue;
        }
        if last_change.elapsed() > Duration::from_secs(120) {
            ended = Some(Ended::Stuck);
            break;
        }
    }
    let status = stop_child(&mut child, &mut input);
    std::thread::sleep(Duration::from_millis(50));
    Outcome { ended: ended.unwrap_or(Ended::Finished(status)), text: plain(&transcript.text) }
}

#[cfg(test)]
mod transcript_tests {
    use super::*;

    #[test]
    fn transcript_waits_for_a_split_escape_and_caps() {
        let mut t = Transcript::default();
        t.feed(b"a\x1b[3");
        assert_eq!(t.text, "a");
        t.feed(b"1mb\r");
        assert_eq!(t.text, "ab\n");
        let big = vec![b'x'; OUTPUT_CAP];
        assert_eq!(t.feed(&big), 3);
        assert_eq!(t.text.len(), OUTPUT_CAP);
    }

    #[test]
    fn the_line_it_is_on_matches_the_whole_transcript_read_from_its_tail() {
        let long = format!("start line\n{}\n⠴ Cleaning caches...\n\n", "é".repeat(20_000));
        assert_eq!(last_line(&long), last_lines(&plain(&long), 1));
        assert_eq!(last_line(&long), "Cleaning caches");
        let only = "é".repeat(20_000);
        assert_eq!(last_line(&only), last_lines(&plain(&only), 1));
    }
}
