//! Chart-ready points: the live readings of the last hour, filled in before with the saved
//! minutes, and the saved minutes alone for longer ranges.

use super::choices::{AppReading, ChartRange};
use super::Store;
use std::collections::HashMap;
use std::sync::Arc;
use velm_core::history::{self, MetricKey, MinuteRecord, TimedValue};
use velm_core::sys::Date;

/// A long range's points by metric, range and how many at most, each with the stamp they were
/// worked out at (see `Store::stamp`).
pub(super) type HistoryCache = HashMap<(MetricKey, ChartRange, usize), (f64, Vec<TimedValue>)>;

/// At most one point per `step` seconds: each stretch keeps its highest point, at the moment it
/// was taken, and the last point is always kept.
fn keep_peaks(points: &[TimedValue], step: f64) -> Vec<TimedValue> {
    let mut kept = Vec::new();
    let mut bucket = f64::NEG_INFINITY;
    let mut best: Option<TimedValue> = None;
    for p in points {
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
    kept
}

/// Whether a metric's reading is a total over the time since the one before (a load from the
/// kernel's tick counts, a rate from byte counts), rather than a level at its moment.
fn measured_over_stretch(key: MetricKey) -> bool {
    matches!(key, MetricKey::Cpu | MetricKey::CpuUser | MetricKey::CpuSystem | MetricKey::DiskRead | MetricKey::DiskWrite | MetricKey::NetDown | MetricKey::NetUp)
}

/// The longest stretch a reading is drawn back over: a reading after a pause covers the whole
/// pause, but a line held flat across it would claim to know how the time went.
const LONGEST_STRETCH: f64 = 15.0;

/// Readings of stretches, for a line that holds each point until the next: each moved back to
/// where its stretch began (the reading before's moment, at most `longest` earlier), and the
/// latest also kept at its own moment, so it holds up to now instead of having no width. The
/// first reading's stretch began before the list, so it is left out.
pub fn held_over(points: &[TimedValue], longest: f64) -> Vec<TimedValue> {
    let mut held: Vec<TimedValue> = points.windows(2).map(|w| TimedValue { date: w[0].date.max(w[1].date - longest), value: w[1].value }).collect();
    held.extend(points.last());
    held
}

impl Store {
    /// Chart-ready points for one metric over a range, oldest first. Each stretch of time keeps
    /// its highest real sample, at the moment it was taken.
    pub fn series(&self, key: MetricKey, range: ChartRange, max_points: usize) -> Vec<TimedValue> {
        self.series_anchored(key, range, max_points, false)
    }

    /// The same, for a stepped line, where each point holds until the next: each saved minute
    /// starts at the start of its minute, and each live reading of a load or a rate at the
    /// start of the stretch it was measured over (see `held_over`), so the line shows every
    /// reading over the time it covers, the latest included.
    pub fn series_steps(&self, key: MetricKey, range: ChartRange, max_points: usize) -> Vec<TimedValue> {
        self.series_anchored(key, range, max_points, true)
    }

    /// `stepped`: a line that holds each point until the next, which has its live readings of a
    /// stretch moved to where the stretch began, and a saved minute's point at the start of its
    /// minute rather than 30 seconds in.
    fn series_anchored(&self, key: MetricKey, range: ChartRange, max_points: usize, stepped: bool) -> Vec<TimedValue> {
        let anchor = if stepped { 0.0 } else { 30.0 };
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
            points = keep_peaks(&points, range.seconds() / max_points as f64);
        }
        if stepped && measured_over_stretch(key) {
            points = held_over(&points, LONGEST_STRETCH);
        }
        // Live samples only reach back to when Velm opened; the saved minutes fill in before,
        // on every range, so a range never starts blank just because Velm was relaunched.
        let live_start = points.first().map_or(self.snapshot.date, |p| p.date);
        if live_start - cutoff > 30.0 {
            let recs = self.minute_records();
            // From the minute that covers the left edge: its point may sit just before it.
            let first = history::first_index(&recs, cutoff - 60.0 + anchor);
            let mut earlier: Vec<TimedValue> = recs[first..]
                .iter()
                .take_while(|r| r.timestamp + 60.0 <= live_start)
                .map(|r| TimedValue { date: r.timestamp + anchor, value: r.value(key) })
                .filter(|p| p.value.is_finite())
                .collect();
            earlier.extend(points);
            points = earlier;
        }
        points
    }

    /// Every saved minute, oldest first, as the history holds it now. Asked for each time
    /// rather than kept: the sampling thread appends a minute in place only while nothing else
    /// holds the list, and a copy kept here made every minute's append copy the whole history
    /// (3 MB a minute at 30 days, 38 MB at a year).
    pub fn minute_records(&self) -> Arc<Vec<MinuteRecord>> {
        self.history.snapshot()
    }

    /// Changes whenever a long range's points could: a minute saved or dropped, or a new minute.
    fn stamp(&self) -> f64 {
        let recs = self.minute_records();
        recs.last().map_or(0.0, |r| r.timestamp) + recs.len() as f64 + (self.snapshot.date / 60.0).floor()
    }

    /// A long range's points from the saved minutes, worked out again only when they could
    /// have changed.
    pub fn history_points(&self, key: MetricKey, range: ChartRange, max_points: usize) -> Vec<TimedValue> {
        let stamp = self.stamp();
        let name = (key, range, max_points);
        if let Some(c) = self.history_cache.borrow().get(&name) && c.0 == stamp {
            return c.1.clone();
        }
        let since = self.snapshot.date - range.seconds();
        let points = history::series(&self.minute_records(), key, since, max_points, key == MetricKey::Battery);
        self.history_cache.borrow_mut().insert(name, (stamp, points.clone()));
        points
    }

    /// The most recent `count` live values, for sparklines.
    pub fn recent(&self, key: MetricKey, count: usize) -> Vec<f64> {
        self.live.get(&key).map(|l| l.suffix(count).iter().map(|p| p.value).collect()).unwrap_or_default()
    }

    /// Highest reading in a live range: the tallest point its chart draws.
    pub fn peak(&self, key: MetricKey, range: ChartRange) -> Option<TimedValue> {
        self.series(key, range, usize::MAX).into_iter().max_by(|a, b| a.value.total_cmp(&b.value))
    }

    /// An app's last minute of readings, oldest first.
    pub fn trail(&self, app: &str) -> Vec<AppReading> {
        self.app_trails.get(app).map(history::RingBuffer::elements).unwrap_or_default()
    }

    /// "in the last 5 minutes", or "since 14:02:31" while the readings do not yet reach back that far.
    pub fn span_label(&self, range: ChartRange) -> String {
        if range.seconds() < 300.0 && let Some(first) = self.first_reading && self.snapshot.date - first < range.seconds() - 5.0 {
            return format!("since {}", velm_core::time::format(first, "%H:%M:%S"));
        }
        format!("in the last {}", range.phrase())
    }

    /// How far back the saved history reaches, in seconds.
    pub fn recorded_span(&self) -> f64 {
        self.minute_records().first().map_or(0.0, |r| self.snapshot.date - r.timestamp)
    }

    /// The whole Mac's draw in each saved minute from `start` to `end`.
    pub fn power_minutes(&self, start: Date, end: Date) -> Vec<(f64, f64)> {
        let recs = self.minute_records();
        let from = history::first_index(&recs, start - 60.0);
        recs[from..].iter().take_while(|r| r.timestamp < end).map(|r| (r.timestamp, r.value(MetricKey::Power))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: f64, value: f64) -> TimedValue {
        TimedValue { date, value }
    }

    #[test]
    fn thinning_keeps_each_stretchs_peak_and_the_last_point() {
        let points = [at(0.0, 1.0), at(1.0, 5.0), at(2.0, 2.0), at(10.0, 3.0), at(11.0, 4.0), at(12.0, 1.0)];
        assert_eq!(keep_peaks(&points, 10.0), vec![at(1.0, 5.0), at(11.0, 4.0), at(12.0, 1.0)]);
        // Nothing to thin: every point is its own stretch.
        assert_eq!(keep_peaks(&points[..2], 1.0), points[..2].to_vec());
        assert!(keep_peaks(&[], 10.0).is_empty());
    }

    #[test]
    fn a_stretchs_reading_holds_over_the_stretch() {
        // Readings a second apart: each covers the second before it.
        let held = held_over(&[at(10.0, 0.1), at(11.0, 0.2), at(12.0, 0.3)], 15.0);
        // 0.2 was measured from 10 to 11, 0.3 from 11 to 12, and the latest holds up to now.
        assert_eq!(held, vec![at(10.0, 0.2), at(11.0, 0.3), at(12.0, 0.3)]);
    }

    #[test]
    fn a_reading_after_a_pause_is_not_drawn_across_it() {
        let held = held_over(&[at(0.0, 0.1), at(100.0, 0.5)], 15.0);
        assert_eq!(held, vec![at(85.0, 0.5), at(100.0, 0.5)]);
    }

    #[test]
    fn only_readings_of_a_stretch_are_moved_back() {
        // Totals over the time since the reading before: the CPU's tick counts, bytes moved.
        for key in [MetricKey::Cpu, MetricKey::CpuUser, MetricKey::CpuSystem, MetricKey::DiskRead, MetricKey::DiskWrite, MetricKey::NetDown, MetricKey::NetUp] {
            assert!(measured_over_stretch(key), "{key:?}");
        }
        // Levels at their moment.
        for key in [MetricKey::Memory, MetricKey::MemoryPressure, MetricKey::Swap, MetricKey::Temperature, MetricKey::Battery, MetricKey::Fan] {
            assert!(!measured_over_stretch(key), "{key:?}");
        }
    }

    #[test]
    fn one_reading_or_none() {
        assert_eq!(held_over(&[at(5.0, 0.4)], 15.0), vec![at(5.0, 0.4)]);
        assert!(held_over(&[], 15.0).is_empty());
    }
}
