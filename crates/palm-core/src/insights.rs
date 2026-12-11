//! Watches successive snapshots and reports what is worth a look.

use crate::format as fmt;
use crate::latch::{BandRule, Latch, Latches, Level, Rule};
use crate::models::{AppGroup, MemoryPressure, Snapshot, ThermalLevel};
use crate::sys::Date;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "i64", into = "i64")]
pub enum Severity {
    Good,
    Info,
    Warning,
    Serious,
    Critical,
}

impl From<i64> for Severity {
    fn from(v: i64) -> Severity {
        match v {
            0 => Severity::Good,
            1 => Severity::Info,
            2 => Severity::Warning,
            3 => Severity::Serious,
            _ => Severity::Critical,
        }
    }
}
impl From<Severity> for i64 {
    fn from(s: Severity) -> i64 {
        s as i64
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Insight {
    /// Stable across samples so the UI can animate and notifications fire once.
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub symbol: String,
    #[serde(with = "crate::time::swift_date")]
    pub since: Date,
    #[serde(rename = "appID", default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    /// How many bytes the app's memory grew by, for a memory growth alert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grew: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub score: i64,
    pub severity: Severity,
    pub headline: String,
    pub detail: String,
}

impl Default for Health {
    fn default() -> Self {
        Health {
            score: 100,
            severity: Severity::Good,
            headline: "No alerts".into(),
            detail: "Waiting for the first reading.".into(),
        }
    }
}

/// Tunable thresholds. Defaults aim to stay quiet unless something is actually wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct InsightThresholds {
    /// An app's CPU, as a percent of the whole Mac, from which it counts as busy.
    pub app_cpu: f64,
    pub app_cpu_seconds: f64,
    pub growth_bytes: u64,
    pub growth_window: f64,
    pub hot_celsius: f64,
    /// How long the hottest sensor must stay above the limit before it counts.
    pub hot_seconds: f64,
    /// Temperatures in alert text are written in the unit the person chose.
    pub fahrenheit: bool,
    pub low_disk_fraction: f64,
}

impl Default for InsightThresholds {
    fn default() -> Self {
        InsightThresholds {
            app_cpu: 10.0,
            app_cpu_seconds: 120.0,
            growth_bytes: 1 << 30,
            growth_window: 900.0,
            hot_celsius: 105.0,
            hot_seconds: 30.0,
            fahrenheit: false,
            low_disk_fraction: 0.10,
        }
    }
}

/// Whole-Mac CPU: counted from 90%, and only let go after ten seconds below 75%, so a build
/// swinging between 85% and 100% is one busy stretch, not none.
const LOAD: Rule = Rule { raise_after: 120.0, release_after: 10.0, band: BandRule::Counts };
/// Memory growth has to last a minute to be raised, and ease well off to be cleared, so an app
/// that briefly balloons and gives the memory back is not an alert, let alone several.
const GROWTH: Rule = Rule { raise_after: 60.0, release_after: 0.0, band: BandRule::OnlyHolds };
/// Storage: raised below the limit, cleared a point above it, so a disk hovering at the limit
/// is one alert, not one for every file written and deleted.
const DISK: Rule = Rule { raise_after: 0.0, release_after: 0.0, band: BandRule::OnlyHolds };

impl InsightThresholds {
    /// An app counts as busy from the limit up, and stays counted until it has been well under
    /// it (below four fifths of it) for ten seconds: one quiet reading does not clear the alert
    /// and restart it.
    fn app_cpu_rule(&self) -> Rule {
        Rule { raise_after: self.app_cpu_seconds, release_after: 10.0, band: BandRule::Counts }
    }
    /// Heat: a sensor has to stay above the limit for a while to raise the alert, and drop five
    /// degrees below it to clear it, so a reading hovering at the limit can't raise it again
    /// and again.
    fn heat_rule(&self) -> Rule {
        Rule { raise_after: self.hot_seconds, release_after: 0.0, band: BandRule::OnlyHolds }
    }
}

/// Where a reading sits: at or over `raise`, under `clear`, or between them.
fn level(value: f64, raise: f64, clear: f64) -> Level {
    if value >= raise {
        Level::Over
    } else if value < clear {
        Level::Under
    } else {
        Level::Band
    }
}

#[derive(Default)]
pub struct InsightEngine {
    pub thresholds: InsightThresholds,
    memory_trail: HashMap<String, Vec<(Date, u64)>>,
    last_trail_sample: Option<Date>,
    first_seen: HashMap<String, Date>,
    /// The last memory pressure above normal, and when: see `evaluate`.
    pressure_seen: Option<(MemoryPressure, Date)>,
    busy: Latches,
    growth: Latches,
    load: Latch,
    hot: Latch,
    disk_low: Latch,
}

impl InsightEngine {
    pub fn new() -> InsightEngine {
        InsightEngine::default()
    }

    pub fn evaluate(&mut self, snapshot: &Snapshot) -> (Health, Vec<Insight>) {
        let mut found = Found { now: snapshot.date, first_seen: std::mem::take(&mut self.first_seen), list: Vec::new() };
        self.memory_pressure(snapshot, &mut found);
        self.busy_apps(snapshot, &mut found);
        self.memory_growth(snapshot, &mut found);
        self.cpu_load(snapshot, &mut found);
        self.heat(snapshot, &mut found);
        self.low_disk(snapshot, &mut found);
        battery_health(snapshot, &mut found);
        let Found { mut first_seen, list: mut insights, .. } = found;
        // An alert that has cleared starts afresh if it ever comes back.
        first_seen.retain(|id, _| insights.iter().any(|i| &i.id == id));
        self.first_seen = first_seen;
        insights.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.since.total_cmp(&b.since)));
        (health(snapshot, &insights), insights)
    }

    /// Memory pressure as macOS reports it, with the largest app named.
    fn memory_pressure(&mut self, snapshot: &Snapshot, found: &mut Found) {
        let memory = &snapshot.memory;
        // Pressure that eases is still reported for half a minute, so it cannot flicker.
        let mut pressure = memory.pressure;
        if pressure != MemoryPressure::Normal {
            self.pressure_seen = Some((pressure, found.now));
        } else if let Some((held, _)) = self.pressure_seen.filter(|(_, at)| !crate::time::due(found.now, *at, 30.0)) {
            pressure = held;
        } else {
            self.pressure_seen = None;
        }
        let (used, total) = (fmt::bytes(memory.used()), fmt::capacity(memory.total));
        let (severity, level, symbol, used) = match pressure {
            MemoryPressure::Normal => return,
            MemoryPressure::Warning => (Severity::Warning, "high", "memorychip", format!("{used} of {total} used ({:.2}%)", memory.used_fraction() * 100.0)),
            MemoryPressure::Critical => (Severity::Critical, "critical", "memorychip.fill", format!("{used} of {total} used, {} compressed", fmt::bytes(memory.compressed))),
        };
        let swap = if memory.swap_total > 0 { format!("with {} of {} swap in use", fmt::bytes(memory.swap_used), fmt::capacity(memory.swap_total)) } else { "with no swap in use".into() };
        let biggest = snapshot.processes.apps.iter().max_by_key(|a| a.memory);
        let largest = biggest.map(|b| format!(" The largest app, {}, is using {}.", b.name, fmt::bytes(b.memory))).unwrap_or_default();
        found.ongoing(alert("memory.pressure", severity, symbol, format!("Memory pressure is {level}"), format!("{used}, {swap}.{largest}")).about(biggest));
    }

    /// An app keeping more than its share of the Mac's CPU for a while.
    fn busy_apps(&mut self, snapshot: &Snapshot, found: &mut Found) {
        let t = &self.thresholds;
        let rule = t.app_cpu_rule();
        let apps = &snapshot.processes.apps;
        for app in apps {
            let share = snapshot.cpu.share(app.cpu);
            let Some(start) = self.busy.step(&app.id, &rule, level(share, t.app_cpu, t.app_cpu * 0.8), found.now) else { continue };
            let limit = trimmed(t.app_cpu);
            let title = format!("{}: CPU above {limit}% for {}", app.name, fmt::duration(t.app_cpu_seconds));
            // The title gives the limit and the alert's time when it began.
            let detail = format!("Using {share:.2}% of the Mac's CPU.");
            let severity = if share >= 50.0 { Severity::Serious } else { Severity::Warning };
            found.raise(alert(format!("cpu.{}", app.id), severity, "cpu", title, detail).about(Some(app)), start);
        }
        self.busy.retain_stepped(&apps.iter().map(|a| a.id.as_str()).collect());
    }

    /// An app whose memory grows fast and keeps it. Each large app's memory is noted once a
    /// minute; growth counts from the earliest note in the window, once that is two minutes
    /// back. Raised by growth of the limit and two fifths of where it started; held while it
    /// stays above half the limit and a quarter.
    fn memory_growth(&mut self, snapshot: &Snapshot, found: &mut Found) {
        let (now, t, apps) = (found.now, &self.thresholds, &snapshot.processes.apps);
        if self.last_trail_sample.is_none_or(|l| crate::time::due(now, l, 60.0)) {
            self.last_trail_sample = Some(now);
            let large: Vec<_> = apps.iter().filter(|a| a.memory > 200 << 20).collect();
            for app in &large {
                let trail = self.memory_trail.entry(app.id.clone()).or_default();
                trail.push((now, app.memory));
                // Notes from a clock since set back are dropped with the old ones.
                trail.retain(|(d, _)| (0.0..=t.growth_window * 2.0).contains(&(now - d)));
            }
            self.memory_trail.retain(|id, _| large.iter().any(|a| &a.id == id));
        }
        for app in apps {
            let baseline = self.memory_trail.get(&app.id).and_then(|trail| trail.iter().find(|(d, _)| (0.0..=t.growth_window).contains(&(now - d)))).copied();
            let (since, from) = baseline.unwrap_or((now, u64::MAX));
            let growth = app.memory.saturating_sub(from);
            let grown = |bytes: u64, share: f64| growth >= bytes && growth as f64 >= from as f64 * share;
            let level = if now - since < 120.0 || growth == 0 {
                Level::Under
            } else if grown(t.growth_bytes, 0.4) {
                Level::Over
            } else if grown(t.growth_bytes / 2, 0.25) {
                Level::Band
            } else {
                Level::Under
            };
            if self.growth.step(&app.id, &GROWTH, level, now).is_none() {
                continue;
            }
            let title = format!("{}: memory grew {} or more in {}", app.name, fmt::capacity(t.growth_bytes), fmt::duration(t.growth_window));
            let detail = format!("Its memory grew {} in {}, from {} at {} to {}.", fmt::bytes(growth), fmt::duration(now - since), fmt::bytes(from), clock(since), fmt::bytes(app.memory));
            found.ongoing(alert(format!("growth.{}", app.id), Severity::Warning, "chart.line.uptrend.xyaxis", title, detail).about(Some(app)).grew(growth));
        }
        self.growth.retain_stepped(&apps.iter().map(|a| a.id.as_str()).collect());
    }

    /// The whole Mac's CPU near full for a while.
    fn cpu_load(&mut self, snapshot: &Snapshot, found: &mut Found) {
        let total = snapshot.cpu.total();
        let Some(start) = self.load.step(&LOAD, level(total, 0.9, 0.75), found.now) else { return };
        let top = busiest(snapshot);
        let top_text = top.map(|a| format!(" The busiest app, {}, is at {:.2}%.", a.name, snapshot.cpu.share(a.cpu))).unwrap_or_default();
        let detail = format!("Total CPU is at {:.2}%.{top_text}", total * 100.0);
        found.raise(alert("cpu.saturated", Severity::Warning, "gauge.with.dots.needle.100percent", "Total CPU at 90% or more for 2m".into(), detail).about(top), start);
    }

    /// macOS's own thermal state, or the hottest sensor above the limit for a while.
    fn heat(&mut self, snapshot: &Snapshot, found: &mut Found) {
        let t = &self.thresholds;
        let hottest = snapshot.sensors.hottest();
        let heat = hottest.map_or(0.0, |h| h.celsius);
        let hot = self.hot.step(&t.heat_rule(), level(heat, t.hot_celsius, t.hot_celsius - 5.0), found.now).is_some();
        let thermal = snapshot.sensors.thermal;
        // How serious it is comes from macOS's own verdict. A hot sensor on its own is ordinary
        // under load on Apple silicon, and is only worth a warning.
        let state_title = format!("Thermal state is {}", thermal.label().to_lowercase());
        let hot_title = format!("A sensor has been above {} for {}", fmt::temperature(t.hot_celsius, t.fahrenheit), fmt::duration(t.hot_seconds));
        let (severity, title) = match thermal {
            ThermalLevel::Critical => (Severity::Critical, state_title),
            ThermalLevel::Serious => (Severity::Serious, state_title),
            ThermalLevel::Nominal | ThermalLevel::Fair if hot => (Severity::Warning, hot_title),
            ThermalLevel::Nominal | ThermalLevel::Fair => return,
        };
        let state = thermal.label().to_lowercase();
        let mut detail = hottest.map_or_else(|| format!("Thermal state is {state}."), |h| format!("{} is at {}, and the thermal state is {state}.", h.name, fmt::temperature(h.celsius, t.fahrenheit)));
        let top = busiest(snapshot);
        if let Some(top) = top.filter(|a| a.cpu > 50.0) {
            detail.push_str(&format!(" The busiest app, {}, is at {:.2}%.", top.name, snapshot.cpu.share(top.cpu)));
        }
        found.ongoing(alert("thermal", severity, "thermometer.high", title, detail).about(top));
    }

    /// The startup disk nearly full.
    fn low_disk(&mut self, snapshot: &Snapshot, found: &mut Found) {
        let Some(boot) = snapshot.disk.boot().filter(|b| b.total > 0) else { return };
        let limit = self.thresholds.low_disk_fraction;
        let free = boot.available as f64 / boot.total as f64;
        let low = if free < limit {
            Level::Over
        } else if free > limit + 0.01 {
            Level::Under
        } else {
            Level::Band
        };
        if self.disk_low.step(&DISK, low, found.now).is_none() {
            return;
        }
        let severity = if free < 0.05 { Severity::Serious } else { Severity::Warning };
        let title = format!("Startup disk has less than {}% free", (limit * 100.0).round() as i64);
        let detail = format!("{} has {} of {} free ({:.1}%).", boot.name, fmt::storage(boot.available), fmt::storage(boot.total), free * 100.0);
        found.ongoing(alert("disk.low", severity, "internaldrive", title, detail));
    }
}

/// The alerts one evaluation raises, as they are found, and when each was first raised in a row.
struct Found {
    now: Date,
    first_seen: HashMap<String, Date>,
    list: Vec<Insight>,
}

impl Found {
    /// Raises an alert that began at `start`, as its latch says.
    fn raise(&mut self, insight: Insight, start: Date) {
        self.list.push(Insight { since: start, ..insight });
    }
    /// Raises an alert dated from the first evaluation in a row that raised it.
    fn ongoing(&mut self, insight: Insight) {
        let since = *self.first_seen.entry(insight.id.clone()).or_insert(self.now);
        self.list.push(Insight { since, ..insight });
    }
}

/// An alert about no app in particular, not yet dated: see `Found`.
fn alert(id: impl Into<String>, severity: Severity, symbol: &str, title: String, detail: String) -> Insight {
    Insight { id: id.into(), severity, title, detail, symbol: symbol.into(), since: 0.0, app_id: None, grew: None }
}

impl Insight {
    /// The same alert, about this app.
    fn about(self, app: Option<&AppGroup>) -> Insight {
        Insight { app_id: app.map(|a| a.id.clone()), ..self }
    }

    /// The same alert, saying how much the app's memory grew.
    fn grew(self, bytes: u64) -> Insight {
        Insight { grew: Some(bytes), ..self }
    }
}

/// The app using the most CPU.
fn busiest(snapshot: &Snapshot) -> Option<&AppGroup> {
    snapshot.processes.apps.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu))
}

/// A moment as alert text gives it: the clock time, so a logged alert never goes stale.
fn clock(at: Date) -> String {
    crate::time::format(at, "%H:%M:%S")
}

/// The battery worn below 80% of what it was made to hold. A low charge is left to macOS,
/// which already warns about it.
fn battery_health(snapshot: &Snapshot, found: &mut Found) {
    let battery = &snapshot.battery;
    let Some(h) = battery.health_percent.filter(|&h| battery.present && h < 80) else { return };
    let cycles = battery.cycle_count.map(|c| format!(" Cycle count: {}.", fmt::count(c))).unwrap_or_default();
    found.ongoing(alert("battery.health", Severity::Info, "battery.50percent", format!("Battery maximum capacity is {h}%"), format!("Compared with when it was new. Palm alerts below 80%.{cycles}")));
}

/// A limit as written in an alert: whole when it is, else to one decimal ("10", "2.5").
fn trimmed(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

pub fn health(snapshot: &Snapshot, insights: &[Insight]) -> Health {
    let mut score = 100.0;
    // Short CPU bursts are normal; only sustained saturation should move the needle much.
    score -= (snapshot.cpu.total() - 0.6).max(0.0) * 35.0;
    score -= match snapshot.memory.pressure {
        MemoryPressure::Normal => ((100 - snapshot.memory.available_percent) as f64 - 70.0).max(0.0) * 0.3,
        MemoryPressure::Warning => 25.0,
        MemoryPressure::Critical => 45.0,
    };
    score -= match snapshot.sensors.thermal {
        ThermalLevel::Nominal => 0.0,
        ThermalLevel::Fair => 6.0,
        ThermalLevel::Serious => 25.0,
        ThermalLevel::Critical => 45.0,
    };
    for i in insights {
        match i.id.as_str() {
            "disk.low" => score -= if i.severity >= Severity::Serious { 25.0 } else { 12.0 },
            "cpu.saturated" => score -= 10.0,
            id => {
                if id.starts_with("growth.") {
                    score -= 6.0;
                }
                if id.starts_with("cpu.") {
                    score -= 5.0;
                }
            }
        }
    }
    let mut h = Health { score: (score.clamp(0.0, 100.0)).round() as i64, ..Default::default() };
    if let Some(worst) = insights.iter().find(|i| i.severity >= Severity::Warning) {
        h.severity = worst.severity;
        h.headline = worst.title.clone();
        h.detail = worst.detail.clone();
        return h;
    }
    // No alert: the figures the alerts watch, as they stand.
    let mut figures = vec![
        format!("CPU is at {:.2}%", snapshot.cpu.total() * 100.0),
        format!("memory is {:.2}% used ({} pressure)", snapshot.memory.used_fraction() * 100.0, match snapshot.memory.pressure {
            MemoryPressure::Normal => "normal",
            MemoryPressure::Warning => "high",
            MemoryPressure::Critical => "critical",
        }),
        format!("the thermal state is {}", snapshot.sensors.thermal.label().to_lowercase()),
    ];
    if let Some(boot) = snapshot.disk.boot().filter(|b| b.total > 0) {
        figures.push(format!("the startup disk is {:.1}% free", boot.available as f64 / boot.total as f64 * 100.0));
    }
    let last = figures.pop().unwrap_or_default();
    h.detail = format!("{}, and {last}", figures.join(", "));
    if let Some(i) = insights.first() {
        h.detail = format!("{}. Note: {}", h.detail, i.title);
    }
    if h.score < 80 {
        h.severity = Severity::Info;
        h.headline = format!("No alerts · health score {}/100", h.score);
    } else {
        h.severity = Severity::Good;
        h.headline = "No alerts".into();
    }
    h
}
