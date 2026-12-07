//! Mole (github.com/tw93/Mole), the free open-source cleaner, driven from Loop.
//!
//! Loop never talks to the network itself. What reads (previews, the app list, the cleanup log)
//! runs `mole` and parses what it prints. What changes things runs `mole` on a pseudo-terminal,
//! inside Loop, with its questions answered as Loop's own page and dialogs decide (`drive`).
//! Installing and updating are Mole's installer reaching GitHub, only when asked.

use crate::sys::{self, Date};
use serde::Deserialize;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod drive;
mod uninstall;

pub use drive::*;
pub use uninstall::*;

pub const HOMEPAGE: &str = "https://github.com/tw93/Mole";
/// The official installer, as Mole's README gives it.
pub const INSTALL_SCRIPT: &str = "curl -fsSL https://raw.githubusercontent.com/tw93/mole/main/install.sh | bash"; // network: Mole's installer, run only when asked

#[derive(Clone, Debug, PartialEq)]
pub struct Install {
    pub path: String,
    pub version: Option<String>,
}

/// The jobs Mole does, in the order a page lists them. Uninstalling, which takes a list of apps,
/// is a `Job` of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Task {
    Clean,
    Optimize,
    Purge,
    Installer,
    Slim,
}

impl Task {
    pub const ALL: [Task; 5] = [Task::Clean, Task::Optimize, Task::Purge, Task::Installer, Task::Slim];

    /// (raw name, title, what it does, symbol).
    fn info(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Task::Clean => ("clean", "Clean", "Clear system, app, browser and developer tool caches and logs, and empty the Trash", "sparkles"),
            Task::Optimize => ("optimize", "Optimize", "Rebuild caches, repair preferences, and refresh DNS and databases", "wand.and.stars"),
            Task::Purge => ("purge", "Project artifacts", "Remove node_modules and build folders your projects can rebuild", "shippingbox"),
            Task::Installer => ("installer", "Installer files", "Remove disk images and installers you no longer need", "opticaldiscdrive"),
            Task::Slim => ("slim", "Slim apps", "Remove Intel code that universal apps don't need on Apple silicon", "scissors"),
        }
    }
    pub fn raw(self) -> &'static str {
        self.info().0
    }
    pub fn title(self) -> &'static str {
        self.info().1
    }
    pub fn detail(self) -> &'static str {
        self.info().2
    }
    pub fn symbol(self) -> &'static str {
        self.info().3
    }
}

/// Where Mole's installer and Homebrew put it.
pub fn candidates() -> Vec<String> {
    let home = sys::home_dir();
    let dirs = ["/opt/homebrew/bin".to_string(), "/usr/local/bin".into(), format!("{home}/.local/bin"), format!("{home}/bin")];
    dirs.iter().map(|d| format!("{d}/mole")).chain(dirs.iter().map(|d| format!("{d}/mo"))).collect()
}

pub fn is_executable(path: &str) -> bool {
    let c = crate::cf::cstr(path);
    std::path::Path::new(path).is_file() && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

pub fn locate() -> Option<String> {
    candidates().into_iter().find(|p| is_executable(p))
}

/// The installed copy, or None when there is none.
pub fn detect() -> Option<Install> {
    let path = locate()?;
    let output = run(&path, &["--version"], Duration::from_secs(10)).map(|r| r.1).unwrap_or_default();
    Some(Install { version: parse_version(&output), path })
}

/// The newer release Mole's own update check found, from the notice it keeps in
/// `~/.cache/mole/update_message` ("Update 1.76.0 available, run mo update"). Loop reads the
/// notice and never asks the network itself. None when there is no notice, when it predates the
/// installed copy, or when it offers this version or an older one.
pub fn update_available(install: &Install) -> Option<String> {
    let cache = format!("{}/.cache/mole/update_message", sys::home_dir());
    let modified = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if let (Some(notice), Some(binary)) = (modified(&cache), modified(&install.path))
        && notice < binary
    {
        return None;
    }
    offered_update(&std::fs::read_to_string(&cache).ok()?, install.version.as_deref())
}

/// Has Mole run its own update check, which it otherwise runs only for a command typed in
/// Terminal. Mole throttles it to one lookup a day (an hour after one that failed) and writes the
/// notice `update_available` reads; Loop itself connects to nothing. Loop loads Mole's entry
/// script without running a command (`MOLE_SKIP_MAIN`) and calls the check. Returns once the
/// lookup has answered, at once when Mole had no need to look, or after 15 seconds.
pub fn check_for_update(install: &Install) {
    // `mo` only hands over to the `mole` beside it, and loading it would run a command.
    let entry = match install.path.strip_suffix("/mo") {
        Some(dir) => format!("{dir}/mole"),
        None => install.path.clone(),
    };
    if !entry.ends_with("/mole") || !is_executable(&entry) {
        return;
    }
    let stamp = format!("{}/.cache/mole/version_check", sys::home_dir());
    let read = || std::fs::read_to_string(&stamp).unwrap_or_default();
    let before = read();
    // Mole's lookup runs in the background with its output closed, so this returns at once.
    let script = r#"source "$1" && declare -F check_for_updates >/dev/null && check_for_updates"#; // network: Mole's own daily update lookup
    let path = "PATH=/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
    let args = ["MOLE_TEST_MODE=1", "MOLE_SKIP_MAIN=1", "NO_COLOR=1", "TERM=dumb", path, "/bin/bash", "-c", script, "loop", &entry];
    sys::run_tool("/usr/bin/env", &args, Duration::from_secs(10));
    // Mole stamps a lookup it starts with an hour's wait, and a day's once it has answered.
    let started = read();
    if started == before {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline && read() == started {
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The version an update notice offers, when it is newer than `installed`.
pub fn offered_update(notice: &str, installed: Option<&str>) -> Option<String> {
    let words: Vec<&str> = notice.split_whitespace().collect();
    let at = words.iter().position(|w| *w == "Update")?;
    let offered = words.get(at + 1).filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let parts = |v: &str| v.split('.').map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    match installed {
        Some(i) if parts(offered) <= parts(i) => None,
        _ => Some(offered.to_string()),
    }
}

/// "Mole version 1.75.0" → "1.75.0".
pub fn parse_version(text: &str) -> Option<String> {
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
        if let Some(i) = words.iter().position(|w| w.to_lowercase() == "version")
            && let Some(next) = words.get(i + 1)
            && next.chars().next().is_some_and(char::is_numeric)
        {
            return Some(next.to_string());
        }
    }
    None
}

pub fn homebrew() -> Option<String> {
    ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"].into_iter().find(|p| is_executable(p)).map(str::to_owned)
}

/// Process groups of the Mole runs still going. Loop's exit ends them, so no scan Mole started
/// (its scripts and the tools they call) outlives Loop.
static RUNNING: Mutex<Vec<i32>> = Mutex::new(Vec::new());

extern "C" fn end_running() {
    for group in RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
        unsafe { libc::killpg(*group, libc::SIGTERM) };
    }
}

/// Starts a Mole process in a process group of its own and registers it with [`RUNNING`];
/// [`end`] ends the group and takes it off.
fn spawn(command: &mut Command) -> Option<std::process::Child> {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| unsafe {
        libc::atexit(end_running);
    });
    std::os::unix::process::CommandExt::process_group(command, 0);
    let child = command.spawn().ok()?;
    RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(child.id().cast_signed());
    Some(child)
}

/// Ends a Mole run's process group (whatever it left running too), takes it off [`RUNNING`] and
/// reaps the child: SIGTERM, up to two seconds of grace, then SIGKILL, so a Mole that ignores
/// TERM can't hang the wait.
fn end(child: &mut std::process::Child) {
    let group = child.id().cast_signed();
    // A group with nobody left in it is not signalled: its leader may have been reaped already,
    // and the number could by now belong to another process.
    if unsafe { libc::killpg(group, 0) } == 0 {
        unsafe { libc::killpg(group, libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    child.wait().ok();
    RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|g| *g != group);
}

fn environment(command: &mut Command, terminal: &str) {
    // An app is launched with a bare PATH; Mole calls on the same tools a shell would find.
    command
        .env("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        .env("NO_COLOR", "1")
        .env("TERM", terminal)
        .current_dir(sys::home_dir());
}

/// The most output kept from a Mole run; older output is dropped.
const OUTPUT_CAP: usize = 4 << 20;

/// Appends `bytes` to `buf`, dropping the oldest bytes beyond `cap`.
fn push_capped(buf: &mut Vec<u8>, bytes: &[u8], cap: usize) {
    buf.extend_from_slice(bytes);
    if buf.len() > cap {
        buf.drain(..buf.len() - cap);
    }
}

/// Copies a child's output stream into `into` on a thread of its own, until the stream ends.
fn collect(name: &str, mut stream: impl Read + Send + 'static, into: Arc<Mutex<Vec<u8>>>) -> std::thread::JoinHandle<()> {
    sys::spawn(name, move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = stream.read(&mut buf) {
            if n == 0 {
                break;
            }
            push_capped(&mut into.lock().unwrap_or_else(std::sync::PoisonError::into_inner), &buf[..n], OUTPUT_CAP);
        }
    })
}

/// Runs Mole with no terminal attached and returns its exit status and what it printed, ANSI
/// colour removed.
// Its own child process rather than `sys::run_tool`: the exit status matters, and both streams.
#[allow(clippy::disallowed_methods)]
pub fn run(path: &str, args: &[&str], timeout: Duration) -> Option<(i32, String)> {
    let mut command = Command::new(path);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    environment(&mut command, "dumb");
    // A preview isn't a cleanup: Mole logs none, or its history fills with Loop's checks until
    // `mo history` takes minutes to read it.
    if args.contains(&"--dry-run") {
        command.env("MO_NO_OPLOG", "1");
    }
    let mut child = spawn(&mut command)?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        end(&mut child);
        return None;
    };
    let collected = Arc::new(Mutex::new(Vec::new()));
    let t1 = collect("loop.mole.stdout", stdout, collected.clone());
    let t2 = collect("loop.mole.stderr", stderr, collected.clone());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() >= deadline => {
                end(&mut child);
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break None,
        }
    };
    // What Mole left running ends with it, or it would hold the output pipes open.
    end(&mut child);
    t1.join().ok();
    t2.join().ok();
    let status = status?;
    let data = collected.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    Some((status.code().unwrap_or(-1), plain(&String::from_utf8_lossy(&data))))
}

/// Text with terminal escape codes removed: colour and cursor codes (`ESC [ … letter`) and window
/// titles (`ESC ] … BEL`).
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\u{1B}') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let skip = if let Some(code) = after.strip_prefix('[') {
            let params = code.find(|c: char| !(c.is_ascii_digit() || c == ';' || c == '?')).unwrap_or(code.len());
            code[params..].chars().next().filter(char::is_ascii_alphabetic).map(|_| 1 + params + 1)
        } else if let Some(title) = after.strip_prefix(']') {
            // Ended by BEL, or by the string terminator ESC \.
            match (title.find('\u{07}'), title.find("\u{1B}\\")) {
                (Some(b), Some(st)) if st < b => Some(1 + st + 2),
                (Some(b), _) => Some(1 + b + 1),
                (None, Some(st)) => Some(1 + st + 2),
                (None, None) => None,
            }
        } else {
            None
        };
        if let Some(n) = skip { rest = &after[n..] } else {
            out.push('\u{1B}');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Terminal output as it would finally read: colour codes dropped, and of a line redrawn with
/// carriage returns (a spinner, a progress count) only the last drawing kept.
pub fn plain(text: &str) -> String {
    let no_escapes = strip_escapes(text);
    let lines: Vec<String> = no_escapes
        .split('\n')
        .map(|line| {
            let drawn = line.split('\r').rfind(|p| !p.trim().is_empty()).unwrap_or("");
            drawn.trim_end().to_string()
        })
        .collect();
    // No runs of blank lines, and none at either end.
    let mut kept: Vec<String> =
        lines.iter().enumerate().filter(|(i, l)| !(l.is_empty() && (*i == 0 || lines[i - 1].is_empty()))).map(|(_, l)| l.clone()).collect();
    while kept.last().is_some_and(std::string::String::is_empty) {
        kept.pop();
    }
    kept.join("\n")
}

/// What `--dry-run` says a job would do; Installer's opens its picker, which is read for the
/// files it lists. Nothing is changed.
pub fn preview(task: Task, path: &str) -> Option<String> {
    run(path, &[task.raw(), "--dry-run"], Duration::from_secs(120)).map(|r| r.1)
}

/// One thing a dry run found: "Maps geo tile cache", "4 items, 52.8MB".
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Finding {
    /// The section Mole put it under ("Developer tools"), empty when it uses none.
    pub group: String,
    pub name: String,
    /// What Mole said about it, "dry" and "would clean" removed.
    pub detail: String,
    pub bytes: u64,
}

/// A dry run, read: its one-line answer and what it found.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Report {
    /// "444.6MB · 125 items", "Would apply 2 optimizations", "Nothing to clean".
    pub summary: String,
    /// The space it would free, when it says.
    pub bytes: u64,
    /// Changes it would make that free no space (Optimize's repairs).
    pub changes: usize,
    pub findings: Vec<Finding>,
    /// Where Mole wrote the full list, when it did.
    pub list_file: Option<String>,
}

const FINE: [&str; 9] = ["already", "healthy", "valid", "skipped", "not available", "unavailable", "nothing to", "not needed", "up to date"];

/// The first size in a piece of text: "4 items, 52.8MB" → 52800000.
fn first_size(text: &str) -> u64 {
    text.split([' ', ',', '·', '(', ')']).find_map(|w| bytes(w).filter(|_| w.chars().next().is_some_and(|c| c.is_ascii_digit()))).unwrap_or(0)
}

/// A picker's row (Installer's): "➤ ○ Aside.dmg      210.7MB | Downloads", the arrow marking
/// the row under the cursor.
fn picker_row(line: &str) -> Option<Finding> {
    let row = line.trim_start_matches('➤').trim_start();
    if !((row.starts_with('○') || row.starts_with('●')) && row.contains(" | ")) {
        return None;
    }
    let row = row.trim_start_matches(['○', '●']).trim();
    let (left, folder) = row.rsplit_once(" | ").unwrap_or((row, ""));
    let left = left.trim();
    let (name, size) = match left.rsplit_once("  ") {
        Some((n, s)) if bytes(s.trim()).is_some() => (n.trim(), s.trim()),
        _ => (left, ""),
    };
    Some(Finding { group: folder.trim().to_string(), name: name.to_string(), detail: size.to_string(), bytes: bytes(size).unwrap_or(0) })
}

/// Reads what `<task> --dry-run` printed (as `plain` leaves it).
pub fn parse_report(text: &str) -> Report {
    let mut r = Report::default();
    let mut group = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        let lower = line.to_lowercase();
        if line.is_empty() || line.chars().all(|c| matches!(c, '=' | '-' | '─' | '━')) {
            continue;
        }
        if let Some(finding) = picker_row(line) {
            r.findings.push(finding);
            continue;
        }
        if let Some(rest) = line.strip_prefix('➤') {
            group = rest.trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("Potential space:") {
            r.summary = rest.trim().to_string();
            r.bytes = first_size(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix("Detailed file list:") {
            r.list_file = Some(rest.trim().to_string());
            continue;
        }
        if lower.starts_with("would apply") {
            r.changes = line.split(' ').find_map(|w| w.parse().ok()).unwrap_or(0);
            r.summary = line.to_string();
            continue;
        }
        // Slim's answer: "7 apps, 87.2MB of Intel code".
        if lower.contains(" of intel code") {
            r.summary = line.to_string();
            r.bytes = first_size(line);
            continue;
        }
        if lower.contains("dry run") || lower.starts_with("run without") || lower.starts_with("skipped in") || line.starts_with('⚙') {
            continue;
        }
        // "✓ Nothing to clean", "✓ No sustained high-CPU bottleneck detected".
        if line.starts_with('✓') {
            continue;
        }
        let item = line.strip_prefix('○').or_else(|| line.strip_prefix('•')).map(str::trim);
        let (name, detail) = match item {
            Some(t) => match t.rsplit_once(" · ") {
                Some((n, d)) => (n.trim().to_string(), d.trim().to_string()),
                None => (t.to_string(), String::new()),
            },
            // Slim lists apps in two columns: "IINA      74.3MB".
            None if raw.starts_with("  ") => {
                let Some((n, d)) = line.split_once("  ") else { continue };
                let d = d.trim();
                if bytes(d).is_none() {
                    continue;
                }
                (n.trim().to_string(), d.to_string())
            }
            None => continue,
        };
        let detail = detail.trim_end_matches(" dry").replace("would clean", "").trim().to_string();
        // A line that says something is already fine, which Optimize lists among what it would do.
        let lower = name.to_lowercase();
        let says_fine = FINE.iter().any(|w| lower.contains(w)) || lower.starts_with("no ");
        if name.is_empty() || (detail.is_empty() && says_fine) {
            continue;
        }
        r.findings.push(Finding { group: group.clone(), bytes: first_size(&detail), name, detail });
    }
    if r.bytes == 0 && r.changes == 0 {
        r.bytes = r.findings.iter().map(|f| f.bytes).sum();
    }
    if r.summary.is_empty() {
        r.summary = if r.findings.is_empty() {
            "Nothing to clean".into()
        } else {
            format!("{} item{}", r.findings.len(), if r.findings.len() == 1 { "" } else { "s" })
        };
    }
    r
}

// MARK: Cleanup history

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Session {
    pub command: String,
    #[serde(rename = "started_at")]
    pub started_at: String,
    pub items: i64,
    pub size: String,
    #[serde(rename = "failed_tasks", default)]
    pub failed_tasks: Option<i64>,
}

impl Session {
    pub fn date(&self) -> Option<Date> {
        let t = &self.started_at;
        if t.len() < 19 {
            return None;
        }
        let n = |r: std::ops::Range<usize>| t.get(r).and_then(|s| s.parse::<i32>().ok());
        Some(crate::time::make(n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?))
    }
    /// Previews ("clean-dry-run") and pickers closed without choosing anything are logged too;
    /// neither changed the Mac.
    pub fn is_real_run(&self) -> bool {
        !self.command.ends_with("dry-run") && (self.items > 0 || self.bytes() > 0 || self.failed_tasks.unwrap_or(0) > 0)
    }
    pub fn bytes(&self) -> u64 {
        bytes(&self.size).unwrap_or(0)
    }
}

#[derive(Deserialize)]
struct HistoryFile {
    sessions: Vec<Session>,
}

/// Mole's log of what it has cleaned, newest first.
pub fn history(path: &str, limit: usize) -> Option<Vec<Session>> {
    let (_, out) = run(path, &["history", "--json", "--limit", &limit.to_string()], Duration::from_secs(30))?;
    parse_history(&out)
}

pub fn parse_history(text: &str) -> Option<Vec<Session>> {
    let start = text.find('{')?;
    let file: HistoryFile = serde_json::from_str(&text[start..]).ok()?;
    Some(file.sessions.into_iter().filter(Session::is_real_run).collect())
}

/// "16.77GB" → 16770000000. Mole counts in thousands, as Finder does.
pub fn bytes(text: &str) -> Option<u64> {
    let units = [("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("KB", 1e3), ("B", 1.0)];
    let trimmed = text.trim().to_uppercase();
    for (unit, scale) in units {
        if let Some(n) = trimmed.strip_suffix(unit) {
            let v: f64 = n.trim().parse().ok()?;
            return Some((v * scale).max(0.0) as u64);
        }
    }
    None
}

#[cfg(test)]
mod end_tests {
    use super::*;

    #[test]
    fn output_keeps_the_newest_bytes() {
        let mut buf = Vec::new();
        push_capped(&mut buf, b"abcdef", 4);
        push_capped(&mut buf, b"gh", 4);
        assert_eq!(buf, b"efgh");
    }

    #[test]
    #[allow(clippy::disallowed_methods, reason = "a stand-in for a Mole that ignores SIGTERM, ended by the test itself")]
    fn end_kills_a_mole_that_ignores_term() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "trap '' TERM; while :; do sleep 1; done"]);
        let mut child = spawn(&mut command).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        end(&mut child);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(matches!(child.try_wait(), Ok(Some(_))));
    }
}
