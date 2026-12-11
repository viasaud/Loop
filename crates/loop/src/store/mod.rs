//! The single source of truth for the interface. Lives on the main thread; a sampling thread
//! takes the readings and hands each one over.
//!
//! - `choices`: what the pages let a person choose (chart ranges, the metric apps rank by).
//! - `sampling`: the sampling thread and what it is told to read.
//! - `alerts`: the alert log and its notifications.
//! - `series`: chart points from live readings and saved minutes.
//! - `discharge`: the stretch on battery and each app's share of it.
//! - `traffic`: when per-app traffic is measured, and when it means something.
//!
//! A page's own state that others reach (`apps`, `background`) is defined in its folder.

mod alerts;
mod choices;
mod discharge;
pub mod peek;
mod sampling;
mod series;
mod traffic;

pub use alerts::{InsightEvent, Status};
pub use peek::{Peek, PeekTarget};
pub use choices::{page_symbol, page_title, AppMetric, AppReading, ChartRange};
pub use traffic::AppTraffic;

use crate::fetch::Fetch;
use crate::pages::apps::{AppsModel, Selection};
use crate::settings::Settings;
use choices::shows_app_traffic;
use discharge::DischargeUsage;
use sampling::Shared;
use series::HistoryCache;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use loop_core::appenergy::{AppEnergyStore, WeekEnergy};
use loop_core::apphistory::{self, AppHistoryStore, AppMinute, AppUsage};
use loop_core::discharge::DischargeSession;
use loop_core::history::{HistoryStore, MetricKey, RingBuffer, TimedValue};
use loop_core::insights::{Health, Insight};
use loop_core::link::PageId as Page;
use loop_core::models::{AppGroup, Pid, ProcessSample, Snapshot};
use loop_core::sampler::Sampler;
use loop_core::sleep::{self, PowerEvent};
use loop_core::sys::{self, Date};

/// Whether this is the installed app rather than a build run straight from Cargo. Only the
/// installed app writes the history, saves alerts and posts notifications.
fn bundled() -> bool {
    crate::app::bundle_identifier().is_some()
}

#[expect(clippy::struct_excessive_bools, reason = "independent facts the app tracks, each its own flag")]
pub struct Store {
    pub snapshot: Snapshot,
    pub health: Health,
    pub insights: Vec<Insight>,
    pub events: Vec<InsightEvent>,
    pub has_data: bool,
    /// The drive's last health log, kept across visits to the Disk page.
    drive_health: Option<loop_core::nvme::DriveHealth>,
    /// When per-app traffic is measured, and whether it means anything yet.
    pub app_traffic: AppTraffic,
    pub page: Page,
    /// The Mac's name, memory and macOS version, read when the Overview first draws.
    pub mac_name: Option<Option<String>>,
    pending_page: Option<Page>,
    /// What the Apps page is set to and pointed at.
    pub apps: AppsModel,
    pub ranges: HashMap<Page, ChartRange>,
    pub notifications_denied: bool,
    pub window_visible: bool,
    pub paused: bool,
    /// When this copy of Loop started sampling: where its running totals (bytes read and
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
    /// What the notch should open for next, if it can: set by a new alert or the charger, taken by the notch.
    pub peek: Option<Peek>,
    first_reading: Option<Date>,
    process_trail: RingBuffer<f64>,
    app_trails: HashMap<String, RingBuffer<AppReading>>,
    history_cache: RefCell<HistoryCache>,

    /// Each range's app totals, and the minute they were summed in.
    app_usage: RefCell<HashMap<ChartRange, Fetch<(f64, Arc<Vec<AppUsage>>)>>>,

    pub discharge: Option<DischargeSession>,
    last_on_ac: Option<bool>,
    discharge_log_seen: Option<Date>,
    discharge_usage: RefCell<Fetch<DischargeUsage>>,

    /// The last week of sleeps and wakes, from macOS's power log.
    pub sleep_log: Fetch<Vec<PowerEvent>>,
    /// What opens at login or runs in the background, for the Login Items page.
    pub background: crate::pages::background::BackgroundModel,
    /// Each switch's state and when it was read (`Toggle::state`).
    pub toggles_seen: crate::toggles::Seen,
    /// Whether `stop` has run.
    stopped: bool,
}

impl Store {
    pub fn new(settings: Settings) -> Store {
        // A build run straight from Cargo, with no bundle, reads the history and leaves it be.
        let history = Arc::new(HistoryStore::new(Some(HistoryStore::default_path()), settings.history_days, !bundled()));
        // Written by the same copy of Loop that writes the readings, and no other.
        let app_history = Arc::new(AppHistoryStore::new(
            apphistory::default_directory().as_deref(),
            settings.history_days,
            !bundled() || !history.is_writable(),
        ));
        let app_energy = Arc::new(AppEnergyStore::new(apphistory::default_directory(), !bundled() || !history.is_writable()));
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
            mac_name: None,
            pending_page: None,
            apps: AppsModel::default(),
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
            peek: None,
            first_reading: None,
            process_trail: RingBuffer::new(120),
            app_trails: HashMap::new(),
            history_cache: RefCell::default(),
            app_usage: RefCell::new(HashMap::new()),
            discharge: None,
            last_on_ac: None,
            drive_health: None,
            discharge_log_seen: None,
            discharge_usage: RefCell::new(Fetch::default()),
            sleep_log: Fetch::default(),
            background: crate::pages::background::BackgroundModel::default(),
            toggles_seen: crate::toggles::Seen::default(),
            stopped: false,
        };
        store.load_events();
        store.load_discharge();
        store.update_options();
        sampling::spawn(Sampler::new(), store.shared.clone(), store.history.clone(), store.app_history.clone(), store.app_energy.clone());
        store
    }

    /// Saves what must outlive this run, and stops the sampling thread.
    pub fn stop(&mut self) {
        // Quit stops it from inside the app, and `will_terminate` asks again when it can.
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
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
    pub fn ingest(&mut self, snapshot: Snapshot, values: HashMap<MetricKey, f64>, health: Health, insights: Vec<Insight>, minute_finished: bool) {
        let was_on_battery = self.on_battery();
        self.snapshot = snapshot;
        self.keep_drive_health();
        // Plugged in or unplugged: the pace may follow.
        if self.settings.slow_on_battery && self.on_battery() != was_on_battery {
            self.update_options();
        }
        self.health = health;
        let date = self.snapshot.date;
        for (key, value) in values {
            if let Some(b) = self.live.get_mut(&key) {
                b.push(TimedValue { date, value });
            }
        }
        self.process_trail.push(self.snapshot.processes.processes.len() as f64);
        self.extend_app_trails();
        self.check_charge(date);
        self.check_plug(date);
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
        // Per-app traffic keeps being measured for a little while after its pages are left.
        if shows_app_traffic(old) {
            self.app_traffic.left_page(sys::now());
        }
        if destination == Page::Disk {
            self.keep_drive_health();
        }
        self.update_options();
    }

    /// Remembers the drive's health log when the snapshot has one. On the Disk page a snapshot
    /// without one gets the last (read at once, the first time: a few milliseconds, in process), so
    /// the drive's card is there from the first frame.
    fn keep_drive_health(&mut self) {
        let health = &mut self.snapshot.disk.health;
        if health.is_some() {
            self.drive_health.clone_from(health);
        } else if self.page == Page::Disk {
            if self.drive_health.is_none() {
                self.drive_health = loop_core::nvme::read_health();
            }
            health.clone_from(&self.drive_health);
        }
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
        let page = crate::pages::ALL.iter().find(|p| (p.explains)(id)).map_or(Page::Overview, |p| p.id);
        self.go(page);
    }

    /// False for a page this Mac has nothing to show on.
    pub fn is_available(&self, page: Page) -> bool {
        (crate::pages::page(page).available)(self)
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
        self.apps.selection = Some(selection);
        self.apps.requests.reveal = true;
        self.go(Page::Apps);
    }

    // MARK: Chart ranges

    /// The range a live page's chart is set to: the page's first range until one is chosen.
    pub fn chart_range(&self, page: Page) -> ChartRange {
        let chosen = self.ranges.get(&page).copied().unwrap_or(crate::pages::page(page).first_range);
        // A long range the kept history no longer reaches falls back to the longest it does.
        let ranges = self.page_ranges(page);
        if ranges.contains(&chosen) || chosen.is_live() { chosen } else { ranges.last().copied().unwrap_or(ChartRange::Hour) }
    }

    /// A hardware page's ranges: the live ones it offers, then the long ones the kept history can
    /// fill.
    pub fn page_ranges(&self, page: Page) -> Vec<ChartRange> {
        let live = (crate::pages::page(page).live_ranges)(self);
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
    pub fn app_usage(&self, range: ChartRange) -> Option<Arc<Vec<AppUsage>>> {
        let stamp = (self.snapshot.date / 60.0).floor();
        let mut all = self.app_usage.borrow_mut();
        let fetch = all.entry(range).or_default();
        if fetch.get().is_none_or(|c| c.0 != stamp) && let Some(ticket) = fetch.begin() {
            let store = self.app_history.clone();
            let since = self.snapshot.date - range.seconds();
            crate::app::job_then(move || store.usage(since, f64::INFINITY), move |app, usage| {
                if let Some(f) = app.store.app_usage.get_mut().get_mut(&range) {
                    f.finish(ticket, (stamp, Arc::new(usage)));
                }
            });
        }
        fetch.get().map(|c| Arc::clone(&c.1))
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

}
