//! The notch's peeks: what a new alert or the charger being plugged in shows there for a moment.
//! Each is worked out here from the readings: an icon, a figure, a few words and a share for the
//! meter, so the notch only draws them. The words and figures come from the functions below,
//! which take plain values, so a snapshot's samples are worded as the real ones are.

use super::Store;
use palm_core::format as fmt;
use palm_core::insights::{Insight, Severity};
use palm_core::sys::Date;

/// What a peek opens when it is clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum PeekTarget {
    /// The alert: its id, and the app it is about.
    Alert(String, Option<String>),
    /// The Power page.
    Power,
}

/// What a peek says: the reading it is about, short ("94%", "12 GB"; empty when there is none),
/// a few words, and how full the reading's meter is (none draws no meter).
pub struct Gist {
    pub figure: String,
    pub words: String,
    pub share: Option<f64>,
    /// The bundle of the app it is about, whose icon stands for it.
    pub bundle: Option<String>,
}

/// Something worth a moment of the notch's attention.
#[derive(Clone, Debug, PartialEq)]
pub struct Peek {
    pub symbol: String,
    pub figure: String,
    pub words: String,
    /// How full the meter is, 0 to 1.
    pub share: Option<f64>,
    /// The path of the bundle of the app it is about, whose icon is drawn instead of the symbol.
    pub bundle: Option<String>,
    /// Its colour: yellow for a warning, red for worse, mint for the charger.
    pub severity: Severity,
    pub target: PeekTarget,
    /// When it happened.
    pub at: Date,
}

impl Peek {
    /// A peek saying `gist`, its share held to 0 to 1.
    pub fn new(symbol: &str, gist: Gist, severity: Severity, target: PeekTarget, at: Date) -> Peek {
        let share = gist.share.map(|s| s.clamp(0.0, 1.0));
        Peek { symbol: symbol.into(), figure: gist.figure, words: gist.words, share, bundle: gist.bundle, severity, target, at }
    }
}

fn gist(figure: String, words: impl Into<String>, share: f64) -> Gist {
    Gist { share: Some(share), ..Gist::plain(figure, words) }
}

impl Gist {
    /// A line with no meter and no app.
    fn plain(figure: impl Into<String>, words: impl Into<String>) -> Gist {
        Gist { figure: figure.into(), words: words.into(), share: None, bundle: None }
    }
}

/// The charger just plugged in at `percent`: its icon, and what it says.
pub fn charger(percent: i64, charging: bool, minutes_to_full: Option<i64>) -> (&'static str, Gist) {
    let share = percent as f64 / 100.0;
    let (symbol, words) = match (charging, minutes_to_full.filter(|m| *m > 0)) {
        (true, Some(m)) => ("bolt", format!("Full in {}", fmt::duration(m as f64 * 60.0))),
        (true, None) => ("bolt", "Charging".into()),
        (false, _) => ("powerplug", "Plugged in".into()),
    };
    (symbol, gist(fmt::percent(share), words, share))
}

/// The whole Mac's CPU, `total` of it (0 to 1).
pub fn cpu_saturated(total: f64) -> Gist {
    gist(fmt::percent(total), "CPU is maxed out", total)
}

/// Memory `used` (0 to 1) under the given pressure.
pub fn memory_pressure(used: f64, severity: Severity) -> Gist {
    let level = if severity == Severity::Warning { "high" } else { "critical" };
    gist(fmt::percent(used), format!("Memory pressure is {level}"), used)
}

/// The hottest sensor at `celsius`. It has no meter: the alert is raised at its limit.
pub fn hot(celsius: f64, fahrenheit: bool) -> Gist {
    let (number, _) = fmt::temperature_reading(celsius, fahrenheit);
    Gist::plain(format!("{number}°"), "Your Mac is running hot")
}

/// The startup disk with `available` of `total` bytes free; its meter is the free share, as its figure is.
pub fn disk_low(available: u64, total: u64) -> Gist {
    gist(fmt::storage(available), "Startup disk is almost full", available as f64 / total as f64)
}

/// An app's name as a peek's words have room for: its tail cut, with the figure and the verb after it kept.
fn short(name: &str) -> String {
    const MAX: usize = 18;
    // A cut at a space is preferred when one is this near the end.
    const NEAR: usize = 6;
    if name.chars().count() <= MAX {
        return name.to_owned();
    }
    let mut cut: String = name.chars().take(MAX - 1).collect();
    if let Some(at) = cut.rfind(' ').filter(|at| cut[*at..].chars().count() <= NEAR) {
        cut.truncate(at);
    }
    let mut cut = cut.trim_end_matches(|c: char| c.is_whitespace() || c.is_ascii_punctuation()).to_owned();
    cut.push('…'); // the name is the person's data, cut: not a line of ours ending in one
    cut
}

/// An app using `share` (0 to 1) of the Mac's CPU.
pub fn app_cpu(name: &str, bundle: Option<&str>, share: f64) -> Gist {
    Gist { bundle: bundle.map(str::to_owned), ..gist(fmt::percent(share), format!("{} is working hard", short(name)), share) }
}

/// An app whose memory grew by `grew` bytes. It has no meter: nothing the growth is a share of.
pub fn app_growth(name: &str, bundle: Option<&str>, grew: u64) -> Gist {
    Gist { bundle: bundle.map(str::to_owned), ..Gist::plain(format!("+{}", fmt::bytes(grew)), format!("{} is using more memory", short(name))) }
}

impl Store {
    /// The charger being plugged in is a peek: the charge, and the time to full if it is known.
    pub(super) fn check_plug(&mut self, date: Date) {
        let b = &self.snapshot.battery;
        if !self.settings.notch_peek || !b.present || !b.on_ac || self.last_on_ac != Some(false) {
            return;
        }
        let (symbol, gist) = charger(b.percent, b.is_charging, b.minutes_remaining);
        self.peek = Some(Peek::new(symbol, gist, Severity::Good, PeekTarget::Power, date));
    }

    /// The peek for a new alert: its figure and meter from the reading it is raised on, or just
    /// the insight's icon and title when it is of a kind not known here.
    pub(super) fn peek_for(&self, insight: &Insight, date: Date) -> Peek {
        let gist = self.gist_of(insight).unwrap_or_else(|| Gist::plain("", insight.title.as_str()));
        let target = PeekTarget::Alert(insight.id.clone(), insight.app_id.clone());
        Peek::new(&insight.symbol, gist, insight.severity, target, date)
    }

    /// What an alert says, as `insights` raises it; none for a kind not known.
    fn gist_of(&self, insight: &Insight) -> Option<Gist> {
        let s = &self.snapshot;
        let id = insight.id.as_str();
        let app = insight.app_id.as_deref().and_then(|a| self.app(a));
        Some(match id {
            "cpu.saturated" => cpu_saturated(s.cpu.total()),
            "memory.pressure" => memory_pressure(s.memory.used_fraction(), insight.severity),
            "thermal" => hot(s.sensors.hottest()?.celsius, self.settings.fahrenheit),
            "disk.low" => {
                let boot = s.disk.boot().filter(|b| b.total > 0)?;
                disk_low(boot.available, boot.total)
            }
            _ if id.starts_with("cpu.") => {
                let app = app?;
                app_cpu(&app.name, app.bundle_path.as_deref(), s.cpu.share(app.cpu) / 100.0)
            }
            _ if id.starts_with("growth.") => {
                let app = app?;
                app_growth(&app.name, app.bundle_path.as_deref(), insight.grew?)
            }
            _ => return None,
        })
    }
}
