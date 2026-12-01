//! Mole (github.com/tw93/Mole), the free open-source cleaner, driven from Velm.
//!
//! Velm never talks to the network itself. What reads (previews, the app list, the cleanup log)
//! runs `mole` and parses what it prints. What changes things runs `mole` on a pseudo-terminal,
//! inside Velm, with its questions answered as Velm's own page and dialogs decide (`drive`).
//! Installing and updating are Mole's installer reaching GitHub, only when asked.

use crate::sys::{self, Date};
use serde::Deserialize;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HOMEPAGE: &str = "https://github.com/tw93/Mole";
/// The official installer, as Mole's README gives it.
pub const INSTALL_SCRIPT: &str = "curl -fsSL https://raw.githubusercontent.com/tw93/mole/main/install.sh | bash";

#[derive(Clone, Debug, PartialEq)]
pub struct Install {
    pub path: String,
    pub version: Option<String>,
}

/// The jobs Mole does, in the order a page lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Task {
    Clean,
    Uninstall,
    Optimize,
    Purge,
    Installer,
    Slim,
}

impl Task {
    pub const ALL: [Task; 6] = [Task::Clean, Task::Uninstall, Task::Optimize, Task::Purge, Task::Installer, Task::Slim];

    pub fn raw(self) -> &'static str {
        match self {
            Task::Clean => "clean",
            Task::Uninstall => "uninstall",
            Task::Optimize => "optimize",
            Task::Purge => "purge",
            Task::Installer => "installer",
            Task::Slim => "slim",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Task::Clean => "Clean",
            Task::Uninstall => "Uninstall apps",
            Task::Optimize => "Optimize",
            Task::Purge => "Project artifacts",
            Task::Installer => "Installer files",
            Task::Slim => "Slim apps",
        }
    }
    pub fn detail(self) -> &'static str {
        match self {
            Task::Clean => "Caches, logs and the Trash: system, apps, browsers and developer tools",
            Task::Uninstall => "Remove apps along with the files they leave behind",
            Task::Optimize => "Rebuild caches, repair preferences, refresh DNS and databases",
            Task::Purge => "Old node_modules, build folders and other regenerable output",
            Task::Installer => "Disk images and installers that have done their job",
            Task::Slim => SLIM_DETAIL,
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Task::Clean => "sparkles",
            Task::Uninstall => "trash",
            Task::Optimize => "wand.and.stars",
            Task::Purge => "shippingbox",
            Task::Installer => "opticaldiscdrive",
            Task::Slim => "scissors",
        }
    }
    /// True when `--dry-run` prints what it found, so Velm can show it. Installer's opens its
    /// picker, which is read for the files it lists.
    pub fn previewable(self) -> bool {
        matches!(self, Task::Clean | Task::Optimize | Task::Purge | Task::Installer | Task::Slim)
    }
}

const SLIM_DETAIL: &str = "Strip Intel code from universal apps on Apple silicon";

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
/// `~/.cache/mole/update_message` ("Update 1.76.0 available, run mo update"). Velm reads the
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
            && next.chars().next().is_some_and(|c| c.is_numeric())
        {
            return Some(next.to_string());
        }
    }
    None
}

pub fn homebrew() -> Option<String> {
    ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"].into_iter().find(|p| is_executable(p)).map(str::to_owned)
}

fn environment(command: &mut Command, terminal: &str) {
    // An app is launched with a bare PATH; Mole calls on the same tools a shell would find.
    command
        .env("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        .env("NO_COLOR", "1")
        .env("TERM", terminal)
        .current_dir(sys::home_dir());
}

/// Runs Mole with no terminal attached and returns its exit status and what it printed, ANSI
/// colour removed.
pub fn run(path: &str, args: &[&str], timeout: Duration) -> Option<(i32, String)> {
    let mut command = Command::new(path);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    environment(&mut command, "dumb");
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    let collected = Arc::new(Mutex::new(Vec::new()));
    let (c1, c2) = (collected.clone(), collected.clone());
    let t1 = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            c1.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let t2 = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            c2.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= deadline => {
                unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
                break child.wait().ok()?;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    };
    let _ = t1.join();
    let _ = t2.join();
    let data = collected.lock().unwrap().clone();
    Some((status.code().unwrap_or(-1), plain(&String::from_utf8_lossy(&data))))
}

/// Text with terminal escape codes removed: colour and cursor codes (`ESC [ … letter`) always,
/// and window titles (`ESC ] … BEL`) when `titles` is true.
fn strip_escapes(text: &str, titles: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\u{1B}') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let skip = if let Some(code) = after.strip_prefix('[') {
            let params = code.find(|c: char| !(c.is_ascii_digit() || c == ';' || c == '?')).unwrap_or(code.len());
            code[params..].chars().next().filter(char::is_ascii_alphabetic).map(|_| 1 + params + 1)
        } else if let Some(title) = after.strip_prefix(']').filter(|_| titles) {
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
        match skip {
            Some(n) => rest = &after[n..],
            None => {
                out.push('\u{1B}');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Terminal output as it would finally read: colour codes dropped, and of a line redrawn with
/// carriage returns (a spinner, a progress count) only the last drawing kept.
pub fn plain(text: &str) -> String {
    let no_escapes = strip_escapes(text, true);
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
    while kept.last().is_some_and(|l| l.is_empty()) {
        kept.pop();
    }
    kept.join("\n")
}

/// What `--dry-run` says a job would do. Nothing is changed.
pub fn preview(task: Task, path: &str) -> Option<String> {
    if !task.previewable() {
        return None;
    }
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

/// The first size in a piece of text: "4 items, 52.8MB" → 52800000.
fn first_size(text: &str) -> u64 {
    text.split([' ', ',', '·', '(', ')']).find_map(|w| bytes(w).filter(|_| w.chars().next().is_some_and(|c| c.is_ascii_digit()))).unwrap_or(0)
}

/// Lines that say something is already fine, which Optimize lists among what it would do.
fn says_fine(text: &str) -> bool {
    let t = text.to_lowercase();
    ["already", "healthy", "valid", "skipped", "not available", "unavailable", "nothing to", "not needed", "up to date"].iter().any(|w| t.contains(w))
        || t.starts_with("no ")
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
        // A picker's row (Installer's): "➤ ○ Aside.dmg      210.7MB | Downloads", the arrow
        // marking the row under the cursor.
        let row = line.trim_start_matches('➤').trim_start();
        if (row.starts_with('○') || row.starts_with('●')) && row.contains(" | ") {
            let row = row.trim_start_matches(['○', '●']).trim();
            let (left, folder) = row.rsplit_once(" | ").unwrap_or((row, ""));
            let left = left.trim();
            let (name, size) = match left.rsplit_once("  ") {
                Some((n, s)) if bytes(s.trim()).is_some() => (n.trim(), s.trim()),
                _ => (left, ""),
            };
            r.findings.push(Finding { group: folder.trim().to_string(), name: name.to_string(), detail: size.to_string(), bytes: bytes(size).unwrap_or(0) });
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
        if name.is_empty() || (detail.is_empty() && says_fine(&name)) {
            continue;
        }
        r.findings.push(Finding { group: group.clone(), bytes: first_size(&detail), name, detail });
    }
    if r.bytes == 0 && r.changes == 0 {
        r.bytes = r.findings.iter().map(|f| f.bytes).sum();
    }
    if r.summary.is_empty() {
        r.summary = if !r.findings.is_empty() {
            format!("{} item{}", r.findings.len(), if r.findings.len() == 1 { "" } else { "s" })
        } else {
            "Nothing to clean".into()
        };
    }
    r
}

pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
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

// MARK: What takes space

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub size: u64,
    #[serde(rename = "is_dir", default)]
    pub is_dir: Option<bool>,
}

impl Entry {
    pub fn is_folder(&self) -> bool {
        self.is_dir.unwrap_or(false)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Usage {
    pub path: String,
    pub entries: Vec<Entry>,
    #[serde(rename = "large_files", default)]
    pub large_files: Option<Vec<Entry>>,
    #[serde(rename = "total_size", default)]
    pub total_size: Option<u64>,
    #[serde(rename = "scan_status", default)]
    pub scan_status: Option<String>,
}

impl Usage {
    /// False when some folders could not be read in full, so the sizes are lower bounds.
    pub fn complete(&self) -> bool {
        self.scan_status.as_deref().is_none_or(|s| s == "complete")
    }
}

/// What is inside a folder, largest first.
pub fn analyze(folder: &str, path: &str) -> Option<Usage> {
    let (_, out) = run(path, &["analyze", "--json", folder], Duration::from_secs(180))?;
    parse_usage(&out)
}

pub fn parse_usage(text: &str) -> Option<Usage> {
    let start = text.find('{')?;
    serde_json::from_str(&text[start..]).ok()
}

// MARK: Uninstalling apps

/// An app Mole can remove, as `mo uninstall --list` gives it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct App {
    pub name: String,
    #[serde(rename = "bundle_id", default)]
    pub bundle_id: Option<String>,
    #[serde(rename = "uninstall_name")]
    pub uninstall_name: String,
    pub path: String,
    #[serde(default)]
    pub size: Option<String>,
}

impl App {
    pub fn bytes(&self) -> u64 {
        self.size.as_deref().and_then(bytes).unwrap_or(0)
    }
}

pub fn apps(path: &str) -> Option<Vec<App>> {
    let (_, out) = run(path, &["uninstall", "--list"], Duration::from_secs(120))?;
    parse_apps(&out)
}

pub fn parse_apps(text: &str) -> Option<Vec<App>> {
    let start = text.find('[')?;
    serde_json::from_str(&text[start..]).ok()
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanItem {
    pub path: String,
    pub size: Option<String>,
    /// Personal data Mole holds back (browser profiles, VM disks) is listed but not ticked.
    pub selected: bool,
}

impl PlanItem {
    pub fn bytes(&self) -> u64 {
        self.size.as_deref().and_then(bytes).unwrap_or(0)
    }
}

/// What uninstalling an app would remove, from Mole's dry run.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Plan {
    pub files: Vec<PlanItem>,
    pub personal_data: Vec<PlanItem>,
}

impl Plan {
    pub fn removed(&self) -> Vec<PlanItem> {
        self.files.iter().chain(&self.personal_data).filter(|i| i.selected).cloned().collect()
    }
    pub fn bytes(&self) -> u64 {
        self.removed().iter().map(PlanItem::bytes).sum()
    }
}

pub fn plan(app: &App, path: &str) -> Option<Plan> {
    let (_, out) = run(path, &["uninstall", "--dry-run", &app.uninstall_name], Duration::from_secs(180))?;
    parse_plan(&out)
}

/// Reads the lists under "Files to be removed:" and "Personal data to remove":
/// `  ✓ ~/Library/Caches/com.example · 8.4MB`, ticked or not.
pub fn parse_plan(text: &str) -> Option<Plan> {
    #[derive(PartialEq)]
    enum Section {
        None,
        Files,
        Data,
    }
    let mut plan = Plan::default();
    let mut section = Section::None;
    let mut saw_heading = false;
    let home = sys::home_dir();
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.starts_with("Files to be removed") {
            section = Section::Files;
            saw_heading = true;
            continue;
        }
        if line.starts_with("Personal data") {
            section = Section::Data;
            saw_heading = true;
            continue;
        }
        if section == Section::None {
            continue;
        }
        let marks = [("✓", true), ("☑", true), ("○", false), ("☐", false), ("✗", false)];
        let Some((mark, selected)) = marks.iter().find(|(m, _)| line.starts_with(&format!("{m} "))) else {
            // A blank line or the next heading ends the list; the app's own summary line
            // ("◎ Name · 17.6MB") sits inside it and is skipped.
            if !line.is_empty() && !line.starts_with('◎') {
                section = Section::None;
            }
            continue;
        };
        let mut body = line[mark.len() + 1..].to_string();
        let mut size = None;
        if let Some(dot) = body.rfind(" · ") {
            size = Some(body[dot + " · ".len()..].trim().to_string());
            body.truncate(dot);
        }
        let path = match body.strip_prefix("~/") {
            Some(rest) => format!("{home}/{rest}"),
            None => body,
        };
        let item = PlanItem { path, size, selected: *selected };
        if section == Section::Files {
            plan.files.push(item);
        } else {
            plan.personal_data.push(item);
        }
    }
    if saw_heading { Some(plan) } else { None }
}


// MARK: Running Mole inside Velm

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
            args: args.iter().map(|a| a.to_string()).collect(),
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
            Task::Uninstall => Job::new(path, &["uninstall"], 10),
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
        match homebrew() {
            Some(brew) => Job::new(&brew, &["install", "mole"], 15),
            None => Job::new("/bin/bash", &["-c", INSTALL_SCRIPT], 15),
        }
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
            Ended::Cancelled => "Cancelled: no password was given".into(),
            Ended::Stopped => "Stopped".into(),
            Ended::Refused(why) => why.clone(),
            Ended::Stuck => "Mole waited for an answer Velm doesn't know, so it was stopped".into(),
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

/// Runs a job on a pseudo-terminal (through `script`), so Mole behaves as it does for a person,
/// and answers its prompts as the job says: keys, a checked Enter, or a password asked for in
/// Velm's window. `progress` hears the line Mole is on; `password` gets whether the last one was
/// wrong, and returns None to cancel.
pub fn drive(job: &Job, stop: &StopFlag, progress: &mut dyn FnMut(&str), password: &mut dyn FnMut(bool) -> Option<String>) -> Outcome {
    let mut command = Command::new("/usr/bin/script");
    command.args(["-q", "/dev/null", &job.program]).args(&job.args);
    environment(&mut command, "xterm-256color");
    // sudo's prompt in English, whatever the Mac's language, so Velm can recognise it.
    command.env("LANG", "en_US.UTF-8").env("LC_ALL", "en_US.UTF-8");
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let Ok(mut child) = command.spawn() else { return Outcome { ended: Ended::NotStarted, text: String::new() } };
    let (Some(mut input), Some(out), Some(err)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        return Outcome { ended: Ended::NotStarted, text: String::new() };
    };
    let buffer = Arc::new(Mutex::new(Vec::<u8>::new()));
    for mut stream in [Box::new(out) as Box<dyn Read + Send>, Box::new(err)] {
        let b = buffer.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = stream.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                b.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
        });
    }
    // Escape codes removed, carriage returns kept as line breaks.
    let text = || -> String {
        let raw = String::from_utf8_lossy(&buffer.lock().unwrap()).into_owned();
        strip_escapes(&raw, true).replace('\r', "\n")
    };
    let running = |c: &mut std::process::Child| matches!(c.try_wait(), Ok(None));
    // Mole clears typed-ahead keys just before it reads, so each key waits for it to.
    let press = |input: &mut std::process::ChildStdin, key: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let _ = input.write_all(key.as_bytes());
        let _ = input.flush();
    };

    let started = Instant::now();
    let mut scanned = 0usize;
    let mut step = 0usize;
    let mut ended = None;
    let mut last_len = 0usize;
    let mut last_change = Instant::now();
    let mut said = String::new();
    while running(&mut child) {
        std::thread::sleep(Duration::from_millis(150));
        let t = text();
        if t.len() != last_len {
            last_len = t.len();
            last_change = Instant::now();
            let line = last_lines(&plain(&t), 1);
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
            match &rule.reply {
                Reply::Keys(keys) => {
                    for k in keys {
                        press(&mut input, k);
                    }
                }
                Reply::ConfirmIf(expected) => {
                    if !prompt_line(&fresh[..at]).contains(expected.as_str()) {
                        ended = Some(Ended::Refused("Mole's plan didn't match what was approved, so nothing was changed".into()));
                        break;
                    }
                    press(&mut input, ENTER);
                }
                Reply::Password => {
                    let wrong = fresh[..at].contains("Sorry, try again");
                    match password(wrong) {
                        Some(p) => {
                            let _ = input.write_all(format!("{p}\n").as_bytes());
                            let _ = input.flush();
                        }
                        None => {
                            ended = Some(Ended::Cancelled);
                            break;
                        }
                    }
                }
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
    if running(&mut child) {
        // Escape, then a hang-up: Mole cancels cleanly on either.
        let _ = input.write_all(ESCAPE.as_bytes());
        let _ = input.write_all(&[0x03]);
        std::thread::sleep(Duration::from_millis(400));
        if running(&mut child) {
            unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        }
    }
    let status = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    std::thread::sleep(Duration::from_millis(50));
    Outcome { ended: ended.unwrap_or(Ended::Finished(status)), text: plain(&text()) }
}
