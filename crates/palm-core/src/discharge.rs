//! One stretch on battery, and where its charge went.

use crate::apphistory::AppUsage;
use crate::history::{MetricKey, MinuteRecord};
use crate::models::BatterySnapshot;
use crate::sleep::{PowerEvent, SleepSummary};
use crate::sys::Date;
use serde::{Deserialize, Serialize};

/// How the start is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Palm saw the adapter go.
    Seen,
    /// Worked out afterwards, from macOS's power log (which notes the power source at each sleep
    /// and wake) and Palm's saved minutes (a charge that went up, or held for an hour while
    /// awake, was on power). Close, but a little later than the real moment.
    Estimated,
    /// Palm opened on battery and had nothing earlier to go on.
    Launch,
}

/// A stretch of time, stored the way Foundation's `DateInterval` encodes itself.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    #[serde(with = "crate::time::swift_date")]
    pub start: Date,
    pub duration: f64,
}

impl Interval {
    pub fn new(start: Date, end: Date) -> Interval {
        Interval { start, duration: (end - start).max(0.0) }
    }
    pub fn end(&self) -> Date {
        self.start + self.duration
    }
}

/// Where a stretch on battery stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// Still on battery. `unchecked` is a gap in the readings (Palm closed, or the Mac asleep)
    /// that the power log hasn't yet been read past: the Mac may have been plugged in and
    /// unplugged again during it.
    OnBattery { unchecked: Option<Interval> },
    /// Plugged in again: it ended at its last reading on battery.
    Ended,
}

/// One stretch on battery: from unplugging to plugging in again, or to now.
///
/// Palm notes the moment it sees the power adapter go, and keeps the stretch on disk so it
/// survives a relaunch. When Palm wasn't running at the time, the power log stands in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedSession", into = "SavedSession")]
pub struct DischargeSession {
    pub start: Date,
    pub start_percent: i64,
    pub origin: Origin,
    /// The last reading on battery, and its charge. While the stretch goes on this is the latest
    /// reading; once it has ended, the end.
    pub last_seen: Date,
    pub last_percent: i64,
    pub stage: Stage,
}

/// A stretch as it is saved, the way the Swift version of Palm wrote it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedSession {
    #[serde(with = "crate::time::swift_date")]
    start: Date,
    start_percent: i64,
    origin: Origin,
    #[serde(with = "crate::time::swift_date")]
    last_seen: Date,
    last_percent: i64,
    ended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unchecked: Option<Interval>,
}

impl From<SavedSession> for DischargeSession {
    fn from(s: SavedSession) -> DischargeSession {
        // An ended stretch has nothing left to check.
        let stage = if s.ended { Stage::Ended } else { Stage::OnBattery { unchecked: s.unchecked } };
        DischargeSession { start: s.start, start_percent: s.start_percent, origin: s.origin, last_seen: s.last_seen, last_percent: s.last_percent, stage }
    }
}

impl From<DischargeSession> for SavedSession {
    fn from(s: DischargeSession) -> SavedSession {
        let (ended, unchecked) = match s.stage {
            Stage::OnBattery { unchecked } => (false, unchecked),
            Stage::Ended => (true, None),
        };
        SavedSession { start: s.start, start_percent: s.start_percent, origin: s.origin, last_seen: s.last_seen, last_percent: s.last_percent, ended, unchecked }
    }
}

impl DischargeSession {
    pub fn new(start: Date, start_percent: i64, origin: Origin) -> DischargeSession {
        DischargeSession {
            start,
            start_percent,
            origin,
            last_seen: start,
            last_percent: start_percent,
            stage: Stage::OnBattery { unchecked: None },
        }
    }
    /// True once the Mac has been plugged in again.
    pub fn ended(&self) -> bool {
        self.stage == Stage::Ended
    }
    /// The gap still to be checked against the power log, while on battery.
    pub fn unchecked(&self) -> Option<Interval> {
        match self.stage {
            Stage::OnBattery { unchecked } => unchecked,
            Stage::Ended => None,
        }
    }
    pub fn duration(&self) -> f64 {
        (self.last_seen - self.start).max(0.0)
    }
    /// Percentage points used.
    pub fn used(&self) -> i64 {
        (self.start_percent - self.last_percent).max(0)
    }
}

/// What the history says about the stretch on battery.
/// - `events`: sleeps and wakes from the power log; `log_read`: when it was read, None before.
/// - `records`: the saved minutes, when there is a new one to look at.
#[derive(Clone, Copy, Default)]
pub struct Evidence<'a> {
    pub events: &'a [PowerEvent],
    pub log_read: Option<Date>,
    pub records: Option<&'a [MinuteRecord]>,
}

/// The stretch on battery after this reading.
///
/// - `saved`: the stretch as it stood after the last reading, or as it was saved.
/// - `saw_adapter`: true when the reading before this one, in this run of Palm, was on power, so
///   an unplugging now was seen as it happened.
/// - `evidence`: what the power log and the saved minutes say, when there is something new.
///
/// Returns the stretch going on, the last one once plugged in, or None without a battery.
pub fn update(saved: Option<DischargeSession>, battery: &BatterySnapshot, now: Date, saw_adapter: bool, evidence: Evidence) -> Option<DischargeSession> {
    let Evidence { events, log_read, records } = evidence;
    let events = if log_read.is_none() { None } else { Some(events) };
    if !battery.present {
        return None;
    }
    if battery.on_ac {
        // The stretch ended at the last reading on battery. One left open by a quit ends at the
        // last reading Palm took, which is as far as its figures reach anyway.
        let mut s = saved?;
        s.stage = Stage::Ended;
        return Some(s);
    }
    if !saw_adapter && let Some(mut s) = saved && !s.ended() && still_going(&s, battery, events) {
        // A start that was a guess is worked out again as the log and the minutes say
        // more: one counted from Palm's opening may reach further back, an estimate may move.
        if s.origin != Origin::Seen && (events.is_some() || records.is_some())
            && let Some(found) = estimate(events, records, battery.percent, now) {
                let moved = if s.origin == Origin::Estimated { found.start != s.start } else { found.start < s.start };
                if moved {
                    s.start = found.start;
                    s.start_percent = found.start_percent;
                    s.origin = Origin::Estimated;
                }
            }
        let mut unchecked = s.unchecked();
        if unchecked.is_none() && now - s.last_seen > 120.0 {
            unchecked = Some(Interval::new(s.last_seen, now));
        }
        // Checked against a log read since the gap: nothing more to wait for.
        if let (Some(gap), Some(read)) = (unchecked, log_read)
            && read >= gap.end() {
                unchecked = None;
            }
        s.stage = Stage::OnBattery { unchecked };
        s.last_seen = now;
        s.last_percent = battery.percent;
        return Some(s);
    }
    if saw_adapter {
        return Some(DischargeSession::new(now, battery.percent, Origin::Seen));
    }
    if let Some(mut found) = estimate(events, records, battery.percent, now) {
        found.last_seen = now;
        found.last_percent = battery.percent;
        return Some(found);
    }
    Some(DischargeSession::new(now, battery.percent, Origin::Launch))
}

/// False when the Mac was plugged in since the stretch was last seen: the charge has gone up,
/// or the power log has a sleep or wake on power since.
pub(crate) fn still_going(s: &DischargeSession, battery: &BatterySnapshot, events: Option<&[PowerEvent]>) -> bool {
    // A point either way is the gauge settling, not a charge.
    if battery.percent > s.last_percent + 1 {
        return false;
    }
    let Some(events) = events else { return true };
    let since = s.unchecked().map_or(s.last_seen, |u| u.start);
    !events.iter().any(|e| e.on_battery == Some(false) && e.date > since)
}

/// When the stretch began, from whatever the power log and the saved minutes say: the later of
/// the two, since each only misses times on power, never invents them. None when neither knows.
pub fn estimate(events: Option<&[PowerEvent]>, records: Option<&[MinuteRecord]>, percent: i64, now: Date) -> Option<DischargeSession> {
    let latest = [from_log(events, percent, now), from_history(records, now)]
        .into_iter()
        .flatten()
        .max_by(|a, b| a.start.total_cmp(&b.start))?;
    Some(DischargeSession::new(latest.start, latest.start_percent.max(percent), Origin::Estimated))
}

/// The stretch as the power log tells it: the first sleep or wake on battery after the last one
/// on power. None when the log has no time on power at all, or its charge doesn't fit.
pub fn from_log(events: Option<&[PowerEvent]>, percent: i64, now: Date) -> Option<DischargeSession> {
    let events = events?;
    if events.is_empty() {
        return None;
    }
    let mut ordered: Vec<&PowerEvent> = events.iter().filter(|e| e.date <= now).collect();
    ordered.sort_by(|a, b| a.date.total_cmp(&b.date));
    // The last sign of power: an entry on power, after which the stretch starts, or a charge
    // higher than at the entry before (it charged in between, with no sleep or wake to log it),
    // at which it may already have started. With neither, how long it has been on battery is not
    // known.
    let on_power = ordered.iter().rposition(|e| e.on_battery == Some(false)).map(|i| i + 1);
    let mut last_charge: Option<(usize, i64)> = None;
    let mut rose: Option<usize> = None;
    for (i, e) in ordered.iter().enumerate() {
        if let Some(c) = e.charge {
            if last_charge.is_some_and(|(_, before)| c > before + 1) {
                rose = Some(i);
            }
            last_charge = Some((i, c));
        }
    }
    let from = on_power.into_iter().chain(rose).max()?;
    let first = ordered[from..].iter().find(|e| e.on_battery == Some(true) && e.charge.is_some())?;
    let charge = first.charge?;
    if charge + 1 < percent {
        return None;
    }
    Some(DischargeSession::new(first.date, charge.max(percent), Origin::Estimated))
}

/// The stretch as Palm's saved minutes tell it, looking back from now for the last sign of
/// power: a charge that went up, or one that held for an hour of minutes back to back (an awake
/// Mac on battery loses a point well within that). None when there is none.
pub fn from_history(records: Option<&[MinuteRecord]>, now: Date) -> Option<DischargeSession> {
    let records = records?;
    let mut peak = f64::NEG_INFINITY;
    let mut peak_time = 0.0;
    let mut run_value = f64::NAN;
    let mut run_end = 0.0;
    let mut previous = f64::INFINITY;
    for r in records.iter().rev().filter(|r| r.timestamp <= now) {
        let charge = r.value(MetricKey::Battery) * 100.0;
        if !charge.is_finite() {
            continue;
        }
        if charge > peak + 0.25 {
            peak = charge;
            peak_time = r.timestamp;
        } else if (charge - peak).abs() <= 0.25 && previous - r.timestamp > 90.0 {
            // Back across a gap at the peak's charge: the Mac asleep (or Palm closed), which on
            // battery loses next to nothing, so the stretch may well reach back past it. Minutes
            // back to back at the peak are left alone: those could as well be on the adapter.
            peak_time = r.timestamp;
        } else if charge < peak - 1.5 {
            // Lower here than later on: it charged in between, and came off power at the peak.
            return Some(DischargeSession::new(peak_time, peak.round() as i64, Origin::Estimated));
        }
        if (charge - run_value).abs() < 0.5 && previous - r.timestamp <= 90.0 {
            if run_end - r.timestamp >= 3600.0 {
                return Some(DischargeSession::new(run_end, run_value.round() as i64, Origin::Estimated));
            }
        } else {
            run_value = charge;
            run_end = r.timestamp;
        }
        previous = r.timestamp;
    }
    None
}

/// One part of where the charge went.
#[derive(Clone, Debug, PartialEq)]
pub struct DrainItem {
    pub id: String,
    pub name: String,
    /// Joules, as measured.
    pub energy: f64,
    /// Percentage points of charge it accounts for. An estimate: a share of the points used
    /// while awake, in proportion to its energy.
    pub points: f64,
}

/// Where a stretch on battery's charge went: each app's share, the rest of the Mac, and sleep.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DrainBreakdown {
    /// Percentage points used in all.
    pub used: i64,
    /// Time asleep during the stretch, and the points it cost.
    pub asleep: f64,
    pub asleep_points: i64,
    /// Joules the whole Mac drew while awake, from the saved minutes, and the time they cover.
    pub awake_energy: f64,
    pub measured: f64,
    /// The apps, most first.
    pub apps: Vec<DrainItem>,
    /// What no app accounts for: the display, the chip, macOS itself, and apps too quiet to be
    /// among a minute's busiest.
    pub rest_energy: f64,
    pub rest_points: f64,
    /// Drawn while awake before the app history began, so no app can be named for it.
    pub untracked_energy: f64,
    pub untracked_points: f64,
}

impl DrainBreakdown {
    /// Points used while awake.
    pub fn awake_points(&self) -> i64 {
        (self.used - self.asleep_points).max(0)
    }

    /// Works out the breakdown.
    ///
    /// - `power`: the whole Mac's draw in each saved minute of the stretch, as (start, watts).
    ///   Minutes asleep have no entry, so these add up to the time awake.
    /// - `usage`: each app's totals over the same minutes.
    /// - `apps_since`: the first minute of the app history, when that is later than the start.
    /// - `events`: the power log, for the time asleep and the charge lost asleep.
    pub fn new(
        session: &DischargeSession,
        power: &[(f64, f64)],
        usage: &[AppUsage],
        apps_since: Option<Date>,
        events: &[PowerEvent],
    ) -> DrainBreakdown {
        let mut b = DrainBreakdown { used: session.used(), ..Default::default() };
        let (start, end) = (session.start, session.last_seen);
        let within: Vec<PowerEvent> = events.iter().filter(|e| e.date <= end).cloned().collect();
        let summary = SleepSummary::new(&within, start);
        b.asleep = summary.asleep;
        b.asleep_points = b.used.min(summary.drained);

        let tracked = apps_since.unwrap_or(f64::NEG_INFINITY);
        let asleep = crate::sleep::asleep_intervals(&within);
        for &(time, watts) in power {
            if !(watts.is_finite() && watts > 0.0) || time < start - 30.0 || time >= end {
                continue;
            }
            // Only the part of the minute the Mac was awake: a dark wake saves a minute too.
            let seconds = crate::sleep::awake_seconds(&asleep, time);
            b.awake_energy += watts * seconds;
            b.measured += seconds;
            if time < tracked - 30.0 {
                b.untracked_energy += watts * seconds;
            }
        }

        let measured: Vec<&AppUsage> = usage.iter().filter(|u| u.has_energy && u.energy > 0.0).collect();
        let apps_energy: f64 = measured.iter().map(|u| u.energy).sum();
        // Estimated per app, so the apps can come to more than the whole was measured at over the
        // time they were tracked. They are then scaled down to fit, and nothing is left for the rest.
        let tracked_energy = b.awake_energy - b.untracked_energy;
        let scale = if apps_energy > tracked_energy { tracked_energy / apps_energy } else { 1.0 };
        let points = b.awake_points() as f64;
        let awake = b.awake_energy;
        b.apps = measured
            .iter()
            .map(|u| {
                let energy = u.energy * scale;
                DrainItem {
                    id: u.id.clone(),
                    name: u.name.clone(),
                    energy,
                    points: if awake > 0.0 { energy / awake * points } else { 0.0 },
                }
            })
            .collect();
        b.apps.sort_by(|x, y| y.energy.total_cmp(&x.energy).then(x.name.cmp(&y.name)));
        b.rest_energy = (tracked_energy - b.apps.iter().map(|a| a.energy).sum::<f64>()).max(0.0);
        b.rest_points = if awake > 0.0 { b.rest_energy / awake * points } else { 0.0 };
        b.untracked_points = if awake > 0.0 { b.untracked_energy / awake * points } else { 0.0 };
        b
    }
}
