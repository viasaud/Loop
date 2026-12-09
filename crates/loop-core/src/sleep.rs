//! What is keeping the Mac awake, and when it slept and woke, and why: read from power assertions, `pmset` and the power log store.

use crate::cf::{self, CFTypeRef, Dict, DictExt, Value};
use crate::models::Pid;
use crate::processes as proc_kit;
use crate::sys::{self, Date, DISTANT_PAST};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

// MARK: - What is keeping the Mac awake

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockerKind {
    /// The Mac will not go to sleep on its own.
    System,
    /// The display will not dim and turn off on its own (and so neither will the Mac).
    Display,
}

/// A process holding the Mac, or its display, awake. Read from macOS's power assertions, which
/// any app may look at: no permission is needed.
#[derive(Clone, Debug, PartialEq)]
pub struct SleepBlocker {
    /// The process the hold is for: the one that asked `caffeinate` to hold it, for instance.
    pub pid: Pid,
    pub name: String,
    /// The process that holds the assertion, when it holds it for another.
    pub holder_pid: Pid,
    pub holder_name: Option<String>,
    /// What the process said the hold is for.
    pub reason: String,
    pub kind: BlockerKind,
    /// The assertion's type as `IOKit` names it: `PreventUserIdleSystemSleep` and the like.
    pub assertion_type: String,
    pub since: Option<Date>,
    pub assertion_id: i64,
    /// True for macOS's own processes.
    pub is_system: bool,
    /// The app it belongs to, when there is one.
    pub bundle_path: Option<String>,
}

impl SleepBlocker {
    pub fn id(&self) -> String {
        format!("{}:{}", self.holder_pid, self.assertion_id)
    }
}

const SYSTEM_TYPES: &[&str] = &["PreventUserIdleSystemSleep", "PreventSystemSleep", "NoIdleSleepAssertion"];
const DISPLAY_TYPES: &[&str] = &["PreventUserIdleDisplaySleep", "NoDisplaySleepAssertion"];

/// Every hold on sleep right now, most far-reaching first, then longest-held.
pub fn current_blockers() -> Vec<SleepBlocker> {
    let mut raw: CFTypeRef = std::ptr::null();
    if unsafe { sys::IOPMCopyAssertionsByProcess(&raw mut raw) } != 0 {
        return Vec::new();
    }
    let Some(raw) = cf::Owned::new(raw) else { return Vec::new() };
    let mut result = Vec::new();
    for (key, value) in unsafe { cf::dict_pairs(raw.0) } {
        let Some(pid) = key.as_i64() else { continue };
        for assertion in value.as_array().unwrap_or(&[]) {
            if let Some(d) = assertion.as_dict() && let Some(b) = blocker(pid as Pid, d) {
                result.push(b);
            }
        }
    }
    sorted_blockers(result)
}

pub fn sorted_blockers(mut blockers: Vec<SleepBlocker>) -> Vec<SleepBlocker> {
    blockers.sort_by(|a, b| {
        a.is_system
            .cmp(&b.is_system)
            .then_with(|| (a.kind != BlockerKind::Display).cmp(&(b.kind != BlockerKind::Display)))
            .then_with(|| a.since.unwrap_or(f64::INFINITY).total_cmp(&b.since.unwrap_or(f64::INFINITY)))
    });
    blockers
}

pub fn blocker(holder: Pid, a: &Dict) -> Option<SleepBlocker> {
    let kind_name = a.str("AssertionTrueType").or(a.str("AssertType")).unwrap_or("");
    let kind = if DISPLAY_TYPES.contains(&kind_name) {
        BlockerKind::Display
    } else if SYSTEM_TYPES.contains(&kind_name) {
        BlockerKind::System
    } else {
        return None;
    };
    // A level of zero is an assertion that exists but is switched off.
    if a.i64("AssertLevel") == Some(0) {
        return None;
    }
    let reason = a.str("AssertName").unwrap_or("").to_string();
    let holder_name = a.str("Process Name").map_or_else(|| proc_kit::name(holder), str::to_owned);
    // macOS's own "the display is on, so don't sleep" is a consequence, not a cause.
    if holder_name == "powerd" && reason.starts_with("Powerd - Prevent sleep while display is on") {
        return None;
    }
    let behalf = a.i64("AssertionOnBehalfOfPID").map(|p| p as Pid);
    let pid = behalf.filter(|&p| p > 0 && p != holder).unwrap_or(holder);
    let path = proc_kit::path(pid);
    let name = if pid == holder {
        holder_name.clone()
    } else {
        let n = proc_kit::name(pid);
        if n.is_empty() { format!("Process {pid}") } else { n }
    };
    Some(SleepBlocker {
        pid,
        name: if name.is_empty() { format!("Process {pid}") } else { name },
        holder_pid: holder,
        holder_name: if pid == holder { None } else { Some(holder_name) },
        reason,
        kind,
        assertion_type: kind_name.to_string(),
        since: match a.get("AssertStartWhen") {
            Some(Value::Date(d)) => Some(*d),
            _ => None,
        },
        assertion_id: a.i64("AssertionId").unwrap_or(0),
        is_system: proc_kit::is_system_path(&path),
        bundle_path: proc_kit::bundle_path(&path),
    })
}

// MARK: - When the Mac slept and woke, and why

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerEventKind {
    Sleep,
    /// A full wake: the display came on.
    Wake,
    /// A wake with the display off, for maintenance, Power Nap or a network request.
    DarkWake,
}

/// One entry from macOS's power log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PowerEvent {
    #[serde(with = "crate::time::swift_date")]
    pub date: Date,
    pub kind: PowerEventKind,
    /// The log's own words: the sleep reason ("Clamshell Sleep"), or what the wake was "due to".
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charge: Option<i64>,
    #[serde(rename = "onBattery", default, skip_serializing_if = "Option::is_none")]
    pub on_battery: Option<bool>,
    /// For a wake that was scheduled: the process that asked for it, and what it said.
    #[serde(rename = "requestedBy", default, skip_serializing_if = "Option::is_none")]
    pub requested_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
}

impl PowerEvent {
    pub fn new(date: Date, kind: PowerEventKind, reason: &str) -> PowerEvent {
        PowerEvent { date, kind, reason: reason.into(), charge: None, on_battery: None, requested_by: None, request: None }
    }

    /// Why, as the log puts it, sorted into kinds.
    pub fn cause(&self) -> WakeCause {
        if self.kind == PowerEventKind::Sleep {
            WakeCause::Sleep(sleep_reason(&self.reason))
        } else {
            wake_cause(&self.reason, self.requested_by.as_deref(), self.request.as_deref())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WakeCause {
    You,
    Lid,
    PowerButton,
    Scheduled(String),
    Network,
    Device(String),
    Power,
    Other(String),
    Sleep(String),
}

impl WakeCause {
    /// True when a person woke the Mac, rather than the Mac waking itself.
    pub fn is_person(&self) -> bool {
        matches!(self, WakeCause::You | WakeCause::Lid | WakeCause::PowerButton)
    }

    pub fn text(&self) -> String {
        match self {
            WakeCause::You => "Keyboard or trackpad".into(),
            WakeCause::Lid => "Lid opened".into(),
            WakeCause::PowerButton => "Power button".into(),
            WakeCause::Scheduled(who) => who.clone(),
            WakeCause::Network => "Network traffic or Wake on LAN".into(),
            WakeCause::Device(what) => what.clone(),
            WakeCause::Power => "Power source changed".into(),
            WakeCause::Other(raw) => {
                if raw.is_empty() {
                    "No reason logged".into()
                } else {
                    raw.clone()
                }
            }
            WakeCause::Sleep(why) => why.clone(),
        }
    }
}

/// A scheduled wake request: the process, its request, and what it said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WakeRequest {
    pub process: String,
    pub request: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<String>,
}

/// Sleeps and wakes from the last `days`, read straight from macOS's power log store. Each
/// day's file is read once: finished days never change, so they come from a small cache, and
/// today's is read again only when it has grown. Falls back to `pmset -g log` (several seconds
/// of processor time) only if the store can't be read.
pub fn read_sleep_log(days: i64, now: Date) -> Vec<PowerEvent> {
    let since = now - days as f64 * 86400.0;
    if let Some(events) = shared().events(since, DIRECTORY) {
        return events;
    }
    // `pmset -g log` takes seconds of processor time, so its answer is kept for a while.
    static CACHE: std::sync::Mutex<Option<(i64, std::time::Instant, Vec<PowerEvent>)>> = std::sync::Mutex::new(None);
    // The lock is let go while pmset runs, which can take most of its 90 s.
    {
        let cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((d, at, events)) = &*cache
            && *d == days
            && at.elapsed() < PMSET_CACHE
        {
            return events.iter().filter(|e| e.date >= since).cloned().collect();
        }
    }
    let events = read_from_pmset(since);
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((days, std::time::Instant::now(), events.clone()));
    events
}

const PMSET_CACHE: Duration = Duration::from_secs(600);

/// The slow way: what `pmset -g log` prints, parsed.
pub fn read_from_pmset(since: Date) -> Vec<PowerEvent> {
    let Some(data) = sys::run_tool("/usr/bin/pmset", &["-g", "log"], Duration::from_secs(90)) else { return Vec::new() };
    parse_sleep_log(&data, since)
}

/// Parses what `pmset -g log` printed.
pub fn parse_sleep_log(data: &[u8], since: Date) -> Vec<PowerEvent> {
    let mut parser = Parser::new(since);
    parser.feed(data);
    parser.events
}

/// The three kinds of entry in the power log that become events, named as the log names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    Sleep,
    Wake,
    DarkWake,
}

impl Transition {
    pub fn from_name(name: &str) -> Option<Transition> {
        match name {
            "Sleep" => Some(Transition::Sleep),
            "Wake" => Some(Transition::Wake),
            "DarkWake" => Some(Transition::DarkWake),
            _ => None,
        }
    }
}

pub struct Parser {
    pub since: Date,
    pub events: Vec<PowerEvent>,
    /// The scheduled wake macOS marked as next, from the last "Wake Requests" line.
    pub next_request: Option<WakeRequest>,
}

/// Parses "2026-11-30 10:00:00 +0100".
pub fn parse_log_date(text: &str) -> Option<Date> {
    if text.len() < 25 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| text.get(r).and_then(|s| s.parse::<i32>().ok());
    let base = crate::time::make_utc(crate::time::Civil {
        year: n(0..4)?,
        month: n(5..7)?,
        day: n(8..10)?,
        hour: n(11..13)?,
        minute: n(14..16)?,
        second: n(17..19)?,
    });
    let sign = match text.as_bytes()[20] {
        b'+' => 1.0,
        b'-' => -1.0,
        _ => return None,
    };
    let oh = f64::from(n(21..23)?);
    let om = f64::from(n(23..25)?);
    Some(base - sign * (oh * 3600.0 + om * 60.0))
}

impl Parser {
    pub fn new(since: Date) -> Parser {
        Parser { since, events: Vec::new(), next_request: None }
    }

    /// The log's lines start with a date, a time and an offset (26 characters), then the kind of
    /// entry padded to 20, then a tab and the details.
    pub fn feed(&mut self, data: &[u8]) {
        for raw in data.split(|&b| b == b'\n') {
            // Only the few kinds that matter are turned into text: the log is mostly assertions,
            // hundreds of thousands of lines of them.
            if raw.len() > 48 && raw[0] == b'2' && matches!(raw[26], b'S' | b'W' | b'D') {
                self.handle(&String::from_utf8_lossy(raw));
            }
        }
    }

    pub fn handle(&mut self, line: &str) {
        if line.chars().count() <= 47 {
            return;
        }
        let Some(tab) = line.find('\t') else { return };
        let head = &line[..tab];
        let kind = head.get(26..).unwrap_or("").trim();
        let details = line[tab + 1..].trim();
        if kind == "Wake Requests" {
            self.next_request = scheduled_request(details);
            return;
        }
        let Some(transition) = Transition::from_name(kind) else { return };
        let Some(date) = line.get(..25).and_then(parse_log_date) else { return };
        self.record(transition, date, details, charge(details));
    }

    /// One sleep or wake, however it was read.
    pub fn record(&mut self, kind: Transition, date: Date, details: &str, reading: ChargeReading) {
        if date < self.since {
            if kind != Transition::Sleep {
                self.next_request = None;
            }
            return;
        }
        if kind == Transition::Sleep {
            if !details.starts_with("Entering Sleep") {
                return;
            }
            let mut e = PowerEvent::new(date, PowerEventKind::Sleep, &quoted(details).unwrap_or_default());
            e.charge = reading.percent;
            e.on_battery = reading.on_battery;
            self.events.push(e);
        } else {
            let reason = due_to(details).unwrap_or_else(|| details.to_string());
            // A dark wake that the person then turned into a full one is a wake by them.
            let full = kind == Transition::Wake || details.starts_with("DarkWake to FullWake");
            let mut e = PowerEvent::new(date, if full { PowerEventKind::Wake } else { PowerEventKind::DarkWake }, &reason);
            e.charge = reading.percent;
            e.on_battery = reading.on_battery;
            if (reason.contains("rtc") || reason.to_lowercase().contains("maintenance") || reason.contains("SleepService"))
                && let Some(r) = &self.next_request
            {
                e.requested_by = Some(r.process.clone());
                e.request = Some(r.info.clone().unwrap_or_else(|| r.request.clone()));
            }
            self.events.push(e);
            self.next_request = None;
        }
    }

    /// One entry from macOS's own power log store, its fields as stored.
    pub fn record_fields(&mut self, domain: &str, date: Date, message: Option<&str>, fields: &HashMap<String, String>) {
        if domain == "ClientWakeRequests" {
            self.next_request = Self::chosen_request(fields);
            return;
        }
        let Some(transition) = Transition::from_name(domain) else { return };
        let reading = ChargeReading {
            percent: fields.get("batterypercentage").and_then(|c| c.parse().ok()),
            on_battery: fields.get("powersource").and_then(|s| on_battery(s)),
        };
        self.record(transition, date, message.unwrap_or(""), reading);
    }

    /// The request macOS chose to act on is the one that will cause the next wake.
    fn chosen_request(fields: &HashMap<String, String>) -> Option<WakeRequest> {
        let chosen = fields.get("WakeRequestChosen")?;
        let process = fields.get(&format!("WakeAppName{chosen}"))?;
        Some(WakeRequest {
            process: process.clone(),
            request: fields.get(&format!("WakeType{chosen}")).cloned().unwrap_or_default(),
            info: fields.get(&format!("WakeClientInfo{chosen}")).cloned(),
        })
    }
}

/// The scheduled wake macOS will act on next: the request marked with a star.
pub fn scheduled_request(details: &str) -> Option<WakeRequest> {
    let star = details.find("[*process=")?;
    let rest = &details[star + "[*process=".len()..];
    let close = rest.find(']')?;
    let body = &rest[..close];
    let process: String = body.chars().take_while(|&c| c != ' ').collect();
    let request = field("request", body).unwrap_or_default();
    let info = body.find("info=\"").map(|i| body[i + 6..].chars().take_while(|&c| c != '"').collect());
    Some(WakeRequest { process, request, info })
}

fn field(name: &str, text: &str) -> Option<String> {
    let key = format!("{name}=");
    let i = text.find(&key)?;
    Some(text[i + key.len()..].chars().take_while(|&c| c != ' ').collect())
}

pub fn quoted(text: &str) -> Option<String> {
    let open = text.find('\'')?;
    let after = &text[open + 1..];
    let close = after.find('\'')?;
    Some(after[..close].to_string())
}

pub fn due_to(text: &str) -> Option<String> {
    let i = text.find("due to ")?;
    let mut reason = &text[i + 7..];
    if let Some(u) = reason.find(" Using ") {
        reason = &reason[..u];
    }
    Some(reason.trim().to_string())
}

/// Whether the log's power source ("Batt", "AC") is the battery; None when it names neither.
fn on_battery(source: &str) -> Option<bool> {
    let source = source.to_uppercase();
    if source.starts_with("BATT") {
        Some(true)
    } else if source.starts_with("AC") {
        Some(false)
    } else {
        None
    }
}

/// The charge percentage and power source a log line reports, each when it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChargeReading {
    pub percent: Option<i64>,
    pub on_battery: Option<bool>,
}

pub fn charge(text: &str) -> ChargeReading {
    let on_battery = text.find("Using ").and_then(|i| on_battery(text[i + 6..].split(' ').next().unwrap_or("")));
    let Some(i) = text.find("Charge:") else { return ChargeReading { percent: None, on_battery } };
    let digits: String = text[i + 7..].chars().skip_while(|&c| c == ' ').take_while(|c| c.is_numeric()).collect();
    ChargeReading { percent: digits.parse().ok(), on_battery }
}

// MARK: Reasons

/// The sleep reason exactly as macOS logs it ("Clamshell Sleep", "Idle Sleep").
pub fn sleep_reason(raw: &str) -> String {
    if raw.is_empty() { "No reason logged".into() } else { raw.into() }
}

pub fn wake_cause(raw: &str, requested_by: Option<&str>, request: Option<&str>) -> WakeCause {
    let lower = raw.to_lowercase();
    let words: HashSet<&str> = lower.split(|c: char| !c.is_alphabetic() && !c.is_numeric() && c != '.').filter(|w| !w.is_empty()).collect();
    if words.contains("lid") || lower.contains("lidopen") {
        return WakeCause::Lid;
    }
    if lower.contains("pwrbtn") || lower.contains("powerbutton") || lower.contains("power button") || words.contains("pwrb") {
        return WakeCause::PowerButton;
    }
    if lower.contains("hid activity") || lower.contains("useractivity") || lower.contains("keyboard") || lower.contains("multi-touch") {
        return WakeCause::You;
    }
    if lower.contains("rtc") || lower.contains("maintenance") || lower.contains("sleepservice") {
        return WakeCause::Scheduled(scheduled_text(requested_by, request, &lower));
    }
    // TCP keep-alive offload: a connection an app keeps open while the Mac sleeps had traffic.
    if ["e_tko", "arpt", "wlan", "en0", "network", "magic packet", "wake on lan"].iter().any(|k| lower.contains(k)) {
        return WakeCause::Network;
    }
    // The chip that does both: either could have woken it.
    if lower.contains("wifibt") || lower.contains("wifi") {
        return WakeCause::Device("Wi-Fi or Bluetooth".into());
    }
    if lower.contains("xhc") || lower.contains("usb") {
        return WakeCause::Device("USB device".into());
    }
    if lower.contains("bluetooth") || lower.contains("bt.") {
        return WakeCause::Device("Bluetooth device".into());
    }
    if lower.contains("ac attach") || lower.contains("adapter") || lower.contains("power source") {
        return WakeCause::Power;
    }
    WakeCause::Other(raw.to_string())
}

/// Who asked for a scheduled wake: the process that requested it, and what it logged with the
/// request (for dasd, the background task's identifier).
pub fn scheduled_text(requested_by: Option<&str>, request: Option<&str>, raw: &str) -> String {
    let info = request.unwrap_or("").trim();
    match requested_by {
        Some("dasd") => {
            // "com.apple.dasd:501:com.apple.Backup.Hourly": the task is the last part.
            info.split(':').rfind(|s| !s.is_empty()).filter(|t| t.contains('.')).map_or_else(|| "Scheduled background task".into(), |task| format!("Background task: {task}"))
        }
        Some(process) if info.is_empty() => format!("Scheduled by {process}"),
        Some(process) => format!("{process}: {info}"),
        None => {
            if raw.contains("maintenance") { "Maintenance (no request logged)".into() } else { "Scheduled wake (no request logged)".into() }
        }
    }
}

/// What a stretch of the power log adds up to.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SleepSummary {
    pub asleep: f64,
    pub sleeps: i64,
    pub wakes_by_person: i64,
    pub wakes_on_its_own: i64,
    /// Darkwakes and full wakes the Mac made by itself, by cause, most frequent first.
    pub causes: Vec<(String, i64)>,
    /// Battery charge lost while asleep on battery, in percentage points.
    pub drained: i64,
}

impl SleepSummary {
    /// Works out the figures for the time from `since` on. Events before it may be passed: a
    /// sleep already going on at `since` then counts, with only its time after `since`, so every
    /// wake counted ends a sleep counted. A sleep the log has no wake for yet is left out.
    pub fn new(events: &[PowerEvent], since: Date) -> SleepSummary {
        let mut s = SleepSummary::default();
        let mut ordered: Vec<&PowerEvent> = events.iter().collect();
        ordered.sort_by(|a, b| a.date.total_cmp(&b.date));
        let mut counts: HashMap<String, i64> = HashMap::new();
        let mut sleep_start: Option<&PowerEvent> = None;
        for e in ordered {
            match e.kind {
                PowerEventKind::Sleep => {
                    sleep_start = Some(e);
                }
                PowerEventKind::Wake | PowerEventKind::DarkWake => {
                    let start = sleep_start.take();
                    if e.date < since {
                        continue;
                    }
                    if let Some(start) = start {
                        s.sleeps += 1;
                        s.asleep += e.date - start.date.max(since);
                        s.drained += drained(start, e, since);
                    }
                    let cause = e.cause();
                    if cause.is_person() {
                        s.wakes_by_person += 1;
                    } else {
                        s.wakes_on_its_own += 1;
                        *counts.entry(cause.text()).or_insert(0) += 1;
                    }
                }
            }
        }
        let mut causes: Vec<(String, i64)> = counts.into_iter().collect();
        causes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        s.causes = causes;
        s
    }
}

/// The stretches the Mac was asleep, from each sleep to the wake (dark or full) that ended it,
/// oldest first. A sleep the log has no wake for yet is left out.
pub fn asleep_intervals(events: &[PowerEvent]) -> Vec<(Date, Date)> {
    let mut ordered: Vec<&PowerEvent> = events.iter().collect();
    ordered.sort_by(|a, b| a.date.total_cmp(&b.date));
    let mut out = Vec::new();
    let mut start: Option<Date> = None;
    for e in ordered {
        match e.kind {
            PowerEventKind::Sleep => start = Some(e.date),
            PowerEventKind::Wake | PowerEventKind::DarkWake => {
                if let Some(s) = start.take() && e.date > s {
                    out.push((s, e.date));
                }
            }
        }
    }
    out
}

/// Seconds of the saved minute starting at `minute` the Mac was awake, given `asleep` from
/// [`asleep_intervals`]. A minute is saved whenever Loop took a reading in it, so one holding a
/// dark wake of a few seconds is mostly sleep, and counting it as a whole minute would add time
/// and energy that were never used. At least a second, since a reading was taken.
pub fn awake_seconds(asleep: &[(Date, Date)], minute: Date) -> f64 {
    let end = minute + 60.0;
    // The intervals are in order: start from the first that could reach into the minute.
    let first = asleep.partition_point(|&(_, e)| e <= minute);
    let mut slept = 0.0;
    for &(s, e) in &asleep[first..] {
        if s >= end {
            break;
        }
        slept += e.min(end) - s.max(minute);
    }
    (60.0 - slept).clamp(1.0, 60.0)
}

// MARK: - The power log store

// Reads macOS's power log store (`/var/log/powermanagement`, one file a day) without `pmset`,
// which spends seconds of processor time printing hundreds of thousands of assertion lines.
// The store is the old Apple System Log format: fixed records that point at their strings. Loop
// walks the records, looks only at each one's domain, and decodes the sleeps, wakes and wake
// requests.

pub const DIRECTORY: &str = "/private/var/log/powermanagement";
pub const DOMAINS: &[&str] = &["Sleep", "Wake", "DarkWake", "ClientWakeRequests"];

/// What one day's file held, and how big it was when it was read.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub size: i64,
    pub modified: f64,
    pub events: Vec<PowerEvent>,
    /// The wake request still waiting when the file ended, for the first wake of the next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing: Option<WakeRequest>,
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: i64,
    files: HashMap<String, Entry>,
}

struct State {
    entries: HashMap<String, Entry>,
    loaded_cache: bool,
}

pub struct PowerLogStore {
    state: Mutex<State>,
    cache: Option<PathBuf>,
}

pub fn shared() -> &'static PowerLogStore {
    static S: OnceLock<PowerLogStore> = OnceLock::new();
    S.get_or_init(|| PowerLogStore::new(crate::apphistory::default_directory().map(|d| d.join("power-log.json"))))
}

impl PowerLogStore {
    pub fn new(cache: Option<PathBuf>) -> PowerLogStore {
        PowerLogStore { state: Mutex::new(State { entries: HashMap::new(), loaded_cache: false }), cache }
    }

    /// Sleeps and wakes at or after `since`, oldest first. None when the store can't be read.
    pub fn events(&self, since: Date, directory: &str) -> Option<Vec<PowerEvent>> {
        let mut st = crate::sys::lock(&self.state);
        if !st.loaded_cache {
            st.loaded_cache = true;
            if let Some(c) = &self.cache
                && let Ok(data) = std::fs::read(c)
                && let Ok(file) = serde_json::from_slice::<CacheFile>(&data)
                && file.version == 1
            {
                st.entries = file.files;
            }
        }
        let names: Vec<String> =
            std::fs::read_dir(directory).ok()?.filter_map(std::result::Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        // Files are named for their day ("2026.11.30.asl"), so the name sorts by date. The day
        // before the window is read too, for the sleep that the window's first wake ends.
        let first_day = day_name(since - 86400.0);
        let mut files: Vec<String> = names.into_iter().filter(|n| n.ends_with(".asl") && *n >= first_day).collect();
        files.sort();
        if files.is_empty() {
            return None;
        }
        let mut result = Vec::new();
        let mut carried: Option<WakeRequest> = None;
        let (mut changed, mut read_any) = (false, false);
        for name in &files {
            let path = Path::new(directory).join(name);
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let size = meta.len() as i64;
            let modified = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0.0, |d| d.as_secs_f64());
            if let Some(e) = st.entries.get(name) && e.size == size && e.modified == modified {
                result.extend(e.events.iter().cloned());
                carried = e.trailing.clone();
                read_any = true;
                continue;
            }
            // Mapped, not read: a day's file runs to tens of megabytes, and mapped pages are the
            // file's own, never counted against Loop and gone once parsed.
            let Ok(file) = std::fs::File::open(&path) else { continue };
            let Ok(data) = (unsafe { memmap2::Mmap::map(&file) }) else { continue };
            let Some(entry) = parse(&data, carried.clone(), size, modified) else { continue };
            result.extend(entry.events.iter().cloned());
            carried = entry.trailing.clone();
            st.entries.insert(name.clone(), entry);
            changed = true;
            read_any = true;
        }
        if !read_any {
            return None;
        }
        // Days that have left the store are forgotten.
        let present: HashSet<&String> = files.iter().collect();
        let stale: Vec<String> = st.entries.keys().filter(|k| !present.contains(k) && **k < first_day).cloned().collect();
        if !stale.is_empty() {
            for k in stale {
                st.entries.remove(&k);
            }
            changed = true;
        }
        if changed && let Some(c) = &self.cache {
            let file = CacheFile { version: 1, files: st.entries.clone() };
            if let Ok(data) = serde_json::to_vec(&file) {
                crate::sys::write_atomic(c, &data);
            }
        }
        Some(result.into_iter().filter(|e| e.date >= since).collect())
    }
}

pub fn day_name(date: Date) -> String {
    crate::time::format(date, "%Y.%m.%d")
}

/// The sleeps and wakes in one store file. None when it isn't one.
pub fn parse(data: &[u8], carried: Option<WakeRequest>, size: i64, modified: f64) -> Option<Entry> {
    let mut parser = Parser::new(DISTANT_PAST);
    parser.next_request = carried;
    let ok = for_each_message(data, DOMAINS, |time, domain, message, fields| {
        parser.record_fields(domain, time, message, fields);
    });
    if !ok {
        return None;
    }
    Some(Entry { size, modified, events: parser.events, trailing: parser.next_request })
}

fn be_u16(raw: &[u8], at: usize) -> usize {
    u16::from_be_bytes(crate::sys::rd(raw, at)) as usize
}

fn be_u32(raw: &[u8], at: usize) -> usize {
    u32::from_be_bytes(crate::sys::rd(raw, at)) as usize
}

fn be_u64(raw: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(crate::sys::rd(raw, at))
}

fn clamp(v: u64) -> usize {
    v.min(usize::MAX as u64) as usize
}

/// A store file's strings by reference. They are shared between records, so each is decoded at
/// most once.
struct Strings<'a> {
    raw: &'a [u8],
    cache: HashMap<u64, Option<String>>,
}

impl Strings<'_> {
    fn get(&mut self, reference: u64) -> Option<String> {
        if reference == 0 {
            return None;
        }
        if let Some(k) = self.cache.get(&reference) {
            return k.clone();
        }
        let text = if reference & (1 << 63) != 0 {
            let length = ((reference >> 56) & 0x7f) as usize;
            if length > 7 {
                return None;
            }
            let bytes: Vec<u8> = (0..length).map(|i| (reference >> (48 - 8 * i as u64)) as u8).collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        } else {
            let (raw, count) = (self.raw, self.raw.len());
            let offset = clamp(reference);
            if offset < 80 || offset + 6 > count {
                return None;
            }
            let length = be_u32(raw, offset + 2);
            if length > count - offset - 6 {
                return None;
            }
            let mut end = offset + 6 + length;
            while end > offset + 6 && raw[end - 1] == 0 {
                end -= 1;
            }
            Some(String::from_utf8_lossy(&raw[offset + 6..end]).into_owned())
        };
        self.cache.insert(reference, text.clone());
        text
    }
}

/// Calls `body` with each message whose `com.apple.iokit.domain` is one of `domains`, in the
/// order written. Every other message is skipped without decoding its strings. False when
/// `data` is not a store file.
///
/// A file is an 80-byte header (`ASL DB`, a version, the offset of the first record) and then
/// records, each a 2-byte type and 4-byte length before its data, all numbers big-endian. A
/// message record links to the next and lists its keys and values as references: a reference
/// with its top bit set holds a short string itself (its length in the rest of the first byte);
/// any other is the offset of a string record.
pub fn for_each_message(
    raw: &[u8],
    domains: &[&str],
    mut body: impl FnMut(f64, &str, Option<&str>, &HashMap<String, String>),
) -> bool {
    let count = raw.len();
    if count < 80 || !raw.starts_with(b"ASL DB") {
        return false;
    }
    let (u16_at, u32_at, u64_at) = (|at| be_u16(raw, at), |at| be_u32(raw, at), |at| be_u64(raw, at));
    let mut strings = Strings { raw, cache: HashMap::new() };
    let mut string = |reference: u64| strings.get(reference);

    // The key's references, once found, are recognised without decoding again.
    let mut domain_keys: HashSet<u64> = HashSet::new();
    let mut other_keys: HashSet<u64> = HashSet::new();
    let domain_key = "com.apple.iokit.domain";
    let mut offset = clamp(u64_at(16));
    let mut visited = 0;
    while offset >= 80 && offset.checked_add(6 + 108).is_some_and(|end| end <= count) && visited < 5_000_000 {
        visited += 1;
        let payload = offset + 6;
        let length = u32_at(offset + 2);
        let next = clamp(u64_at(payload));
        let pairs = u32_at(payload + 56);
        let kv = payload + 108;
        // A record that would run past its own length or the file is the end of what can be trusted.
        if u16_at(offset) > 5 || pairs > 4096 || kv + pairs * 8 > count.min(payload.saturating_add(length)) {
            break;
        }
        let mut domain: Option<String> = None;
        let mut i = 0;
        while i + 1 < pairs {
            let key = u64_at(kv + i * 8);
            if domain_keys.contains(&key) {
                domain = string(u64_at(kv + i * 8 + 8));
                break;
            }
            if !other_keys.contains(&key) {
                if string(key).as_deref() == Some(domain_key) {
                    domain_keys.insert(key);
                    domain = string(u64_at(kv + i * 8 + 8));
                    break;
                }
                other_keys.insert(key);
            }
            i += 2;
        }
        if let Some(d) = domain.filter(|d| domains.contains(&d.as_str())) {
            let mut fields = HashMap::new();
            let mut p = 0;
            while p + 1 < pairs {
                if let (Some(k), Some(v)) = (string(u64_at(kv + p * 8)), string(u64_at(kv + p * 8 + 8))) {
                    fields.insert(k, v);
                }
                p += 2;
            }
            let time = u64_at(payload + 16) as f64;
            let message = string(u64_at(payload + 84));
            body(time, &d, message.as_deref(), &fields);
        }
        // Records only ever point forward; anything else is damage, and the walk stops.
        if next <= offset {
            break;
        }
        offset = next;
    }
    true
}

/// Charge lost between falling asleep and waking, all of it on battery. A sleep begun before
/// `since` is left out: its loss can't be split.
fn drained(start: &PowerEvent, wake: &PowerEvent, since: Date) -> i64 {
    let on_battery = start.on_battery == Some(true) && wake.on_battery == Some(true);
    match (start.charge, wake.charge) {
        (Some(before), Some(after)) if start.date >= since && on_battery && before >= after => before - after,
        _ => 0,
    }
}

#[cfg(test)]
mod store_tests {
    use super::*;

    #[test]
    fn a_first_record_offset_past_the_end_is_not_followed() {
        let mut raw = vec![0u8; 128];
        raw[..6].copy_from_slice(b"ASL DB");
        raw[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
        assert!(for_each_message(&raw, &["x"], |_, _, _, _| panic!("no record")));
    }
}
