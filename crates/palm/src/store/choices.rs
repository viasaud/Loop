//! What the pages let a person choose: chart ranges and the metric apps are ranked by.

use palm_core::link::PageId as Page;
use crate::pages::page::Read;
use palm_core::models::AppGroup;

/// A page's name, in the sidebar, the View menu and its own head (`pages::Page`).
pub fn page_title(p: Page) -> &'static str {
    crate::pages::page(p).title
}

/// A page's symbol, in the sidebar and the View menu.
pub fn page_symbol(p: Page) -> &'static str {
    crate::pages::page(p).symbol
}

/// The pages that show per-app traffic, which is measured only while one is open (and a little
/// after).
pub(super) fn shows_app_traffic(p: Page) -> bool {
    crate::pages::page(p).reads.contains(&Read::AppTraffic)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChartRange {
    Minute,
    Five,
    Fifteen,
    Hour,
    SixHours,
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

impl ChartRange {
    pub const LIVE: [ChartRange; 4] = [ChartRange::Minute, ChartRange::Five, ChartRange::Fifteen, ChartRange::Hour];
    pub const LONG_TERM: [ChartRange; 7] =
        [ChartRange::Hour, ChartRange::SixHours, ChartRange::Day, ChartRange::Week, ChartRange::Month, ChartRange::Quarter, ChartRange::Year];

    /// Its name, how many seconds it spans, and its place in "in the last 5 minutes".
    fn info(self) -> (&'static str, f64, &'static str) {
        const DAY: f64 = 86400.0;
        match self {
            ChartRange::Minute => ("1m", 60.0, "minute"),
            ChartRange::Five => ("5m", 300.0, "5 minutes"),
            ChartRange::Fifteen => ("15m", 900.0, "15 minutes"),
            ChartRange::Hour => ("1h", 3600.0, "hour"),
            ChartRange::SixHours => ("6h", 6.0 * 3600.0, "6 hours"),
            ChartRange::Day => ("24h", DAY, "24 hours"),
            ChartRange::Week => ("7d", 7.0 * DAY, "7 days"),
            ChartRange::Month => ("30d", 30.0 * DAY, "30 days"),
            ChartRange::Quarter => ("90d", 90.0 * DAY, "90 days"),
            ChartRange::Year => ("1y", 365.0 * DAY, "year"),
        }
    }
    pub fn raw(self) -> &'static str {
        self.info().0
    }
    pub fn seconds(self) -> f64 {
        self.info().1
    }
    pub fn phrase(self) -> &'static str {
        self.info().2
    }
    /// Ranges up to an hour come from live samples; longer ones from the per-minute history.
    pub fn is_live(self) -> bool {
        self.seconds() <= 3600.0
    }
    /// The range named `raw` ("5m", "24h"), live or long.
    pub fn parse(raw: &str) -> Option<ChartRange> {
        ChartRange::LIVE.into_iter().chain(ChartRange::LONG_TERM).find(|r| r.raw() == raw)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppMetric {
    Cpu,
    Gpu,
    Memory,
    Disk,
    Network,
}

impl AppMetric {
    /// Its name in a sentence; the smallest value worth listing, as anything below it would
    /// display as zero; and what a list says when no app reaches that.
    fn info(self) -> (&'static str, f64, &'static str) {
        match self {
            AppMetric::Cpu => ("CPU", 0.05, "All apps are at 0.00% CPU"),
            AppMetric::Gpu => ("GPU", 0.005, "All apps are at 0.00% GPU"),
            AppMetric::Memory => ("memory", 1.0, "Couldn't read any app's memory"),
            AppMetric::Disk => ("disk activity", 1024.0, "All apps are reading and writing under 1 KB/s"),
            AppMetric::Network => ("traffic", 1024.0, "All apps are sending and receiving under 1 KB/s"),
        }
    }
    pub fn label(self) -> &'static str {
        self.info().0
    }
    /// How a setting keeps it; the Overview offers only these three, so anything else is CPU.
    pub fn saved(self) -> &'static str {
        match self {
            AppMetric::Gpu => "gpu",
            AppMetric::Memory => "memory",
            AppMetric::Cpu | AppMetric::Disk | AppMetric::Network => "cpu",
        }
    }
    /// The one a setting kept (`saved`); CPU when it kept nothing or something unknown.
    pub fn from_saved(saved: Option<&str>) -> AppMetric {
        match saved {
            Some("gpu") => AppMetric::Gpu,
            Some("memory") => AppMetric::Memory,
            _ => AppMetric::Cpu,
        }
    }
    pub fn floor(self) -> f64 {
        self.info().1
    }
    pub fn empty_text(self) -> &'static str {
        self.info().2
    }
    pub fn value(self, app: &AppGroup) -> f64 {
        match self {
            AppMetric::Cpu => app.cpu,
            AppMetric::Gpu => app.gpu,
            AppMetric::Memory => app.memory as f64,
            AppMetric::Disk => app.disk_rate,
            AppMetric::Network => app.net_rate(),
        }
    }
    pub fn text(self, app: &AppGroup) -> String {
        use palm_core::format as fmt;
        match self {
            AppMetric::Cpu => fmt::cpu(app.cpu),
            AppMetric::Gpu => format!("{:.2}%", app.gpu),
            AppMetric::Memory => fmt::bytes(app.memory),
            AppMetric::Disk => fmt::rate(app.disk_rate),
            AppMetric::Network => fmt::net_rate(app.net_rate()),
        }
    }
}

/// One app at one reading: what its open row in Apps charts.
#[derive(Clone, Copy, Debug)]
pub struct AppReading {
    pub cpu: f64,
    pub gpu: f64,
    pub memory: f64,
}
