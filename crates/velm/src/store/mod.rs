//! The single source of truth for the interface. Lives on the main thread; a sampling thread
//! takes the readings and hands each one over.
//!
//! - `choices`: what the pages let a person choose (chart ranges, the Apps page's metric).
//! - `sampling`: the sampling thread and what it is told to read.
//! - `alerts`: the alert log and its notifications.
//! - `series`: chart points from live readings and saved minutes.
//! - `discharge`: the stretch on battery and each app's share of it.
//! - `traffic`: when per-app traffic is measured, and when it means something.

mod alerts;
mod choices;
mod discharge;
mod sampling;
mod series;
mod traffic;

pub use alerts::{InsightEvent, Status};
pub use choices::{page_symbol, page_title, AppMetric, AppReading, AppSection, AppsRequests, ChartRange, Selection};
pub use traffic::AppTraffic;

use crate::fetch::Fetch;
use crate::settings::Settings;
use choices::shows_app_traffic;
use discharge::DischargeUsage;
use sampling::Shared;
use series::HistoryCache;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use velm_core::appenergy::{AppEnergyStore, WeekEnergy};
use velm_core::apphistory::{self, AppHistoryStore, AppMinute, AppUsage};
use velm_core::background::{self, BackgroundItem};
use velm_core::discharge::DischargeSession;
use velm_core::history::{HistoryStore, MetricKey, RingBuffer, TimedValue};
use velm_core::insights::{Health, Insight, Severity};
use velm_core::link::PageId as Page;
use velm_core::models::{AppGroup, Pid, ProcessSample, Snapshot};
use velm_core::sampler::Sampler;
use velm_core::sleep::{self, PowerEvent};
use velm_core::sys::{self, Date};

/// Whether this is the installed app rather than a build run straight from Cargo. Only the
/// installed app writes the history, saves alerts and posts notifications.
fn bundled() -> bool {
    crate::app::bundle_identifier().is_some()
}

pub struct Store {
    pub snapshot: Snapshot,
    pub health: Health,
    pub insights: Vec<Insight>,
    pub events: Vec<InsightEvent>,
    pub has_data: bool,
    /// When per-app traffic is measured, and whether it means anything yet.
    pub app_traffic: AppTraffic,
    pub page: Page,
    /// What the Mac is made of, read when the Specs page opens.
    pub specs: Option<velm_core::specs::MacSpecs>,
    /// The Mac's name, memory and macOS version, read when the Overview first draws.
    pub mac_title: Option<Option<velm_core::specs::MacTitle>>,
    pending_page: Option<Page>,
    pub show_filter_help: bool,
    pub apps_requests: AppsRequests,
    pub selection: Option<Selection>,
    pub search: String,
    pub apps_metric: AppMetric,
    pub apps_by_name: bool,
    pub apps_expanded: HashSet<String>,
    pub apps_collapsed: HashSet<AppSection>,
    pub ranges: HashMap<Page, ChartRange>,
    pub notifications_denied: bool,
    pub window_visible: bool,
    pub paused: bool,
    /// When this copy of Velm started sampling: where its running totals (bytes read and
    /// written, received and sent) count from.
    pub started: Date,
    pub settings: Settings,

    shared: Arc<Shared>,
    history: Arc<HistoryStore>,
    app_history: Arc<AppHistoryStore>,
    /// The week's energy for each app, summed from the kernel's own counters.
    app_energy: Arc<AppEnergyStore>,
    live: HashMap<MetricKey, RingBuffer<TimedValue>>,
    notified: HashMap<String, Date>,
    events_dirty: bool,
    carried_over: HashSet<String>,
    /// The charge has been below the charge alert's limit since it last went off.
    charge_armed: bool,
    first_reading: Option<Date>,
    process_trail: RingBuffer<f64>,
    app_trails: HashMap<String, RingBuffer<AppReading>>,
    history_cache: RefCell<HistoryCache>,

    /// Each range's app totals, and the minute they were summed in.
    app_usage: RefCell<HashMap<ChartRange, Fetch<(f64, Vec<AppUsage>)>>>,

    pub discharge: Option<DischargeSession>,
    last_on_ac: Option<bool>,
    discharge_log_seen: Option<Date>,
    discharge_usage: RefCell<Fetch<DischargeUsage>>,

    /// The last week of sleeps and wakes, from macOS's power log.
    pub sleep_log: Fetch<Vec<PowerEvent>>,
    pub background_items: Fetch<Vec<BackgroundItem>>,
    /// Items being switched or removed, and whether each should end up on: shown that way until
    /// macOS's list says so.
    pub background_busy: HashMap<String, crate::pages::background::Change>,
    /// Whether macOS let Velm read its own list (it takes Full Disk Access): when not, the list
    /// is what was last read in full, plus the LaunchAgents and LaunchDaemons folders.
    pub background_complete: bool,
    pub mole: crate::pages::mole::MoleModel,
}

impl Store {
    pub fn new(settings: Settings) -> Store {
        // A build run straight from Cargo, with no bundle, reads the history and leaves it be.
        let history = Arc::new(HistoryStore::new(HistoryStore::default_path(), settings.history_days, !bundled()));
        // Written by the same copy of Velm that writes the readings, and no other.
        let app_history = Arc::new(AppHistoryStore::new(
            apphistory::default_directory(),
            settings.history_days,
            !bundled() || !history.is_writable,
        ));
        let app_energy = Arc::new(AppEnergyStore::new(apphistory::default_directory(), !bundled() || !history.is_writable));
        let shared = Arc::new(Shared::new(settings.thresholds(), settings.update_interval.max(1.0)));
        let live = MetricKey::ALL.iter().map(|k| (*k, RingBuffer::new(3700))).collect();
        let mut store = Store {
            snapshot: Snapshot::new(),
            health: Health::default(),
            insights: Vec::new(),
            events: Vec::new(),
            has_data: false,
            app_traffic: AppTraffic::default(),
            page: Page::Overview,
            specs: None,
            mac_title: None,
            pending_page: None,
            show_filter_help: false,
            apps_requests: AppsRequests::default(),
            selection: None,
            search: String::new(),
            apps_metric: AppMetric::Cpu,
            apps_by_name: false,
            apps_expanded: HashSet::new(),
            apps_collapsed: HashSet::from([AppSection::Background, AppSection::System]),
            ranges: HashMap::new(),
            notifications_denied: false,
            window_visible: false,
            paused: false,
            started: sys::now(),
            settings,
            shared,
            history,
            app_history,
            app_energy,
            live,
            notified: HashMap::new(),
            events_dirty: false,
            carried_over: HashSet::new(),
            charge_armed: false,
            first_reading: None,
            process_trail: RingBuffer::new(120),
            app_trails: HashMap::new(),
            history_cache: RefCell::default(),
            app_usage: RefCell::new(HashMap::new()),
            discharge: None,
            last_on_ac: None,
            discharge_log_seen: None,
            discharge_usage: RefCell::new(Fetch::default()),
            sleep_log: Fetch::default(),
            background_items: Fetch::default(),
            background_busy: HashMap::new(),
            background_complete: true,
            mole: crate::pages::mole::MoleModel::default(),
        };
        store.load_events();
        store.load_discharge();
        store.update_options();
        sampling::spawn(Sampler::new(), store.shared.clone(), store.history.clone(), store.app_history.clone(), store.app_energy.clone());
        store
    }

    /// Saves what must outlive this run, and stops the sampling thread.
    pub fn stop(&mut self) {
        self.end_events_at_quit(sys::now());
        self.save_discharge();
        self.stop_sampler();
        self.history.flush();
        self.app_history.flush();
        self.app_energy.flush();
    }

    /// The power log's events, or none before it has been read.
    pub fn sleep_events(&self) -> &[PowerEvent] {
        self.sleep_log.get().map_or(&[], Vec::as_slice)
    }

    /// Running on the battery, not on a power adapter.
    fn on_battery(&self) -> bool {
        self.snapshot.battery.present && !self.snapshot.battery.on_ac
    }

    pub fn set_window_visible(&mut self, v: bool) {
        if self.window_visible != v {
            self.window_visible = v;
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
        let date = self.snapshot.date;
        for (key, value) in self.snapshot.metric_values() {
            if let Some(b) = self.live.get_mut(&key) {
                b.push(TimedValue { date, value });
            }
        }
        self.process_trail.push(self.snapshot.processes.processes.len() as f64);
        self.extend_app_trails();
        self.check_charge(date);
        self.track(&insights, date);
        self.insights = insights;
        // Lent out for the call rather than copied: a snapshot holds every process.
        let snap = std::mem::take(&mut self.snapshot);
        self.track_discharge(&snap, minute_finished);
        self.snapshot = snap;
        let per_app = self.per_app_network_on();
        self.app_traffic.reading(per_app);
        // Its linger after leaving its pages is over: stop measuring it.
        if per_app && !self.app_traffic.wanted(shows_app_traffic(self.page), date) {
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

    /// A short trail for every app, so the details show a trend the moment one is selected.
    fn extend_app_trails(&mut self) {
        let apps = &self.snapshot.processes.apps;
        for a in apps {
            let reading = AppReading { cpu: a.cpu, gpu: a.gpu, memory: a.memory as f64 };
            self.app_trails.entry(a.id.clone()).or_insert_with(|| RingBuffer::new(60)).push(reading);
        }
        // Apps that quit are let go in batches, not one by one.
        if self.app_trails.len() > apps.len() + 64 {
            let alive: HashSet<&str> = apps.iter().map(|a| a.id.as_str()).collect();
            self.app_trails.retain(|k, _| alive.contains(k.as_str()));
        }
    }

    /// Deletes every saved reading and alert, at once.
    pub fn clear_history(&mut self) {
        self.history.clear();
        self.app_history.clear();
        self.app_energy.clear();
        self.forget_saved_sums();
        self.events.clear();
        self.save_events();
    }

    /// Drops what was summed from the saved history, once it has changed under it: a sum begun
    /// before can't land after and bring back what was deleted.
    fn forget_saved_sums(&mut self) {
        self.history_cache.get_mut().clear();
        self.app_usage.get_mut().values_mut().for_each(Fetch::forget);
        self.discharge_usage.get_mut().forget();
    }

    /// Keeps history for a different length of time, from now.
    pub fn set_history_retention(&mut self, days: i64) {
        self.history.set_retention(days);
        self.app_history.set_retention(days);
        self.forget_saved_sums();
        let cutoff = sys::now() - days as f64 * 86400.0;
        self.events.retain(|e| e.date >= cutoff);
        self.save_events();
    }

    // MARK: Lookups

    pub fn app(&self, id: &str) -> Option<&AppGroup> {
        self.snapshot.processes.apps.iter().find(|a| a.id == id)
    }

    pub fn processes_in(&self, app: &AppGroup) -> Vec<&ProcessSample> {
        let pids: HashSet<Pid> = app.pids.iter().copied().collect();
        self.snapshot.processes.processes.iter().filter(|p| pids.contains(&p.pid)).collect()
    }

    /// The most serious active alert, at warning or above, whose id starts with any of these.
    pub fn alert_on(&self, prefixes: &[&str]) -> Option<Severity> {
        self.insights
            .iter()
            .filter(|i| i.severity >= Severity::Warning && prefixes.iter().any(|p| i.id.starts_with(p)))
            .map(|i| i.severity)
            .max()
    }

    // MARK: Pages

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
        if shows_app_traffic(old) {
            self.app_traffic.left_page(sys::now());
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

    pub fn reveal_app(&mut self, id: &str) {
        self.reveal(Selection::App(id.to_string()));
    }

    pub fn reveal_process(&mut self, pid: Pid) {
        self.reveal(Selection::Process(pid));
    }

    /// Opens Apps on this row.
    fn reveal(&mut self, selection: Selection) {
        self.selection = Some(selection);
        self.apps_requests.reveal = true;
        self.go(Page::Apps);
    }

    // MARK: Chart ranges

    /// The range a live page's chart is set to: one minute until one is chosen, fifteen on Sensors.
    pub fn chart_range(&self, page: Page) -> ChartRange {
        let chosen = self.ranges.get(&page).copied().unwrap_or(if page == Page::Sensors { ChartRange::Fifteen } else { ChartRange::Minute });
        // A long range the kept history no longer reaches falls back to the longest it does.
        let ranges = self.page_ranges(page);
        if ranges.contains(&chosen) || chosen.is_live() { chosen } else { ranges.last().copied().unwrap_or(ChartRange::Hour) }
    }

    /// A hardware page's ranges: the live ones, then the long ones the kept history can fill.
    /// A battery's charge moves too slowly for the shortest.
    pub fn page_ranges(&self, page: Page) -> Vec<ChartRange> {
        let live: &[ChartRange] = if page == Page::Battery && self.snapshot.battery.present { &[ChartRange::Hour] } else { &ChartRange::LIVE };
        live.iter().copied().chain(self.history_ranges().into_iter().filter(|r| !r.is_live())).collect()
    }

    /// The long ranges that the kept history can fill.
    pub fn history_ranges(&self) -> Vec<ChartRange> {
        let kept = self.settings.history_seconds();
        ChartRange::LONG_TERM.iter().copied().filter(|r| r.seconds() <= kept).collect()
    }

    // MARK: Background work

    /// What each app added up to over a range of the saved history. None until worked out the
    /// first time; after that, the last answer while a fresher one is found.
    pub fn app_usage(&self, range: ChartRange) -> Option<Vec<AppUsage>> {
        let stamp = (self.snapshot.date / 60.0).floor();
        let mut all = self.app_usage.borrow_mut();
        let fetch = all.entry(range).or_default();
        if fetch.get().is_none_or(|c| c.0 != stamp) && let Some(ticket) = fetch.begin() {
            let store = self.app_history.clone();
            let since = self.snapshot.date - range.seconds();
            crate::app::job_then(move || store.usage(since, f64::INFINITY), move |app, usage| {
                if let Some(f) = app.store.app_usage.get_mut().get_mut(&range) {
                    f.finish(ticket, (stamp, usage));
                }
            });
        }
        fetch.get().map(|c| c.1.clone())
    }

    /// Each app's energy over the last seven days, from the kernel's own counters.
    pub fn energy_week(&self) -> WeekEnergy {
        self.app_energy.week(self.snapshot.date)
    }

    pub fn apps_at(&self, date: Date) -> Vec<AppMinute> {
        self.app_history.apps_at(date)
    }

    /// Reads the power log again if it has not been read for a minute.
    pub fn refresh_sleep_log(&mut self, force: bool) {
        let Some(ticket) = self.sleep_log.begin_forced_or_due(force, 60.0) else { return };
        crate::app::job_then(|| sleep::read_sleep_log(7, sys::now()), move |app, events| {
            app.store.sleep_log.finish(ticket, events);
        });
    }

    /// Checks what is set to open at login or run in the background. While nothing in macOS's
    /// list has changed it costs a few `stat` calls.
    pub fn refresh_background_items(&mut self, force: bool) {
        let Some(ticket) = self.background_items.begin_forced_or_due(force, 3.0) else { return };
        let show_cached = self.background_items.get().is_none();
        crate::app::job(move || {
            let merged = crate::pages::background::with_turned_off;
            if show_cached && let Some(cached) = background::cached().map(merged) {
                crate::app::post_send(move |app| {
                    app.store.background_items.preview(cached);
                    app.refresh();
                });
            }
            let items = merged(background::read());
            let complete = background::can_read_store();
            crate::app::post_send(move |app| {
                // A switch Velm made since this read began has already put in a newer list.
                if app.store.background_items.finish(ticket, items) {
                    app.store.background_complete = complete;
                }
                app.refresh();
            });
        });
    }
}
