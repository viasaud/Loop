//! Meters: a row of ticks lit to a share, a strip of ticks split into parts, a stack of shares, a
//! ladder, and a figure with its meter.

use super::*;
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

/// A whole as one long tick meter across a column, centred on `mid`: each tick in the colour
/// of the part it falls in, in order, and what the parts leave over unlit.
pub fn tick_strip(ui: &Ui, parts: &[(f64, Color)], x: f64, mid: f64, w: f64) {
    if ui.dry() {
        return;
    }
    let _whole = crate::ui::guides::note_whole(Rect::new(x, mid - TICK_H / 2.0, w, TICK_H), "strip");
    // Flush with the column at both ends, the ticks about four points apart, each on a whole
    // device pixel so none of them blurs.
    let n = ((w + 2.0) / 4.0).round().max(2.0) as usize;
    let step = (w - 2.0) / (n - 1) as f64;
    let ends: Vec<f64> = parts
        .iter()
        .scan(0.0, |acc, p| {
            *acc += p.0;
            Some(*acc)
        })
        .collect();
    for i in 0..n {
        let at = (i as f64 + 0.5) / n as f64;
        let color = ends.iter().position(|e| at < *e).map_or(TRACK, |k| parts[k].1);
        ui.p.fill_round(Rect::new(x + (i as f64 * step * 2.0).round() / 2.0, mid - TICK_H / 2.0, 2.0, TICK_H), 1.0, color);
    }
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

    /// A reading with a meter in one colour: lit to `fraction` of the whole, at least a tick and
    /// at most the whole, while `active`; dark otherwise.
    pub fn steady(text: String, fraction: f64, active: bool, color: Color) -> MeterFigure {
        MeterFigure { text, fraction: if active { fraction.clamp(0.01, 1.0) } else { 0.0 }, active, color }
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

/// A ladder of ten steps, 8 by 2 points with two between, climbing from y_bottom, `filled` of them
/// in `ink` and the rest in gray 5. Its height is `LADDER_H`.
pub fn ladder(ui: &Ui, x: f64, y_bottom: f64, filled: usize, ink: Color) {
    for i in 0..10 {
        let r = Rect::new(x, y_bottom - 2.0 - i as f64 * 4.0, 8.0, 2.0);
        ui.p.fill_round(r, 1.0, if i < filled { ink } else { palette::GRAY_5 });
    }
}

pub const LADDER_H: f64 = 38.0;
