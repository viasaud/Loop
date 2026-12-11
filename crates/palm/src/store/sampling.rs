//! The sampling thread, and the instructions the store hands it: what to read and how often.
//!
//! The thread is in one `SamplerMode` at a time. `Sampling` takes a reading every `interval`
//! seconds; `Paused` waits until told otherwise; `Stopping` returns at its next look, and nothing
//! moves it out of that. A change of pace or mode bumps `generation` and wakes the thread, so it
//! works out its deadline again from now rather than from the last reading.

use super::choices::shows_app_traffic;
use super::Store;
use crate::pages::page::Read;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use palm_core::appenergy::AppEnergyStore;
use palm_core::apphistory::AppHistoryStore;
use palm_core::history::HistoryStore;
use palm_core::insights::{InsightEngine, InsightThresholds};
use palm_core::sampler::{Sampler, SamplerOptions};
use palm_core::sensors::SensorScope;
use palm_core::sys;

/// What the sampling thread should collect on its next pass, and how often.
pub struct SamplerConfig {
    pub options: SamplerOptions,
    pub thresholds: InsightThresholds,
    pub interval: f64,
    pub mode: SamplerMode,
    /// Bumped when the pace or the mode changes, so a waiting thread works out its deadline again.
    pub generation: u64,
    /// A reading is wanted now, with the battery read afresh.
    pub now: bool,
}

/// Whether the sampling thread takes readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerMode {
    Sampling,
    Paused,
    /// Palm is quitting: the thread returns at its next look.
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
                now: false,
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
        let mut cfg = crate::sys::locked(&self.config);
        let started = cfg.generation;
        let mut deadline = Instant::now() + Duration::from_secs_f64(if first { 0.4 } else { cfg.interval });
        loop {
            let now = Instant::now();
            let wait = match cfg.mode {
                SamplerMode::Stopping => return None,
                SamplerMode::Paused => Duration::from_secs(3600),
                SamplerMode::Sampling => {
                    if now >= deadline || cfg.now {
                        let options = SamplerOptions { fresh_battery: std::mem::take(&mut cfg.now), ..cfg.options.clone() };
                        return Some((options, cfg.thresholds.clone()));
                    }
                    // A new pace takes effect from now, not from the last reading.
                    if cfg.generation != started {
                        deadline = deadline.min(now + Duration::from_secs_f64(cfg.interval));
                    }
                    deadline.saturating_duration_since(now)
                }
            };
            cfg = self.wake.wait_timeout(cfg, wait).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }
}

/// Takes readings until told to stop, saving each to the history and handing it to the store.
pub(super) fn spawn(mut sampler: Sampler, shared: Arc<Shared>, history: Arc<HistoryStore>, app_history: Arc<AppHistoryStore>, app_energy: Arc<AppEnergyStore>) {
    sys::spawn("palm.sampler", move || {
        let mut engine = InsightEngine::new();
        // Prime the delta-based readings so the first visible sample already has rates.
        let options = crate::sys::locked(&shared.config).options.clone();
        sampler.sample(&options);
        crate::perf::mark("sampler primed");
        let mut first = true;
        while let Some((options, thresholds)) = shared.next_turn(first) {
            first = false;
            let snapshot = sampler.sample(&options);
            engine.thresholds = thresholds;
            let (health, insights) = engine.evaluate(&snapshot);
            let values = snapshot.metric_values();
            let finished = history.add(snapshot.date, &values);
            app_history.add(snapshot.date, &snapshot.processes.apps);
            // A snapshot carried between readings has its reading's time, so it is added once.
            app_energy.add(snapshot.processes.read_at, snapshot.processes.interval, &snapshot.processes.apps);
            crate::app::post_send(move |app| app.ingest(snapshot, values, health, insights, finished.is_some()));
        }
    });
}

impl Store {
    /// Seconds between readings.
    fn interval(&self) -> f64 {
        let base = self.settings.update_interval.max(1.0);
        // With the window shut, the menu bar item's gauges need no more than a reading every
        // three seconds; with no readings in it either, history and alerts need far less.
        let base = if self.settings.slow_on_battery && self.on_battery() { base.max(crate::settings::BATTERY_INTERVAL) } else { base };
        if self.window_visible {
            base
        } else if self.settings.menu_bar_readings.is_empty() {
            base.max(5.0)
        } else {
            base.max(3.0)
        }
    }

    /// What to read, for what is on show.
    fn sampler_options(&self) -> SamplerOptions {
        use crate::settings::MenuBarReading;
        let visible = self.window_visible;
        // What the page on show reads beyond what every page gets; nothing with the window shut.
        let reads = if visible { crate::pages::page(self.page).reads } else { &[] };
        let has = |r| reads.contains(&r);
        SamplerOptions {
            developer: has(Read::Developer),
            per_app_network: visible && self.app_traffic.wanted(shows_app_traffic(self.page), sys::now()),
            // With only the menu bar item on show, the list of every process is read every 15 seconds.
            process_interval: if visible { 0.0 } else { 15.0 },
            restricted_interval: if visible { 3.5 } else { 10.0 },
            // Each temperature is a round trip to a sensor, dozens of them a reading, and
            // temperatures move slowly: only their own page reads them at the full pace.
            sensor_interval: if has(Read::Temperatures) {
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
            smc_interval: if has(Read::Temperatures) { 3.0 } else { 30.0 },
            chip: reads.iter().find_map(|r| if let Read::Chip(c) = r { Some(*c) } else { None }),
            sensors: if has(Read::AllSensors) { SensorScope::All } else { SensorScope::Chip },
            // The sidebar shows free space whenever the window is open; with it closed only
            // the low-disk alert reads it, and what can be purged is asked every five minutes.
            purgeable_interval: if visible { 20.0 } else { 300.0 },
            drive_health: has(Read::DriveHealth).then_some(30.0),
            memory_detail: has(Read::MemoryDetail),
            battery_detail: has(Read::BatteryDetail),
            fresh_battery: false,
            network_detail: has(Read::NetworkDetail),
        }
    }

    /// Hands the sampling thread its current instructions.
    pub fn update_options(&self) {
        let options = self.sampler_options();
        let interval = self.interval();
        let mode = if self.paused { SamplerMode::Paused } else { SamplerMode::Sampling };
        let mut cfg = crate::sys::locked(&self.shared.config);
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

    /// Asks for a reading now, the battery read afresh, for when the power source changed. The
    /// pace after it is the same.
    pub fn sample_now(&self) {
        crate::sys::locked(&self.shared.config).now = true;
        self.shared.wake.notify_all();
    }

    /// Tells the sampling thread to return at its next look.
    pub(super) fn stop_sampler(&self) {
        crate::sys::locked(&self.shared.config).mode = SamplerMode::Stopping;
        self.shared.wake.notify_all();
    }

    /// Whether per-app traffic was asked for in the instructions last handed over.
    pub(super) fn per_app_network_on(&self) -> bool {
        crate::sys::locked(&self.shared.config).options.per_app_network
    }
}
