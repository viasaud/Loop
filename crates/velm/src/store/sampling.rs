//! The sampling thread, and the instructions the store hands it: what to read and how often.
//!
//! The thread is in one `SamplerMode` at a time. `Sampling` takes a reading every `interval`
//! seconds; `Paused` waits until told otherwise; `Stopping` returns at its next look, and nothing
//! moves it out of that. A change of pace or mode bumps `generation` and wakes the thread, so it
//! works out its deadline again from now rather than from the last reading.

use super::choices::shows_app_traffic;
use super::Store;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use velm_core::appenergy::AppEnergyStore;
use velm_core::apphistory::AppHistoryStore;
use velm_core::history::HistoryStore;
use velm_core::insights::{InsightEngine, InsightThresholds};
use velm_core::ioreport::ChipPart;
use velm_core::link::PageId as Page;
use velm_core::sampler::{Sampler, SamplerOptions};
use velm_core::sensors::SensorScope;
use velm_core::sys;

/// What the sampling thread should collect on its next pass, and how often.
pub struct SamplerConfig {
    pub options: SamplerOptions,
    pub thresholds: InsightThresholds,
    pub interval: f64,
    pub mode: SamplerMode,
    /// Bumped when the pace or the mode changes, so a waiting thread works out its deadline again.
    pub generation: u64,
}

/// Whether the sampling thread takes readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerMode {
    Sampling,
    Paused,
    /// Velm is quitting: the thread returns at its next look.
    Stopping,
}

/// The instructions, shared between the store and the thread.
pub struct Shared {
    pub config: Mutex<SamplerConfig>,
    pub wake: Condvar,
}

impl Shared {
    pub(super) fn new(thresholds: InsightThresholds, interval: f64) -> Shared {
        Shared {
            config: Mutex::new(SamplerConfig {
                options: SamplerOptions::default(),
                thresholds,
                interval,
                mode: SamplerMode::Sampling,
                generation: 0,
            }),
            wake: Condvar::new(),
        }
    }

    /// Waits for the next reading to be due, then hands back what to read. None once told to stop.
    ///
    /// The first reading follows the priming one closely: rates need a gap between two readings,
    /// and 0.4 s (plus the priming reading's own tenth of a second) is enough for them while the
    /// window waits on nothing.
    fn next_turn(&self, first: bool) -> Option<(SamplerOptions, InsightThresholds)> {
        let mut cfg = self.config.lock().unwrap();
        let started = cfg.generation;
        let mut deadline = Instant::now() + Duration::from_secs_f64(if first { 0.4 } else { cfg.interval });
        loop {
            let now = Instant::now();
            let wait = match cfg.mode {
                SamplerMode::Stopping => return None,
                SamplerMode::Paused => Duration::from_secs(3600),
                SamplerMode::Sampling => {
                    if now >= deadline {
                        return Some((cfg.options.clone(), cfg.thresholds.clone()));
                    }
                    // A new pace takes effect from now, not from the last reading.
                    if cfg.generation != started {
                        deadline = deadline.min(now + Duration::from_secs_f64(cfg.interval));
                    }
                    deadline.saturating_duration_since(now)
                }
            };
            cfg = self.wake.wait_timeout(cfg, wait).unwrap().0;
        }
    }
}

/// Takes readings until told to stop, saving each to the history and handing it to the store.
pub(super) fn spawn(mut sampler: Sampler, shared: Arc<Shared>, history: Arc<HistoryStore>, app_history: Arc<AppHistoryStore>, app_energy: Arc<AppEnergyStore>) {
    sys::spawn("velm.sampler", move || {
        let mut engine = InsightEngine::new();
        // Prime the delta-based readings so the first visible sample already has rates.
        let options = shared.config.lock().unwrap().options.clone();
        sampler.sample(&options);
        crate::perf::mark("sampler primed");
        let mut first = true;
        while let Some((options, thresholds)) = shared.next_turn(first) {
            first = false;
            let snapshot = sampler.sample(&options);
            engine.thresholds = thresholds;
            let (health, insights) = engine.evaluate(&snapshot);
            let finished = history.add(snapshot.date, &snapshot.metric_values());
            app_history.add(snapshot.date, &snapshot.processes.apps);
            // A snapshot carried between readings has its reading's time, so it is added once.
            app_energy.add(snapshot.processes.read_at, snapshot.processes.interval, &snapshot.processes.apps);
            crate::app::post_send(move |app| app.ingest(snapshot, health, insights, finished.is_some()));
        }
    });
}

impl Store {
    /// Seconds between readings.
    fn interval(&self) -> f64 {
        let base = self.settings.update_interval.max(1.0);
        // The menu bar item is always on show, so its readings keep the chosen pace. With no
        // readings in the menu bar and nothing open, history and alerts need far less.
        let base = if self.settings.slow_on_battery && self.on_battery() { base.max(crate::settings::BATTERY_INTERVAL) } else { base };
        if self.window_visible || !self.settings.menu_bar_readings.is_empty() { base } else { base.max(5.0) }
    }

    /// What to read, for what is on show.
    fn sampler_options(&self) -> SamplerOptions {
        use crate::settings::MenuBarReading;
        let visible = self.window_visible;
        let on_page = |p: Page| visible && self.page == p;
        let sensors_open = on_page(Page::Sensors);
        SamplerOptions {
            developer: on_page(Page::Developer) || on_page(Page::Apps),
            per_app_network: visible && self.app_traffic.wanted(shows_app_traffic(self.page), sys::now()),
            // With only the menu bar item on show, the list of every process is read less often.
            process_interval: if visible { 0.0 } else { 5.0 },
            restricted_interval: if visible { 3.5 } else { 10.0 },
            // Each temperature is a round trip to a sensor, dozens of them a reading, and
            // temperatures move slowly: only their own page reads them at the full pace.
            sensor_interval: if sensors_open {
                1.5
            } else if self.settings.menu_bar_readings.contains(&MenuBarReading::Temperature) {
                3.0
            } else if visible {
                5.0
            } else {
                // Nothing on show reads them: only the minute's history and the heat alert do.
                30.0
            },
            // The SMC's own temperatures cost a fifth of a millisecond each; their page gets
            // them every few seconds, everything else twice a minute.
            smc_interval: if sensors_open { 3.0 } else { 30.0 },
            chip: if on_page(Page::Cpu) {
                Some(ChipPart::Cpu)
            } else if on_page(Page::Gpu) {
                Some(ChipPart::Gpu)
            } else {
                None
            },
            // The Battery page lists the USB-C ports, which only a full reading takes.
            sensors: if sensors_open || on_page(Page::Battery) { SensorScope::All } else { SensorScope::Chip },
            // The sidebar shows free space whenever the window is open; with it closed only
            // the low-disk alert reads it, and what can be purged is asked every five minutes.
            purgeable_interval: if visible { 20.0 } else { 300.0 },
            // The SSD's temperature and lifetime counts, for its page and the sensors', which show its temperature.
            drive_health: (on_page(Page::Disk) || sensors_open).then_some(30.0),
            memory_detail: on_page(Page::Memory),
            // The pack's own temperature is in the detail; the sensors page shows it.
            battery_detail: on_page(Page::Battery) || sensors_open,
            network_detail: on_page(Page::Network),
        }
    }

    /// Hands the sampling thread its current instructions.
    pub fn update_options(&mut self) {
        let options = self.sampler_options();
        let interval = self.interval();
        let mode = if self.paused { SamplerMode::Paused } else { SamplerMode::Sampling };
        let mut cfg = self.shared.config.lock().unwrap();
        let pace_changed = cfg.interval != interval || cfg.mode != mode;
        cfg.options = options;
        cfg.thresholds = self.settings.thresholds();
        cfg.interval = interval;
        // Nothing restarts a thread that has been told to stop.
        if cfg.mode != SamplerMode::Stopping {
            cfg.mode = mode;
        }
        if pace_changed {
            cfg.generation += 1;
            drop(cfg);
            self.shared.wake.notify_all();
        }
    }

    /// Tells the sampling thread to return at its next look.
    pub(super) fn stop_sampler(&self) {
        self.shared.config.lock().unwrap().mode = SamplerMode::Stopping;
        self.shared.wake.notify_all();
    }

    /// Whether per-app traffic was asked for in the instructions last handed over.
    pub(super) fn per_app_network_on(&self) -> bool {
        self.shared.config.lock().unwrap().options.per_app_network
    }
}
