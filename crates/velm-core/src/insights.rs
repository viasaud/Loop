//! Watches successive snapshots and reports what is worth a look.

use crate::format as fmt;
use crate::models::{MemoryPressure, Snapshot, ThermalLevel};
use crate::sys::{Date, DISTANT_PAST};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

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
            detail: "No sample taken yet.".into(),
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

#[derive(Default)]
pub struct InsightEngine {
    pub thresholds: InsightThresholds,
    busy_since: HashMap<String, Date>,
    memory_trail: HashMap<String, Vec<(Date, u64)>>,
    last_trail_sample: Option<Date>,
    first_seen: HashMap<String, Date>,
    load_high_since: Option<Date>,
    last_busy: HashMap<String, Date>,
    pressure_seen: Option<(MemoryPressure, Date)>,
    disk_low: bool,
    hot_since: Option<Date>,
    hot_active: bool,
    /// When each app's growth was first seen, and which apps' growth alerts are up.
    growth_since: HashMap<String, Date>,
    growth_active: HashSet<String>,
    load_low_since: Option<Date>,
    load_active: bool,
}

impl InsightEngine {
    pub fn new() -> InsightEngine {
        InsightEngine::default()
    }

    pub fn evaluate(&mut self, snapshot: &Snapshot) -> (Health, Vec<Insight>) {
        let now = snapshot.date;
        let mut insights: Vec<Insight> = Vec::new();
        let first_seen = &mut self.first_seen;
        let mut since = |id: &str| *first_seen.entry(id.to_string()).or_insert(now);
        let t = self.thresholds.clone();
        let apps = &snapshot.processes.apps;
        let top_cpu = || apps.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu));

        // Memory pressure
        let memory = &snapshot.memory;
        let biggest = apps.iter().max_by_key(|a| a.memory);
        let biggest_text = biggest.map(|b| format!(" Largest app: {} at {}.", b.name, fmt::bytes(b.memory))).unwrap_or_default();
        let swap_text = if memory.swap_total > 0 {
            format!("swap {} of {}", fmt::bytes(memory.swap_used), fmt::capacity(memory.swap_total))
        } else {
            "no swap".to_string()
        };
        // Pressure that eases is still reported for half a minute, so it cannot flicker.
        let mut pressure = memory.pressure;
        if pressure != MemoryPressure::Normal {
            self.pressure_seen = Some((pressure, now));
        } else if let Some((level, _)) = self.pressure_seen.filter(|(_, at)| now - at < 30.0) {
            pressure = level;
        } else {
            self.pressure_seen = None;
        }
        match pressure {
            MemoryPressure::Critical => insights.push(Insight {
                id: "memory.pressure".into(),
                severity: Severity::Critical,
                title: "Memory pressure: critical".into(),
                detail: format!(
                    "{} used of {}, {} compressed, {}.{}",
                    fmt::bytes(memory.used()),
                    fmt::capacity(memory.total),
                    fmt::bytes(memory.compressed),
                    swap_text,
                    biggest_text
                ),
                symbol: "memorychip.fill".into(),
                since: since("memory.pressure"),
                app_id: biggest.map(|b| b.id.clone()),
            }),
            MemoryPressure::Warning => insights.push(Insight {
                id: "memory.pressure".into(),
                severity: Severity::Warning,
                title: "Memory pressure: warning".into(),
                detail: format!(
                    "{} used of {} ({:.2}%), {}.{}",
                    fmt::bytes(memory.used()),
                    fmt::capacity(memory.total),
                    memory.used_fraction() * 100.0,
                    swap_text,
                    biggest_text
                ),
                symbol: "memorychip".into(),
                since: since("memory.pressure"),
                app_id: biggest.map(|b| b.id.clone()),
            }),
            MemoryPressure::Normal => {}
        }

        // Sustained CPU per app. An app counts as busy from the limit up, and stays counted
        // until it has been well under it for ten seconds: one quiet reading does not clear the
        // alert and restart it.
        let mut still_busy = HashSet::new();
        for app in apps {
            let share = snapshot.cpu.share(app.cpu);
            if share >= t.app_cpu * 0.8 {
                self.last_busy.insert(app.id.clone(), now);
            }
            let tracked = self.busy_since.contains_key(&app.id);
            let recent = now - self.last_busy.get(&app.id).copied().unwrap_or(DISTANT_PAST) < 10.0;
            if !(share >= t.app_cpu || (tracked && recent)) {
                continue;
            }
            still_busy.insert(app.id.clone());
            let start = *self.busy_since.entry(app.id.clone()).or_insert(now);
            if now - start >= t.app_cpu_seconds {
                insights.push(Insight {
                    id: format!("cpu.{}", app.id),
                    severity: if share >= 50.0 { Severity::Serious } else { Severity::Warning },
                    title: format!("{}: CPU above {}% for {}", app.name, trimmed(t.app_cpu), fmt::duration(t.app_cpu_seconds)),
                    detail: format!(
                        "{:.2}% of the Mac's CPU; at or above {}% since {}.",
                        share,
                        trimmed(t.app_cpu),
                        crate::time::format(start, "%H:%M:%S")
                    ),
                    symbol: "cpu".into(),
                    since: start,
                    app_id: Some(app.id.clone()),
                });
            }
        }
        self.busy_since.retain(|k, _| still_busy.contains(k));
        self.last_busy.retain(|_, v| now - *v < 60.0);

        // Memory growth per app, sampled once a minute
        if self.last_trail_sample.is_none_or(|l| now - l >= 60.0) {
            self.last_trail_sample = Some(now);
            let mut alive = HashSet::new();
            for app in apps.iter().filter(|a| a.memory > 200 << 20) {
                alive.insert(app.id.clone());
                let trail = self.memory_trail.entry(app.id.clone()).or_default();
                trail.push((now, app.memory));
                trail.retain(|(d, _)| now - d <= t.growth_window * 2.0);
            }
            self.memory_trail.retain(|k, _| alive.contains(k));
        }
        // Growth has to last a minute to be raised, and ease well off to be cleared, so an app
        // that briefly balloons and gives the memory back is not an alert, let alone several.
        let mut growing = HashSet::new();
        for app in apps {
            let Some(trail) = self.memory_trail.get(&app.id) else { continue };
            let Some(&(bdate, bbytes)) = trail.iter().find(|(d, _)| now - d <= t.growth_window) else { continue };
            if now - bdate < 120.0 || app.memory <= bbytes {
                continue;
            }
            let growth = app.memory - bbytes;
            let key = format!("growth.{}", app.id);
            let raised = growth >= t.growth_bytes && growth as f64 >= bbytes as f64 * 0.4;
            let held = self.growth_active.contains(&app.id) && growth >= t.growth_bytes / 2 && growth as f64 >= bbytes as f64 * 0.25;
            if !(raised || held) {
                continue;
            }
            growing.insert(app.id.clone());
            let start = *self.growth_since.entry(app.id.clone()).or_insert(now);
            if now - start >= 60.0 {
                self.growth_active.insert(app.id.clone());
            }
            if self.growth_active.contains(&app.id) {
                insights.push(Insight {
                    id: key.clone(),
                    severity: Severity::Warning,
                    title: format!("{}: memory up {} or more in {}", app.name, fmt::capacity(t.growth_bytes), fmt::duration(t.growth_window)),
                    detail: format!(
                        "+{} in {}: {} at {}, then {}.",
                        fmt::bytes(growth),
                        fmt::duration(now - bdate),
                        fmt::bytes(bbytes),
                        crate::time::format(bdate, "%H:%M:%S"),
                        fmt::bytes(app.memory)
                    ),
                    symbol: "chart.line.uptrend.xyaxis".into(),
                    since: since(&key),
                    app_id: Some(app.id.clone()),
                });
            }
        }
        self.growth_since.retain(|k, _| growing.contains(k));
        self.growth_active.retain(|k| growing.contains(k));

        // Whole-Mac CPU saturation: counted from 90%, and only let go after ten seconds below
        // 75%, so a build swinging between 85% and 100% is one busy stretch, not none.
        let total = snapshot.cpu.total();
        if total >= 0.9 {
            self.load_high_since.get_or_insert(now);
            self.load_low_since = None;
        } else if total < 0.75 {
            let low = *self.load_low_since.get_or_insert(now);
            if now - low >= 10.0 {
                self.load_high_since = None;
                self.load_active = false;
            }
        } else {
            self.load_low_since = None;
        }
        if let Some(start) = self.load_high_since {
            if now - start >= 120.0 {
                self.load_active = true;
            }
            if self.load_active {
                let top = top_cpu();
                insights.push(Insight {
                    id: "cpu.saturated".into(),
                    severity: Severity::Warning,
                    title: "Total CPU at or above 90% for 2m".into(),
                    detail: format!(
                        "Total CPU {:.2}%; at or above 90% since {}.{}",
                        total * 100.0,
                        crate::time::format(start, "%H:%M:%S"),
                        top.map(|a| format!(" Top app: {} at {:.2}%.", a.name, snapshot.cpu.share(a.cpu))).unwrap_or_default()
                    ),
                    symbol: "gauge.with.dots.needle.100percent".into(),
                    since: start,
                    app_id: top.map(|a| a.id.clone()),
                });
            }
        }

        // Heat. A sensor has to stay above the limit for a while to raise the alert, and drop
        // well below it to clear it, so a reading hovering at the limit cannot raise it again
        // and again.
        let hottest = snapshot.sensors.hottest();
        let heat = hottest.map_or(0.0, |h| h.celsius);
        if heat >= t.hot_celsius {
            let start = *self.hot_since.get_or_insert(now);
            if now - start >= t.hot_seconds {
                self.hot_active = true;
            }
        } else if heat < t.hot_celsius - 5.0 {
            self.hot_since = None;
            self.hot_active = false;
        } else if !self.hot_active {
            self.hot_since = None;
        }
        let thermal = snapshot.sensors.thermal;
        if thermal >= ThermalLevel::Serious || self.hot_active {
            // How serious it is comes from macOS's own verdict. A hot sensor on its own is
            // ordinary under load on Apple silicon, and is only worth a warning.
            let severity = if thermal == ThermalLevel::Critical {
                Severity::Critical
            } else if thermal >= ThermalLevel::Serious {
                Severity::Serious
            } else {
                Severity::Warning
            };
            let top = top_cpu();
            let mut detail = match hottest {
                Some(h) => format!("{} at {}; thermal state {}.", h.name, fmt::temperature(h.celsius, t.fahrenheit), thermal.label().to_lowercase()),
                None => format!("Thermal state {}.", thermal.label().to_lowercase()),
            };
            if let Some(top) = top.filter(|a| a.cpu > 50.0) {
                detail.push_str(&format!(" Top app: {} at {:.2}%.", top.name, snapshot.cpu.share(top.cpu)));
            }
            let title = if thermal >= ThermalLevel::Serious {
                format!("Thermal state: {}", thermal.label().to_lowercase())
            } else {
                format!("Hottest sensor above {} for {}", fmt::temperature(t.hot_celsius, t.fahrenheit), fmt::duration(t.hot_seconds))
            };
            insights.push(Insight {
                id: "thermal".into(),
                severity,
                title,
                detail,
                symbol: "thermometer.high".into(),
                since: since("thermal"),
                app_id: top.map(|a| a.id.clone()),
            });
        }

        // Storage
        if let Some(boot) = snapshot.disk.boot().filter(|b| b.total > 0) {
            let free = boot.available as f64 / boot.total as f64;
            // Raised below the limit, cleared a point above it: a disk hovering at the limit is
            // one alert, not one for every file written and deleted.
            if free < t.low_disk_fraction {
                self.disk_low = true;
            } else if free > t.low_disk_fraction + 0.01 {
                self.disk_low = false;
            }
            if self.disk_low {
                insights.push(Insight {
                    id: "disk.low".into(),
                    severity: if free < 0.05 { Severity::Serious } else { Severity::Warning },
                    title: format!("Startup disk below {}% free", (t.low_disk_fraction * 100.0).round() as i64),
                    detail: format!("{}: {} free of {} ({:.1}%).", boot.name, fmt::storage(boot.available), fmt::storage(boot.total), free * 100.0),
                    symbol: "internaldrive".into(),
                    since: since("disk.low"),
                    app_id: None,
                });
            }
        }

        // Battery. A low charge is left to macOS, which already warns about it.
        let battery = &snapshot.battery;
        if battery.present && let Some(h) = battery.health_percent.filter(|&h| h < 80) {
            insights.push(Insight {
                id: "battery.health".into(),
                severity: Severity::Info,
                title: format!("Battery maximum capacity {h}%"),
                detail: format!(
                    "{h}% of design capacity (alert below 80%).{}",
                    battery.cycle_count.map(|c| format!(" Cycle count {}.", fmt::count(c))).unwrap_or_default()
                ),
                symbol: "battery.50percent".into(),
                since: since("battery.health"),
                app_id: None,
            });
        }

        // An alert that has cleared starts afresh if it ever comes back.
        let live: HashSet<String> = insights.iter().map(|i| i.id.clone()).collect();
        self.first_seen.retain(|k, _| live.contains(k));
        insights.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.since.total_cmp(&b.since)));
        (health(snapshot, &insights), insights)
    }
}

/// A limit as written in an alert: whole when it is, else to one decimal ("10", "2.5").
fn trimmed(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

/// Rewrites an alert saved in an earlier version's wording ("cloudd is working hard") in the
/// current one, from the figures its old text carries. Only what the old text says is kept: a
/// limit it never recorded (the app CPU alert's, which can be changed) is not made up. Returns
/// whether anything changed.
pub fn modernize(i: &mut Insight) -> bool {
    let id = i.id.as_str();
    let title = i.title.clone();
    let detail = i.detail.clone();
    let sentence = |s: &str| s.trim().trim_end_matches('.').to_string();
    let (new_title, new_detail): (String, String) = if id == "cpu.saturated" && title == "Every core is busy" {
        let rest = detail.strip_prefix("The processor has been above 90%.").unwrap_or("").trim();
        let top = rest
            .strip_suffix(" of one core.")
            .and_then(|r| r.split_once(" leads at "))
            .map(|(app, cpu)| format!(" Top app: {app} at {cpu} of one core."))
            .unwrap_or_default();
        ("Total CPU at or above 90% for 2m".into(), format!("Total CPU at or above 90% for 2m.{top}"))
    } else if id.starts_with("cpu.") && let Some(app) = title.strip_suffix(" is working hard") {
        let cpu = detail.strip_prefix("Using ").and_then(|d| d.strip_suffix(" of one core.")).map(str::to_owned);
        (
            format!("{app}: CPU above the alert limit for 2m"),
            cpu.map_or(sentence(&detail) + ".", |c| format!("{c} of one core when raised.")),
        )
    } else if id.starts_with("growth.") && let Some(app) = title.strip_suffix(" is growing fast") {
        // "Up 1.67 GB in 14m, now 2.43 GB."
        let parsed = detail
            .strip_prefix("Up ")
            .and_then(|d| d.strip_suffix('.'))
            .and_then(|d| d.split_once(", now "))
            .map(|(up, now)| format!("+{up}, then {now}."));
        (format!("{app}: memory up 1 GB or more in 15m"), parsed.unwrap_or_else(|| sentence(&detail) + "."))
    } else if id == "memory.pressure" && (title == "Memory is under pressure" || title == "Memory is critically low") {
        let critical = title == "Memory is critically low";
        let (head, largest) = match detail.split_once(". ") {
            Some((h, rest)) => (h.to_string(), rest.strip_suffix('.').and_then(|r| r.split_once(" is using ")).map(|(a, m)| format!(" Largest app: {a} at {m}."))),
            None => (sentence(&detail), None),
        };
        // "76% of memory is in use with 2.09 GB swapped", or "macOS is compressing and swapping
        // heavily (2.09 GB of swap in use)".
        let figures = if let Some((used, swap)) = head.strip_suffix(" swapped").and_then(|h| h.split_once(" of memory is in use with ")) {
            format!("{used} used, swap {swap}.")
        } else if let Some(swap) = head.split_once('(').and_then(|(_, r)| r.strip_suffix(" of swap in use)").or_else(|| r.strip_suffix(" of swap in use"))) {
            format!("Swap {swap} in use.")
        } else {
            format!("{head}.")
        };
        (format!("Memory pressure: {}", if critical { "critical" } else { "warning" }), format!("{figures}{}", largest.unwrap_or_default()))
    } else if id == "thermal" && title == "Your Mac is running hot" {
        let t = match i.severity {
            Severity::Critical => "Thermal state: critical".to_string(),
            Severity::Serious => "Thermal state: serious".to_string(),
            _ => "Hottest sensor above the alert limit for 30s".to_string(),
        };
        let mut d = match detail.split_once(" is at ") {
            Some((sensor, rest)) => format!("{sensor} at {}", rest.split_once('.').map_or(rest, |r| r.0)) + ".",
            None => "Thermal state serious or above.".to_string(),
        };
        if let Some(app) = detail.split(". ").find_map(|p| p.trim_end_matches('.').strip_suffix(" is the busiest app")) {
            d.push_str(&format!(" Top app: {app}."));
        }
        (t, d)
    } else if id == "disk.low" && title == "Startup disk is nearly full" {
        ("Startup disk below 10% free".into(), detail.clone())
    } else if id == "battery.health" && title == "Battery capacity is reduced" {
        let h = detail.strip_prefix("Maximum capacity is ").and_then(|d| d.strip_suffix("% of the original.")).unwrap_or("?");
        (format!("Battery maximum capacity {h}%"), format!("{h}% of design capacity (alert below 80%)."))
    } else {
        return false;
    };
    i.title = new_title;
    i.detail = new_detail;
    true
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
        format!("CPU {:.2}%", snapshot.cpu.total() * 100.0),
        format!("memory {:.2}% used, pressure {}", snapshot.memory.used_fraction() * 100.0, snapshot.memory.pressure.label().to_lowercase()),
        format!("thermal state {}", snapshot.sensors.thermal.label().to_lowercase()),
    ];
    if let Some(boot) = snapshot.disk.boot().filter(|b| b.total > 0) {
        figures.push(format!("startup disk {:.1}% free", boot.available as f64 / boot.total as f64 * 100.0));
    }
    h.detail = figures.join(" · ");
    if let Some(i) = insights.first() {
        h.detail = format!("{} · note: {}", h.detail, i.title);
    }
    if h.score < 80 {
        h.severity = Severity::Info;
        h.headline = format!("No alerts · load score {}/100", h.score);
    } else {
        h.severity = Severity::Good;
        h.headline = "No alerts".into();
    }
    h
}
