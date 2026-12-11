//! The cards the settings pages (Settings and Tweaks) are built of: a card for each group, its icon
//! and name at the top, then one setting a row, a name on the left and its control on the right,
//! each row under a hairline. What a row does is said on hover, not under it. A row that is on or
//! off switches with a click anywhere on it. Settings that only matter while another is on sit
//! indented under it, in muted text. Switches can also stand in two columns, each an icon, mint
//! while on, a name and its switch.

use super::{row, row_columns, Lead, Row, Trail, CARD_PAD, CARD_ROW, card_frame, card_head, hairline};
use crate::ui::widgets::{TOGGLE_W, write, toggle_at_right, write_width, segments_at_right, select_at_right, sunken};
use crate::app::App;
use crate::settings::Settings;
use crate::ui::ctx::{action, id, lit, Action, Ui};
use crate::ui::geom::{Rect, Point};
use crate::ui::motion;
use crate::ui::num::{fli, whole};
use crate::ui::paint::{Align, Path};
use crate::ui::theme::{palette, icon, role, size, text};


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

/// A switch that stands in a column: its icon, its name, whether it is on, and what a click does.
pub struct SwitchCell<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub name: &'a str,
    pub tip: Option<&'a str>,
    pub on: bool,
    pub click: Action,
}

/// Switches in two columns, a hairline over each line and one down between the columns, from the
/// inner x, y and width of a card. Each is a row in its column: its icon, mint while it is on, its
/// name, and its switch; a click anywhere on it flips it. Read across, set down. Returns the height.
pub fn cells(ui: &mut Ui, items: &[SwitchCell], x: f64, y: f64, w: f64) -> f64 {
    let across = items.iter().step_by(2).chain(items.iter().skip(1).step_by(2));
    hairline(ui, x, y, w);
    row_columns(ui, across.map(SwitchCell::row).collect(), x, y, w)
}

impl<'a> SwitchCell<'a> {
    fn row(&self) -> Row<'a> {
        let mut r = Row::new(format!("{}.row", self.key), Lead::Symbol(self.symbol, if self.on { role::ACCENT } else { palette::GRAY_9 }), self.name);
        r.cells = vec![Trail::Switch(self.key.clone(), self.on, Some(self.click.clone()))];
        r.click = Some(self.click.clone());
        r.tip = self.tip.map(str::to_string);
        r
    }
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
        let mut r = Row::new(format!("{key}.row"), if sub { Lead::Indent } else { Lead::Bare }, name);
        r.name_style = style;
        r.trail = CONTROL_ROOM;
        r.click = click;
        r.tip = tip.map(str::to_string);
        self.y += row(self.ui, r, x, y, w);
        control(self.ui, x + w, y + CARD_ROW / 2.0);
    }

    /// A setting that is on or off; a click on its row or its switch sets it the other way.
    pub fn switch(&mut self, name: &str, tip: Option<&str>, key: &str, (on, set): (bool, fn(&mut Settings, bool)), sub: bool) {
        let flip = change(move |s| set(s, !on));
        self.row(key, name, tip, sub, Some(flip.clone()), |ui, right, mid| {
            toggle_at_right(ui, key, right, mid, on, Some(flip));
        });
    }

    /// A switch that does nothing as things stand: its name and switch in gray 8, taking no click,
    /// and `tip` saying why.
    pub fn idle_switch(&mut self, name: &str, tip: &str, key: &str, on: bool) {
        self.styled_row(key, name, text::BODY.ink(palette::GRAY_8), Some(tip), false, None, |ui, right, mid| {
            toggle_at_right(ui, key, right, mid, on, None);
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
    // Held, it is the pointer's value exactly; the glide is for a click's jump and the release.
    let glided = ui.glide(motion::key(sid, "at"), fli(value), motion::CONTROL);
    let shown = if dragging && ui.mouse.is_some() { fli(value) } else { glided };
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

/// A shortcut as the keys pressed, ending at `right`: the hold key's glyph, a right-hand one with
/// a small R at its top right corner, then `key`. Every key gets the widest of `keys` as its
/// slot, centred in it, so the hold glyphs line up down a list.
pub fn hold_and_key<'a>(ui: &Ui, glyph: &str, right_hand: bool, key: &str, keys: impl Iterator<Item = &'a str>, right: f64, mid: f64) {
    use crate::ui::paint::Truncate;
    let style = text::MUTED;
    let key_w = keys.map(|k| ui.p.text_width(k, style.typo)).fold(0.0, f64::max);
    let glyph_w = ui.p.text_width(glyph, style.typo);
    let gap = if right_hand { 10.0 } else { 6.0 };
    let row = Rect::new(right - key_w, mid - CARD_ROW / 2.0, key_w, CARD_ROW);
    ui.p.text_in(key, style.typo, style.ink, row, Align::Center, Truncate::Tail);
    let at = Rect::new(right - key_w - gap - glyph_w, row.y, glyph_w, CARD_ROW);
    ui.p.text_in(glyph, style.typo, style.ink, at, Align::Center, Truncate::Tail);
    if right_hand {
        let small = crate::ui::theme::Typo { size: 11.0, line: 11.0, weight: 600, ..style.typo };
        // Centred on the glyph's top right corner, over it.
        let r_w = ui.p.text_width("R", small);
        let corner = (at.x + glyph_w, mid - style.typo.size * 0.35);
        let (x, y) = (corner.0 - r_w * 0.3, corner.1 - small.line * 0.65);
        // A cut-out in the card's colour, so the R reads clear of the glyph's loop.
        ui.p.circle(Point::new(x + r_w / 2.0, y + small.line / 2.0), small.line * 0.55, palette::GRAY_2);
        ui.p.text("R", small, style.ink, x, y);
    }
}
