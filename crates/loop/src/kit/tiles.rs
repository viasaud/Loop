//! Tiles: raised plates that stand in a row, each a reading or a key. One surface serves them
//! all: lighter under the pointer and sunk while held when a click does something.

use crate::ui::num::fl;
use crate::kit::{hairline, GUTTER};
use crate::ui::ctx::{id, Action, Ui, lit};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::Align;
use crate::ui::theme::{icon, palette, role, size, text, Color, Width};
use crate::ui::widgets::{raised, sunken, write, write_width};

/// A tile's corners and the room inside them.
pub const TILE_RADIUS: f64 = 10.0;
pub const TILE_PAD: f64 = 12.0;

/// How a plate's surface reads: gray 3 under a hairline ring, or plain gray 4.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Plate {
    Outlined,
    Flat,
}

/// The surface of a tile at `r`, with the pointer's light on it (0 to 1) and whether it is held.
/// `outlined` plates are gray 3 under a hairline ring; the others are gray 4, as the keys of a
/// list of actions are.
pub fn plate(ui: &Ui, r: Rect, radius: f64, style: Plate, lit: f64, pressed: bool) {
    if ui.dry() {
        return;
    }
    let outlined = style == Plate::Outlined;
    let (base, up) = if outlined { (palette::GRAY_3, palette::GRAY_4) } else { (palette::GRAY_4, palette::GRAY_5) };
    if pressed {
        sunken(ui, r, radius, palette::GRAY_3);
    } else {
        raised(ui, r, radius, base.mix(up, lit));
    }
    if outlined {
        ui.p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, palette::GRAY_4.mix(palette::GRAY_5, lit), 1.0);
    }
}

/// A plate that answers the pointer: its region, its tooltip, and its surface lit while the
/// pointer is on it and a click can run (`click` is None for one that can't). Returns the plate's
/// region's light, for what is drawn on it.
pub fn press_plate(ui: &mut Ui, key: &str, r: Rect, radius: f64, style: Plate, tip: Option<&str>, click: Option<Action>) -> f64 {
    let live = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    if let Some(tip) = tip {
        ui.tip(tip);
    }
    let lit = lit(hover && live);
    plate(ui, r, radius, style, lit, pressed && live);
    lit
}

// MARK: Keys

/// A key among a line of them: its icon, its name, a figure under it, whether it is on, whether
/// it can be changed now, and what a click does.
pub struct KeyTile<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub name: &'a str,
    pub value: String,
    pub tip: Option<&'a str>,
    pub on: bool,
    pub enabled: bool,
    pub click: Action,
}

/// The keys' height, the room round them in their row, and between them.
const KEY_TILE_H: f64 = 76.0;
const KEY_ROW_PAD: f64 = 12.0;
const KEY_GAP: f64 = 8.0;
/// From a key's foot up to the top of its name, with its figure under it.
const KEY_LINES: f64 = 42.0;

/// Keys in one line across a card's row, all the same width, under a hairline: each a key that is
/// on or off, as a room is on a home panel, its icon at the top, mint while on, and its name and
/// figure at the foot. One that can't be changed now is drawn in the grays of a disabled control.
/// Returns the height.
pub fn key_tiles(ui: &mut Ui, items: &[KeyTile], x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let count = fl(items.len().max(1));
    let tile_w = (w - KEY_GAP * (count - 1.0)) / count;
    for (at, tile) in items.iter().enumerate() {
        let r = Rect::new(x + fl(at) * (tile_w + KEY_GAP), y + KEY_ROW_PAD, tile_w, KEY_TILE_H);
        press_plate(ui, &tile.key, r, TILE_RADIUS, Plate::Outlined, tile.tip, tile.enabled.then(|| tile.click.clone()));
        let (icon_ink, name_ink, value_ink) = match (tile.enabled, tile.on) {
            (false, _) => (palette::GRAY_7, palette::GRAY_8, palette::GRAY_7),
            (true, true) => (role::ACCENT, palette::GRAY_10, palette::GRAY_9),
            (true, false) => (palette::GRAY_8, palette::GRAY_9, palette::GRAY_8),
        };
        let ix = r.x + TILE_PAD;
        ui.p.symbol(tile.symbol, icon::SIZE, icon_ink, Point::new(ix + icon::SIZE / 2.0, r.y + TILE_PAD + icon::SIZE / 2.0));
        let room = r.w - TILE_PAD * 2.0;
        write(ui, text::BODY.ink(name_ink), tile.name, Rect::new(ix, r.max_y() - KEY_LINES, room, 20.0), Align::Left);
        write(ui, text::META.ink(value_ink), &tile.value, Rect::new(ix, r.max_y() - KEY_LINES + 18.0, room, 16.0), Align::Left);
    }
    KEY_ROW_PAD + KEY_TILE_H + KEY_ROW_PAD
}

// MARK: Actions

/// An action as a key in a grid: its icon and its name, and whether its icon is a mint check
/// (it just ran) in place of its own.
pub struct ActionKey<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub done: bool,
    pub name: &'a str,
    pub tip: Option<&'a str>,
    pub click: Action,
}

/// The grid's columns, an action key's height, the room inside it at either end, its corners, and
/// the room above and below the grid.
const ACTION_COLS: usize = 3;
const ACTION_H: f64 = 36.0;
const ACTION_INSET: f64 = 12.0;
const ACTION_RADIUS: f64 = 8.0;
const ACTION_PAD: f64 = 12.0;

/// Action keys in even columns across w, `GUTTER` apart, from x, y. Every name is set in the one
/// style: body text, in the narrower widths of the face if the longest needs them to fit, so no
/// name is cut and none is set apart. Returns the grid's height, none without keys.
pub fn action_keys(ui: &mut Ui, items: &[ActionKey], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let key_w = (w - GUTTER * fl(ACTION_COLS - 1)) / fl(ACTION_COLS);
    let room = key_w - ACTION_INSET * 2.0 - icon::SIZE - size::UNIT * 2.0;
    let fits = |style| items.iter().all(|key| write_width(ui, style, key.name) <= room);
    let mut style = text::BODY;
    for width in [Width::SemiCondensed, Width::Condensed] {
        if fits(style) {
            break;
        }
        style.typo.width = width;
    }
    for (at, key) in items.iter().enumerate() {
        let (col, row) = (at % ACTION_COLS, at / ACTION_COLS);
        let r = Rect::new(x + fl(col) * (key_w + GUTTER), y + ACTION_PAD + fl(row) * (ACTION_H + GUTTER), key_w, ACTION_H);
        press_plate(ui, &key.key, r, ACTION_RADIUS, Plate::Flat, key.tip, Some(key.click.clone()));
        // Once it has run, a mint check stands in for its icon a moment.
        let (symbol, ink) = if key.done { ("checkmark", role::ACCENT) } else { (key.symbol, palette::GRAY_10) };
        ui.p.symbol(symbol, icon::SIZE, ink, Point::new(r.x + ACTION_INSET + icon::SIZE / 2.0, r.mid_y()));
        let nx = r.x + ACTION_INSET + icon::SIZE + size::UNIT * 2.0;
        write(ui, style, key.name, Rect::new(nx, r.y, r.max_x() - ACTION_INSET - nx, r.h), Align::Left);
    }
    action_keys_height(items.len())
}

/// The height `action_keys` takes for `count` keys.
pub fn action_keys_height(count: usize) -> f64 {
    if count == 0 {
        return 0.0;
    }
    ACTION_PAD + fl(count.div_ceil(ACTION_COLS)) * (ACTION_H + GUTTER) - GUTTER + ACTION_PAD
}

/// A round key holding one icon, `r` across: raised, lighter under the pointer, sunk while held.
/// `symbol` is drawn in `ink`.
pub fn icon_key(ui: &mut Ui, key: &str, r: Rect, symbol: &str, ink: Color, tip: &str, click: Action) {
    press_plate(ui, key, r, r.w / 2.0, Plate::Outlined, Some(tip), Some(click));
    ui.p.symbol(symbol, icon::SIZE, ink, Point::new(r.mid_x(), r.mid_y()));
}
