//! Charts: a chart of tick columns, a strip of trends, and the series a flow chart (two directions,
//! as disk and network) is drawn from.

use super::{fitted, COLUMN_GAP, COLUMN_W, TICK_H, TRACK};
use crate::ui::chart::step_chart;
use crate::ui::ctx::{id, Action, Ui, lit};
use crate::ui::geom::Rect;
use crate::ui::guides::note_whole;
use crate::ui::num::{fl, index};
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text, Color};
use crate::ui::widgets::write;
use velm_core::history::TimedValue;

/// How many of Velm's ticks, 2 points wide on a 4 point pitch, fit across w.
pub fn tick_count(w: f64) -> usize {
    index(((w + 2.0) / 4.0).floor().max(1.0))
}

/// `n` of Velm's ticks side by side, centred across a width: the one geometry every tick chart,
/// meter, ruler and spread shares.
#[derive(Clone, Copy)]
pub struct Ticks {
    pub n: usize,
    pub left: f64,
}

impl Ticks {
    /// `n` ticks centred across w from x.
    pub fn centred(n: usize, x: f64, w: f64) -> Ticks {
        Ticks { n, left: x + (w - (fl(n) * 4.0 - 2.0)) / 2.0 }
    }

    /// As many ticks as fit across w from x.
    pub fn across(x: f64, w: f64) -> Ticks {
        Ticks::centred(tick_count(w), x, w)
    }

    /// How wide they run.
    pub fn span(self) -> f64 {
        fl(self.n) * 4.0 - 2.0
    }

    /// The tick `i`, `h` tall on a baseline at `bottom`.
    pub fn rect(self, i: usize, bottom: f64, h: f64) -> Rect {
        Rect::new(self.left + fl(i) * 4.0, bottom - h, 2.0, h)
    }

    /// The tick under the pointer's x, as a place along the ticks (before clamping to them).
    pub fn place(self, px: f64) -> f64 {
        ((px - self.left + 1.0) / 4.0).floor()
    }

    /// The tick under the pointer's x, the nearest end's beyond them.
    pub fn at(self, px: f64) -> usize {
        index(self.place(px)).min(self.n - 1)
    }
}

/// One column of a tick chart: its parts from the bottom up, each a share of the chart's top
/// (0 to 1) and a colour; None where nothing was read.
pub type TickColumn = Option<Vec<(f64, Color)>>;

/// The room over a tick chart's ticks for the figure its top stands for.
pub const TICK_CHART_LABEL: f64 = 18.0;

/// Fainter than a meter's track: a chart is mostly track, and the readings must stand out of it.
const CHART_TRACK: Color = palette::GRAY_3;

/// A column's parts lit from the bottom, each a share of `extent` and at least 2 points tall,
/// `rect` giving the tick from one height to another; the column steps back when `dim`.
fn light_parts(ui: &Ui, parts: &[(f64, Color)], extent: f64, dim: bool, rect: impl Fn(f64, f64) -> Rect) {
    let mut at = 0.0;
    for &(share, color) in parts.iter().filter(|p| p.0 > 0.0) {
        let to = (at + (share * extent).max(2.0)).min(extent);
        if to > at {
            ui.p.fill_round(rect(at, to), 1.0, if dim { color.alpha(0.4) } else { color });
        }
        at = to;
    }
}

/// A chart of ticks: a column of Velm's ticks for each of `columns` (as many as `tick_count`
/// gives for w), each a track as tall as the chart, lit from the bottom by its parts. `top` says
/// what the full height stands for, at the right over the ticks. Pointed at, the column under the
/// pointer stays lit and the others step back; returns that column, when it was read. In `area`,
/// the label's row included.
pub fn tick_chart(ui: &mut Ui, key: &str, columns: &[TickColumn], top: &str, area: Rect) -> Option<usize> {
    let ticks = Ticks::centred(columns.len().max(1), area.x, area.w);
    let (ty, th) = (area.y + TICK_CHART_LABEL, area.h - TICK_CHART_LABEL);
    write(ui, text::META, top, Rect::new(area.x, area.y, area.w, 14.0), Align::Right);
    let (hovered, _) = ui.hit(id(key), Rect::new(area.x, ty, area.w, th), None);
    let _whole = note_whole(Rect::new(ticks.left, ty, ticks.span(), th), "chart");
    let pointed = ui.mouse.filter(|_| hovered).map(|m| ticks.at(m.x)).filter(|&i| columns.get(i).is_some_and(Option::is_some));
    let tick = |i: usize, from: f64, to: f64| Rect::new(ticks.left + fl(i) * 4.0, ty + th - to, 2.0, to - from);
    ui.p.fill_rounds(columns.iter().enumerate().filter(|(i, c)| c.is_some() && Some(*i) != pointed).map(|(i, _)| tick(i, 0.0, th)), 1.0, CHART_TRACK);
    if let Some(i) = pointed {
        ui.p.fill_round(tick(i, 0.0, th), 1.0, palette::GRAY_6);
    }
    for (i, parts) in columns.iter().enumerate() {
        if let Some(parts) = parts {
            light_parts(ui, parts, th, pointed.is_some_and(|p| p != i), |from, to| tick(i, from, to));
        }
    }
    pointed
}

/// A chart of ticks either side of a middle line, for a figure that moves two ways at once (read
/// and written, received and sent): for each column (as many as `tick_count` gives for w), a
/// tick climbing from the middle by its `up` parts and one hanging from it by its `down` parts,
/// each a share of a half's height (0 to 1) and a colour, on tracks as tall as the halves. The
/// label row over the ticks names the upper half at its left (`upper`) and says what a full half
/// stands for at its right (`top`); the lower half is named in the row under the chart, as
/// `past::axis_named` sets it. Pointed at, the column under the pointer stays lit
/// and the others step back; returns that column, when it was read. In `area`, the label row
/// included. While no column was read, `empty` stands in the middle instead.
pub fn mirror_chart(ui: &mut Ui, key: &str, up: &[TickColumn], down: &[TickColumn], words: [&str; 3], area: Rect) -> Option<usize> {
    /// Between the halves, so a column's two ticks read as two.
    const SPLIT: f64 = 2.0;
    let [upper, top, empty] = words;
    let ticks = Ticks::centred(up.len().max(down.len()).max(1), area.x, area.w);
    let (ty, th) = (area.y + TICK_CHART_LABEL, area.h - TICK_CHART_LABEL);
    let half = ((th - SPLIT) / 2.0).floor();
    let mid = ty + half;
    if !empty.is_empty() && up.iter().chain(down).all(Option::is_none) {
        write(ui, fitted(ui, text::MUTED, empty, area.w), empty, Rect::new(area.x, mid - 10.0, area.w, 20.0), Align::Center);
        return None;
    }
    write(ui, text::META, upper, Rect::new(area.x, area.y, area.w / 2.0, 14.0), Align::Left);
    write(ui, text::META, top, Rect::new(area.x + area.w / 2.0, area.y, area.w / 2.0, 14.0), Align::Right);
    let (hovered, _) = ui.hit(id(key), Rect::new(area.x, ty, area.w, th), None);
    let _whole = note_whole(Rect::new(ticks.left, ty, ticks.span(), half * 2.0 + SPLIT), "chart");
    let read = |i: usize| up.get(i).is_some_and(Option::is_some) || down.get(i).is_some_and(Option::is_some);
    let pointed = ui.mouse.filter(|_| hovered).map(|m| ticks.at(m.x)).filter(|&i| read(i));
    if ui.dry() {
        return pointed;
    }
    // A tick from `from` to `to` points out of the middle, upward or downward.
    let tick = |i: usize, from: f64, to: f64, upward: bool| {
        let cx = ticks.left + fl(i) * 4.0;
        if upward { Rect::new(cx, mid - to, 2.0, to - from) } else { Rect::new(cx, mid + SPLIT + from, 2.0, to - from) }
    };
    for upward in [true, false] {
        ui.p.fill_rounds((0..ticks.n).filter(|&i| read(i) && Some(i) != pointed).map(|i| tick(i, 0.0, half, upward)), 1.0, CHART_TRACK);
        if let Some(i) = pointed {
            ui.p.fill_round(tick(i, 0.0, half, upward), 1.0, palette::GRAY_6);
        }
    }
    for (columns, upward) in [(up, true), (down, false)] {
        for (i, parts) in columns.iter().enumerate() {
            if let Some(parts) = parts {
                light_parts(ui, parts, half, pointed.is_some_and(|p| p != i), |from, to| tick(i, from, to, upward));
            }
        }
    }
    pointed
}

/// Something that happened over a stretch of a chart's time: when it began, when it ended (None
/// while it goes on), its state's colour, what it says on hover and what a click on it does.
pub struct EventMark {
    pub key: String,
    pub from: f64,
    pub to: Option<f64>,
    pub ink: Color,
    pub tip: String,
    pub click: Option<Action>,
}

/// The room one lane of `event_lane` takes under a chart.
pub const EVENT_LANE: f64 = 12.0;

/// The most lanes `event_lane` stacks; marks past them share the last.
const MOST_LANES: usize = 3;

/// `marks` under a tick chart drawn by `tick_chart` in `chart`, over the window from `start` to
/// `end`: each a pill along a lane under the ticks from when it began to when it ended (to the
/// chart's right edge while it goes on), a dot where it began, and a hairline from the dot up
/// through the ticks, so the chart shows what was happening then. One that is over is drawn
/// quieter than one going on; pointed at, a mark lights and says its tip. Marks that would touch
/// take lanes of their own. Returns the lanes' height, none without marks.
pub fn event_lane(ui: &mut Ui, key: &str, marks: &[EventMark], (start, end): (f64, f64), chart: Rect) -> f64 {
    let ticks = Ticks::across(chart.x, chart.w);
    let span_w = ticks.span();
    let x_of = |t: f64| ticks.left + ((t - start) / (end - start).max(1.0)).clamp(0.0, 1.0) * span_w;
    let mut order: Vec<&EventMark> = marks.iter().filter(|m| m.to.is_none_or(|t| t >= start) && m.from <= end).collect();
    if order.is_empty() {
        return 0.0;
    }
    order.sort_by(|a, b| a.from.total_cmp(&b.from));
    // Each mark in the first lane it leaves a gap in.
    let mut ends: Vec<f64> = Vec::new();
    let placed: Vec<(&EventMark, usize, f64, f64)> = order
        .into_iter()
        .map(|m| {
            let (a, b) = (x_of(m.from), x_of(m.to.unwrap_or(end)));
            let b = b.max(a + 6.0).min(ticks.left + span_w).max(a);
            let lane = ends.iter().position(|e| a > e + 6.0).unwrap_or(ends.len()).min(MOST_LANES - 1);
            match ends.get_mut(lane) {
                Some(e) => *e = e.max(b),
                None => ends.push(b),
            }
            (m, lane, a, b)
        })
        .collect();
    let top = chart.y + TICK_CHART_LABEL;
    let lane_y = chart.max_y() + 4.0;
    for (m, lane, a, b) in placed {
        let mid = (lane_y + fl(lane) * EVENT_LANE + EVENT_LANE / 2.0).round();
        let area = Rect::new(a - 4.0, mid - EVENT_LANE / 2.0, b - a + 8.0, EVENT_LANE);
        let (hover, _) = ui.hit(id(&format!("{key}.{}", m.key)), area, m.click.clone());
        if !m.tip.is_empty() {
            ui.tip(&m.tip);
        }
        let lit = lit(hover);
        let rest = if m.to.is_none() { 1.0 } else { 0.5 };
        let ink = m.ink.alpha(rest + (1.0 - rest) * lit);
        if ui.dry() {
            continue;
        }
        let began = m.from >= start;
        if began {
            ui.p.vline(a, top, mid - top, m.ink.alpha(0.25 + 0.5 * lit));
        }
        ui.p.fill_round(Rect::new(a, mid - 1.5, b - a, 3.0), 1.5, ink);
        if began {
            ui.p.fill_round(Rect::new(a - 3.0, mid - 3.0, 6.0, 6.0), 3.0, ink);
        }
    }
    4.0 + fl(ends.len().min(MOST_LANES)) * EVENT_LANE
}

/// The top a chart of rates goes to, so its label reads round in the unit it is shown in: the
/// first 1, 2 or 5 of a unit's tens at or over `peak` (bytes a second), and never under `floor`.
/// `factor` and `base` give the unit, as bytes (1, 1024) or bits (8, 1000).
pub fn rate_top(peak: f64, floor: f64, factor: f64, base: f64) -> f64 {
    let value = peak.max(floor) * factor;
    let mut unit = 1.0;
    while value / unit >= 1000.0 {
        unit *= base;
    }
    let n = value / unit;
    let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0].into_iter().find(|s| n <= *s + 1e-9).unwrap_or(1000.0);
    step * unit / factor
}

/// One mark on a tick ruler: where it stands along the scale (0 to 1), its height as a share of
/// the ruler's top (0 to 1), and its colour.
pub type RulerMark = (f64, f64, Color);

/// The room under a tick ruler's ticks for the names of its ends.
pub const RULER_ENDS: f64 = 26.0;

/// What stands on one tick of a ruler: the marks' shares added, and the tallest mark's index.
struct Standing {
    sum: f64,
    mark: usize,
    top: f64,
}

/// A ruler of fine ticks from one end of a scale to the other, as many as `tick_count` gives for
/// w: each a short tick in the track's gray, but those at `marks` grown to their share of the
/// height and lit in their colour, as a dial's ticks grow by what they stand for. `top` says what
/// the full height stands for, at the right over the ticks; `ends` name the scale's two ends under
/// them. Pointed at, the mark nearest the pointer stays lit and the others step back; returns it.
/// In `area`, the top's row and the ends' included.
pub fn tick_ruler(ui: &mut Ui, key: &str, marks: &[RulerMark], top: &str, ends: (&str, &str), area: Rect) -> Option<usize> {
    let ticks = Ticks::across(area.x, area.w);
    let (ty, th) = (area.y + TICK_CHART_LABEL, area.h - TICK_CHART_LABEL - RULER_ENDS);
    write(ui, text::META, top, Rect::new(area.x, area.y, area.w, 14.0), Align::Right);
    let (hovered, _) = ui.hit(id(key), Rect::new(area.x, ty, area.w, th), None);
    let _whole = note_whole(Rect::new(ticks.left, ty, ticks.span(), th), "ruler");
    // Each mark's tick; two that fall on one tick add up, the taller one standing for both.
    let mut standing: Vec<Option<Standing>> = (0..ticks.n).map(|_| None).collect();
    for (mark, &(at, share, _)) in marks.iter().enumerate() {
        if let Some(slot) = standing.get_mut(ruler_tick(at, ticks.n)) {
            *slot = Some(match slot.take() {
                Some(s) if share <= s.top => Standing { sum: s.sum + share, ..s },
                Some(s) => Standing { sum: s.sum + share, mark, top: share },
                None => Standing { sum: share, mark, top: share },
            });
        }
    }
    let pointed = ui.mouse.filter(|_| hovered).and_then(|m| {
        let p = ticks.place(m.x);
        let near = |t: usize| (fl(t) - p).abs();
        (0..ticks.n).filter(|&t| standing.get(t).is_some_and(Option::is_some)).min_by(|&a, &b| near(a).total_cmp(&near(b))).and_then(|t| standing.get(t)?.as_ref().map(|s| s.mark))
    });
    let tick = |t: usize, tall: f64| ticks.rect(t, ty + th, tall);
    ui.p.fill_rounds(standing.iter().enumerate().filter(|(_, s)| s.is_none()).map(|(t, _)| tick(t, TICK_H)), 1.0, TRACK);
    for (t, s) in standing.iter().enumerate() {
        let Some(s) = s else { continue };
        let ink = marks.get(s.mark).map_or(TRACK, |m| m.2);
        let ink = if pointed.is_some_and(|p| p != s.mark) { ink.alpha(0.4) } else { ink };
        ui.p.fill_round(tick(t, (s.sum.min(1.0) * th).max(TICK_H)), 1.0, ink);
    }
    let ey = ty + th + 10.0;
    write(ui, text::META, ends.0, Rect::new(area.x, ey, area.w / 2.0, 14.0), Align::Left);
    write(ui, text::META, ends.1, Rect::new(area.x + area.w / 2.0, ey, area.w / 2.0, 14.0), Align::Right);
    pointed
}

/// The tick of `n` a ruler's mark at `at` (0 to 1) falls on.
fn ruler_tick(at: f64, n: usize) -> usize {
    index((at.clamp(0.0, 1.0) * fl(n - 1)).round()).min(n - 1)
}

/// A stepped series (each point holding until the next, the last until `end`) as `n` equal
/// columns from `start` to `end`: each the mean of the readings that fall in it, or the reading
/// held over it, and None where nothing was read for longer than the readings' usual gap.
pub fn buckets(points: &[TimedValue], start: f64, end: f64, n: usize) -> Vec<Option<f64>> {
    let gap = crate::ui::chart::gap_after(points);
    let span = (end - start) / fl(n.max(1));
    let (before, mut rest) = points.split_at(points.partition_point(|p| p.date < start));
    let mut held = before.last();
    (0..n)
        .map(|i| {
            let (a, b) = (start + fl(i) * span, start + fl(i + 1) * span);
            let (inside, after) = rest.split_at(rest.partition_point(|p| p.date < b));
            rest = after;
            let value = if inside.is_empty() { held.filter(|p| a - p.date <= gap).map(|p| p.value) } else { Some(inside.iter().map(|p| p.value).sum::<f64>() / fl(inside.len())) };
            held = inside.last().or(held);
            value
        })
        .collect()
}

/// One trend: the readings it has moved through. Named for its key.
pub struct Trend {
    pub label: String,
    pub values: Vec<f64>,
    pub hue: Color,
    /// What fills the chart's height, and the least span it shows.
    pub full: f64,
    pub min_span: f64,
}

/// The height of a band of trends.
pub const TRENDS_H: f64 = 84.0;

/// Trends as step charts, each under the figure column it charts (the columns of a list that
/// start at `cols_x`), `h` tall from `y`. The row above carries their figures, so they don't.
pub fn trends(ui: &mut Ui, key: &str, items: &[Trend], cols_x: f64, y: f64, h: f64) {
    for (i, t) in items.iter().enumerate() {
        let r = Rect::new(cols_x + fl(i) * (COLUMN_W + COLUMN_GAP), y + 12.0, COLUMN_W, h - 24.0);
        step_chart(ui, &format!("{key}.{}", t.label), &t.values, "", t.hue, t.full, t.min_span, 60, r);
    }
}

/// The steps of a stepped line that show after `start`: each point holds until the next, so one
/// before `start` shows when the next comes after it.
pub fn shown_steps(points: &[TimedValue], start: f64) -> impl Iterator<Item = (usize, &TimedValue)> {
    points.iter().enumerate().filter(move |(i, p)| p.date >= start || points.get(i + 1).is_some_and(|n| n.date > start))
}

/// A stepped line's tallest step on show.
pub fn held_peak(points: &[TimedValue], start: f64) -> Option<TimedValue> {
    shown_steps(points, start).map(|(_, p)| *p).max_by(|a, b| a.value.total_cmp(&b.value))
}

/// The value of a series at a moment: the reading nearest it, if it has any.
pub fn nearest(points: &[TimedValue], date: f64) -> Option<f64> {
    points.iter().min_by(|a, b| (a.date - date).abs().total_cmp(&(b.date - date).abs())).map(|p| p.value)
}

/// Two series added reading by reading, each of the first's readings matched with the second's
/// nearest.
pub fn sum_series(a: &[TimedValue], b: &[TimedValue]) -> Vec<TimedValue> {
    a.iter()
        .enumerate()
        .map(|(i, p)| {
            let other = b.get(i).filter(|q| q.date.total_cmp(&p.date).is_eq()).map_or_else(|| nearest(b, p.date).unwrap_or(0.0), |q| q.value);
            TimedValue { date: p.date, value: p.value + other }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::even_columns;
    use velm_core::history::TimedValue;

    fn at(date: f64, value: f64) -> TimedValue {
        TimedValue { date, value }
    }

    #[test]
    fn a_column_is_the_mean_of_its_readings_or_the_one_held_over_it() {
        // Readings every 10 s; columns of 20 s from 0 to 100.
        let points: Vec<TimedValue> = (0..10).map(|i| at(f64::from(i) * 10.0, f64::from(i))).collect();
        let b = buckets(&points, 0.0, 100.0, 5);
        assert_eq!(b, vec![Some(0.5), Some(2.5), Some(4.5), Some(6.5), Some(8.5)]);
        // Finer columns than readings: one with none in it holds the reading before.
        let fine = buckets(&points, 0.0, 20.0, 4);
        assert_eq!(fine, vec![Some(0.0), Some(0.0), Some(1.0), Some(1.0)]);
    }

    #[test]
    fn a_long_silence_is_a_gap_not_a_held_reading() {
        // Minutes, then an hour with nothing, then minutes again.
        let mut points: Vec<TimedValue> = (0..5).map(|i| at(f64::from(i) * 60.0, 0.5)).collect();
        points.extend((0..5).map(|i| at(4000.0 + f64::from(i) * 60.0, 0.2)));
        let b = buckets(&points, 0.0, 4300.0, 43);
        assert_eq!([b.get(1), b.get(20), b.get(41)], [Some(&Some(0.5)), Some(&None), Some(&Some(0.2))]);
        // Before the first reading there is nothing to hold.
        assert_eq!(buckets(&points, -1000.0, 0.0, 2), vec![None, None]);
    }

    #[test]
    fn an_even_grid_fills_its_rows_alike() {
        assert_eq!(even_columns(5, 612.0, 96.0), 5);
        assert_eq!(even_columns(8, 612.0, 96.0), 4);
        assert_eq!(even_columns(12, 612.0, 96.0), 6);
        assert_eq!(even_columns(5, 300.0, 96.0), 3);
        assert_eq!(even_columns(0, 300.0, 96.0), 1);
        // Rows that fill alike win over the fewest rows, while they keep half the columns.
        assert_eq!(even_columns(8, 420.0, 128.0), 2);
        assert_eq!(even_columns(10, 530.0, 128.0), 2);
        assert_eq!(even_columns(7, 612.0, 96.0), 4);
    }

    #[test]
    fn a_rulers_ends_fall_on_its_first_and_last_ticks() {
        assert_eq!(ruler_tick(0.0, 150), 0);
        assert_eq!(ruler_tick(1.0, 150), 149);
        assert_eq!(ruler_tick(0.5, 151), 75);
        // Past the scale, a mark stays on the ruler.
        assert_eq!(ruler_tick(1.4, 150), 149);
        assert_eq!(ruler_tick(-0.1, 150), 0);
    }

    #[test]
    fn ticks_fit_on_their_pitch() {
        assert_eq!(tick_count(2.0), 1);
        assert_eq!(tick_count(6.0), 2);
        assert_eq!(tick_count(612.0), 153);
    }
}

#[cfg(test)]
mod flow_tests {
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
}
