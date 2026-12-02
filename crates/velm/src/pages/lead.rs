//! The top of a hardware page and the two columns under it: the page's name and range tabs, one
//! big figure over its line with supporting figures beside it, then a table of the page's own
//! beside the apps using the most of it. The Battery page and the gallery are laid out the same way.

use super::common::{app_list, range_tabs, rows_level_with, side_stat, table_head, TABLE_HEAD_H};
use super::past;
use crate::app::App;
use crate::store::{AppMetric, ChartRange, Store};
use crate::ui::chart::{time_weighted, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{baseline, cap_height, line_height, Align, Truncate};
use crate::ui::theme::{ds, metrics, size, Color, Typo};
use crate::ui::widgets::{page_header, two_columns, DOT};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::link::PageId as Page;

/// A supporting figure beside the headline: its name, the figure, and what it means on hover.
pub struct Stat {
    pub label: &'static str,
    pub value: String,
    pub tip: Option<String>,
}

impl Stat {
    pub fn new(label: &'static str, value: String, tip: impl Into<String>) -> Stat {
        Stat { label, value, tip: Some(tip.into()) }
    }

    /// A reading's highest over the range, and when it was reached.
    pub fn peak(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let peak = st.peak(key, range);
        let when = peak.as_ref().map(|p| format!(", at {}", fmt::when(p.date, st.snapshot.date))).unwrap_or_default();
        Stat::new("Peak", peak.map_or("—".into(), |p| f(p.value)), format!("Highest sample {}{when}", st.span_label(range)))
    }

    /// A reading's average over the range, by how long each value held.
    pub fn average(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let value = time_weighted(&st.series(key, range, usize::MAX)).map_or("—".into(), |t| f(t.0));
        Stat::new("Average", value, format!("Time-weighted average, {}", st.span_label(range)))
    }
}

/// The top of a hardware page, the Overview's way: the page's name and the range tabs, then a
/// lit dot and one big figure over a caption, a few supporting figures on the right, and the
/// figure's stepped line over the range. `read` turns the reading under the pointer (its time
/// and each series' value), or the latest when nothing is pointed at, into the figure, the dot's
/// colour and the caption. Its ranges run from the last minute to as far back as the history is
/// kept.
/// Returns the height, with the gap under it, and the moment under the pointer when the line is
/// pointed at.
pub fn lead(ui: &mut Ui, st: &Store, page: Page, mut chart: TimeChart, stats: &[Stat], read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String), x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    chart.stepped = true;
    let (h, moment) = lead_over(ui, st, page, &st.page_ranges(page), st.chart_range(page), chart, stats, read, x, y, w);
    (h + metrics::LEAD_GAP, moment)
}

/// `lead`, over ranges of the page's own choosing, with the chart drawn as it comes.
pub fn lead_over(
    ui: &mut Ui,
    st: &Store,
    page: Page,
    ranges: &[ChartRange],
    range: ChartRange,
    mut chart: TimeChart,
    stats: &[Stat],
    read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String),
    x: f64,
    y: f64,
    w: f64,
) -> (f64, Option<f64>) {
    let mut cy = y + page_header(ui, st.title(page), x, y, w, |ui, right, ty| {
        if ranges.len() > 1 {
            range_tabs(ui, page, ranges, right, ty, range);
        }
    });

    // The headline's height is fixed, so the chart under it is drawn first and the headline can
    // then show the reading under the pointer.
    let dh = line_height(FIGURE);
    let caption_h = line_height(CAPTION);
    // The caption is a line of its own under the figure's.
    let head_y = cy;
    let head_h = dh + caption_h;
    cy += head_h + size::GAP;

    chart.height = 200.0;
    let (window, end) = (chart.window, chart.end);
    let (chart_h, reading) = chart.render(ui, x, cy, w);
    cy += chart_h;
    // A line over hours or days has its moments named under it.
    if window > 3600.0 {
        cy += past::axis(ui, window, end, x, cy, w);
    }

    let (value, dot, caption) = read(reading.as_ref().map(|(date, values)| (*date, values.as_slice())));
    // The dot and the figure are the pieces of one row, centred on the middle of the figure's
    // capitals where the figure's line would put them, the way the Overview's verdict does.
    let indent = DOT * 2.0 + size::GAP_HALF;
    let mid = ((head_y + baseline(FIGURE) - cap_height(FIGURE) / 2.0) * 2.0).round() / 2.0;
    crate::ui::widgets::dot(ui, Point::new(x + DOT, mid), Some(dot));
    ui.p.text_in(&value, FIGURE, ds::GRAY_1000, Rect::new(x + indent, mid - dh / 2.0, w - indent, dh), Align::Left, Truncate::Tail);
    ui.p.text(&caption, CAPTION, ds::GRAY_900, x + indent, head_y + dh);

    // The supporting figures, on the right, their figures on the caption's baseline; the last
    // listed at the far right.
    let caption_baseline = head_y + dh + baseline(CAPTION);
    let mut sx = x + w;
    for s in stats.iter().rev() {
        sx -= side_stat(ui, s.label, &s.value, s.tip.as_deref(), sx, caption_baseline) + size::GAP_DOUBLE;
    }
    (cy - y, reading.map(|r| r.0))
}

/// A hardware page's headline figure (`heading-48`) and the line under it
/// (`label-14`).
const FIGURE: Typo = Typo::HEADING_48;
const CAPTION: Typo = Typo::LABEL_14;

/// Below a hardware page's line: a table of its own on the left beside the apps using the most
/// of it on the right, side by side when each half has `min_col`, else one under the other. Side
/// by side, the app list runs as long as the table so both columns end level. `left` draws the
/// table at (x, y) across a width and returns its height (none, for no table). Over a range of
/// hours or days the apps are those that used the most over it, or in the minute at `moment`.
pub fn beside_top_apps(
    app: &App,
    ui: &mut Ui,
    metric: AppMetric,
    column: &str,
    min_col: f64,
    range: ChartRange,
    moment: Option<f64>,
    x: f64,
    y: f64,
    w: f64,
    left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64,
) -> f64 {
    let key = &format!("top.{metric:?}");
    beside_list(ui, min_col, x, y, w, left, |ui, count, x, y, w| {
        if !range.is_live() && past::has_usage(metric) {
            past::range_apps(app, ui, key, metric, range, moment, count, x, y, w)
        } else {
            let h = table_head(ui, "Top apps", Some(column), x, y, w);
            h + app_list(app, ui, key, metric, count, x, y + h, w)
        }
    })
}

/// A table on the left beside a list on the right, side by side when each half has `min_col`,
/// else one under the other. Side by side, the list is given as many rows (`count`, at least 5)
/// as run level with the left table, so both columns end level; one under the other, 5. Each
/// side gets its x, y and width and returns its height. Returns the height.
pub fn beside_list(ui: &mut Ui, min_col: f64, x: f64, y: f64, w: f64, left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64, right: impl FnOnce(&mut Ui, usize, f64, f64, f64) -> f64) -> f64 {
    let (cw, side_by_side) = two_columns(w, min_col);
    let left_h = left(ui, x, y, cw);
    let (rx, ry) = if side_by_side { (x + cw + metrics::COLUMN_SPACE, y) } else if left_h > 0.0 { (x, y + left_h + metrics::SECTION_GAP) } else { (x, y) };
    let count = if side_by_side { rows_level_with(left_h - TABLE_HEAD_H).max(5) } else { 5 };
    let right_h = right(ui, count, rx, ry, cw);
    let bottom = if side_by_side { y + f64::max(left_h, right_h) } else { ry + right_h };
    bottom - y
}

