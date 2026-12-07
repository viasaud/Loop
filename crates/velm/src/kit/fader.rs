//! A fader: a bar as wide as its card, filled in mint up to a value.

use crate::kit::{hairline, CARD_PAD};
use crate::ui::ctx::{id, Action, Ui, lit};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion;
use crate::ui::num::{fli, whole};
use crate::ui::paint::{Align, Path};
use crate::ui::theme::{icon, palette, role, size, text};
use crate::ui::widgets::{sunken, write, write_width};

/// The bar's height, its corners, and its row (the room round it).
const FADER_H: f64 = 40.0;
const FADER_RADIUS: f64 = 10.0;
pub const FADER_ROW: f64 = FADER_H + 12.0;

/// What the fader sets: its icon and name, the value as a percent, and the values it steps
/// through, from `min` to 100 in steps of `step`.
pub struct Fader<'a> {
    pub key: &'a str,
    pub symbol: &'a str,
    pub name: &'a str,
    pub value: i64,
    pub min: i64,
    pub step: i64,
}

/// A fader under a hairline at x, y across w. A click or a drag anywhere on it sets the value, by
/// `pick`. The words and the number are ink on the fill and white off it. Returns `FADER_ROW`.
pub fn fader(ui: &mut Ui, set: &Fader, pick: impl Fn(i64) -> Action, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let bar = Rect::new(x, y + (FADER_ROW - FADER_H) / 2.0, w, FADER_H);
    let step = set.step;
    let stops: Vec<i64> = (set.min..=100).step_by(usize::try_from(step).unwrap_or(1)).collect();
    let at = |px: f64| (whole(((px - bar.x) / bar.w * 100.0 / fli(step)).round()) * step).clamp(set.min, 100);
    // Every stop's stretch of the bar shares one region's id, so a press on one stop and a release
    // on another picks the second (`app::pointer` runs the region let go over).
    let sid = id(set.key);
    let x_of = |stop: i64| bar.x + bar.w * fli(stop) / 100.0;
    let mut hover = false;
    for (i, &stop) in stops.iter().enumerate() {
        let from = if i == 0 { bar.x } else { x_of(stop - step / 2) };
        let to = if i + 1 == stops.len() { bar.max_x() } else { x_of(stop + step / 2) };
        hover |= ui.hit(sid, Rect::new(from, bar.y, to - from, bar.h), Some(pick(stop))).0;
    }
    // While held, the fill follows the pointer.
    let dragging = ui.pressed == Some(sid);
    let value = ui.mouse.filter(|_| dragging).map_or(set.value, |m| at(m.x));
    let shown = ui.glide(motion::key(sid, "at"), fli(value), motion::CONTROL);
    let fill_end = bar.x + bar.w * shown / 100.0;
    if ui.dry() {
        return FADER_ROW;
    }
    sunken(ui, bar, FADER_RADIUS, palette::GRAY_3);
    let lit = lit(hover || dragging);
    ui.p.save();
    ui.p.clip_path(&Path::round(bar, FADER_RADIUS));
    ui.p.fill_rect(Rect::new(bar.x, bar.y, fill_end - bar.x, bar.h), role::ACCENT.mix(palette::GRAY_10, lit * 0.12));
    ui.p.restore();
    // A short upright grip just inside the fill's end.
    if fill_end - bar.x > 16.0 {
        ui.p.fill_round(Rect::new(fill_end - 10.0, bar.mid_y() - 10.0, 3.0, 20.0), 1.5, palette::GRAY_0.alpha(0.4));
    }
    // Drawn twice: gray 0 where it sits on the fill, white where it doesn't.
    let number = value.to_string();
    let (pw, nw) = (write_width(ui, text::META, "%"), write_width(ui, text::FIGURE, &number));
    for (clip, ink) in [(Rect::new(bar.x, bar.y, fill_end - bar.x, bar.h), palette::GRAY_0), (Rect::new(fill_end, bar.y, bar.max_x() - fill_end, bar.h), palette::GRAY_10)] {
        ui.p.save();
        ui.p.clip(clip);
        ui.p.symbol(set.symbol, icon::SIZE, ink, Point::new(bar.x + CARD_PAD + icon::SIZE / 2.0, bar.mid_y()));
        let nx = bar.x + CARD_PAD + icon::SIZE + size::GAP_HALF - 2.0;
        write(ui, text::BODY.ink(ink), set.name, Rect::new(nx, bar.y, bar.w / 2.0, bar.h), Align::Left);
        write(ui, text::META.ink(ink), "%", Rect::new(bar.max_x() - CARD_PAD - pw, bar.y + 10.0, pw, 16.0), Align::Right);
        write(ui, text::FIGURE.ink(ink), &number, Rect::new(bar.max_x() - CARD_PAD - pw - 2.0 - nw, bar.y, nw, bar.h), Align::Right);
        ui.p.restore();
    }
    FADER_ROW
}
