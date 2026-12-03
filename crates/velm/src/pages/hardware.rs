//! What the hardware pages share: breakdowns, series read and added at a moment, and counts
//! written out exactly for tooltips.

use super::common::Kind;
use super::text;
use crate::store::ChartRange;
use crate::ui::chart::{time_label, Scale, Series, TimeChart};
use crate::ui::theme::{kind, role, Color, Hue};
use velm_core::format as fmt;
use velm_core::history::TimedValue;

/// One kind of a breakdown: its name, its bytes, its colour and what it means on hover.
pub(super) struct Space {
    pub name: &'static str,
    pub bytes: u64,
    color: Color,
    tip: String,
    /// Space nothing holds: it has a row but no tick in the whole's meter.
    free: bool,
}

impl Space {
    pub fn used(name: &'static str, bytes: u64, color: Color, tip: impl Into<String>) -> Space {
        Space { name, bytes, color, tip: tip.into(), free: false }
    }

    /// The "Free" kind: what is left.
    pub fn free(bytes: u64, tip: impl Into<String>) -> Space {
        Space { name: "Free", bytes, color: kind::FREE, tip: tip.into(), free: true }
    }
}

/// A breakdown's rows, each kind with its share of `total` and a dot in its colour, and under
/// them, the whole as one long tick meter: each tick in the colour of the kind it falls in, the
/// free space left unlit.
pub(super) fn breakdown(kinds: impl IntoIterator<Item = Space>, total: f64, amount: fn(u64) -> String) -> (Vec<Kind>, Vec<(f64, Color)>) {
    let mut rows = Vec::new();
    let mut parts = Vec::new();
    for Space { name, bytes, color, tip, free } in kinds {
        if !free {
            parts.push((bytes as f64 / total, color));
        }
        rows.push(Kind::share(name, amount(bytes), tip, color, bytes as f64, total));
    }
    (rows, parts)
}

// MARK: Traffic

/// The line of the Disk and Network pages: everything moving in the hue's first colour, with
/// `over` (what was read, or downloaded) drawn over it in the second, so the band of the first
/// left showing above is `rest` (written, or uploaded). `names` are the two series' names, the
/// total's first. The caller sets the text said over an empty or resting line.
pub(super) fn flow_chart<'a>(key: &'a str, hue: Hue, names: (&str, &str), over: Vec<TimedValue>, rest: &[TimedValue], floor: f64, format: &'a dyn Fn(f64) -> String, range: ChartRange, now: f64) -> TimeChart<'a> {
    let total = sum_series(&over, rest);
    let mut chart = TimeChart::new(key, vec![Series::new(names.0, hue.main, total), Series::new(names.1, hue.over, over)], range.seconds(), now);
    chart.layered = true;
    chart.scale = Scale::Auto { floor, cap: f64::INFINITY };
    chart.binary = true;
    chart.format = format;
    chart
}

/// What a traffic page reads out for a moment on its line: the total, a dot that is quiet while
/// both directions are, and the time with each direction's rate, the one drawn over first
/// (`words`, as "read" and "write"). `v` is the line's values at that moment: the total, then
/// the one drawn over.
pub(super) fn flow_at(hue: Hue, words: (&str, &str), total: fn(f64, f64) -> String, rate: fn(f64) -> String, range: ChartRange, date: f64, v: &[f64]) -> (String, Color, String) {
    let first = v.get(1).copied().unwrap_or(0.0);
    let second = (v[0] - first).max(0.0);
    (total(first, second), flow_color(hue, first, second), format!("{} · {} {}, {} {}", time_label(date, range.seconds()), words.0, rate(first), words.1, rate(second)))
}

/// The dot of a traffic page: the hue's, or quiet while both directions are idle.
pub(super) fn flow_color(hue: Hue, a: f64, b: f64) -> Color {
    if text::flow_idle(a, b) { role::QUIET } else { hue.main }
}

/// The steps of a stepped line that show after `start`: each point holds until the next, so one
/// before `start` shows when the next comes after it.
pub(super) fn shown_steps(points: &[TimedValue], start: f64) -> impl Iterator<Item = (usize, &TimedValue)> {
    points.iter().enumerate().filter(move |(i, p)| p.date >= start || points.get(i + 1).is_some_and(|n| n.date > start))
}

/// A stepped line's tallest step on show.
pub(super) fn held_peak(points: &[TimedValue], start: f64) -> Option<TimedValue> {
    shown_steps(points, start).map(|(_, p)| *p).max_by(|a, b| a.value.total_cmp(&b.value))
}

// MARK: Readings

/// The value of a series at a moment: the reading nearest it, if it has any.
pub(super) fn nearest(points: &[TimedValue], date: f64) -> Option<f64> {
    points.iter().min_by(|a, b| (a.date - date).abs().total_cmp(&(b.date - date).abs())).map(|p| p.value)
}

/// Two series added reading by reading, each of the first's readings matched with the second's
/// nearest.
pub(super) fn sum_series(a: &[TimedValue], b: &[TimedValue]) -> Vec<TimedValue> {
    a.iter()
        .enumerate()
        .map(|(i, p)| {
            let other = b.get(i).filter(|q| q.date == p.date).map_or_else(|| nearest(b, p.date).unwrap_or(0.0), |q| q.value);
            TimedValue { date: p.date, value: p.value + other }
        })
        .collect()
}

/// A count to the unit, its thousands separated.
pub(super) fn count(n: u64) -> String {
    fmt::count(n.min(i64::MAX as u64) as i64)
}

/// A count to the unit, as `count` writes it, of one the drive keeps in 128 bits.
pub(super) fn count128(n: u128) -> String {
    fmt::count(n.min(i64::MAX as u128) as i64)
}

/// A size the drive keeps in 128 bits, in the unit a person reads.
pub(super) fn big(b: u128) -> String {
    fmt::storage(b.min(u64::MAX as u128) as u64)
}

/// Bytes to the byte.
pub(super) fn exact_bytes(n: u64) -> String {
    format!("{} bytes", count(n))
}

/// Events a second: a tenth under ten, whole numbers above. Judged after rounding, so 9.96 is
/// "10", never "10.0".
pub(super) fn per_second(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "0".into();
    }
    let tenths = (v * 10.0).round() / 10.0;
    if tenths < 10.0 { format!("{tenths:.1}") } else { fmt::count(fmt::whole(v)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reading_nearest_a_moment_is_taken() {
        let points = [TimedValue { date: 10.0, value: 1.0 }, TimedValue { date: 20.0, value: 2.0 }, TimedValue { date: 30.0, value: 3.0 }];
        assert_eq!(nearest(&[], 15.0), None);
        assert_eq!(nearest(&points, 14.0), Some(1.0));
        assert_eq!(nearest(&points, 16.0), Some(2.0));
        assert_eq!(nearest(&points, -100.0), Some(1.0));
        assert_eq!(nearest(&points, 100.0), Some(3.0));
    }

    #[test]
    fn counts_are_written_out_in_full() {
        assert_eq!(exact_bytes(24 << 30), "25,769,803,776 bytes");
        assert_eq!(count(u64::MAX), count(i64::MAX as u64), "too large to write is written as the most it can");
    }

    #[test]
    fn events_a_second_are_whole_from_ten() {
        for v in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(per_second(v), "0", "{v}");
        }
        // Judged after rounding: 9.96 a second is 10, not "10.0".
        assert_eq!((per_second(9.94), per_second(9.96), per_second(0.04)), ("9.9".into(), "10".into(), "0.0".into()));
        assert_eq!((per_second(0.5), per_second(4.0), per_second(4.26)), ("0.5".into(), "4.0".into(), "4.3".into()));
        assert_eq!((per_second(1234.4), per_second(1866.6)), ("1,234".into(), "1,867".into()));
    }
}
