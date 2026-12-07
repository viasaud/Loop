//! Charts: a chart of tick columns, a strip of trends, and the series a flow chart (two directions,
//! as disk and network) is drawn from.

use super::*;
use crate::ui::widgets::*;
use crate::store::ChartRange;
use crate::ui::chart::{step_chart, time_label, Scale, Series, TimeChart};
use crate::ui::ctx::{Ui, id, Action};
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, role, text, Color, Hue};
use velm_core::history::TimedValue;

/// How many of Velm's ticks, 2 points wide on a 4 point pitch, fit across w.
pub fn tick_count(w: f64) -> usize {
    ((w + 2.0) / 4.0).floor().max(1.0) as usize
}

/// One column of a tick chart: its parts from the bottom up, each a share of the chart's top
/// (0 to 1) and a colour; None where nothing was read.
pub type TickColumn = Option<Vec<(f64, Color)>>;

/// The room over a tick chart's ticks for the figure its top stands for.
pub const TICK_CHART_LABEL: f64 = 18.0;

/// A chart of ticks: a column of Velm's ticks for each of `columns` (as many as `tick_count`
/// gives for w), each a track as tall as the chart, lit from the bottom by its parts. `top` says
/// what the full height stands for, at the right over the ticks. Pointed at, the column under the
/// pointer stays lit and the others step back; returns that column, when it was read. At x, y,
/// w across and h tall, the label's row included.
#[allow(clippy::too_many_arguments)]
pub fn tick_chart(ui: &mut Ui, key: &str, columns: &[TickColumn], top: &str, x: f64, y: f64, w: f64, h: f64) -> Option<usize> {
    // Fainter than a meter's track: a chart is mostly track, and the readings must stand out of it.
    const TRACK: Color = palette::GRAY_3;
    let n = columns.len().max(1);
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let (ty, th) = (y + TICK_CHART_LABEL, h - TICK_CHART_LABEL);
    write(ui, text::META, top, Rect::new(x, y, w, 14.0), Align::Right);
    let area = Rect::new(x, ty, w, th);
    let (hovered, _) = ui.hit(id(key), area, None);
    let _whole = crate::ui::guides::note_whole(Rect::new(left, ty, n as f64 * 4.0 - 2.0, th), "chart");
    let pointed = hovered.then(|| ui.mouse.map(|m| (((m.x - left + 1.0) / 4.0).floor().max(0.0) as usize).min(n - 1))).flatten();
    let pointed = pointed.filter(|&i| columns.get(i).is_some_and(|c| c.is_some()));
    let tick = |i: usize, from: f64, to: f64| Rect::new(left + i as f64 * 4.0, ty + th - to, 2.0, to - from);
    ui.p.fill_rounds(columns.iter().enumerate().filter(|(i, c)| c.is_some() && Some(*i) != pointed).map(|(i, _)| tick(i, 0.0, th)), 1.0, TRACK);
    if let Some(i) = pointed {
        ui.p.fill_round(tick(i, 0.0, th), 1.0, palette::GRAY_6);
    }
    for (i, parts) in columns.iter().enumerate() {
        let Some(parts) = parts else { continue };
        let dim = pointed.is_some_and(|p| p != i);
        let mut at = 0.0;
        for (share, color) in parts {
            if *share <= 0.0 {
                continue;
            }
            let to = (at + (share * th).max(2.0)).min(th);
            if to > at {
                ui.p.fill_round(tick(i, at, to), 1.0, if dim { color.alpha(0.4) } else { *color });
            }
            at = to;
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

/// `marks` under a tick chart drawn by `tick_chart` at x, `chart_y` across w and `chart_h` tall,
/// over the window from `start` to `end`: each a pill along a lane under the ticks from when it
/// began to when it ended (to the chart's right edge while it goes on), a dot where it began, and
/// a hairline from the dot up through the ticks, so the chart shows what was happening then. One
/// that is over is drawn quieter than one going on; pointed at, a mark lights and says its tip.
/// Marks that would touch take lanes of their own. Returns the lanes' height, none without marks.
#[allow(clippy::too_many_arguments)]
pub fn event_lane(ui: &mut Ui, key: &str, marks: &[EventMark], start: f64, end: f64, x: f64, chart_y: f64, w: f64, chart_h: f64) -> f64 {
    let n = tick_count(w);
    let span_w = n as f64 * 4.0 - 2.0;
    let left = x + (w - span_w) / 2.0;
    let x_of = |t: f64| left + ((t - start) / (end - start).max(1.0)).clamp(0.0, 1.0) * span_w;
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
            let b = b.max(a + 6.0).min(left + span_w).max(a);
            let lane = ends.iter().position(|e| a > e + 6.0).unwrap_or_else(|| {
                ends.push(f64::NEG_INFINITY);
                ends.len() - 1
            });
            let lane = lane.min(MOST_LANES - 1);
            ends[lane] = ends[lane].max(b);
            (m, lane, a, b)
        })
        .collect();
    let lanes = ends.len().min(MOST_LANES);
    let top = chart_y + TICK_CHART_LABEL;
    let lane_y = chart_y + chart_h + 4.0;
    for (m, lane, a, b) in placed {
        let mid = (lane_y + lane as f64 * EVENT_LANE + EVENT_LANE / 2.0).round();
        let area = Rect::new(a - 4.0, mid - EVENT_LANE / 2.0, b - a + 8.0, EVENT_LANE);
        let (hover, _) = ui.hit(id(&format!("{key}.{}", m.key)), area, m.click.clone());
        if !m.tip.is_empty() {
            ui.tip(&m.tip);
        }
        let lit = ui.lit(hover);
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
    4.0 + lanes as f64 * EVENT_LANE
}

/// One column of a mirrored tick chart: how far it reaches above its middle line and below it,
/// each a share of the chart's half (0 to 1); None where nothing was read.
pub type MirrorColumn = Option<(f64, f64)>;

/// A chart of ticks for something with two directions (in and out): a column of Velm's ticks for
/// each of `columns`, each a track the chart's height split at a middle line, lit from the line
/// up in `inks.0` and down in `inks.1`. `top` says what either half's full height stands for,
/// at the right over the ticks, and `empty` stands in the middle while no column was read. Pointed at, it behaves as `tick_chart` does and returns the
/// column under the pointer, when it was read. At x, y, w across and h tall, the label's row
/// included.
#[allow(clippy::too_many_arguments)]
pub fn mirror_chart(ui: &mut Ui, key: &str, columns: &[MirrorColumn], inks: (Color, Color), top: &str, empty: &str, x: f64, y: f64, w: f64, h: f64) -> Option<usize> {
    const TRACK: Color = palette::GRAY_3;
    /// The gap between the halves, where the middle line runs.
    const SPLIT: f64 = 4.0;
    let n = columns.len().max(1);
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let ty = y + TICK_CHART_LABEL;
    let half = ((h - TICK_CHART_LABEL - SPLIT) / 2.0).max(1.0);
    let mid = ty + half + SPLIT / 2.0;
    let area = Rect::new(x, ty, w, h - TICK_CHART_LABEL);
    if columns.iter().all(Option::is_none) {
        write(ui, fitted(ui, text::MUTED, empty, w), empty, Rect::new(x, mid - 10.0, w, 20.0), Align::Center);
        return None;
    }
    write(ui, text::META, top, Rect::new(x, y, w, 14.0), Align::Right);
    let (hovered, _) = ui.hit(id(key), area, None);
    let _whole = crate::ui::guides::note_whole(Rect::new(left, ty, n as f64 * 4.0 - 2.0, h - TICK_CHART_LABEL), "chart");
    let pointed = hovered.then(|| ui.mouse.map(|m| (((m.x - left + 1.0) / 4.0).floor().max(0.0) as usize).min(n - 1))).flatten();
    let pointed = pointed.filter(|&i| columns.get(i).is_some_and(|c| c.is_some()));
    // A tick from the middle line out to `reach` of its half, upward or downward.
    let tick = |i: usize, reach: f64, up: bool| {
        let len = reach * half;
        let cx = left + i as f64 * 4.0;
        if up { Rect::new(cx, mid - SPLIT / 2.0 - len, 2.0, len) } else { Rect::new(cx, mid + SPLIT / 2.0, 2.0, len) }
    };
    let read = |i: &usize| columns[*i].is_some() && Some(*i) != pointed;
    ui.p.fill_rounds((0..n).filter(read).flat_map(|i| [tick(i, 1.0, true), tick(i, 1.0, false)]), 1.0, TRACK);
    if let Some(i) = pointed {
        ui.p.fill_rounds([tick(i, 1.0, true), tick(i, 1.0, false)], 1.0, palette::GRAY_6);
    }
    for (i, c) in columns.iter().enumerate() {
        let Some((above, below)) = c else { continue };
        let dim = pointed.is_some_and(|p| p != i);
        for (share, up, ink) in [(*above, true, inks.0), (*below, false, inks.1)] {
            if share > 0.0 {
                // Anything at all reaches one tick's height, so a trickle still shows.
                let reach = share.clamp((2.0 / half).min(1.0), 1.0);
                ui.p.fill_round(tick(i, reach, up), 1.0, if dim { ink.alpha(0.4) } else { ink });
            }
        }
    }
    pointed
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

/// A ruler of fine ticks from one end of a scale to the other, as many as `tick_count` gives for
/// w: each a short tick in the track's gray, but those at `marks` grown to their share of the
/// height and lit in their colour, as a dial's ticks grow by what they stand for. `top` says what
/// the full height stands for, at the right over the ticks; `ends` name the scale's two ends under
/// them. Pointed at, the mark nearest the pointer stays lit and the others step back; returns it.
/// At x, y, w across and h tall, the top's row and the ends' included.
#[allow(clippy::too_many_arguments)]
pub fn tick_ruler(ui: &mut Ui, key: &str, marks: &[RulerMark], top: &str, ends: (&str, &str), x: f64, y: f64, w: f64, h: f64) -> Option<usize> {
    let n = tick_count(w);
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let (ty, th) = (y + TICK_CHART_LABEL, h - TICK_CHART_LABEL - RULER_ENDS);
    write(ui, text::META, top, Rect::new(x, y, w, 14.0), Align::Right);
    let (hovered, _) = ui.hit(id(key), Rect::new(x, ty, w, th), None);
    let _whole = crate::ui::guides::note_whole(Rect::new(left, ty, n as f64 * 4.0 - 2.0, th), "ruler");
    // Each mark's tick; two that fall on one tick add up, the taller one standing for both.
    let mut lit: Vec<Option<(f64, usize)>> = vec![None; n];
    for (i, (at, share, _)) in marks.iter().enumerate() {
        let t = ruler_tick(*at, n);
        lit[t] = Some(match lit[t] {
            Some((sum, j)) => (sum + share, if *share > marks[j].1 { i } else { j }),
            None => (*share, i),
        });
    }
    let pointer = hovered.then(|| ui.mouse.map(|m| ((m.x - left + 1.0) / 4.0).floor())).flatten();
    let pointed = pointer.and_then(|p| lit.iter().enumerate().filter_map(|(t, l)| l.map(|(_, i)| (t, i))).min_by(|a, b| (a.0 as f64 - p).abs().total_cmp(&(b.0 as f64 - p).abs())).map(|(_, i)| i));
    let tick = |t: usize, tall: f64| Rect::new(left + t as f64 * 4.0, ty + th - tall, 2.0, tall);
    ui.p.fill_rounds(lit.iter().enumerate().filter(|(_, l)| l.is_none()).map(|(t, _)| tick(t, TICK_H)), 1.0, TRACK);
    for (t, l) in lit.iter().enumerate() {
        let Some((share, i)) = l else { continue };
        let ink = marks[*i].2;
        let ink = if pointed.is_some_and(|p| p != *i) { ink.alpha(0.4) } else { ink };
        ui.p.fill_round(tick(t, (share.min(1.0) * th).max(TICK_H)), 1.0, ink);
    }
    let ey = ty + th + 10.0;
    write(ui, text::META, ends.0, Rect::new(x, ey, w / 2.0, 14.0), Align::Left);
    write(ui, text::META, ends.1, Rect::new(x + w / 2.0, ey, w / 2.0, 14.0), Align::Right);
    pointed
}

/// The tick of `n` a ruler's mark at `at` (0 to 1) falls on.
fn ruler_tick(at: f64, n: usize) -> usize {
    ((at.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize).min(n - 1)
}

/// A stepped series (each point holding until the next, the last until `end`) as `n` equal
/// columns from `start` to `end`: each the mean of the readings that fall in it, or the reading
/// held over it, and None where nothing was read for longer than the readings' usual gap.
pub fn buckets(points: &[velm_core::history::TimedValue], start: f64, end: f64, n: usize) -> Vec<Option<f64>> {
    let gap = crate::ui::chart::gap_after(points);
    let span = (end - start) / n.max(1) as f64;
    let mut out = Vec::with_capacity(n);
    let mut next = points.partition_point(|p| p.date < start);
    for i in 0..n {
        let (a, b) = (start + i as f64 * span, start + (i + 1) as f64 * span);
        let from = next;
        while next < points.len() && points[next].date < b {
            next += 1;
        }
        let inside = &points[from..next];
        out.push(if !inside.is_empty() {
            Some(inside.iter().map(|p| p.value).sum::<f64>() / inside.len() as f64)
        } else {
            from.checked_sub(1).map(|j| &points[j]).filter(|p| a - p.date <= gap).map(|p| p.value)
        });
    }
    out
}

/// One trend of a strip: its name, its figure now, and the readings it has moved through.
pub struct Trend {
    pub label: String,
    pub value: String,
    pub values: Vec<f64>,
    pub hue: Color,
    /// What fills the chart's height, and the least span it shows.
    pub full: f64,
    pub min_span: f64,
}

pub const TRENDS_H: f64 = 84.0;

/// Trends side by side, edge to edge across a card (inner x and width given) between hairlines,
/// each its name and a step chart that sets its figure at its marker. Returns the height.
pub fn trends(ui: &mut Ui, key: &str, items: &[Trend], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / items.len() as f64;
    for (i, t) in items.iter().enumerate() {
        let cx = left + i as f64 * cw;
        if i > 0 {
            ui.p.vline(cx, y, TRENDS_H, palette::GRAY_4);
        }
        let r = Rect::new(cx + CARD_PAD, y + 10.0, cw - CARD_PAD * 2.0, TRENDS_H - 20.0);
        step_chart(ui, &format!("{key}.{}", t.label), &t.values, &t.value, t.hue, t.full, t.min_span, 60, r);
        write(ui, text::META, &t.label, Rect::new(r.x, r.y, r.w * 0.6, 20.0), Align::Left);
    }
    TRENDS_H
}

/// The line of the Disk and Network pages: everything moving in the hue's first colour, with
/// `over` (what was read, or downloaded) drawn over it in the second, so the band of the first
/// left showing above is `rest` (written, or uploaded). `names` are the two series' names, the
/// total's first. The caller sets the text said over an empty or resting line.
pub fn flow_chart<'a>(key: &'a str, hue: Hue, names: (&str, &str), over: Vec<TimedValue>, rest: &[TimedValue], floor: f64, format: &'a dyn Fn(f64) -> String, range: ChartRange, now: f64) -> TimeChart<'a> {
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
pub fn flow_at(hue: Hue, words: (&str, &str), total: fn(f64, f64) -> String, rate: fn(f64) -> String, range: ChartRange, date: f64, v: &[f64]) -> (String, Color, String) {
    let first = v.get(1).copied().unwrap_or(0.0);
    let second = (v[0] - first).max(0.0);
    (total(first, second), flow_color(hue, first, second), format!("{} · {} {}, {} {}", time_label(date, range.seconds()), words.0, rate(first), words.1, rate(second)))
}

/// The dot of a traffic page: the hue's, or quiet while both directions are idle.
pub fn flow_color(hue: Hue, a: f64, b: f64) -> Color {
    if words::flow_idle(a, b) { role::QUIET } else { hue.main }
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
            let other = b.get(i).filter(|q| q.date == p.date).map_or_else(|| nearest(b, p.date).unwrap_or(0.0), |q| q.value);
            TimedValue { date: p.date, value: p.value + other }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::history::TimedValue;

    fn at(date: f64, value: f64) -> TimedValue {
        TimedValue { date, value }
    }

    #[test]
    fn a_column_is_the_mean_of_its_readings_or_the_one_held_over_it() {
        // Readings every 10 s; columns of 20 s from 0 to 100.
        let points: Vec<TimedValue> = (0..10).map(|i| at(i as f64 * 10.0, i as f64)).collect();
        let b = buckets(&points, 0.0, 100.0, 5);
        assert_eq!(b, vec![Some(0.5), Some(2.5), Some(4.5), Some(6.5), Some(8.5)]);
        // Finer columns than readings: one with none in it holds the reading before.
        let fine = buckets(&points, 0.0, 20.0, 4);
        assert_eq!(fine, vec![Some(0.0), Some(0.0), Some(1.0), Some(1.0)]);
    }

    #[test]
    fn a_long_silence_is_a_gap_not_a_held_reading() {
        // Minutes, then an hour with nothing, then minutes again.
        let mut points: Vec<TimedValue> = (0..5).map(|i| at(i as f64 * 60.0, 0.5)).collect();
        points.extend((0..5).map(|i| at(4000.0 + i as f64 * 60.0, 0.2)));
        let b = buckets(&points, 0.0, 4300.0, 43);
        assert_eq!(b[1], Some(0.5));
        assert_eq!(b[20], None);
        assert_eq!(b[41], Some(0.2));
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
