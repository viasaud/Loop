//! Meters: a row of ticks lit to a share, a strip of ticks split into parts, a stack of shares, a
//! ladder, and a figure with its meter.

use super::{draw_figure, figure_width, is_idle, Figure, Ticks};
use crate::ui::chart::load_color;
use crate::ui::ctx::{id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::guides::{mute, note_whole};
use crate::ui::num::{fl, index};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{palette, size, text, Color, Typo};
use crate::ui::widgets::write;

pub const TICKS: usize = 16;

/// A tick's height: the capitals of the `label-14` figure beside it, so a row's meter and figure
/// share one top and one baseline.
pub const TICK_H: f64 = 10.0;

/// `TICKS` ticks 2 points wide on a 4 point pitch.
pub const METER_W: f64 = 62.0;

/// Room for a figure: a share ("100.00%") or a rate ("816 KB/s") at `label-14`.
pub const VALUE_W: f64 = 68.0;

pub const METER_GAP: f64 = size::GAP_QUARTER;

pub const COLUMN_W: f64 = METER_W + METER_GAP + VALUE_W;

pub const COLUMN_GAP: f64 = size::GAP;

/// The colour of a meter's unlit ticks: the line gray a meter's empty track is left in.
pub const TRACK: Color = palette::GRAY_4;

/// A meter of discrete ticks: as many lit as the share they stand for.
pub fn tick_meter(ui: &Ui, fraction: f64, color: Color, x: f64, cy: f64, alpha: f64) {
    let lit = if fraction <= 0.0 { 0 } else { index((fraction.min(1.0) * fl(TICKS)).ceil()) }.min(TICKS);
    let ticks = Ticks { n: TICKS, left: x };
    let tick = |i: usize| ticks.rect(i, cy + TICK_H / 2.0, TICK_H);
    let _whole = note_whole(Rect::new(x, cy - TICK_H / 2.0, METER_W, TICK_H), "meter");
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
    // Velm's meter: ticks 2 pt wide on a 4 pt pitch, as tall as a row meter's, centred where a
    // bar of height h would sit. Each part lights its share of them, at least one if it has any.
    let ticks = Ticks::across(x, w);
    let top = y + h / 2.0 - TICK_H / 2.0;
    let _whole = note_whole(Rect::new(ticks.left, top, ticks.span(), TICK_H), "meter");
    let tick = |i: usize| ticks.rect(i, top + TICK_H, TICK_H);
    let mut at = 0;
    let mut sum = 0.0;
    for &(share, color) in parts.iter().filter(|p| p.0 > 0.0) {
        sum += share;
        let end = index((sum / 100.0 * fl(ticks.n)).round()).max(at + 1).min(ticks.n);
        ui.p.fill_rounds((at..end).map(tick), 1.0, color);
        at = end;
    }
    ui.p.fill_rounds((at..ticks.n).map(tick), 1.0, TRACK);
}

/// A day, or any stretch, as one row of Velm's ticks, `h` tall: each tick a slice of `slots`
/// (resampled to the ticks that fit across w), lit in `ink` where its slot is set and the track
/// where it isn't. At x, y; returns where the ticks start and how wide they run, for an axis
/// under them.
pub fn tick_strip(ui: &Ui, slots: &[bool], ink: Color, x: f64, y: f64, w: f64, h: f64) -> (f64, f64) {
    let ticks = Ticks::across(x, w);
    let lit = |i: usize| slots.get(index((fl(i) + 0.5) / fl(ticks.n) * fl(slots.len()))).copied().unwrap_or(false);
    let tick = |i: usize| ticks.rect(i, y + h, h);
    ui.p.fill_rounds((0..ticks.n).filter(|&i| lit(i)).map(tick), 1.0, ink);
    ui.p.fill_rounds((0..ticks.n).filter(|&i| !lit(i)).map(tick), 1.0, TRACK);
    (ticks.left, ticks.span())
}

/// One step of `segments`: a pill this wide.
pub const SEGMENT_W: f64 = 14.0;

/// How far a job of `n` steps has got: a pill a step side by side, the first `done` lit in `ink`,
/// the rest in gray 5. Drawn ending at `right`, centred on `mid`. Returns its width.
pub fn segments(ui: &Ui, n: usize, done: usize, ink: Color, right: f64, mid: f64) -> f64 {
    let gap = 3.0;
    let width = fl(n) * (SEGMENT_W + gap) - gap;
    for i in 0..n {
        let r = Rect::new(right - width + fl(i) * (SEGMENT_W + gap), mid - 2.0, SEGMENT_W, 4.0);
        ui.p.fill_round(r, 2.0, if i < done { ink } else { palette::GRAY_5 });
    }
    width.max(0.0)
}

/// A ladder of ten steps, 8 by 2 points with two between, climbing from `y_bottom`, `filled` of them
/// in `ink` and the rest in gray 5. Its height is `LADDER_H`.
pub fn ladder(ui: &Ui, x: f64, y_bottom: f64, filled: usize, ink: Color) {
    for i in 0..10 {
        let r = Rect::new(x, y_bottom - 2.0 - fl(i) * 4.0, 8.0, 2.0);
        ui.p.fill_round(r, 1.0, if i < filled { ink } else { palette::GRAY_5 });
    }
}

// MARK: Spread

/// A spread's height: its tallest tick, the needle's.
pub const SPREAD_H: f64 = 18.0;

/// Names along a spread's scale, under its baseline at `y`: each at its share of the way across
/// (0 to 1), the first set from the left edge, the last ending at the right, the rest centred.
pub fn spread_scale(ui: &Ui, marks: &[(f64, String)], x: f64, y: f64, w: f64) {
    let ticks = Ticks::across(x, w);
    let _mute = mute();
    for (i, (at, label)) in marks.iter().enumerate() {
        let mx = ticks.left + at.clamp(0.0, 1.0) * ticks.span();
        let lw = ui.p.text_width(label, text::META.typo);
        let lx = match i {
            0 => mx,
            _ if i + 1 == marks.len() => mx - lw,
            _ => mx - lw / 2.0,
        };
        write(ui, text::META, label, Rect::new(lx, y, lw + 1.0, 16.0), Align::Left);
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
/// and the ends' words in the opening, under the arc's two ends. Centred in `area`.
fn tick_dial(ui: &mut Ui, key: &str, d: &Dial, area: Rect) {
    let radius = (DIAL_D.min(area.w - 16.0) / 2.0).floor();
    let c = Point::new(area.mid_x().round(), area.y + radius + 4.0);
    let _whole = note_whole(Rect::new(c.x - radius, c.y - radius, radius * 2.0, radius * 2.0), "dial");
    if let Some(tip) = &d.tip {
        ui.hit(id(key), Rect::new(c.x - radius - 8.0, area.y, radius * 2.0 + 16.0, DIAL_H), None);
        ui.tip(tip);
    }
    let lit = d.fraction.map(|f| f.clamp(0.0, 1.0));
    let at = lit.map(|f| index((f * fl(DIAL_TICKS - 1)).round()));
    if !ui.dry() {
        for i in 0..DIAL_TICKS {
            // From the lower left, clockwise over the top, to the lower right.
            let deg = 90.0 + (360.0 - DIAL_SWEEP) / 2.0 + fl(i) * DIAL_SWEEP / fl(DIAL_TICKS - 1);
            let (sin, cos) = deg.to_radians().sin_cos();
            let on = at.is_some_and(|a| i <= a) && lit.is_some_and(|f| f > 0.0);
            let (inner, outer) = if on && at == Some(i) { (radius - 14.0, radius + 2.0) } else { (radius - 9.0, radius) };
            let color = if on { d.ink } else { TRACK };
            ui.p.line(Point::new(c.x + cos * inner, c.y + sin * inner), Point::new(c.x + cos * outer, c.y + sin * outer), color, 2.0);
        }
    }
    let fw = figure_width(ui, &d.figure);
    draw_figure(ui, &d.figure, d.ink, c.x - fw / 2.0, c.y - 20.0);
    write(ui, text::META, &d.name, Rect::new(c.x - radius, c.y + 10.0, radius * 2.0, 16.0), Align::Center);
    // The ends' words sit in the arc's opening, each from under its end inwards.
    let open = ((360.0 - DIAL_SWEEP) / 2.0).to_radians();
    let (half, end_y) = (radius * open.sin(), c.y + radius * open.cos() + 2.0);
    write(ui, text::META, &d.ends.0, Rect::new(c.x - half, end_y, half - 4.0, 16.0), Align::Left);
    write(ui, text::META, &d.ends.1, Rect::new(c.x + 4.0, end_y, half - 4.0, 16.0), Align::Right);
}

/// Dials side by side in even columns across w, from y. Returns the height.
pub fn dials(ui: &mut Ui, key: &str, items: &[Dial], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let cols = items.len().min(index((w / DIAL_MIN_W).floor()).max(1));
    let cw = w / fl(cols);
    for (i, d) in items.iter().enumerate() {
        tick_dial(ui, &format!("{key}.{i}"), d, Rect::new(x + fl(i % cols) * cw, y + fl(i / cols) * DIAL_H, cw, DIAL_H));
    }
    fl(items.len().div_ceil(cols)) * DIAL_H
}
