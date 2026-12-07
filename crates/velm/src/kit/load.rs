//! A load card: the card a hardware page leads with. A sheet of figures, a chart of ticks over the
//! range under them, the axis, and the range's average and peak in the foot. Pointed at, the
//! chart's moment fills the figures, and the card hands that moment back for the page's apps.

use crate::ui::num::fl;
use super::{TickColumn, SheetCell, Stat, share_text, range_tabs, foot_ends, Card, card, tick_count, even_columns, sheet, tick_chart, past};
use crate::app::App;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use std::cell::Cell as Slot;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::link::PageId;

/// The chart's height, the row for its top's figure included.
pub const LOAD_CHART_H: f64 = 96.0;

/// What a load card is: its key, head and page, and the metric its foot's average and peak are
/// taken from.
pub struct Load<'a> {
    pub key: &'a str,
    pub symbol: &'a str,
    pub name: &'a str,
    pub page: PageId,
    pub metric: MetricKey,
    /// The narrowest a figure's cell gets before the sheet takes another row.
    pub cell_min: f64,
}

/// What a load card's chart shows: its columns, what its top stands for, the readings that date
/// its columns, and the values each column was made from, one list per figure the page keeps.
pub struct LoadChart {
    pub columns: Vec<TickColumn>,
    pub top: String,
    pub readings: Vec<TimedValue>,
    pub values: Vec<Vec<Option<f64>>>,
}

/// A column pointed at on a load card's chart, and the moment it stands for: its last reading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointed {
    pub column: usize,
    pub date: Option<f64>,
}

/// A load card at x, y across w. `chart` makes the chart's columns given how many fit, the range's
/// start and its end; `cells` makes the figures, now or at the column pointed at. Returns the
/// card's height and the moment pointed at on the chart.
#[allow(clippy::too_many_arguments, reason = "the card's own page-facing call, every page passes its own chart and cells")]
pub fn load_card(app: &App, ui: &mut Ui, load: &Load, chart: impl Fn(usize, f64, f64) -> LoadChart, cells: impl Fn(&LoadChart, Option<Pointed>) -> Vec<SheetCell>, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let range = st.chart_range(load.page);
    let ranges = st.page_ranges(load.page);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let [peak, average] = Stat::peak_average(st, load.metric, range, share_text);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, load.page, &ranges, right, mid - 16.0, range);
    };
    let (average_key, peak_key) = (format!("{}.average", load.key), format!("{}.peak", load.key));
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [(&average_key, "Average", &average.value, average.tip.as_deref()), (&peak_key, "Peak", &peak.value, peak.tip.as_deref())], x, y, w);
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
        let cols = even_columns(now.len(), w, load.cell_min);
        let chart_y = y + ui.measure(|ui| sheet(ui, &now, cols, x, y, w)) + 16.0;
        let column = tick_chart(ui, &format!("{}.chart", load.key), &made.columns, &made.top, Rect::new(x, chart_y, w, LOAD_CHART_H));
        let pointed = column.map(|i| Pointed { column: i, date: column_date(&made.readings, start, window, n, i) });
        if !ui.dry() {
            moment.set(pointed.and_then(|p| p.date));
        }
        past::axis(ui, window, end, x, chart_y + LOAD_CHART_H, w);
        sheet(ui, &cells(&made, pointed), cols, x, y, w);
        chart_y + LOAD_CHART_H + 26.0 - y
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
