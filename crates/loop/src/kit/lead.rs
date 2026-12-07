//! The figures a hardware card's foot carries: a reading's peak and average over the range, the
//! words for the stretch they cover, and the range tabs.

use crate::app::App;
use crate::store::{ChartRange, Store};
use crate::kit::time_weighted;
use crate::ui::ctx::{Ui, action};
use crate::ui::theme::size;
use crate::ui::widgets::segments_at_right;
use loop_core::format as fmt;
use loop_core::history::MetricKey;
use loop_core::link::PageId as Page;

/// A supporting figure: the figure and what it means on hover.
pub struct Stat {
    pub value: String,
    pub tip: Option<String>,
}

impl Stat {
    pub fn new(value: String, tip: impl Into<String>) -> Stat {
        Stat { value, tip: Some(tip.into()) }
    }

    /// A reading's highest over the range, and when it was reached.
    pub fn peak(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let peak = st.peak(key, range);
        let when = peak.as_ref().map(|p| format!(", reached at {}", fmt::when(p.date, st.snapshot.date))).unwrap_or_default();
        Stat::new(peak.map_or("—".into(), |p| f(p.value)), format!("Highest reading {}{when}", span(st, range, "in")))
    }

    /// A reading's highest and its average over the range, side by side.
    pub fn peak_average(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> [Stat; 2] {
        [Stat::peak(st, key, range, &f), Stat::average(st, key, range, &f)]
    }

    /// A reading's average over the range, by how long each value held.
    pub fn average(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let value = time_weighted(&st.series(key, range, usize::MAX)).map_or("—".into(), |t| f(t.0));
        let mut over = span(st, range, "over");
        if let Some(first) = over.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        Stat::new(value, format!("{over}, weighted by time"))
    }
}

/// A share of the whole (0 to 1) as the pages write it.
pub fn share_text(fraction: f64) -> String {
    fmt::joined(&share_reading(fraction))
}

/// The same, as a figure and its unit.
pub fn share_reading(fraction: f64) -> fmt::Reading {
    fmt::percent_reading(fraction * 100.0, 2)
}

/// The stretch a figure covers, in words: "since 07:46:31" while the range reaches back before
/// Loop started, else "in the last 5 minutes" (`preposition` "in") or "over the last hour".
pub fn span(st: &Store, range: ChartRange, preposition: &str) -> String {
    let label = st.span_label(range);
    match label.strip_prefix("in ") {
        Some(rest) => format!("{preposition} {rest}"),
        None => label,
    }
}

/// The range choices, as the same Geist switch Settings uses for a choice, ending at `x_right`.
/// Returns its width.
pub fn range_tabs(ui: &mut Ui, page: Page, ranges: &[ChartRange], x_right: f64, y: f64, current: ChartRange) -> f64 {
    let labels: Vec<String> = ranges.iter().map(|range| range.raw().to_string()).collect();
    let selected = ranges.iter().position(|range| *range == current).unwrap_or(0);
    let ranges = ranges.to_vec();
    segments_at_right(ui, &format!("tabs.{}", page.raw()), x_right, y + size::SMALL / 2.0, &labels, selected, move |i| {
        let range = ranges.get(i).copied().unwrap_or(current);
        action(move |app: &mut App| {
            app.store.ranges.insert(page, range);
        })
    })
}
