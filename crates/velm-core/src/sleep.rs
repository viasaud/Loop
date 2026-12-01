//! What is keeping the Mac awake, and when it slept and woke, and why.

use crate::cf::{self, CFTypeRef, Dict, DictExt, Value};
use crate::models::Pid;
use crate::processes as proc_kit;
use crate::sys::{self, Date};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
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
    /// The assertion's type as IOKit names it: PreventUserIdleSystemSleep and the like.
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
    if unsafe { sys::IOPMCopyAssertionsByProcess(&mut raw) } != 0 {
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
    let holder_name = a.str("Process Name").map(str::to_owned).unwrap_or_else(|| proc_kit::name(holder));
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
pub enum PowerEventKind {
    #[serde(rename = "sleep")]
    Sleep,
    /// A full wake: the display came on.
    #[serde(rename = "wake")]
    Wake,
    /// A wake with the display off, for maintenance, Power Nap or a network request.
    #[serde(rename = "darkWake")]
    DarkWake,
}

impl PowerEventKind {
    pub fn raw(self) -> &'static str {
        match self {
            PowerEventKind::Sleep => "sleep",
            PowerEventKind::Wake => "wake",
            PowerEventKind::DarkWake => "darkWake",
        }
    }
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

    pub fn id(&self) -> String {
        format!("{}-{}", self.date, self.kind.raw())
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
            WakeCause::You => "HID activity (keyboard or trackpad)".into(),
            WakeCause::Lid => "Lid open".into(),
            WakeCause::PowerButton => "Power button".into(),
            WakeCause::Scheduled(who) => who.clone(),
            WakeCause::Network => "Network wake (TCP keepalive or Wake on LAN)".into(),
            WakeCause::Device(what) => what.clone(),
            WakeCause::Power => "Power source change".into(),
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
    if let Some(events) = crate::powerlog::shared().events(since, crate::powerlog::DIRECTORY) {
        return events;
    }
    read_from_pmset(since)
}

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
    let base = crate::time::make_utc(n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    let sign = match text.as_bytes()[20] {
        b'+' => 1.0,
        b'-' => -1.0,
        _ => return None,
    };
    let oh = n(21..23)? as f64;
    let om = n(23..25)? as f64;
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
        match kind {
            "Wake Requests" => {
                self.next_request = scheduled_request(details);
                return;
            }
            "Sleep" | "Wake" | "DarkWake" => {}
            _ => return,
        }
        let Some(date) = parse_log_date(&line[..25]) else { return };
        let (charge, battery) = charge(details);
        let kind = kind.to_string();
        self.record(&kind, date, details, charge, battery);
    }

    /// One sleep or wake, however it was read.
    pub fn record(&mut self, kind: &str, date: Date, details: &str, charge: Option<i64>, on_battery: Option<bool>) {
        if date < self.since {
            if kind != "Sleep" {
                self.next_request = None;
            }
            return;
        }
        if kind == "Sleep" {
            if !details.starts_with("Entering Sleep") {
                return;
            }
            let mut e = PowerEvent::new(date, PowerEventKind::Sleep, &quoted(details).unwrap_or_default());
            e.charge = charge;
            e.on_battery = on_battery;
            self.events.push(e);
        } else {
            let reason = due_to(details).unwrap_or_else(|| details.to_string());
            // A dark wake that the person then turned into a full one is a wake by them.
            let full = kind == "Wake" || details.starts_with("DarkWake to FullWake");
            let mut e = PowerEvent::new(date, if full { PowerEventKind::Wake } else { PowerEventKind::DarkWake }, &reason);
            e.charge = charge;
            e.on_battery = on_battery;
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
        match domain {
            "ClientWakeRequests" => {
                // The request macOS chose to act on is the one that will cause the next wake.
                let chosen = fields.get("WakeRequestChosen");
                let process = chosen.and_then(|c| fields.get(&format!("WakeAppName{c}")));
                match (chosen, process) {
                    (Some(c), Some(p)) => {
                        self.next_request = Some(WakeRequest {
                            process: p.clone(),
                            request: fields.get(&format!("WakeType{c}")).cloned().unwrap_or_default(),
                            info: fields.get(&format!("WakeClientInfo{c}")).cloned(),
                        })
                    }
                    _ => self.next_request = None,
                }
            }
            "Sleep" | "Wake" | "DarkWake" => {
                let source = fields.get("powersource").map(|s| s.to_uppercase());
                let on_battery = source.and_then(|s| {
                    if s.starts_with("BATT") {
                        Some(true)
                    } else if s.starts_with("AC") {
                        Some(false)
                    } else {
                        None
                    }
                });
                let charge = fields.get("batterypercentage").and_then(|c| c.parse().ok());
                self.record(domain, date, message.unwrap_or(""), charge, on_battery);
            }
            _ => {}
        }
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

pub fn charge(text: &str) -> (Option<i64>, Option<bool>) {
    let mut battery = None;
    if let Some(i) = text.find("Using ") {
        let source: String = text[i + 6..].chars().take_while(|&c| c != ' ').collect::<String>().to_uppercase();
        battery = if source.starts_with("BATT") {
            Some(true)
        } else if source.starts_with("AC") {
            Some(false)
        } else {
            None
        };
    }
    let Some(i) = text.find("Charge:") else { return (None, battery) };
    let digits: String = text[i + 7..].chars().skip_while(|&c| c == ' ').take_while(|c| c.is_numeric()).collect();
    (digits.parse().ok(), battery)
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
        return WakeCause::Device("Wi-Fi/Bluetooth (wifibt)".into());
    }
    if lower.contains("xhc") || lower.contains("usb") {
        return WakeCause::Device("USB device (XHC)".into());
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
            match info.split(':').rfind(|s| !s.is_empty()).filter(|t| t.contains('.')) {
                Some(task) => format!("dasd: {task}"),
                None => "dasd (scheduled background tasks)".into(),
            }
        }
        Some(process) if info.is_empty() => format!("{process} (scheduled wake)"),
        Some(process) => format!("{process}: {info}"),
        None => {
            if raw.contains("maintenance") { "Maintenance wake (no request logged)".into() } else { "RTC wake (no request logged)".into() }
        }
    }
}

/// "com.apple.GenerativeFunctions.PeriodicTasks.SystemAppInstall.PostBuddy" → "GenerativeFunctions PeriodicTasks".
pub fn friendly_task(identifier: &str) -> String {
    let parts: Vec<&str> = identifier.split('.').filter(|s| !s.is_empty()).collect();
    let skip = parts.iter().take_while(|p| ["com", "apple", "org", "net", "io"].contains(&p.to_lowercase().as_str())).count();
    let text = parts[skip..].iter().take(2).copied().collect::<Vec<_>>().join(" ");
    if text.is_empty() { identifier.to_string() } else { text }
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
    /// Battery charge lost while asleep on battery, in percentage points, and over how long.
    pub drained: i64,
    pub drained_over: f64,
}

impl SleepSummary {
    /// Percentage points lost per hour asleep on battery. None without enough to go on.
    pub fn drain_per_hour(&self) -> Option<f64> {
        if self.drained_over >= 3600.0 { Some(self.drained as f64 / (self.drained_over / 3600.0)) } else { None }
    }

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
                        // Charge lost between falling asleep and waking, all of it on battery. A
                        // sleep begun before `since` is left out: its loss can't be split.
                        if start.date >= since
                            && start.on_battery == Some(true)
                            && e.on_battery == Some(true)
                            && let (Some(before), Some(after)) = (start.charge, e.charge)
                            && before >= after
                        {
                            s.drained += before - after;
                            s.drained_over += e.date - start.date;
                        }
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
/// [`asleep_intervals`]. A minute is saved whenever Velm took a reading in it, so one holding a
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
