//! Meters: a row of ticks lit to a share, a strip of ticks split into parts, a stack of shares, a
//! ladder, and a figure with its meter.

use super::{draw_figure, figure_width, is_idle, tick_meter, Figure, Ticks, COLUMN_GAP, METER_GAP, TRACK, VALUE_W};
use crate::kit::load_color;
use crate::ui::ctx::{id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::guides::{mute, note_whole};
use crate::ui::num::{fl, index};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{palette, text, Color, Typo};
use crate::ui::widgets::write;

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

/// How a spread's ticks are read: the scale they stand on, from its left end to its right, the
/// ink of a tick given the highest reading on it, and what a tick says on hover given the span of
/// the scale it covers.
pub struct Scale<'a> {
    pub range: (f64, f64),
    pub ink: &'a dyn Fn(f64) -> Color,
    pub tip: &'a dyn Fn(f64, f64) -> String,
}

/// Readings on one scale, the needle the one a row's figure stands for.
pub struct Spread<'a> {
    pub values: Vec<f64>,
    pub needle: Option<f64>,
    pub scale: Scale<'a>,
}

/// Where a spread row's spread starts in from the row's left, and how wide it is, across w.
pub fn spread_span(w: f64) -> (f64, f64) {
    let lead = (w * 0.36).clamp(150.0, 220.0);
    (lead, (w - lead - VALUE_W - COLUMN_GAP).max(40.0))
}

/// Draws `s` in `w` from x, centred on `mid`, as a ruler of Loop's ticks rising from a baseline: a
/// tick a reading falls on stands up, taller the more readings share it, lit in the ink of the
/// highest of them; the needle's tick stands the full `SPREAD_H`. Pointed at, the nearest lit tick
/// stays lit, the others step back, and the scale's `tip` says what is on it; a click does the
/// row's `click`. Unlit ticks are `track`.
pub fn spread(ui: &mut Ui, key: &str, s: &Spread, click: Option<Action>, track: Color, x: f64, mid: f64, w: f64) {
    let ticks = Ticks::across(x, w);
    let bottom = mid + SPREAD_H / 2.0;
    let (lo, hi) = (s.scale.range.0, s.scale.range.1.max(s.scale.range.0 + 1e-9));
    let step = (hi - lo) / fl(ticks.n);
    let bin = |v: f64| index((v - lo) / step).min(ticks.n - 1);
    // Each tick's count and the highest reading on it.
    let mut standing: Vec<(usize, f64)> = vec![(0, f64::NEG_INFINITY); ticks.n];
    for &v in s.values.iter().filter(|v| v.is_finite()) {
        if let Some(t) = standing.get_mut(bin(v)) {
            *t = (t.0 + 1, t.1.max(v));
        }
    }
    let needle = s.needle.filter(|v| v.is_finite()).map(bin);
    let area = Rect::new(ticks.left - 2.0, bottom - SPREAD_H - 4.0, fl(ticks.n) * 4.0 + 2.0, SPREAD_H + 8.0);
    let _whole = note_whole(Rect::new(ticks.left, bottom - SPREAD_H, ticks.span(), SPREAD_H), "spread");
    let (over, _) = ui.hit(id(&format!("{key}.spread")), area, click);
    // The lit tick nearest the pointer, within a few ticks of it.
    let pointed = ui.mouse.filter(|_| over).and_then(|m| {
        let at = ticks.place(m.x);
        let near = |i: usize| (fl(i) - at).abs();
        standing.iter().enumerate().filter(|(_, t)| t.0 > 0).map(|(i, _)| i).min_by(|&a, &b| near(a).total_cmp(&near(b))).filter(|&i| near(i) <= 3.0)
    });
    ui.p.fill_rounds(standing.iter().enumerate().filter(|(_, t)| t.0 == 0).map(|(i, _)| ticks.rect(i, bottom, 4.0)), 1.0, track);
    for (i, &(count, top)) in standing.iter().enumerate().filter(|(_, t)| t.0 > 0) {
        let tall = if needle == Some(i) { SPREAD_H } else { (6.0 + 2.0 * fl(count)).min(SPREAD_H - 4.0) };
        let color = (s.scale.ink)(top);
        ui.p.fill_round(ticks.rect(i, bottom, tall), 1.0, if pointed.is_some_and(|p| p != i) { color.alpha(0.4) } else { color });
    }
    if let Some(i) = pointed {
        let from = lo + fl(i) * step;
        ui.tip(&(s.scale.tip)(from, from + step));
    }
}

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
