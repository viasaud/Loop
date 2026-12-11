//! Figures: a reading set in pieces (its number and its unit), and the supporting figures a
//! hardware card's foot carries: a reading's peak and average over the range, the words for the
//! stretch they cover, and the range tabs.

use crate::app::App;
use crate::kit::time_weighted;
use crate::store::{ChartRange, Store};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::Rect;
use crate::ui::num::fl;
use crate::ui::paint::{baseline, Align};
use crate::ui::theme::{size, text, Color};
use crate::ui::widgets::{segments_at_right, write, write_width};
use palm_core::format as fmt;
use palm_core::history::MetricKey;
use palm_core::link::PageId as Page;

/// A figure: each number in FIGURE with its unit after it in META, as pairs of the two.
pub type Figure = Vec<(String, String)>;

/// A cell before its first reading: its place at full size, the figure the dash and the meter
/// unlit, so the reading arriving changes no height.
pub fn empty_cell(label: impl Into<String>) -> crate::kit::SheetCell {
    let mut cell = crate::kit::SheetCell::new(label, Vec::new());
    cell.meter = Some(Vec::new());
    cell
}

/// A formatted reading such as "12.0 W", "30°C" or "<1 KB/s" as a figure's piece: its number and
/// its unit, or words alone ("—", "Off") set as the number.
pub fn split_reading(reading: &str) -> (String, String) {
    let at = reading.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '\u{2212}' | '-' | '<'))).unwrap_or(reading.len());
    if at == 0 {
        return (reading.to_string(), String::new());
    }
    (reading[..at].trim().to_string(), reading[at..].trim().to_string())
}

/// The room between a figure and its unit: none before `%` and `°` (45%, 38°C), as `joined`
/// writes them, else a thin space (2.91 GB).
pub fn unit_gap(unit: &str) -> f64 {
    if unit.is_empty() || unit.starts_with(['%', '°']) { 0.0 } else { 3.0 }
}

/// How wide `figure` draws.
pub fn figure_width(ui: &Ui, figure: &Figure) -> f64 {
    let parts: Vec<f64> = figure.iter().map(|(n, u)| write_width(ui, text::FIGURE, n) + if u.is_empty() { 0.0 } else { unit_gap(u) + write_width(ui, text::META, u) }).collect();
    parts.iter().sum::<f64>() + 6.0 * fl(figure.len().saturating_sub(1))
}

/// Draws `figure` with the top of its 28 point line at y, from x, both type sizes multiplied by
/// `scale`.
pub fn draw_figure(ui: &Ui, figure: &Figure, ink: Color, x: f64, y: f64, scale: f64) {
    let (mut number, mut unit) = (text::FIGURE.ink(ink), text::META);
    number.typo.size *= scale;
    unit.typo.size *= scale;
    let lift = baseline(number.typo) - baseline(unit.typo);
    let mut cx = x;
    for (i, (n, u)) in figure.iter().enumerate() {
        if i > 0 {
            cx += 6.0;
        }
        cx += write(ui, number, n, Rect::new(cx, y, 200.0, 28.0), Align::Left);
        if !u.is_empty() {
            cx += unit_gap(u) + write(ui, unit, u, Rect::new(cx + unit_gap(u), y + lift, 240.0, 16.0), Align::Left);
        }
    }
}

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
    fmt::percent_reading(fraction * 100.0, 1)
}

/// The stretch a figure covers, in words: "since 07:46:31" while the range reaches back before
/// Palm started, else "in the last 5 minutes" (`preposition` "in") or "over the last hour".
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_with_no_number_is_set_whole() {
        assert_eq!(split_reading("12.72 GB"), ("12.72".to_string(), "GB".to_string()));
        assert_eq!(split_reading("2.52×"), ("2.52".to_string(), "×".to_string()));
        assert_eq!(split_reading("—"), ("—".to_string(), String::new()));
        assert_eq!(split_reading("Off"), ("Off".to_string(), String::new()));
    }
}
