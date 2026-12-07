//! The cards the settings pages (Settings and Tweaks) are built of: a card for each group, its
//! icon and name at the top, then one setting a row, a name on the left and its control on the
//! right, each row under a hairline. What a row does is said on hover, not under it. A row that is
//! on or off switches with a click anywhere on it. Settings that only matter while another is on
//! sit indented under it, in muted text. Switches can also stand in two columns, each an icon,
//! mint while on, a name and its switch.

use crate::app::App;
use crate::settings::Settings;
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Path};
use crate::ui::theme::{depth, icon, palette, role, size, text};
use crate::ui::widgets::{card_shadow, row_button, segments_at_right, select_at_right, toggle_at_right, write, write_width, TOGGLE_W};

/// The widest a settings page runs: past this a name and its control drift apart.
pub const MAX_W: f64 = 640.0;
/// Between one card and the next.
pub const GUTTER: f64 = 8.0;
/// A card's corners.
pub const RADIUS: f64 = 14.0;
/// A settings row, and a card's header, inside a card.
pub const CARD_ROW: f64 = 40.0;
/// A card's padding left and right of its rows.
pub const CARD_PAD: f64 = 14.0;
/// A row's hover tint sits this far in from the card on every side, its corners following the
/// card's; it reaches past the row's text by what is left of the card's padding.
pub const TINT_INSET: f64 = 4.0;
pub const TINT_RADIUS: f64 = RADIUS - TINT_INSET;
pub const CARD_TINT_OUT: f64 = CARD_PAD - TINT_INSET;
/// How far a row that depends on the one above sits in.
const INDENT: f64 = size::UNIT * 4.0;
/// The room a row's name leaves for its control.
pub const CONTROL_ROOM: f64 = TOGGLE_W + size::GAP_HALF;
/// The page's header: its name, and under it a line of summary.
pub const TITLE_H: f64 = 34.0;
pub const SUMMARY_H: f64 = 16.0;

pub fn strings(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|s| s.to_string()).collect()
}

/// A `Settings` field named once: its value now, and the function that sets it.
macro_rules! field {
    ($s:expr, $($f:ident).+) => {
        ($s.$($f).+, |s: &mut Settings, v| s.$($f).+ = v)
    };
}
pub(super) use field;

pub fn change(f: impl Fn(&mut Settings) + 'static) -> Action {
    action(move |app: &mut App| {
        f(&mut app.store.settings);
        app.settings_changed();
    })
}

/// A page's header: its name, and a line of summary under it, the room for a key at the right
/// left free when `key_room` is. Returns the height.
pub fn header(ui: &Ui, name: &str, summary: &str, x: f64, y: f64, w: f64, key_room: f64) -> f64 {
    write(ui, text::DISPLAY, name, Rect::new(x, y, w - key_room, TITLE_H), Align::Left);
    write(ui, text::META, summary, Rect::new(x, y + TITLE_H, w, SUMMARY_H), Align::Left);
    TITLE_H + SUMMARY_H
}

/// A card's surface: gray 2 in a one-point ring of gray 4, its head row (when `headed`) in gray 3,
/// drawn before what is in it.
pub fn card_frame(ui: &Ui, r: Rect, headed: bool) {
    if ui.dry() {
        return;
    }
    card_shadow(ui, r, RADIUS);
    ui.p.fill_round(r, RADIUS, palette::GRAY_2);
    if headed {
        // The head row is its own band, a step lighter, under the card's rounded top.
        ui.p.save();
        ui.p.clip_path(&Path::round(r, RADIUS));
        // It stands off the card: its shadow falls on the card below it.
        // It ends where `hairline` draws, on a whole point, so no sliver shows between them.
        let head = Rect::new(r.x, r.y, r.w, (r.y + CARD_ROW).round() - r.y);
        ui.p.shadow_round(head, 0.0, &depth::HEAD_SHADOW);
        ui.p.fill_rect(head, palette::GRAY_3);
        ui.p.restore();
    }
    ui.p.stroke_round(r.inset(-0.5, -0.5), RADIUS + 0.5, palette::GRAY_4, 1.0);
}

/// A card's header row from the card's x and y: its icon and its name, and a line of meta text at
/// its right when there is one.
pub fn card_head(ui: &Ui, symbol: &str, name: &str, meta: Option<&str>, x: f64, y: f64, w: f64) {
    let mid = y + CARD_ROW / 2.0;
    ui.p.symbol(symbol, icon::SIZE, palette::GRAY_9, Point::new(x + CARD_PAD + icon::SIZE / 2.0, mid));
    let nx = x + CARD_PAD + icon::SIZE + size::GAP_HALF - 2.0;
    let nw = write(ui, text::TITLE, name, Rect::new(nx, y, x + w - CARD_PAD - nx, CARD_ROW), Align::Left);
    if let Some(m) = meta {
        let left = nx + nw + size::GAP_HALF;
        let mw = write_width(ui, text::META, m).min(x + w - CARD_PAD - left);
        write(ui, text::META, m, Rect::new(x + w - CARD_PAD - mw, y, mw, CARD_ROW), Align::Right);
    }
}

/// A hairline across a card at y, from the card's inner edge x and width.
pub fn hairline(ui: &Ui, x: f64, y: f64, w: f64) {
    ui.p.hline(x - CARD_PAD, y, w + CARD_PAD * 2.0, palette::GRAY_4);
}

/// A row's hover tint inside a card, for a row of the given inner x, y and width.
pub fn tint_rect(x: f64, y: f64, w: f64) -> Rect {
    Rect::new(x - CARD_TINT_OUT, y + TINT_INSET, w + CARD_TINT_OUT * 2.0, CARD_ROW - TINT_INSET * 2.0)
}

/// A settings card: its icon and name (and meta text at the right), then the rows `rows` adds
/// (inside the card's padding, each under its own hairline). Returns the card's height.
pub fn section(ui: &mut Ui, symbol: &str, name: &str, meta: Option<&str>, x: f64, y: f64, w: f64, rows: impl Fn(&mut Rows)) -> f64 {
    let (ix, iw, top) = (x + CARD_PAD, w - CARD_PAD * 2.0, y + CARD_ROW);
    let draw = |ui: &mut Ui| {
        let mut stack = Rows { ui, x: ix, w: iw, y: top };
        rows(&mut stack);
        stack.y - top
    };
    let h = CARD_ROW + ui.measure(draw);
    card_frame(ui, Rect::new(x, y, w, h), true);
    card_head(ui, symbol, name, meta, x, y, w);
    draw(ui);
    h
}

/// A switch that stands in a column: its icon, its name, whether it is on, whether it can be
/// changed now, and what a click does.
pub struct Cell<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub name: &'a str,
    pub tip: Option<&'a str>,
    pub on: bool,
    pub enabled: bool,
    pub click: Action,
}

/// A switch as a row in its column: its icon, mint while it is on, its name, and its switch. A
/// click anywhere on it flips it. One that can't be changed now is drawn in gray 8.
pub fn cell(ui: &mut Ui, c: &Cell, x: f64, y: f64, w: f64) {
    let click = c.enabled.then(|| c.click.clone());
    row_button(ui, &format!("{}.row", c.key), tint_rect(x, y, w), TINT_RADIUS, click);
    if let Some(t) = c.tip {
        ui.tip(t);
    }
    let mid = y + CARD_ROW / 2.0;
    let icon_ink = if !c.enabled { palette::GRAY_7 } else if c.on { role::ACCENT } else { palette::GRAY_9 };
    ui.p.symbol(c.symbol, icon::SIZE, icon_ink, Point::new(x + icon::SIZE / 2.0, mid));
    let nx = x + icon::SIZE + size::UNIT * 2.0;
    let style = if c.enabled { text::BODY } else { text::BODY.ink(palette::GRAY_8) };
    write(ui, style, c.name, Rect::new(nx, y, x + w - CONTROL_ROOM - nx, CARD_ROW), Align::Left);
    toggle_at_right(ui, &c.key, x + w, mid, c.on, c.enabled, c.click.clone());
}

/// Switches in two columns, a hairline over each line and one down between the columns, from the
/// inner x, y and width of a card. Returns the height.
pub fn cells(ui: &mut Ui, items: &[Cell], x: f64, y: f64, w: f64) -> f64 {
    let lines = items.len().div_ceil(2);
    let col_w = (w - CARD_PAD * 2.0) / 2.0;
    for (i, c) in items.iter().enumerate() {
        let (col, line) = (i % 2, i / 2);
        let ry = y + line as f64 * CARD_ROW;
        if col == 0 {
            hairline(ui, x, ry, w);
        }
        cell(ui, c, x + col as f64 * (col_w + CARD_PAD * 2.0), ry, col_w);
    }
    if lines > 0 {
        ui.p.vline(x + col_w + CARD_PAD, y, lines as f64 * CARD_ROW, palette::GRAY_4);
    }
    lines as f64 * CARD_ROW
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
            let pick = |i: usize| {
                let v = values[i];
                change(move |s| set(s, v))
            };
            if labels.len() <= 3 {
                segments_at_right(ui, key, right, mid, &strings(labels), selected, pick);
            } else {
                select_at_right(ui, key, right, mid, &strings(labels), selected, pick);
            }
        });
    }
}
