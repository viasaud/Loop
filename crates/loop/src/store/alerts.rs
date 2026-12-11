//! The alert log and the notifications it sends.
//!
//! Each alert at warning or above becomes one `InsightEvent`, whose `Status` moves from `Open`
//! to `Cleared` when the alert stops being true, or to `Quit` when Loop stops watching while it
//! still is. A `Quit` entry is opened again if the same alert is true just after the next launch
//! (`carried_over`), so a relaunch neither splits an entry in two nor notifies twice.
//!
//! The log is saved as `alerts.json`, in the format the Swift version of Loop wrote.

use super::{bundled, Store};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use loop_core::history::HistoryStore;
use loop_core::insights::{Insight, Severity};
use loop_core::sys::{self, Date};

/// How long an alert that cleared stays quiet if it comes straight back, and how soon after the
/// last quit one still going on is taken up again rather than logged anew.
const QUIET: f64 = 1800.0;

/// Where a logged alert stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// Still going on.
    Open,
    /// Cleared at this moment.
    Cleared(Date),
    /// Still going on when Loop quit (or crashed) at this moment: it didn't clear, Loop stopped
    /// watching. Taken up again if it is still true just after the next launch.
    Quit(Date),
}

/// One alert in the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedEvent", into = "SavedEvent")]
pub struct InsightEvent {
    pub id: String,
    pub date: Date,
    pub insight: Insight,
    pub status: Status,
}

impl InsightEvent {
    pub fn is_open(&self) -> bool {
        self.status == Status::Open
    }
    /// When it stopped being watched: cleared, or Loop quit.
    pub fn ended(&self) -> Option<Date> {
        match self.status {
            Status::Open => None,
            Status::Cleared(at) | Status::Quit(at) => Some(at),
        }
    }
    /// When Loop quit while it was going on.
    fn quit_at(&self) -> Option<Date> {
        if let Status::Quit(at) = self.status { Some(at) } else { None }
    }
}

/// An alert as `alerts.json` keeps it, the way the Swift version of Loop wrote it.
#[derive(Clone, Serialize, Deserialize)]
struct SavedEvent {
    id: String,
    #[serde(with = "loop_core::time::swift_date")]
    date: Date,
    insight: Insight,
    #[serde(default, with = "loop_core::time::swift_date::option", skip_serializing_if = "Option::is_none")]
    resolved: Option<Date>,
    #[serde(rename = "endedByQuit", default, skip_serializing_if = "Option::is_none")]
    ended_by_quit: Option<bool>,
}

impl From<SavedEvent> for InsightEvent {
    fn from(e: SavedEvent) -> InsightEvent {
        let status = match (e.resolved, e.ended_by_quit) {
            (None, _) => Status::Open,
            (Some(at), Some(true)) => Status::Quit(at),
            (Some(at), _) => Status::Cleared(at),
        };
        InsightEvent { id: e.id, date: e.date, insight: e.insight, status }
    }
}

impl From<InsightEvent> for SavedEvent {
    fn from(e: InsightEvent) -> SavedEvent {
        let (resolved, ended_by_quit) = match e.status {
            Status::Open => (None, None),
            Status::Cleared(at) => (Some(at), None),
            Status::Quit(at) => (Some(at), Some(true)),
        };
        SavedEvent { id: e.id, date: e.date, insight: e.insight, resolved, ended_by_quit }
    }
}

impl Store {
    /// Logs alerts that started, updates ones that got worse, and closes ones that cleared.
    pub(super) fn track(&mut self, all: &[Insight], date: Date) {
        // The log is for things that needed attention. A standing note is said on its own page.
        let current: Vec<&Insight> = all.iter().filter(|i| i.severity >= Severity::Warning).collect();
        let previous: HashSet<String> =
            self.insights.iter().filter(|i| i.severity >= Severity::Warning).map(|i| i.id.clone()).collect();
        for insight in current.iter().copied().filter(|i| !previous.contains(&i.id)) {
            if !self.resume(insight, date) {
                self.events.insert(0, InsightEvent { id: sys::new_uuid(), date, insight: insight.clone(), status: Status::Open });
                self.events_dirty = true;
                self.notify(insight, date);
            }
        }
        let by_id: HashMap<&str, &Insight> = current.iter().map(|i| (i.id.as_str(), *i)).collect();
        let mut withdraw = Vec::new();
        let mut renotify = Vec::new();
        for e in self.events.iter_mut().filter(|e| e.is_open()) {
            let Some(latest) = by_id.get(e.insight.id.as_str()) else {
                e.status = Status::Cleared(date);
                self.events_dirty = true;
                // The quiet time runs from when it cleared, so one that flickers isn't announced again.
                if let Some(at) = self.notified.get_mut(&e.insight.id) {
                    *at = date;
                }
                withdraw.push(e.insight.id.clone());
                continue;
            };
            // Getting worse is news in its own right.
            if latest.severity <= e.insight.severity {
                continue;
            }
            if latest.severity >= Severity::Serious {
                renotify.push((*latest).clone());
            }
            e.insight = (*latest).clone();
            self.events_dirty = true;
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
        // One still open keeps its entry, so its quiet time can run from when it clears.
        let (carried, events) = (&self.carried_over, &self.events);
        self.notified.retain(|k, v| date - *v < QUIET || carried.contains(k) || events.iter().any(|e| e.is_open() && e.insight.id == *k));
        match self.first_reading {
            Some(first) => {
                if date - first > 150.0 {
                    self.carried_over.clear();
                }
            }
            None => self.first_reading = Some(date),
        }
    }

    /// Takes up the entry of an alert still true from before the relaunch, rather than logging
    /// it anew: nobody is notified a second time. False when there is no such entry.
    fn resume(&mut self, insight: &Insight, date: Date) -> bool {
        if !self.carried_over.contains(&insight.id) {
            return false;
        }
        let Some(e) = self.events.iter_mut().find(|e| e.insight.id == insight.id && e.quit_at().is_some()) else { return false };
        if !e.quit_at().is_some_and(|quit| date - quit < QUIET) {
            return false;
        }
        e.status = Status::Open;
        e.insight = insight.clone();
        self.events_dirty = true;
        self.carried_over.remove(&insight.id);
        true
    }

    /// The charge alert: one notification when the battery, charging on power, reaches the
    /// chosen percent. It is armed again only once the charge has been below that.
    pub(super) fn check_charge(&mut self, date: Date) {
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
        if self.settings.notifications && !self.settings.is_muted(crate::settings::AlertKind::Battery) && bundled() {
            crate::notify::post(&Insight {
                id: "battery.charged".into(),
                severity: Severity::Info,
                title: format!("Battery charged to {limit}%"),
                detail: "Unplug now to keep the battery from charging any higher.".into(),
                symbol: "battery.100percent".into(),
                since: date,
                app_id: None,
                grew: None,
            });
        }
    }

    /// One announcement per alert: a peek of the notch, and a notification when those are on. An
    /// alert that clears and comes straight back stays quiet for half an hour.
    fn notify(&mut self, insight: &Insight, date: Date) {
        let muted = crate::settings::alert_kind(&insight.id).is_some_and(|k| self.settings.is_muted(k));
        if muted || insight.severity < Severity::Warning || self.notified.contains_key(&insight.id) {
            return;
        }
        self.notified.insert(insight.id.clone(), date);
        if self.settings.notch_peek {
            self.peek = Some(self.peek_for(insight, date));
        }
        if !self.settings.notifications || !bundled() {
            return;
        }
        let saved: BTreeMap<String, f64> = self.notified.iter().map(|(k, v)| (k.clone(), *v)).collect();
        if let Ok(json) = serde_json::to_vec(&saved) {
            crate::settings::set_data("notifiedAlertsJSON", Some(&json));
        }
        crate::notify::post(insight);
    }

    /// Marks every alert still going on as ended by this quit, and saves the log.
    pub(super) fn end_events_at_quit(&mut self, now: Date) {
        for e in self.events.iter_mut().filter(|e| e.is_open()) {
            e.status = Status::Quit(now);
        }
        self.save_events();
    }

    fn events_path() -> Option<PathBuf> {
        if !bundled() {
            return None;
        }
        HistoryStore::default_path().parent().map(|d| d.join("alerts.json"))
    }

    pub(super) fn load_events(&mut self) {
        if let Some(saved) = crate::settings::get_data("notifiedAlertsJSON")
            && let Ok(map) = serde_json::from_slice::<BTreeMap<String, f64>>(&saved)
        {
            let now = sys::now();
            self.notified = map.into_iter().filter(|(_, v)| now - v < 86400.0).collect();
        }
        let Some(path) = Self::events_path() else { return };
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => return Self::set_aside(&path),
        };
        let Ok(mut loaded) = serde_json::from_slice::<Vec<InsightEvent>>(&data) else { return Self::set_aside(&path) };
        let cutoff = sys::now() - self.settings.history_seconds();
        loaded.retain(|e| e.date >= cutoff && e.insight.severity >= Severity::Warning);
        // An entry left open by a crash ended, as far as anyone can know, when the log was last written.
        let written = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(sys::now(), |d| d.as_secs_f64());
        for e in loaded.iter_mut().filter(|e| e.is_open()) {
            e.status = Status::Quit(e.date.max(written));
        }
        // Only what was going on at the last quit, and only if that was minutes ago.
        let last_quit = loaded.iter().filter_map(InsightEvent::quit_at).reduce(f64::max);
        if let Some(lq) = last_quit && sys::now() - lq < 600.0 {
            for e in loaded.iter().filter(|e| e.quit_at() == Some(lq)) {
                self.carried_over.insert(e.insight.id.clone());
            }
        }
        self.events = loaded;
    }

    /// Moves a log that can't be read out of the way, so the next save does not overwrite it.
    fn set_aside(path: &std::path::Path) {
        std::fs::rename(path, path.with_extension("json.corrupt")).ok();
    }

    pub(super) fn save_events(&mut self) {
        self.events_dirty = false;
        let Some(path) = Self::events_path() else { return };
        if let Ok(data) = serde_json::to_vec(&self.events) {
            sys::write_atomic(&path, &data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(resolved: Option<Date>, ended_by_quit: Option<bool>) -> SavedEvent {
        let insight = Insight {
            id: "thermal".into(),
            severity: Severity::Warning,
            title: "Hot".into(),
            detail: String::new(),
            symbol: "thermometer.high".into(),
            since: 800_000_000.0,
            app_id: None,
            grew: None,
        };
        SavedEvent { id: "A1".into(), date: 800_000_000.0, insight, resolved, ended_by_quit }
    }

    #[test]
    fn the_alert_log_reads_and_writes_as_before() {
        for (old, status) in [
            (saved(None, None), Status::Open),
            (saved(Some(800_000_060.0), None), Status::Cleared(800_000_060.0)),
            (saved(Some(800_000_090.0), Some(true)), Status::Quit(800_000_090.0)),
        ] {
            let json = serde_json::to_string(&old).unwrap();
            let event: InsightEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(event.status, status);
            assert_eq!(serde_json::to_string(&event).unwrap(), json, "written back byte for byte");
        }
        // Open with a stray quit mark (never written, but readable) is open.
        let odd: InsightEvent = serde_json::from_str(&serde_json::to_string(&saved(None, Some(true))).unwrap()).unwrap();
        assert!(odd.is_open());
    }
}
