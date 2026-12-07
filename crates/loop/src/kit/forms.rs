//! The cards the settings pages (Settings and Tweaks) are built of: a card for each group, its icon
//! and name at the top, then one setting a row, a name on the left and its control on the right,
//! each row under a hairline. What a row does is said on hover, not under it. A row that is on or
//! off switches with a click anywhere on it. Settings that only matter while another is on sit
//! indented under it, in muted text. Switches can also stand in two columns, each an icon, mint
//! while on, a name and its switch.

use crate::ui::num::fl;
use super::{CARD_PAD, CARD_ROW, card_frame, card_head, tint_rect, TINT_RADIUS, hairline};
use crate::ui::widgets::{TOGGLE_W, row_button, write, toggle_at_right, write_width, segments_at_right, select_at_right, sunken};
use crate::app::App;
use crate::settings::Settings;
use crate::ui::ctx::{action, id, lit, Action, Ui};
use crate::ui::geom::{Rect, Point};
use crate::ui::motion;
use crate::ui::num::{fli, whole};
use crate::ui::paint::{Align, Path};
use crate::ui::theme::{palette, icon, role, size, text};

/// How far a row that depends on the one above sits in.
const INDENT: f64 = size::UNIT * 4.0;

/// The room a row's name leaves for its control.
pub const CONTROL_ROOM: f64 = TOGGLE_W + size::GAP_HALF;

pub fn strings(labels: &[&str]) -> Vec<String> {
    labels.iter().map(ToString::to_string).collect()
}

/// A `Settings` field named once: its value now, and the function that sets it.
macro_rules! field {
    ($s:expr, $($f:ident).+) => {
        ($s.$($f).+, |s: &mut Settings, v| s.$($f).+ = v)
    };
}

pub fn change(f: impl Fn(&mut Settings) + 'static) -> Action {
    action(move |app: &mut App| {
        f(&mut app.store.settings);
        app.settings_changed();
    })
}

/// A settings card: its icon and name, then the rows `rows` adds
/// (inside the card's padding, each under its own hairline). Returns the card's height.
pub fn section(ui: &mut Ui, symbol: &str, name: &str, x: f64, y: f64, w: f64, rows: impl Fn(&mut Rows)) -> f64 {
    let (ix, iw, top) = (x + CARD_PAD, w - CARD_PAD * 2.0, y + CARD_ROW);
    let draw = |ui: &mut Ui| {
        let mut stack = Rows { ui, x: ix, w: iw, y: top };
        rows(&mut stack);
        stack.y - top
    };
    let h = CARD_ROW + ui.measure(draw);
    card_frame(ui, Rect::new(x, y, w, h), true);
    card_head(ui, symbol, name, x, y, w);
    draw(ui);
    h
}

/// A switch that stands in a column: its icon, its name, whether it is on, whether it can be
/// changed now, and what a click does.
pub struct SwitchCell<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub name: &'a str,
    pub tip: Option<&'a str>,
    pub on: bool,
    pub enabled: bool,
    pub click: Action,
}

/// Switches in two columns, a hairline over each line and one down between the columns, from the
/// inner x, y and width of a card. Each is a row in its column: its icon, mint while it is on, its
/// name, and its switch; a click anywhere on it flips it, and one that can't be changed now is
/// drawn in gray 8. Returns the height.
pub fn cells(ui: &mut Ui, items: &[SwitchCell], x: f64, y: f64, w: f64) -> f64 {
    let lines = items.len().div_ceil(2);
    let col_w = (w - CARD_PAD * 2.0) / 2.0;
    for (at, switch) in items.iter().enumerate() {
        let (col, line) = (at % 2, at / 2);
        let row_y = y + fl(line) * CARD_ROW;
        if col == 0 {
            hairline(ui, x, row_y, w);
        }
        let cx = x + fl(col) * (col_w + CARD_PAD * 2.0);
        row_button(ui, &format!("{}.row", switch.key), tint_rect(cx, row_y, col_w), TINT_RADIUS, switch.enabled.then(|| switch.click.clone()));
        if let Some(tip) = switch.tip {
            ui.tip(tip);
        }
        let mid = row_y + CARD_ROW / 2.0;
        let icon_ink = if !switch.enabled { palette::GRAY_7 } else if switch.on { role::ACCENT } else { palette::GRAY_9 };
        ui.p.symbol(switch.symbol, icon::SIZE, icon_ink, Point::new(cx + icon::SIZE / 2.0, mid));
        let nx = cx + icon::SIZE + size::UNIT * 2.0;
        let style = if switch.enabled { text::BODY } else { text::BODY.ink(palette::GRAY_8) };
        write(ui, style, switch.name, Rect::new(nx, row_y, cx + col_w - CONTROL_ROOM - nx, CARD_ROW), Align::Left);
        toggle_at_right(ui, &switch.key, cx + col_w, mid, switch.on, switch.enabled, switch.click.clone());
    }
    if lines > 0 {
        ui.p.vline(x + col_w + CARD_PAD, y, fl(lines) * CARD_ROW, palette::GRAY_4);
    }
    fl(lines) * CARD_ROW
}

/// The rows of a settings card, each added under the last: `y` is where the next one goes.
pub struct Rows<'a, 'b> {
    pub ui: &'a mut Ui<'b>,
    pub x: f64,
    pub w: f64,
    pub y: f64,
}

impl Rows<'_, '_> {
    /// Adds what `draw` paints from the next row's x, y and width, and returns its height.
    pub fn add(&mut self, draw: impl FnOnce(&mut Ui, f64, f64, f64) -> f64) {
        self.y += draw(self.ui, self.x, self.y, self.w);
    }

    /// A row, `CARD_ROW` tall, under a hairline: its name on the left and its control, drawn by
    /// `control` against the right edge and the row's middle. With `click` the whole row tints and
    /// takes it; `tip` says what the row does. A `sub` row sits in, in muted text.
    pub fn row(&mut self, key: &str, name: &str, tip: Option<&str>, sub: bool, click: Option<Action>, control: impl FnOnce(&mut Ui, f64, f64)) {
        let style = if sub { text::MUTED } else { text::BODY };
        self.styled_row(key, name, style, tip, sub, click, control);
    }

    /// `row` with its name in `style`.
    fn styled_row(&mut self, key: &str, name: &str, style: text::Style, tip: Option<&str>, sub: bool, click: Option<Action>, control: impl FnOnce(&mut Ui, f64, f64)) {
        let (x, y, w) = (self.x, self.y, self.w);
        let ui = &mut *self.ui;
        hairline(ui, x, y, w);
        let nx = if sub { x + INDENT } else { x };
        let nw = write_width(ui, style, name).min(x + w - CONTROL_ROOM - nx).max(0.0);
        if let Some(click) = click {
            row_button(ui, &format!("{key}.row"), tint_rect(x, y, w), TINT_RADIUS, Some(click));
        } else if tip.is_some() {
            ui.hit(id(&format!("{key}.name")), Rect::new(nx, y, nw, CARD_ROW), None);
        }
        if let Some(t) = tip {
            ui.tip(t);
        }
        write(ui, style, name, Rect::new(nx, y, nw, CARD_ROW), Align::Left);
        control(ui, x + w, y + CARD_ROW / 2.0);
        self.y += CARD_ROW;
    }

    /// A setting that is on or off; a click on its row or its switch sets it the other way.
    pub fn switch(&mut self, name: &str, tip: Option<&str>, key: &str, (on, set): (bool, fn(&mut Settings, bool)), sub: bool) {
        let flip = change(move |s| set(s, !on));
        self.row(key, name, tip, sub, Some(flip.clone()), |ui, right, mid| {
            toggle_at_right(ui, key, right, mid, on, true, flip);
        });
    }

    /// A switch that does nothing as things stand: its name and switch in gray 8, taking no click,
    /// and `tip` saying why.
    pub fn idle_switch(&mut self, name: &str, tip: &str, key: &str, on: bool) {
        self.styled_row(key, name, text::BODY.ink(palette::GRAY_8), Some(tip), false, None, |ui, right, mid| {
            toggle_at_right(ui, key, right, mid, on, false, action(|_| {}));
        });
    }

    /// A setting that is one of a few values: two or three as segments, more as a select. A value
    /// that is none of them shows as the one at `fallback`.
    pub fn choice<T: PartialEq + Copy + 'static>(&mut self, name: &str, tip: Option<&str>, key: &str, labels: &[&str], values: &[T], (current, set): (T, fn(&mut Settings, T)), fallback: usize, sub: bool) {
        let selected = values.iter().position(|v| *v == current).unwrap_or(fallback);
        self.row(key, name, tip, sub, None, |ui, right, mid| {
            let pick = |at: usize| {
                let value = values.get(at).copied().unwrap_or(current);
                change(move |s| set(s, value))
            };
            if labels.len() <= 3 {
                segments_at_right(ui, key, right, mid, &strings(labels), selected, pick);
            } else {
                select_at_right(ui, key, right, mid, &strings(labels), selected, pick);
            }
        });
    }
}
pub(crate) use field;


/// A strip sunk into a card with `image` centred on it, under a hairline, at x, y across w.
/// Returns the height, the room round the strip included.
pub fn image_strip(ui: &mut Ui, image: &objc2_app_kit::NSImage, x: f64, y: f64, w: f64) -> f64 {
    const STRIP_H: f64 = 44.0;
    const STRIP_PAD: f64 = 12.0;
    const STRIP_RADIUS: f64 = 10.0;
    hairline(ui, x, y, w);
    let strip = Rect::new(x, y + STRIP_PAD, w, STRIP_H);
    if !ui.dry() {
        sunken(ui, strip, STRIP_RADIUS, palette::GRAY_1);
    }
    let size = image.size();
    ui.p.image(image, Rect::new(strip.x + (strip.w - size.width) / 2.0, strip.y + (strip.h - size.height) / 2.0, size.width, size.height), 1.0);
    STRIP_PAD + STRIP_H + STRIP_PAD
}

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
