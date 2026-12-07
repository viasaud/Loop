//! The top of a hardware page: its name and range tabs, one big figure over its chart with
//! supporting figures beside it, and the busiest apps under it.

use super::*;
use crate::ui::widgets::*;
use crate::app::App;
use crate::store::{ChartRange, AppMetric, Store};
use crate::ui::chart::{TimeChart, time_weighted};
use crate::ui::ctx::{Ui, action, id};
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, baseline, cap_height, line_height, Truncate, self};
use crate::ui::theme::{palette, metrics, role, size, Color, Typo};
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
        let when = peak.as_ref().map(|p| format!(", reached at {}", fmt::when(p.date, st.snapshot.date))).unwrap_or_default();
        Stat::new("Peak", peak.map_or("—".into(), |p| f(p.value)), format!("Highest reading {}{when}", span(st, range, "in")))
    }

    /// A reading's highest and its average over the range, side by side.
    pub fn peak_average(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> [Stat; 2] {
        [Stat::peak(st, key, range, &f), Stat::average(st, key, range, &f)]
    }

    /// A reading's average over the range, by how long each value held.
    pub fn average(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let value = time_weighted(&st.series(key, range, usize::MAX)).map_or("—".into(), |t| f(t.0));
        let mut over = span(st, range, "over");
        over[..1].make_ascii_uppercase();
        Stat::new("Average", value, format!("{over}, weighted by time"))
    }
}

/// A share of the whole (0 to 1) as the pages write it.
pub fn share_text(fraction: f64) -> String {
    percent_text(fraction * 100.0)
}

/// What `lead` reads out for a page whose figure is one share of a whole, the line's value
/// (0 to 1) as `share_text` says it: a reading under the pointer is drawn in `color` of its value
/// with `moment`'s caption (given its time and value), the latest in `latest`'s colour, value and
/// caption (the caption made only when it is shown).
pub fn share_read<'a>(
    color: impl Fn(f64) -> Color + 'a,
    moment: impl Fn(f64, f64) -> String + 'a,
    latest: f64,
    latest_caption: impl Fn() -> String + 'a,
) -> impl Fn(Option<(f64, &[f64])>) -> (String, Color, String) + 'a {
    move |reading| match reading {
        Some((date, v)) => (share_text(v[0]), color(v[0]), moment(date, v[0])),
        None => (share_text(latest), color(latest), latest_caption()),
    }
}

/// The stretch a figure covers, in words: "since 07:46:31" while the range reaches back before
/// Velm started, else "in the last 5 minutes" (`preposition` "in") or "over the last hour".
pub fn span(st: &Store, range: ChartRange, preposition: &str) -> String {
    let label = st.span_label(range);
    match label.strip_prefix("in ") {
        Some(rest) => format!("{preposition} {rest}"),
        None => label,
    }
}

/// The top of a hardware page, the Overview's way: the page's name and the range tabs, then one
/// big figure, in its reading's colour, over a caption, a few supporting figures on the right, and the
/// figure's stepped line over the range. `read` turns the reading under the pointer (its time
/// and each series' value), or the latest when nothing is pointed at, into the figure, its colour
/// and the caption. Its ranges run from the last minute to as far back as the history is
/// kept.
/// Returns the height, with the gap under it, and the moment under the pointer when the line is
/// pointed at.
pub fn lead(ui: &mut Ui, st: &Store, page: Page, chart: TimeChart, stats: &[Stat], read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String), x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let (h, moment) = lead_over(ui, page, &st.page_ranges(page), st.chart_range(page), chart, stats, read, x, y, w);
    (h + metrics::LEAD_GAP, moment)
}

/// `lead`, over ranges of the page's own choosing, with the chart drawn as it comes.
pub fn lead_over(
    ui: &mut Ui,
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
    let mut cy = y + page_header(ui, crate::store::page_title(page), x, y, w, |ui, right, ty| {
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

    let (value, color, caption) = read(reading.as_ref().map(|(date, values)| (*date, values.as_slice())));
    headline(ui, head_y, &value, color, &caption, stats, x, w);
    (cy - y, reading.map(|r| r.0))
}

/// The headline over a hardware page's line: the big figure in its reading's colour, the caption
/// under it, and the supporting figures at the far right, their figures on the caption's
/// baseline. `head_y` is its top; its height is `line_height(FIGURE) + line_height(CAPTION)`.
pub fn headline(ui: &mut Ui, head_y: f64, value: &str, color: Color, caption: &str, stats: &[Stat], x: f64, w: f64) {
    let dh = line_height(FIGURE);
    // The figure is drawn in its reading's colour, the line's, so it reads as the line's key: its
    // state's colour, yellow or red past a threshold. Idle, the quiet gray would be too faint for
    // a figure, so it takes secondary text's.
    let ink = if color == role::QUIET { palette::GRAY_9 } else { color };
    let mid = ((head_y + baseline(FIGURE) - cap_height(FIGURE) / 2.0) * 2.0).round() / 2.0;
    // Its ink starts where the caption's does: at 48 points the first digit's side bearing
    // would otherwise set the figure two and a half points in from the line under it.
    let caption_ink = x + crate::ui::paint::ink_inset(caption, CAPTION);
    ui.p.text_in_inked(value, FIGURE, ink, Rect::new(x, mid - dh / 2.0, w, dh), caption_ink, Truncate::Tail);
    ui.p.text(caption, CAPTION, palette::GRAY_9, x, head_y + dh);

    // The supporting figures, on the right, their figures on the caption's baseline; the last
    // listed at the far right.
    let caption_baseline = head_y + dh + baseline(CAPTION);
    let mut sx = x + w;
    for s in stats.iter().rev() {
        sx -= side_stat(ui, s.label, &s.value, s.tip.as_deref(), sx, caption_baseline) + size::GAP_DOUBLE;
    }
}

/// A hardware page's headline figure (`heading-48`) and the line under it
/// (`label-14`).
const FIGURE: Typo = Typo::HEADING_48;

const CAPTION: Typo = Typo::LABEL_14;

/// Below a hardware page's line: a table of its own, then the apps using the most of it under it.
/// `left` draws the table at (x, y) across a width and returns its height (none, for no table). Over a range of
/// hours or days the apps are those that used the most over it, or in the minute at `moment`.
pub fn top_apps_under(
    app: &App,
    ui: &mut Ui,
    metric: AppMetric,
    column: &str,
    range: ChartRange,
    moment: Option<f64>,
    x: f64,
    y: f64,
    w: f64,
    left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64,
) -> f64 {
    let key = &format!("top.{metric:?}");
    list_under(ui, x, y, w, left, |ui, x, y, w| {
        if !range.is_live() && past::has_usage(metric) {
            past::range_apps(app, ui, key, metric, range, moment, TOP_ROWS, x, y, w)
        } else {
            let h = table_head(ui, "Top apps", Some(column), x, y, w);
            h + app_list(app, ui, key, metric, TOP_ROWS, x, y + h, w)
        }
    })
}

/// How many apps the list under a table shows.
pub const TOP_ROWS: usize = 5;

/// A table with a list under it: the list's `TOP_ROWS` rows. `left` and `right` each get their x,
/// y and width and return their height (`left` none, for no table). Returns the height.
pub fn list_under(ui: &mut Ui, x: f64, y: f64, w: f64, left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64, right: impl FnOnce(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let left_h = left(ui, x, y, w);
    let ry = if left_h > 0.0 { y + left_h + metrics::SECTION_GAP } else { y };
    ry + right(ui, x, ry, w) - y
}

/// A supporting figure for the headline row: its name (`label-14`, secondary) over the figure
/// (`heading-24`), right-aligned to `x_right`, the figure standing on `baseline` and the name on
/// its own baseline the two lines' pitch above. Returns its width.
pub fn side_stat(ui: &mut Ui, label: &str, value: &str, tip: Option<&str>, x_right: f64, baseline: f64) -> f64 {
    let w = ui.p.text_width(label, STAT_LABEL).max(ui.p.text_width(value, STAT_VALUE));
    // As two lines stack: the name's line, a unit's gap, the figure's line.
    let pitch = line_height(STAT_LABEL) + size::UNIT + paint::baseline(STAT_VALUE) - paint::baseline(STAT_LABEL);
    let label_baseline = baseline - pitch;
    let column = Rect::new(x_right - w, label_baseline, w, 0.0);
    ui.p.text_at_baseline(label, STAT_LABEL, palette::GRAY_9, column, label_baseline, Align::Right, Truncate::Tail);
    ui.p.text_at_baseline(value, STAT_VALUE, palette::GRAY_10, column, baseline, Align::Right, Truncate::Tail);
    if let Some(t) = tip {
        let top = label_baseline - paint::baseline(STAT_LABEL);
        let bottom = baseline - paint::baseline(STAT_VALUE) + line_height(STAT_VALUE);
        ui.hit(id(&format!("stat.{label}")), Rect::new(x_right - w, top, w, bottom - top), None);
        ui.tip(t);
    }
    w
}

/// A supporting figure's name and value: the same pair as an Overview tile's.
const STAT_LABEL: Typo = Typo::LABEL_14;

const STAT_VALUE: Typo = Typo::HEADING_24;

/// The range choices, as the same Geist switch Settings uses for a choice, ending at `x_right`.
/// Returns its width.
pub fn range_tabs(ui: &mut Ui, page: Page, ranges: &[ChartRange], x_right: f64, y: f64, current: ChartRange) -> f64 {
    let labels: Vec<String> = ranges.iter().map(|r| r.raw().to_string()).collect();
    let selected = ranges.iter().position(|r| *r == current).unwrap_or(0);
    let ranges = ranges.to_vec();
    segments_at_right(ui, &format!("tabs.{}", page.raw()), x_right, y + size::SMALL / 2.0, &labels, selected, move |i| {
        let range = ranges[i];
        action(move |app: &mut App| {
            app.store.ranges.insert(page, range);
        })
    })
}
