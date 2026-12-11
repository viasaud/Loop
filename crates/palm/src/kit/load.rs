//! A history card: the card a hardware page leads with. A sheet of figures, a chart of ticks over
//! the range under them, the axis, and the range's average and peak (or what the page says) in the
//! foot. Pointed at, the chart's moment fills the figures, and the card hands that moment back for
//! the page's apps.

use crate::ui::num::fl;
use super::{mirror_chart, note, TickColumn, SheetCell, Stat, share_text, range_tabs, foot_ends, Card, EventMark, FootEnd, card, tick_count, event_lane, EVENT_LANE_H, even_columns, sheet, tick_chart, past, CELL_MIN};
use crate::app::App;
use crate::store::ChartRange;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use std::cell::Cell as Slot;
use palm_core::history::{MetricKey, TimedValue};
use palm_core::link::PageId;

/// A tick chart's height, the row for its top's figure included, and a mirrored chart's.
pub const CHART_H: f64 = 96.0;
pub const MIRROR_H: f64 = 112.0;

/// What a history card is: its key, head and page, and what its foot says.
pub struct Load<'a> {
    pub key: &'a str,
    pub symbol: &'a str,
    pub name: &'a str,
    pub page: PageId,
    pub range: ChartRange,
    /// Stretches marked along a lane under a tick chart.
    pub events: &'a [EventMark],
    pub foot: Foot<'a>,
}

/// A history card's foot: one metric's average and peak as shares of the whole, or the two
/// readings the page words itself.
pub enum Foot<'a> {
    Share(MetricKey),
    Ends([FootEnd<'a>; 2]),
}

/// What a history card's chart draws.
pub enum Plot {
    /// Columns of ticks rising from the baseline, and what the top stands for.
    Ticks { columns: Vec<TickColumn>, top: String },
    /// Two halves of ticks about a midline, the name and top and the empty words of the upper
    /// half, and the name of the lower one under the chart.
    Mirror { up: Vec<TickColumn>, down: Vec<TickColumn>, words: [String; 3], lower: &'static str },
    /// Nothing to plot: these words stand in its place.
    Note(String),
}
/// What a history card's chart shows: its plot, the readings that date its columns, and the
/// values each column was made from, one list per figure the page keeps.
pub struct LoadChart {
    pub plot: Plot,
    pub readings: Vec<TimedValue>,
    pub values: Vec<Vec<Option<f64>>>,
}

/// A column pointed at on a history card's chart, and the moment it stands for: its last reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointed {
    pub column: usize,
    pub date: Option<f64>,
}

/// A history card at x, y across w. `chart` makes the chart given how many columns fit, the
/// range's start and its end; `cells` makes the figures, now or at the column pointed at. Returns
/// the card's height and the moment pointed at on the chart.
pub fn load_card(app: &App, ui: &mut Ui, load: &Load, chart: impl Fn(usize, f64, f64) -> LoadChart, cells: impl Fn(&LoadChart, Option<Pointed>) -> Vec<SheetCell>, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let range = load.range;
    let ranges = st.page_ranges(load.page);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let share = match &load.foot {
        Foot::Share(metric) => Some(Stat::peak_average(st, *metric, range, share_text)),
        Foot::Ends(_) => None,
    };
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, load.page, &ranges, right, mid - 16.0, range);
    };
    let (average_key, peak_key) = (format!("{}.average", load.key), format!("{}.peak", load.key));
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let ends = match (&load.foot, &share) {
            (Foot::Ends(ends), _) => *ends,
            (Foot::Share(_), Some([peak, average])) => [(average_key.as_str(), "Average", average.value.as_str(), average.tip.as_deref()), (peak_key.as_str(), "Peak", peak.value.as_str(), peak.tip.as_deref())],
            (Foot::Share(_), None) => return,
        };
        foot_ends(ui, ends, x, y, w);
    };
    let mut head = Card::new(load.symbol, load.name).badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    let moment = Slot::new(None);
    let h = card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let n = tick_count(w);
        let start = end - window;
        let made = chart(n, start, end);
        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let now = cells(&made, None);
        let cols = even_columns(now.len(), w, CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &now, cols, x, y, w)) + 16.0;
        let key = format!("{}.chart", load.key);
        let (column, below) = match &made.plot {
            Plot::Ticks { columns, top } => {
                let area = Rect::new(x, chart_y, w, CHART_H);
                let column = tick_chart(ui, &key, columns, top, area);
                let lane = event_lane(ui, &format!("{}.events", load.key), load.events, (start, end), area);
                (column, CHART_H + lane)
            }
            Plot::Mirror { up, down, words, .. } => {
                let [upper, top, empty] = words;
                let column = mirror_chart(ui, &key, up, down, [upper, top, empty], Rect::new(x, chart_y, w, MIRROR_H));
                (column, MIRROR_H)
            }
            Plot::Note(words) => {
                sheet(ui, &now, cols, x, y, w);
                note(ui, words, x, chart_y, w);
                // The height of a drawn chart, its event lane and its axis row, so a reading
                // arriving doesn't resize the card.
                return chart_y + CHART_H + EVENT_LANE_H + 26.0 - y;
            }
        };
        let pointed = column.map(|i| Pointed { column: i, date: column_date(&made.readings, start, window, n, i) });
        if !ui.dry() {
            moment.set(pointed.and_then(|p| p.date));
        }
        match &made.plot {
            Plot::Mirror { lower, .. } => past::axis_named(ui, lower, window, end, x, chart_y + below, w),
            Plot::Ticks { .. } | Plot::Note(_) => past::axis(ui, window, end, x, chart_y + below, w),
        };
        sheet(ui, &cells(&made, pointed), cols, x, y, w);
        chart_y + below + 26.0 - y
    });
    (h, moment.get())
}

/// The moment column `i` of `n` across `window` from `start` stands for: the last reading in it,
/// so the apps of that minute are found.
fn column_date(readings: &[TimedValue], start: f64, window: f64, n: usize, i: usize) -> Option<f64> {
    let column_end = start + fl(i + 1) * window / fl(n);
    readings.iter().rev().find(|p| p.date < column_end).map(|p| p.date)
}

/// The steps a chart's top takes to fit its highest column (`peak`, 0 to 1): a tenth when nearly
/// idle, a quarter, a half, or the whole.
pub fn share_top(peak: f64) -> f64 {
    [0.1, 0.25, 0.5].into_iter().find(|t| peak <= *t).unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_stands_for_its_last_reading() {
        let at = |date: f64| TimedValue { date, value: 0.0 };
        let readings = [at(1.0), at(4.0), at(6.0), at(9.5)];
        // Ten columns of a second from 0: the fifth (4 to 5 s) holds the reading at 4.
        assert_eq!(column_date(&readings, 0.0, 10.0, 10, 4), Some(4.0));
        // One with none in it stands for the last before it.
        assert_eq!(column_date(&readings, 0.0, 10.0, 10, 8), Some(6.0));
        assert_eq!(column_date(&readings, 0.0, 10.0, 10, 0), None);
    }

    #[test]
    fn the_charts_top_is_the_first_step_over_its_highest_column() {
        assert_eq!(share_top(0.0), 0.1);
        assert_eq!(share_top(0.1), 0.1);
        assert_eq!(share_top(0.19), 0.25);
        assert_eq!(share_top(0.3), 0.5);
        assert_eq!(share_top(0.51), 1.0);
    }
}
