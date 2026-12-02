//! The stretch on battery since the Mac was last unplugged, and what each app drew over it.
//! The stretch's own stages are `velm_core::discharge`'s; this keeps it, saves it, and sums the
//! apps' share off the main thread.

use super::Store;
use velm_core::apphistory::AppUsage;
use velm_core::discharge::{self, DischargeSession, Origin};
use velm_core::history::MetricKey;
use velm_core::models::Snapshot;
use velm_core::sleep;
use velm_core::sys::Date;

const SAVED_KEY: &str = "dischargeSession";

/// Each app's share of a stretch on battery, as last summed: for which stretch (`start`), up to
/// when (`end`), in which minute, and weighed by which read of the power log.
#[derive(Clone)]
pub(super) struct DischargeUsage {
    start: Date,
    end: Date,
    minute: f64,
    log: f64,
    usage: Vec<AppUsage>,
    /// The first minute of the app history.
    since: Option<Date>,
}

impl Store {
    pub(super) fn load_discharge(&mut self) {
        if let Some(data) = crate::settings::get_data(SAVED_KEY) {
            self.discharge = serde_json::from_slice(&data).ok();
        }
    }

    pub(super) fn save_discharge(&self) {
        let data = self.discharge.as_ref().and_then(|d| serde_json::to_vec(d).ok());
        crate::settings::set_data(SAVED_KEY, data.as_deref());
    }

    pub(super) fn track_discharge(&mut self, snapshot: &Snapshot, minute_finished: bool) {
        let battery = &snapshot.battery;
        let before = self.discharge.clone();
        let log_read = self.sleep_log.read_at();
        // The power log and the saved minutes are looked through again only when either has
        // something new, or on the first reading.
        let fresh = self.last_on_ac.is_none() || minute_finished || log_read != self.discharge_log_seen;
        self.discharge_log_seen = log_read;
        let records = self.minute_records();
        let after = discharge::update(
            before.clone(),
            battery,
            snapshot.date,
            self.last_on_ac == Some(true),
            if fresh { self.sleep_events() } else { &[] },
            if fresh { log_read } else { None },
            if fresh { Some(&records) } else { None },
        );
        if battery.present {
            self.last_on_ac = Some(battery.on_ac);
        }
        if after == before {
            return;
        }
        self.discharge.clone_from(&after);
        let key = |d: &DischargeSession| (d.start, d.stage, d.origin);
        let changed = after.as_ref().map(key) != before.as_ref().map(key);
        if changed || minute_finished {
            self.save_discharge();
        }
        if let Some(a) = &after && !a.ended() && (a.unchecked().is_some() || (a.origin == Origin::Launch && log_read.is_none())) {
            self.refresh_sleep_log(false);
        }
    }

    /// Each app's totals over a stretch on battery, and the first minute of the app history.
    /// None until summed the first time; after that, the last sum while a fresher one is found.
    pub fn discharge_usage(&self, session: &DischargeSession) -> Option<(Vec<AppUsage>, Option<Date>)> {
        let stamp = (self.snapshot.date / 60.0).floor();
        let end = session.last_seen;
        // Summed again when the power log has been read since: its sleeps weigh each minute.
        let log = self.sleep_log.read_at().unwrap_or(0.0);
        let cached = self.discharge_usage_cache.borrow().clone().filter(|c| c.start == session.start && c.log == log);
        // A finished stretch is summed once; one going on, once a minute.
        let fresh = cached.as_ref().is_some_and(|c| if session.ended() { c.end == end } else { c.minute == stamp });
        if !fresh && !self.discharge_usage_pending.get() {
            self.discharge_usage_pending.set(true);
            let store = self.app_history.clone();
            let start = session.start;
            let asleep = sleep::asleep_intervals(self.sleep_events());
            let records = self.minute_records();
            let work = move || {
                // Every measured app's watts in a minute, from the saved minutes.
                let all_apps = |minute: f64| {
                    let i = records.partition_point(|r| r.timestamp < minute);
                    records.get(i).filter(|r| r.timestamp == minute).map_or(f64::NAN, |r| r.value(MetricKey::AppsPower))
                };
                (store.usage_awake(start - 30.0, end, &asleep, &all_apps), store.first_minute())
            };
            crate::app::job_then(work, move |app, (usage, since)| {
                app.store.discharge_usage_pending.set(false);
                *app.store.discharge_usage_cache.borrow_mut() = Some(DischargeUsage { start, end, minute: stamp, log, usage, since });
            });
        }
        cached.map(|c| (c.usage, c.since))
    }
}
