//! The single source of truth for the interface. Lives on the main thread; a sampling thread
//! takes the readings and hands each one over.

use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use velm_core::apphistory::{self, AppHistoryStore, AppMinute, AppUsage};
use velm_core::background::{self, BackgroundItem};
use velm_core::link::PageId as Page;
use velm_core::discharge::{self, DischargeSession, Origin};
use velm_core::history::{self, HistoryStore, MetricKey, MinuteRecord, RingBuffer, TimedValue};
use velm_core::insights::{Health, Insight, InsightEngine, InsightThresholds, Severity};
use velm_core::models::{AppGroup, Pid, ProcessSample, Snapshot};
use velm_core::sampler::{Sampler, SamplerOptions};
use velm_core::sleep::{self, PowerEvent};
use velm_core::sys::{self, Date, DISTANT_PAST};

pub fn page_title(p: Page) -> &'static str {
    match p {
        Page::Overview => "Overview",
        Page::Apps => "Apps",
        Page::Cpu => "CPU",
        Page::Memory => "Memory",
        Page::Gpu => "GPU",
        Page::Disk => "Disk",
        Page::Network => "Network",
        Page::Battery => "Battery",
        Page::Sensors => "Sensors",
        Page::Specs => "Specs",
        Page::Developer => "Developer",
        Page::Background => "Background",
        Page::Mole => "Mole",
        Page::Settings => "Settings",
    }
}

pub fn page_symbol(p: Page) -> &'static str {
    match p {
        Page::Overview => "square.grid.2x2",
        Page::Apps => "square.stack.3d.up",
        Page::Cpu => "cpu",
        Page::Memory => "memorychip",
        Page::Gpu => "cube",
        Page::Disk => "internaldrive",
        Page::Network => "arrow.up.arrow.down",
        Page::Battery => "battery.100percent",
        Page::Sensors => "thermometer.medium",
        Page::Specs => "display",
        Page::Developer => "terminal",
        Page::Background => "gearshape.2",
        // Hugeicons has no mole: its rat stands in.
        Page::Mole => "velm.mole",
        Page::Settings => "gearshape",
    }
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

    pub fn raw(self) -> &'static str {
        match self {
            ChartRange::Minute => "1m",
            ChartRange::Five => "5m",
            ChartRange::Fifteen => "15m",
            ChartRange::Hour => "1h",
            ChartRange::SixHours => "6h",
            ChartRange::Day => "24h",
            ChartRange::Week => "7d",
            ChartRange::Month => "30d",
            ChartRange::Quarter => "90d",
            ChartRange::Year => "1y",
        }
    }
    pub fn seconds(self) -> f64 {
        match self {
            ChartRange::Minute => 60.0,
            ChartRange::Five => 300.0,
            ChartRange::Fifteen => 900.0,
            ChartRange::Hour => 3600.0,
            ChartRange::SixHours => 6.0 * 3600.0,
            ChartRange::Day => 86400.0,
            ChartRange::Week => 7.0 * 86400.0,
            ChartRange::Month => 30.0 * 86400.0,
            ChartRange::Quarter => 90.0 * 86400.0,
            ChartRange::Year => 365.0 * 86400.0,
        }
    }
    /// Ranges up to an hour come from live samples; longer ones from the per-minute history.
    pub fn is_live(self) -> bool {
        self.seconds() <= 3600.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppMetric {
    Cpu,
    Gpu,
    Memory,
    Power,
    Disk,
    Network,
}

impl AppMetric {
    pub fn label(self) -> &'static str {
        match self {
            AppMetric::Cpu => "CPU",
            AppMetric::Gpu => "GPU",
            AppMetric::Memory => "memory",
            AppMetric::Power => "power",
            AppMetric::Disk => "disk activity",
            AppMetric::Network => "traffic",
        }
    }
    /// The smallest value worth listing: anything below it would display as zero.
    pub fn floor(self) -> f64 {
        match self {
            AppMetric::Cpu => 0.05,
            AppMetric::Gpu => 0.005,
            AppMetric::Memory => 1.0,
            AppMetric::Power => 0.005,
            AppMetric::Disk | AppMetric::Network => 1024.0,
        }
    }
    pub fn empty_text(self) -> &'static str {
        match self {
            AppMetric::Cpu => "Every app at 0.00% CPU",
            AppMetric::Gpu => "Every app at 0.00% GPU",
            AppMetric::Memory => "No process memory read",
            AppMetric::Power => "Every app at 0.00 W",
            AppMetric::Disk => "Every app under 1 KB/s disk I/O",
            AppMetric::Network => "Every app under 1 KB/s traffic",
        }
    }
    pub fn value(self, app: &AppGroup) -> f64 {
        match self {
            AppMetric::Cpu => app.cpu,
            AppMetric::Gpu => app.gpu,
            AppMetric::Memory => app.memory as f64,
            AppMetric::Power => app.power,
            AppMetric::Disk => app.disk_rate,
            AppMetric::Network => app.net_rate(),
        }
    }
    pub fn text(self, app: &AppGroup) -> String {
        use velm_core::format as fmt;
        match self {
            AppMetric::Cpu => fmt::cpu(app.cpu),
            AppMetric::Gpu => format!("{:.2}%", app.gpu),
            AppMetric::Memory => fmt::bytes(app.memory),
            AppMetric::Power => fmt::power(app.power),
            AppMetric::Disk => fmt::rate(app.disk_rate),
            AppMetric::Network => fmt::net_rate(app.net_rate()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppSection {
    Apps,
    Background,
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InsightEvent {
    pub id: String,
    #[serde(with = "velm_core::time::swift_date")]
    pub date: Date,
    pub insight: Insight,
    #[serde(default, with = "velm_core::time::swift_date::option", skip_serializing_if = "Option::is_none")]
    pub resolved: Option<Date>,
    /// True when the alert was still going on when Velm quit: it did not clear, Velm stopped watching.
    #[serde(rename = "endedByQuit", default, skip_serializing_if = "Option::is_none")]
    pub ended_by_quit: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Selection {
    App(String),
    Process(Pid),
}

/// One app at one reading: what its open row in Apps charts.
#[derive(Clone, Copy, Debug)]
pub struct AppReading {
    pub cpu: f64,
    pub gpu: f64,
    pub memory: f64,
}

/// What the sampling thread should collect on its next pass, and how often.
pub struct SamplerConfig {
    pub options: SamplerOptions,
    pub thresholds: InsightThresholds,
    pub interval: f64,
    pub paused: bool,
    pub generation: u64,
    pub stop: bool,
}

pub struct Shared {
    pub config: Mutex<SamplerConfig>,
    pub wake: Condvar,
}

fn bundled() -> bool {
    crate::app::bundle_identifier().is_some()
}

type HistoryCache = (f64, Vec<TimedValue>);

pub struct Store {
    pub snapshot: Snapshot,
    pub health: Health,
    pub insights: Vec<Insight>,
    pub events: Vec<InsightEvent>,
    pub minute_records: Arc<Vec<MinuteRecord>>,
    pub has_data: bool,
    pub per_app_network_ready: bool,
    pub per_app_network_ticks: u32,
    pub page: Page,
    /// What the Mac is made of, read when the Specs page opens.
    pub specs: Option<velm_core::specs::MacSpecs>,
    pending_page: Option<Page>,
    per_app_network_linger: Date,
    pub panel_rows: usize,
    pub panel_metric: AppMetric,
    pub show_filter_help: bool,
    pub search_focus_pending: bool,
    pub selection: Option<Selection>,
    pub search: String,
    pub apps_metric: AppMetric,
    pub apps_by_name: bool,
    pub apps_expanded: HashSet<String>,
    pub apps_collapsed: HashSet<AppSection>,
    pub ranges: HashMap<Page, ChartRange>,
    pub pending_reveal: bool,
    pub notifications_denied: bool,
    pub window_visible: bool,
    pub popover_visible: bool,
    pub paused: bool,
    /// When this copy of Velm started sampling: where its running totals (bytes read and
    /// written, received and sent) count from.
    pub started: Date,
    pub settings: Settings,
    pub history_retention_days: i64,

    shared: Arc<Shared>,
    history: Arc<HistoryStore>,
    app_history: Arc<AppHistoryStore>,
    live: HashMap<MetricKey, RingBuffer<TimedValue>>,
    notified: HashMap<String, Date>,
    events_dirty: bool,
    carried_over: HashSet<String>,
    /// The charge has been below the charge alert's limit since it last went off.
    charge_armed: bool,
    first_reading: Option<Date>,
    process_trail: RingBuffer<f64>,
    app_trails: HashMap<String, RingBuffer<AppReading>>,
    history_cache: RefCell<HashMap<String, HistoryCache>>,

    pub app_usage_cache: RefCell<BTreeMap<ChartRange, (f64, Vec<AppUsage>)>>,
    app_usage_pending: RefCell<HashSet<ChartRange>>,

    pub discharge: Option<DischargeSession>,
    last_on_ac: Option<bool>,
    discharge_log_seen: Option<Date>,
    discharge_usage_pending: RefCell<bool>,
    pub discharge_usage_cache: RefCell<Option<(Date, f64, f64, Vec<AppUsage>, Option<Date>, f64)>>,

    pub sleep_events: Vec<PowerEvent>,
    pub sleep_log_read: Option<Date>,
    pub sleep_log_reading: bool,
    pub background_items: Option<Vec<BackgroundItem>>,
    background_items_read: Option<Date>,
    pub background_items_reading: bool,
    /// Items being switched or removed, and whether each should end up on: shown that way until
    /// macOS's list says so.
    pub background_busy: HashMap<String, bool>,
    /// Whether macOS let Velm read its own list (it takes Full Disk Access): when not, the list
    /// is what was last read in full, plus the LaunchAgents and LaunchDaemons folders.
    pub background_complete: bool,
    pub mole: crate::pages::mole::MoleModel,
}

impl Store {
    pub fn new(settings: Settings) -> Store {
        let sampler = Sampler::new();
        // A build run straight from Cargo, with no bundle, reads the history and leaves it be.
        let history = Arc::new(HistoryStore::new(HistoryStore::default_path(), settings.history_days, !bundled()));
        // Written by the same copy of Velm that writes the readings, and no other.
        let app_history = Arc::new(AppHistoryStore::new(
            apphistory::default_directory(),
            settings.history_days,
            !bundled() || !history.is_writable,
        ));
        let shared = Arc::new(Shared {
            config: Mutex::new(SamplerConfig {
                options: SamplerOptions::default(),
                thresholds: settings.thresholds(),
                interval: settings.update_interval.max(1.0),
                paused: false,
                generation: 0,
                stop: false,
            }),
            wake: Condvar::new(),
        });
        let live = MetricKey::ALL.iter().map(|k| (*k, RingBuffer::new(3700))).collect();
        let mut store = Store {
            snapshot: Snapshot::new(),
            health: Health::default(),
            insights: Vec::new(),
            events: Vec::new(),
            minute_records: history.snapshot(),
            has_data: false,
            per_app_network_ready: false,
            per_app_network_ticks: 0,
            page: Page::Overview,
            specs: None,
            pending_page: None,
            per_app_network_linger: DISTANT_PAST,
            panel_rows: 5,
            panel_metric: AppMetric::Cpu,
            show_filter_help: false,
            search_focus_pending: false,
            selection: None,
            search: String::new(),
            apps_metric: AppMetric::Cpu,
            apps_by_name: false,
            apps_expanded: HashSet::new(),
            apps_collapsed: HashSet::from([AppSection::Background, AppSection::System]),
            ranges: HashMap::new(),
            pending_reveal: false,
            notifications_denied: false,
            window_visible: false,
            popover_visible: false,
            paused: false,
            started: sys::now(),
            history_retention_days: history.retention_days(),
            settings,
            shared,
            history,
            app_history,
            live,
            notified: HashMap::new(),
            events_dirty: false,
            carried_over: HashSet::new(),
            charge_armed: false,
            first_reading: None,
            process_trail: RingBuffer::new(120),
            app_trails: HashMap::new(),
            history_cache: RefCell::new(HashMap::new()),
            app_usage_cache: RefCell::new(BTreeMap::new()),
            app_usage_pending: RefCell::new(HashSet::new()),
            discharge: None,
            last_on_ac: None,
            discharge_log_seen: None,
            discharge_usage_pending: RefCell::new(false),
            discharge_usage_cache: RefCell::new(None),
            sleep_events: Vec::new(),
            sleep_log_read: None,
            sleep_log_reading: false,
            background_items: None,
            background_items_read: None,
            background_items_reading: false,
            background_busy: HashMap::new(),
            background_complete: true,
            mole: crate::pages::mole::MoleModel::default(),
        };
        store.load_events();
        store.load_discharge();
        store.start_sampler(sampler);
        store
    }

    // MARK: Sampling

    fn start_sampler(&mut self, mut sampler: Sampler) {
        self.update_options();
        let shared = self.shared.clone();
        let history = self.history.clone();
        let app_history = self.app_history.clone();
        std::thread::Builder::new()
            .name("velm.sampler".into())
            .spawn(move || {
                let mut engine = InsightEngine::new();
                let mut first = true;
                // Prime the delta-based readings so the first visible sample already has rates.
                {
                    let options = shared.config.lock().unwrap().options.clone();
                    sampler.sample(&options);
                }
                loop {
                    let (options, thresholds) = {
                        let mut cfg = shared.config.lock().unwrap();
                        let started = cfg.generation;
                        let mut deadline = std::time::Instant::now()
                            + Duration::from_secs_f64(if first { 0.7 } else { cfg.interval });
                        loop {
                            if cfg.stop {
                                return;
                            }
                            let now = std::time::Instant::now();
                            if !cfg.paused && now >= deadline {
                                break;
                            }
                            // A new pace takes effect from now, not from the last reading.
                            if cfg.generation != started && !cfg.paused {
                                deadline = deadline.min(now + Duration::from_secs_f64(cfg.interval));
                            }
                            let wait = if cfg.paused { Duration::from_secs(3600) } else { deadline.saturating_duration_since(now) };
                            cfg = shared.wake.wait_timeout(cfg, wait).unwrap().0;
                        }
                        (cfg.options.clone(), cfg.thresholds.clone())
                    };
                    first = false;
                    let snapshot = sampler.sample(&options);
                    engine.thresholds = thresholds;
                    let (health, insights) = engine.evaluate(&snapshot);
                    let finished = history.add(snapshot.date, &snapshot.metric_values());
                    app_history.add(snapshot.date, &snapshot.processes.apps);
                    crate::app::post_send(move |app| app.ingest(snapshot, health, insights, finished.is_some()));
                }
            })
            .expect("sampler thread");
    }

    pub fn stop(&mut self) {
        let now = sys::now();
        for e in self.events.iter_mut().filter(|e| e.resolved.is_none()) {
            e.resolved = Some(now);
            e.ended_by_quit = Some(true);
        }
        self.save_events();
        self.save_discharge();
        {
            let mut cfg = self.shared.config.lock().unwrap();
            cfg.stop = true;
        }
        self.shared.wake.notify_all();
        self.history.flush();
        self.app_history.flush();
    }

    pub fn is_visible(&self) -> bool {
        self.window_visible || self.popover_visible
    }

    fn interval(&self) -> f64 {
        let base = self.settings.update_interval.max(1.0);
        // The menu bar item is always on show, so its readings keep the chosen pace. With no
        // readings in the menu bar and nothing open, history and alerts need far less.
        let base = if self.settings.slow_on_battery && self.on_battery() { base.max(5.0) } else { base };
        if self.is_visible() || !self.settings.menu_bar_readings.is_empty() { base } else { base.max(5.0) }
    }

    /// Running on the battery, not on a power adapter.
    fn on_battery(&self) -> bool {
        self.snapshot.battery.present && !self.snapshot.battery.on_ac
    }

    /// Hands the sampling thread its current instructions.
    pub fn update_options(&mut self) {
        use crate::settings::MenuBarReading;
        let visible = self.is_visible();
        let o = SamplerOptions {
            developer: visible && (self.page == Page::Developer || self.page == Page::Apps || self.popover_visible),
            per_app_network: self.window_visible
                && (self.page == Page::Network || self.page == Page::Apps || sys::now() < self.per_app_network_linger),
            // With only the menu bar item on show, the list of every process is read less often.
            process_interval: if visible { 0.0 } else { 5.0 },
            restricted_interval: if visible { 3.5 } else { 10.0 },
            // Each temperature is a round trip to a sensor, dozens of them a reading, and
            // temperatures move slowly: only their own page reads them at the full pace.
            sensor_interval: if self.window_visible && self.page == Page::Sensors {
                1.5
            } else if self.popover_visible || self.settings.menu_bar_readings.contains(&MenuBarReading::Temperature) {
                3.0
            } else if visible {
                5.0
            } else {
                // Nothing on show reads them: only the minute's history and the heat alert do.
                30.0
            },
            // The SMC's own temperatures cost a fifth of a millisecond each; their page gets
            // them every few seconds, everything else twice a minute.
            smc_interval: if self.window_visible && self.page == Page::Sensors { 3.0 } else { 30.0 },
            chip: self.window_visible && (self.page == Page::Cpu || self.page == Page::Gpu),
        };
        let interval = self.interval();
        let mut cfg = self.shared.config.lock().unwrap();
        let pace_changed = cfg.interval != interval || cfg.paused != self.paused;
        cfg.options = o;
        cfg.thresholds = self.settings.thresholds();
        cfg.interval = interval;
        cfg.paused = self.paused;
        if pace_changed {
            cfg.generation += 1;
            drop(cfg);
            self.shared.wake.notify_all();
        }
    }

    pub fn set_window_visible(&mut self, v: bool) {
        if self.window_visible != v {
            self.window_visible = v;
            self.update_options();
        }
    }

    pub fn set_popover_visible(&mut self, v: bool) {
        if self.popover_visible != v {
            self.popover_visible = v;
            self.update_options();
        }
    }

    pub fn set_paused(&mut self, v: bool) {
        self.paused = v;
        self.update_options();
    }

    /// Takes in one reading.
    pub fn ingest(&mut self, snapshot: Snapshot, health: Health, insights: Vec<Insight>, minute_finished: bool) {
        let was_on_battery = self.on_battery();
        self.snapshot = snapshot;
        // Plugged in or unplugged: the pace may follow.
        if self.settings.slow_on_battery && self.on_battery() != was_on_battery {
            self.update_options();
        }
        self.health = health;
        for (key, value) in self.snapshot.metric_values() {
            if let Some(b) = self.live.get_mut(&key) {
                b.push(TimedValue { date: self.snapshot.date, value });
            }
        }
        // The history's own array; it is copied at most once a minute.
        if minute_finished {
            self.minute_records = self.history.snapshot();
        }
        self.process_trail.push(self.snapshot.processes.processes.len() as f64);
        // A short trail for every app, so the details show a trend the moment one is selected.
        let mut alive = HashSet::new();
        for a in &self.snapshot.processes.apps {
            alive.insert(a.id.clone());
            self.app_trails.entry(a.id.clone()).or_insert_with(|| RingBuffer::new(60)).push(AppReading {
                cpu: a.cpu,
                gpu: a.gpu,
                memory: a.memory as f64,
            });
        }
        if self.app_trails.len() > alive.len() + 64 {
            self.app_trails.retain(|k, _| alive.contains(k));
        }
        let date = self.snapshot.date;
        self.check_charge(date);
        self.track(&insights, date);
        self.insights = insights;
        // Lent out for the call rather than copied: a snapshot holds every process.
        let snap = std::mem::take(&mut self.snapshot);
        self.track_discharge(&snap, minute_finished);
        self.snapshot = snap;
        // Per-app traffic needs two polls a few seconds apart before it means anything.
        let per_app = self.shared.config.lock().unwrap().options.per_app_network;
        self.per_app_network_ticks = if per_app { self.per_app_network_ticks + 1 } else { 0 };
        self.per_app_network_ready = self.per_app_network_ticks >= 4;
        if per_app && self.page != Page::Network && self.page != Page::Apps && date >= self.per_app_network_linger {
            self.update_options();
        }
        self.has_data = true;
        if let Some(p) = self.pending_page.take() {
            self.go(p);
        }
        // A page can stop existing while it is open.
        if !self.is_available(self.page) {
            self.go(Page::Overview);
        }
    }

    fn track(&mut self, all: &[Insight], date: Date) {
        // The log is for things that needed attention. A standing note is said on its own page.
        let current: Vec<&Insight> = all.iter().filter(|i| i.severity >= Severity::Warning).collect();
        let previous: HashSet<String> =
            self.insights.iter().filter(|i| i.severity >= Severity::Warning).map(|i| i.id.clone()).collect();
        for insight in &current {
            if previous.contains(&insight.id) {
                continue;
            }
            // Still true from before the relaunch: the old entry carries on, and nobody is
            // notified a second time.
            if self.carried_over.contains(&insight.id)
                && let Some(i) = self.events.iter().position(|e| e.insight.id == insight.id && e.ended_by_quit == Some(true))
                && date - self.events[i].resolved.unwrap_or(date) < 1800.0
            {
                self.events[i].resolved = None;
                self.events[i].ended_by_quit = None;
                self.events[i].insight = (*insight).clone();
                self.events_dirty = true;
                self.carried_over.remove(&insight.id);
                continue;
            }
            self.events.insert(0, InsightEvent { id: sys::new_uuid(), date, insight: (*insight).clone(), resolved: None, ended_by_quit: None });
            self.events_dirty = true;
            self.notify(insight, date);
        }
        let by_id: HashMap<&str, &Insight> = current.iter().map(|i| (i.id.as_str(), *i)).collect();
        let mut withdraw = Vec::new();
        let mut renotify = Vec::new();
        for e in self.events.iter_mut().filter(|e| e.resolved.is_none()) {
            if let Some(latest) = by_id.get(e.insight.id.as_str()) {
                // Getting worse is news in its own right.
                if latest.severity > e.insight.severity {
                    if latest.severity >= Severity::Serious {
                        renotify.push((*latest).clone());
                    }
                    e.insight = (*latest).clone();
                    self.events_dirty = true;
                }
            } else {
                e.resolved = Some(date);
                self.events_dirty = true;
                withdraw.push(e.insight.id.clone());
            }
        }
        for i in renotify {
            self.notified.remove(&i.id);
            self.notify(&i, date);
        }
        for id in withdraw {
            crate::notify::withdraw(&id);
        }
        self.events.truncate(1000);
        if self.events_dirty {
            self.save_events();
        }
        let carried = self.carried_over.clone();
        self.notified.retain(|k, v| date - *v < 1800.0 || carried.contains(k));
        match self.first_reading {
            Some(first) => {
                if date - first > 150.0 {
                    self.carried_over.clear();
                }
            }
            None => self.first_reading = Some(date),
        }
    }

    /// The charge alert: one notification when the battery, charging on power, reaches the
    /// chosen percent. It is armed again only once the charge has been below that.
    fn check_charge(&mut self, date: Date) {
        let limit = self.settings.charge_alert;
        let b = &self.snapshot.battery;
        if limit <= 0 || !b.present {
            self.charge_armed = false;
            return;
        }
        if b.percent < limit {
            self.charge_armed = true;
            return;
        }
        if !(self.charge_armed && b.on_ac) {
            return;
        }
        self.charge_armed = false;
        let muted = self.settings.muted_alerts.iter().any(|m| m == "battery");
        if self.settings.notifications && !muted && bundled() {
            crate::notify::post(&Insight {
                id: "battery.charged".into(),
                severity: Severity::Info,
                title: format!("Battery charged to {limit}%"),
                detail: "Unplug now to spare the battery the top of its charge.".into(),
                symbol: "battery.100percent".into(),
                since: date,
                app_id: None,
            });
        }
    }

    /// Deletes every saved reading and alert, at once.
    pub fn clear_history(&mut self) {
        self.history.clear();
        self.app_history.clear();
        self.app_usage_cache.borrow_mut().clear();
        self.minute_records = self.history.snapshot();
        self.history_cache.borrow_mut().clear();
        self.events.clear();
        self.save_events();
    }

    /// One notification per alert. An alert that clears and comes straight back stays quiet for
    /// half an hour.
    fn notify(&mut self, insight: &Insight, date: Date) {
        let muted = self.settings.muted_alerts.iter().any(|m| m == crate::settings::alert_kind(&insight.id));
        if !self.settings.notifications || muted || insight.severity < Severity::Warning || self.notified.contains_key(&insight.id) || !bundled() {
            return;
        }
        self.notified.insert(insight.id.clone(), date);
        let saved: BTreeMap<String, f64> = self.notified.iter().map(|(k, v)| (k.clone(), *v)).collect();
        if let Ok(json) = serde_json::to_vec(&saved) {
            crate::settings::set_data("notifiedAlertsJSON", Some(&json));
        }
        crate::notify::post(insight);
    }

    // MARK: Alert log

    fn events_path() -> Option<PathBuf> {
        if !bundled() {
            return None;
        }
        HistoryStore::default_path().and_then(|p| p.parent().map(|d| d.join("alerts.json")))
    }

    fn load_events(&mut self) {
        if let Some(saved) = crate::settings::get_data("notifiedAlertsJSON")
            && let Ok(map) = serde_json::from_slice::<BTreeMap<String, f64>>(&saved)
        {
            let now = sys::now();
            self.notified = map.into_iter().filter(|(_, v)| now - v < 86400.0).collect();
        }
        let Some(path) = Self::events_path() else { return };
        let Ok(data) = std::fs::read(&path) else { return };
        let Ok(mut loaded) = serde_json::from_slice::<Vec<InsightEvent>>(&data) else { return };
        let cutoff = sys::now() - self.history.retention_days() as f64 * 86400.0;
        loaded.retain(|e| e.date >= cutoff && e.insight.severity >= Severity::Warning);
        // Entries saved in an earlier version's wording are reworded, and saved so, once.
        let mut reworded = false;
        for e in loaded.iter_mut() {
            reworded |= velm_core::insights::modernize(&mut e.insight);
        }
        // An entry left open by a crash ended, as far as anyone can know, when the log was last written.
        let written = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(sys::now(), |d| d.as_secs_f64());
        for e in loaded.iter_mut().filter(|e| e.resolved.is_none()) {
            e.resolved = Some(e.date.max(written));
            e.ended_by_quit = Some(true);
        }
        // Only what was going on at the last quit, and only if that was minutes ago.
        let last_quit = loaded.iter().filter(|e| e.ended_by_quit == Some(true)).filter_map(|e| e.resolved).fold(None, |m: Option<f64>, v| {
            Some(m.map_or(v, |m| m.max(v)))
        });
        if let Some(lq) = last_quit && sys::now() - lq < 600.0 {
            for e in loaded.iter().filter(|e| e.ended_by_quit == Some(true) && e.resolved == Some(lq)) {
                self.carried_over.insert(e.insight.id.clone());
            }
        }
        self.events = loaded;
        if reworded {
            self.save_events();
        }
    }

    fn save_events(&mut self) {
        self.events_dirty = false;
        let Some(path) = Self::events_path() else { return };
        if let Ok(data) = serde_json::to_vec(&self.events) {
            sys::write_atomic(&path, &data);
        }
    }

    // MARK: Series

    /// Chart-ready points for one metric over a range, oldest first. Each stretch of time keeps
    /// its highest real sample, at the moment it was taken.
    pub fn series(&self, key: MetricKey, range: ChartRange, max_points: usize) -> Vec<TimedValue> {
        self.series_anchored(key, range, max_points, 30.0)
    }

    /// The same, for a stepped line: each saved minute starts at the start of its minute and
    /// holds to the next, so it lines up with the live readings after it and across ranges.
    pub fn series_steps(&self, key: MetricKey, range: ChartRange, max_points: usize) -> Vec<TimedValue> {
        self.series_anchored(key, range, max_points, 0.0)
    }

    /// `anchor`: where within its minute a saved minute's point sits, in seconds.
    fn series_anchored(&self, key: MetricKey, range: ChartRange, max_points: usize, anchor: f64) -> Vec<TimedValue> {
        if !range.is_live() {
            let mut points = self.history_points(key, range, max_points);
            if let Some(last) = self.live.get(&key).and_then(|l| l.last()) && points.last().is_none_or(|p| last.date > p.date) {
                points.push(*last);
            }
            return points;
        }
        let cutoff = self.snapshot.date - range.seconds();
        let mut points = self.live.get(&key).map(|l| l.since(|p| p.date >= cutoff)).unwrap_or_default();
        if points.len() > max_points && max_points > 0 {
            let step = range.seconds() / max_points as f64;
            let mut kept = Vec::with_capacity(max_points + 2);
            let mut bucket = f64::NEG_INFINITY;
            let mut best: Option<TimedValue> = None;
            for p in &points {
                let current = (p.date / step).floor();
                if current != bucket {
                    kept.extend(best);
                    bucket = current;
                    best = Some(*p);
                } else if best.is_some_and(|b| p.value > b.value) {
                    best = Some(*p);
                }
            }
            kept.extend(best);
            if let Some(last) = points.last() && kept.last() != Some(last) {
                kept.push(*last);
            }
            points = kept;
        }
        // Live samples only reach back to when Velm opened; the saved minutes fill in before,
        // on every range, so a range never starts blank just because Velm was relaunched.
        let live_start = points.first().map_or(self.snapshot.date, |p| p.date);
        if live_start - cutoff > 30.0 {
            let recs = &self.minute_records;
            let mut earlier = Vec::new();
            // From the minute that covers the left edge: its point may sit just before it.
            let mut i = history::first_index(recs, cutoff - 60.0 + anchor);
            while i < recs.len() && recs[i].timestamp + 60.0 <= live_start {
                let v = recs[i].value(key);
                if v.is_finite() {
                    earlier.push(TimedValue { date: recs[i].timestamp + anchor, value: v });
                }
                i += 1;
            }
            earlier.extend(points);
            points = earlier;
        }
        points
    }

    fn stamp(&self) -> f64 {
        self.minute_records.last().map_or(0.0, |r| r.timestamp) + self.minute_records.len() as f64 + (self.snapshot.date / 60.0).floor()
    }

    fn cached_history(&self, key: MetricKey, range: ChartRange, max_points: usize) -> HistoryCache {
        let stamp = self.stamp();
        let name = format!("{:?}-{}-{}", key, range.raw(), max_points);
        if let Some(c) = self.history_cache.borrow().get(&name) && c.0 == stamp {
            return c.clone();
        }
        let since = self.snapshot.date - range.seconds();
        let recs = &self.minute_records;
        let points = history::series(recs, key, since, max_points, key == MetricKey::Battery);
        let entry = (stamp, points);
        self.history_cache.borrow_mut().insert(name, entry.clone());
        entry
    }

    pub fn history_points(&self, key: MetricKey, range: ChartRange, max_points: usize) -> Vec<TimedValue> {
        self.cached_history(key, range, max_points).1
    }

    /// The most recent `count` live values, for sparklines.
    pub fn recent(&self, key: MetricKey, count: usize) -> Vec<f64> {
        self.live.get(&key).map(|l| l.suffix(count).iter().map(|p| p.value).collect()).unwrap_or_default()
    }

    pub fn recent_process_counts(&self, count: usize) -> Vec<f64> {
        self.process_trail.suffix(count)
    }

    /// Highest reading in a live range: the tallest point its chart draws.
    pub fn peak(&self, key: MetricKey, range: ChartRange) -> Option<TimedValue> {
        self.series(key, range, usize::MAX).into_iter().max_by(|a, b| a.value.total_cmp(&b.value))
    }

    pub fn trail(&self, app: &str) -> Vec<AppReading> {
        self.app_trails.get(app).map(|t| t.elements()).unwrap_or_default()
    }

    /// "last 5m", or "since 14:02:31" while the readings do not yet reach back that far.
    pub fn span_label(&self, range: ChartRange) -> String {
        if range.seconds() < 300.0 && let Some(first) = self.first_reading && self.snapshot.date - first < range.seconds() - 5.0 {
            return format!("since {}", velm_core::time::format(first, "%H:%M:%S"));
        }
        format!("last {}", range.raw())
    }

    // MARK: Lookups

    pub fn app(&self, id: &str) -> Option<&AppGroup> {
        self.snapshot.processes.apps.iter().find(|a| a.id == id)
    }

    pub fn processes_in(&self, app: &AppGroup) -> Vec<&ProcessSample> {
        let pids: HashSet<Pid> = app.pids.iter().copied().collect();
        self.snapshot.processes.processes.iter().filter(|p| pids.contains(&p.pid)).collect()
    }

    pub fn go(&mut self, destination: Page) {
        if !self.has_data {
            // Nothing is known about this Mac yet; decide once the first reading is in.
            self.pending_page = Some(destination);
            return;
        }
        if destination == self.page || !self.is_available(destination) {
            return;
        }
        let old = self.page;
        self.page = destination;
        crate::settings::set_string("lastPage", destination.raw());
        // Per-app traffic keeps being measured for a little while after its pages are left.
        if old == Page::Network || old == Page::Apps {
            self.per_app_network_linger = sys::now() + 30.0;
        }
        self.update_options();
    }

    /// Where an alert leads: the app it is about, or the page that explains it.
    pub fn open_alert(&mut self, id: &str, app: Option<&str>) {
        if (id.starts_with("cpu.") || id.starts_with("growth.")) && id != "cpu.saturated"
            && let Some(a) = app.filter(|a| self.app(a).is_some())
        {
            let a = a.to_string();
            self.reveal_app(&a);
            return;
        }
        let page = if id.starts_with("growth.") || id.starts_with("memory") {
            Page::Memory
        } else if id == "thermal" {
            Page::Sensors
        } else if id == "disk.low" {
            Page::Disk
        } else if id.starts_with("battery") {
            Page::Battery
        } else if id.starts_with("cpu.") {
            Page::Cpu
        } else {
            Page::Overview
        };
        self.go(page);
    }

    /// False for a page this Mac has nothing to show on.
    pub fn is_available(&self, page: Page) -> bool {
        match page {
            Page::Gpu => self.snapshot.gpu.available,
            // Without a battery the page is still worth having: it becomes "Power".
            Page::Battery => self.snapshot.battery.present || self.snapshot.battery.system_power.is_some(),
            _ => true,
        }
    }

    /// A page's name on this Mac. Battery is "Power" on a Mac that has no battery to show.
    pub fn title(&self, page: Page) -> &'static str {
        if page == Page::Battery && self.has_data && !self.snapshot.battery.present { "Power" } else { page_title(page) }
    }

    pub fn available_pages(&self) -> Vec<Page> {
        Page::ALL.iter().copied().filter(|p| self.is_available(*p)).collect()
    }

    /// The most serious active alert, at warning or above, whose id starts with any of these.
    pub fn alert_on(&self, prefixes: &[&str]) -> Option<Severity> {
        self.insights
            .iter()
            .filter(|i| i.severity >= Severity::Warning && prefixes.iter().any(|p| i.id.starts_with(p)))
            .map(|i| i.severity)
            .max()
    }

    pub fn reveal_app(&mut self, id: &str) {
        self.selection = Some(Selection::App(id.to_string()));
        self.pending_reveal = true;
        self.go(Page::Apps);
    }

    pub fn reveal_process(&mut self, pid: Pid) {
        self.selection = Some(Selection::Process(pid));
        self.pending_reveal = true;
        self.go(Page::Apps);
    }

    /// The range a live page's chart is set to: five minutes until one is chosen, fifteen on Sensors.
    pub fn chart_range(&self, page: Page) -> ChartRange {
        let chosen = self.ranges.get(&page).copied().unwrap_or(if page == Page::Sensors { ChartRange::Fifteen } else { ChartRange::Five });
        // A long range the kept history no longer reaches falls back to the longest it does.
        let ranges = self.page_ranges(page);
        if ranges.contains(&chosen) || chosen.is_live() { chosen } else { ranges.last().copied().unwrap_or(ChartRange::Hour) }
    }

    /// Keeps history for a different length of time, from now.
    pub fn set_history_retention(&mut self, days: i64) {
        self.history.set_retention(days);
        self.app_history.set_retention(days);
        self.app_usage_cache.borrow_mut().clear();
        self.history_retention_days = self.history.retention_days();
        self.minute_records = self.history.snapshot();
        self.history_cache.borrow_mut().clear();
        let cutoff = sys::now() - self.history_retention_days as f64 * 86400.0;
        self.events.retain(|e| e.date >= cutoff);
        self.save_events();
    }

    /// A hardware page's ranges: the live ones, then the long ones the kept history can fill.
    /// A battery's charge moves too slowly for the shortest.
    pub fn page_ranges(&self, page: Page) -> Vec<ChartRange> {
        let live: &[ChartRange] = if page == Page::Battery && self.snapshot.battery.present { &[ChartRange::Hour] } else { &ChartRange::LIVE };
        live.iter().copied().chain(self.history_ranges().into_iter().filter(|r| !r.is_live())).collect()
    }

    /// The long ranges that the kept history can fill.
    pub fn history_ranges(&self) -> Vec<ChartRange> {
        ChartRange::LONG_TERM.iter().copied().filter(|r| r.seconds() <= self.history_retention_days as f64 * 86400.0).collect()
    }

    /// How far back the saved history reaches, in seconds.
    pub fn recorded_span(&self) -> f64 {
        self.minute_records.first().map_or(0.0, |r| self.snapshot.date - r.timestamp)
    }

    // MARK: App history

    /// What each app added up to over a range of the saved history. None until worked out the
    /// first time; after that, the last answer while a fresher one is found.
    pub fn app_usage(&self, range: ChartRange) -> Option<Vec<AppUsage>> {
        let stamp = (self.snapshot.date / 60.0).floor();
        let cached = self.app_usage_cache.borrow().get(&range).cloned();
        if cached.as_ref().is_none_or(|c| c.0 != stamp) && !self.app_usage_pending.borrow().contains(&range) {
            self.app_usage_pending.borrow_mut().insert(range);
            let store = self.app_history.clone();
            let since = self.snapshot.date - range.seconds();
            crate::app::job(move || {
                let usage = store.usage(since, f64::INFINITY);
                crate::app::post_send(move |app| {
                    app.store.app_usage_pending.borrow_mut().remove(&range);
                    app.store.app_usage_cache.borrow_mut().insert(range, (stamp, usage));
                    app.refresh();
                });
            });
        }
        cached.map(|c| c.1)
    }

    pub fn apps_at(&self, date: Date) -> Vec<AppMinute> {
        self.app_history.apps_at(date)
    }

    // MARK: Since unplugged

    fn load_discharge(&mut self) {
        if let Some(data) = crate::settings::get_data("dischargeSession") {
            self.discharge = serde_json::from_slice(&data).ok();
        }
    }

    fn save_discharge(&self) {
        match &self.discharge {
            Some(d) => crate::settings::set_data("dischargeSession", serde_json::to_vec(d).ok().as_deref()),
            None => crate::settings::set_data("dischargeSession", None),
        }
    }

    fn track_discharge(&mut self, snapshot: &Snapshot, minute_finished: bool) {
        let battery = &snapshot.battery;
        let before = self.discharge.clone();
        let fresh = self.last_on_ac.is_none() || minute_finished || self.sleep_log_read != self.discharge_log_seen;
        self.discharge_log_seen = self.sleep_log_read;
        let records = self.minute_records.clone();
        let after = discharge::update(
            before.clone(),
            battery,
            snapshot.date,
            self.last_on_ac == Some(true),
            if fresh { &self.sleep_events } else { &[] },
            if fresh { self.sleep_log_read } else { None },
            if fresh { Some(&records) } else { None },
        );
        if battery.present {
            self.last_on_ac = Some(battery.on_ac);
        }
        if after == before {
            return;
        }
        self.discharge = after.clone();
        let changed = after.as_ref().map(|a| (a.start, a.ended, a.origin, a.unchecked))
            != before.as_ref().map(|b| (b.start, b.ended, b.origin, b.unchecked));
        if changed || minute_finished {
            self.save_discharge();
        }
        if let Some(a) = &after && !a.ended && (a.unchecked.is_some() || (a.origin == Origin::Launch && self.sleep_log_read.is_none())) {
            self.refresh_sleep_log(false);
        }
    }

    /// The whole Mac's draw in each saved minute from `start` to `end`.
    pub fn power_minutes(&self, start: Date, end: Date) -> Vec<(f64, f64)> {
        let (from, to) = (start - 60.0, end);
        let mut out: Vec<(f64, f64)> = Vec::new();
        for r in self.minute_records.iter().rev() {
            if r.timestamp < from {
                break;
            }
            if r.timestamp < to {
                out.push((r.timestamp, r.value(MetricKey::Power)));
            }
        }
        out.reverse();
        out
    }

    /// Each app's totals over a stretch on battery, and the first minute of the app history.
    pub fn discharge_usage(&self, session: &DischargeSession) -> Option<(Vec<AppUsage>, Option<Date>)> {
        let stamp = (self.snapshot.date / 60.0).floor();
        let end = session.last_seen;
        // Summed again when the power log has been read since: its sleeps weigh each minute.
        let log = self.sleep_log_read.unwrap_or(0.0);
        let cached = self.discharge_usage_cache.borrow().clone().filter(|c| c.0 == session.start && c.5 == log);
        let fresh = cached.as_ref().is_some_and(|c| if session.ended { c.1 == end } else { c.2 == stamp });
        if !fresh && !*self.discharge_usage_pending.borrow() {
            *self.discharge_usage_pending.borrow_mut() = true;
            let store = self.app_history.clone();
            let start = session.start;
            let asleep = sleep::asleep_intervals(&self.sleep_events);
            let records = self.minute_records.clone();
            crate::app::job(move || {
                // Every measured app's watts in a minute, from the saved minutes.
                let all_apps = |minute: f64| {
                    let i = records.partition_point(|r| r.timestamp < minute);
                    records.get(i).filter(|r| r.timestamp == minute).map_or(f64::NAN, |r| r.value(MetricKey::AppsPower))
                };
                let usage = store.usage_awake(start - 30.0, end, &asleep, &all_apps);
                let since = store.first_minute();
                crate::app::post_send(move |app| {
                    *app.store.discharge_usage_pending.borrow_mut() = false;
                    *app.store.discharge_usage_cache.borrow_mut() = Some((start, end, stamp, usage, since, log));
                    app.refresh();
                });
            });
        }
        cached.map(|c| (c.3, c.4))
    }

    // MARK: Sleep and background items

    /// Reads the power log again if it has not been read for a minute.
    pub fn refresh_sleep_log(&mut self, force: bool) {
        if self.sleep_log_reading {
            return;
        }
        if !force && self.sleep_log_read.is_some_and(|r| sys::now() - r < 60.0) {
            return;
        }
        self.sleep_log_reading = true;
        crate::app::job(|| {
            let events = sleep::read_sleep_log(7, sys::now());
            crate::app::post_send(move |app| {
                app.store.sleep_events = events;
                app.store.sleep_log_read = Some(sys::now());
                app.store.sleep_log_reading = false;
                app.refresh();
            });
        });
    }

    /// Checks what is set to open at login or run in the background. Reading macOS's own list
    /// needs no permission, and while nothing in it has changed costs a few `stat` calls.
    pub fn refresh_background_items(&mut self, force: bool) {
        self.load_background_items(force);
    }

    fn load_background_items(&mut self, force: bool) {
        if self.background_items_reading {
            return;
        }
        if !force && self.background_items_read.is_some_and(|r| sys::now() - r < 3.0) {
            return;
        }
        self.background_items_reading = true;
        let show_cached = self.background_items.is_none();
        crate::app::job(move || {
            if show_cached && let Some(cached) = background::cached() {
                crate::app::post_send(move |app| {
                    if app.store.background_items.is_none() {
                        app.store.background_items = Some(cached);
                        app.refresh();
                    }
                });
            }
            let items = background::read();
            let complete = background::can_read_store();
            crate::app::post_send(move |app| {
                app.store.background_items = Some(items);
                app.store.background_complete = complete;
                app.store.background_items_read = Some(sys::now());
                app.store.background_items_reading = false;
                app.refresh();
            });
        });
    }
}
