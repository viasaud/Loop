//! Meters: a row of ticks lit to a share, a strip of ticks split into parts, a stack of shares, a
//! ladder, and a figure with its meter.

use super::{is_idle, tick_count, Figure, figure_width, draw_figure};
use crate::ui::chart::load_color;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, line_height, Truncate};
use crate::ui::theme::{palette, size, Color, Typo};

pub const TICKS: usize = 16;

/// A tick's height: the capitals of the `label-14` figure beside it, so a row's meter and figure
/// share one top and one baseline.
pub const TICK_H: f64 = 10.0;

pub const METER_W: f64 = TICKS as f64 * 2.0 + (TICKS - 1) as f64 * 2.0;

/// Room for a figure: a share ("100.00%") or a rate ("816 KB/s") at `label-14`.
pub const VALUE_W: f64 = 68.0;

pub const METER_GAP: f64 = size::GAP_QUARTER;

pub const COLUMN_W: f64 = METER_W + METER_GAP + VALUE_W;

pub const COLUMN_GAP: f64 = size::GAP;

/// The colour of a meter's unlit ticks: the line gray a meter's empty track is left in.
pub const TRACK: Color = palette::GRAY_4;

/// A meter of discrete ticks: as many lit as the share they stand for.
pub fn tick_meter(ui: &Ui, fraction: f64, color: Color, x: f64, cy: f64, alpha: f64) {
    let lit = if fraction <= 0.0 { 0 } else { (fraction.min(1.0) * TICKS as f64).ceil() as usize }.min(TICKS);
    let tick = |i: usize| Rect::new(x + i as f64 * 4.0, cy - TICK_H / 2.0, 2.0, TICK_H);
    let _whole = crate::ui::guides::note_whole(Rect::new(x, cy - TICK_H / 2.0, METER_W, TICK_H), "meter");
    ui.p.fill_rounds((0..lit).map(tick), 1.0, color.alpha(alpha));
    ui.p.fill_rounds((lit..TICKS).map(tick), 1.0, TRACK.alpha(alpha));
}

/// One of an app's figures as a list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct MeterFigure {
    pub text: String,
    pub fraction: f64,
    pub active: bool,
    pub color: Color,
}

impl MeterFigure {
    /// A share of a whole (`fraction`, 0 to 1) as a load: quiet when it reads as nothing, else lit
    /// to its share in `normal`'s hue, turning yellow then red past the load thresholds.
    pub fn load(text: String, fraction: f64, normal: Color) -> MeterFigure {
        let idle = is_idle(fraction * 100.0);
        MeterFigure { text, fraction: if idle { 0.0 } else { fraction }, active: !idle, color: load_color(normal, fraction) }
    }
}

/// A figure's column: its share, then its tick meter. The share is right-aligned against the
/// meter, so a short figure sits a fixed gap from its own meter and the room it doesn't use falls
/// at the column's left, not between the two. An idle figure is gray 8, the step for what
/// has nothing to show, beside a dimmed meter.
pub fn figure_cell(ui: &Ui, f: &MeterFigure, x: f64, cy: f64, typo: Typo) {
    let h = line_height(typo);
    ui.p.text_in(&f.text, typo, if f.active { palette::GRAY_10 } else { palette::GRAY_8 }, Rect::new(x, cy - h / 2.0, VALUE_W, h), Align::Right, Truncate::Tail);
    tick_meter(ui, f.fraction, f.color, x + VALUE_W + METER_GAP, cy, if f.active { 1.0 } else { 0.35 });
}

/// A bar `h` points tall with round ends in gray 4, filled from the left by `parts` (a share of
/// 100 and a colour each). At x, y across w.
pub fn stack(ui: &Ui, x: f64, y: f64, w: f64, h: f64, parts: &[(f64, Color)]) {
    use {TICK_H, TRACK};
    // Velm's meter: ticks 2 pt wide on a 4 pt pitch, as tall as a row meter's, centred where a
    // bar of height h would sit. Each part lights its share of them, at least one if it has any.
    let n = ((w + 2.0) / 4.0).floor().max(1.0) as usize;
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let top = y + h / 2.0 - TICK_H / 2.0;
    let _whole = crate::ui::guides::note_whole(Rect::new(left, top, n as f64 * 4.0 - 2.0, TICK_H), "meter");
    let tick = |i: usize| Rect::new(left + i as f64 * 4.0, top, 2.0, TICK_H);
    let mut at = 0usize;
    let mut sum = 0.0;
    for (v, color) in parts {
        if *v <= 0.0 {
            continue;
        }
        sum += v;
        let end = ((sum / 100.0 * n as f64).round() as usize).max(at + 1).min(n);
        ui.p.fill_rounds((at..end).map(tick), 1.0, *color);
        at = end;
    }
    ui.p.fill_rounds((at..n).map(tick), 1.0, TRACK);
}

/// A day, or any stretch, as one row of Velm's ticks, `h` tall: each tick a slice of `slots`
/// (resampled to the ticks that fit across w), lit in `ink` where its slot is set and the track
/// where it isn't. At x, y; returns where the ticks start and how wide they run, for an axis
/// under them.
pub fn tick_strip(ui: &Ui, slots: &[bool], ink: Color, x: f64, y: f64, w: f64, h: f64) -> (f64, f64) {
    let n = ((w + 2.0) / 4.0).floor().max(1.0) as usize;
    let span = n as f64 * 4.0 - 2.0;
    let left = x + (w - span) / 2.0;
    let lit = |i: usize| !slots.is_empty() && slots[((i as f64 + 0.5) / n as f64 * slots.len() as f64) as usize];
    let tick = |i: usize| Rect::new(left + i as f64 * 4.0, y, 2.0, h);
    ui.p.fill_rounds((0..n).filter(|&i| lit(i)).map(tick), 1.0, ink);
    ui.p.fill_rounds((0..n).filter(|&i| !lit(i)).map(tick), 1.0, TRACK);
    (left, span)
}

/// One step of `segments`: a pill this wide.
pub const SEGMENT_W: f64 = 14.0;

/// How far a job of `n` steps has got: a pill a step side by side, the first `done` lit in `ink`,
/// the rest in gray 5. Drawn ending at `right`, centred on `mid`. Returns its width.
pub fn segments(ui: &Ui, n: usize, done: usize, ink: Color, right: f64, mid: f64) -> f64 {
    let gap = 3.0;
    let w = n as f64 * (SEGMENT_W + gap) - gap;
    for i in 0..n {
        let r = Rect::new(right - w + i as f64 * (SEGMENT_W + gap), mid - 2.0, SEGMENT_W, 4.0);
        ui.p.fill_round(r, 2.0, if i < done { ink } else { palette::GRAY_5 });
    }
    w.max(0.0)
}

/// A ladder of ten steps, 8 by 2 points with two between, climbing from `y_bottom`, `filled` of them
/// in `ink` and the rest in gray 5. Its height is `LADDER_H`.
pub fn ladder(ui: &Ui, x: f64, y_bottom: f64, filled: usize, ink: Color) {
    for i in 0..10 {
        let r = Rect::new(x, y_bottom - 2.0 - i as f64 * 4.0, 8.0, 2.0);
        ui.p.fill_round(r, 1.0, if i < filled { ink } else { palette::GRAY_5 });
    }
}

// MARK: Spread

/// A spread's height: its tallest tick, the needle's.
pub const SPREAD_H: f64 = 18.0;

/// Readings on one scale, as a ruler of Velm's ticks (2 points wide on a 4 point pitch) from
/// `scale.0` at the left to `scale.1` at the right, rising from a baseline at `bottom`. Every
/// tick is a short track; a tick a reading falls on stands up, taller the more readings share it,
/// lit in `ink` of the highest of them; the `needle` reading's tick stands the full `SPREAD_H`.
/// Pointed at, the nearest lit tick stays lit, the others step back, and `tip` (given the span
/// of the scale that tick covers) says what is on it; a click does `click`. `tinted` lightens the
/// track for a spread on a row's hover tint. Returns the tick
/// pointed at.
#[allow(clippy::too_many_arguments)]
pub fn tick_spread(ui: &mut Ui, key: &str, values: &[f64], scale: (f64, f64), needle: Option<f64>, ink: &dyn Fn(f64) -> Color, tip: &dyn Fn(f64, f64) -> String, click: Option<crate::ui::ctx::Action>, tinted: bool, x: f64, bottom: f64, w: f64) -> Option<usize> {
    let n = tick_count(w);
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let (lo, hi) = (scale.0, scale.1.max(scale.0 + 1e-9));
    let step = (hi - lo) / n as f64;
    let bin = |v: f64| (((v - lo) / step).floor().max(0.0) as usize).min(n - 1);
    // Each tick's count and the highest reading on it.
    let mut ticks: Vec<(usize, f64)> = vec![(0, f64::NEG_INFINITY); n];
    for &v in values.iter().filter(|v| v.is_finite()) {
        let t = &mut ticks[bin(v)];
        *t = (t.0 + 1, t.1.max(v));
    }
    let lead = needle.filter(|v| v.is_finite()).map(bin);
    let area = Rect::new(left - 2.0, bottom - SPREAD_H - 4.0, n as f64 * 4.0 + 2.0, SPREAD_H + 8.0);
    let _whole = crate::ui::guides::note_whole(Rect::new(left, bottom - SPREAD_H, n as f64 * 4.0 - 2.0, SPREAD_H), "spread");
    let (hovered, _) = ui.hit(crate::ui::ctx::id(key), area, click);
    // The lit tick nearest the pointer, within a few ticks of it.
    let pointed = hovered
        .then_some(ui.mouse)
        .flatten()
        .and_then(|m| {
            let at = ((m.x - left + 1.0) / 4.0).floor();
            (0..n).filter(|&i| ticks[i].0 > 0).min_by(|a, b| (*a as f64 - at).abs().total_cmp(&(*b as f64 - at).abs())).filter(|&i| (i as f64 - at).abs() <= 3.0)
        });
    let tick = |i: usize, h: f64| Rect::new(left + i as f64 * 4.0, bottom - h, 2.0, h);
    // On a row's hover tint, the track a step lighter, so it stays in sight.
    ui.p.fill_rounds((0..n).filter(|&i| ticks[i].0 == 0).map(|i| tick(i, 4.0)), 1.0, if tinted { palette::GRAY_5 } else { TRACK });
    for (i, &(count, top)) in ticks.iter().enumerate().filter(|(_, t)| t.0 > 0) {
        let h = if lead == Some(i) { SPREAD_H } else { (6.0 + 2.0 * count as f64).min(SPREAD_H - 4.0) };
        let dim = pointed.is_some_and(|p| p != i);
        let color = ink(top);
        ui.p.fill_round(tick(i, h), 1.0, if dim { color.alpha(0.4) } else { color });
    }
    if let Some(i) = pointed {
        let from = lo + i as f64 * step;
        ui.tip(&tip(from, from + step));
    }
    pointed
}

/// Names along a spread's scale, under its baseline at `y`: each at its share of the way across
/// (0 to 1), the first set from the left edge, the last ending at the right, the rest centred.
pub fn spread_scale(ui: &Ui, marks: &[(f64, String)], x: f64, y: f64, w: f64) {
    let n = tick_count(w);
    let (left, span) = (x + (w - (n as f64 * 4.0 - 2.0)) / 2.0, n as f64 * 4.0 - 2.0);
    let _mute = crate::ui::guides::mute();
    for (i, (at, label)) in marks.iter().enumerate() {
        let mx = left + at.clamp(0.0, 1.0) * span;
        let lw = ui.p.text_width(label, crate::ui::theme::text::META.typo);
        let lx = match i {
            0 => mx,
            _ if i + 1 == marks.len() => mx - lw,
            _ => mx - lw / 2.0,
        };
        crate::ui::widgets::write(ui, crate::ui::theme::text::META, label, Rect::new(lx, y, lw + 1.0, 16.0), Align::Left);
    }
}

// MARK: Dial

/// A dial's reading: how far round it is lit (0 to 1, None for no scale to light), its ink, the
/// figure in its middle and the name under it, the words at the two ends of its arc, and what it
/// says on hover.
pub struct Dial {
    pub fraction: Option<f64>,
    pub ink: Color,
    pub figure: Figure,
    pub name: String,
    pub ends: (String, String),
    pub tip: Option<String>,
}

/// A dial's height: its arc, the figure and name inside it, and the ends' row under it.
pub const DIAL_H: f64 = 132.0;
/// The widest a dial's arc gets, and the narrowest a dial's column.
const DIAL_D: f64 = 136.0;
const DIAL_MIN_W: f64 = 120.0;
/// How many ticks go round a dial.
const DIAL_TICKS: usize = 41;
/// How far round a dial's arc runs, in degrees: open at the bottom.
const DIAL_SWEEP: f64 = 240.0;

/// An arc of fine ticks open at the bottom, lit in `d.ink` from its left end round to its share,
/// the tick at the share standing longer than the rest; the figure and the name in the middle,
/// and the ends' words in the opening, under the arc's two ends. At x, y in a column w wide, centred in it.
/// Returns `DIAL_H`.
pub fn tick_dial(ui: &mut Ui, key: &str, d: &Dial, x: f64, y: f64, w: f64) -> f64 {
    use crate::ui::geom::Point;
    use crate::ui::theme::text;
    let r = (DIAL_D.min(w - 16.0) / 2.0).floor();
    let c = Point::new((x + w / 2.0).round(), y + r + 4.0);
    let _whole = crate::ui::guides::note_whole(Rect::new(c.x - r, c.y - r, r * 2.0, r * 2.0), "dial");
    if let Some(tip) = &d.tip {
        ui.hit(crate::ui::ctx::id(key), Rect::new(c.x - r - 8.0, y, r * 2.0 + 16.0, DIAL_H), None);
        ui.tip(tip);
    }
    let lit = d.fraction.map(|f| f.clamp(0.0, 1.0));
    let at = lit.map(|f| (f * (DIAL_TICKS - 1) as f64).round() as usize);
    if !ui.dry() {
        for i in 0..DIAL_TICKS {
            // From the lower left, clockwise over the top, to the lower right.
            let deg = 90.0 + (360.0 - DIAL_SWEEP) / 2.0 + i as f64 * DIAL_SWEEP / (DIAL_TICKS - 1) as f64;
            let (s, k) = deg.to_radians().sin_cos();
            let on = at.is_some_and(|a| i <= a) && lit.is_some_and(|f| f > 0.0);
            let (inner, outer) = if on && at == Some(i) { (r - 14.0, r + 2.0) } else { (r - 9.0, r) };
            let color = if on { d.ink } else { TRACK };
            ui.p.line(Point::new(c.x + k * inner, c.y + s * inner), Point::new(c.x + k * outer, c.y + s * outer), color, 2.0);
        }
    }
    let fw = figure_width(ui, &d.figure);
    draw_figure(ui, &d.figure, d.ink, c.x - fw / 2.0, c.y - 20.0);
    crate::ui::widgets::write(ui, text::META, &d.name, Rect::new(c.x - r, c.y + 10.0, r * 2.0, 16.0), Align::Center);
    // The ends' words sit in the arc's opening, each from under its end inwards.
    let open = ((360.0 - DIAL_SWEEP) / 2.0).to_radians();
    let (half, end_y) = (r * open.sin(), c.y + r * open.cos() + 2.0);
    crate::ui::widgets::write(ui, text::META, &d.ends.0, Rect::new(c.x - half, end_y, half - 4.0, 16.0), Align::Left);
    crate::ui::widgets::write(ui, text::META, &d.ends.1, Rect::new(c.x + 4.0, end_y, half - 4.0, 16.0), Align::Right);
    DIAL_H
}

/// Dials side by side in even columns across w, from y. Returns the height.
pub fn dials(ui: &mut Ui, key: &str, items: &[Dial], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let cols = items.len().min(((w / DIAL_MIN_W).floor() as usize).max(1));
    let cw = w / cols as f64;
    for (i, d) in items.iter().enumerate() {
        tick_dial(ui, &format!("{key}.{i}"), d, x + (i % cols) as f64 * cw, y + (i / cols) as f64 * DIAL_H, cw);
    }
    items.len().div_ceil(cols) as f64 * DIAL_H
}
