//! Tiles: raised plates that stand in a row, each a reading or a key. One surface serves them
//! all: lighter under the pointer and sunk while held when a click does something.

use crate::kit::{draw_figure, hairline, stack, Figure, GUTTER};
use crate::ui::ctx::{id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::Align;
use crate::ui::theme::{icon, palette, role, text, Color};
use crate::ui::widgets::{raised, sunken, write};

/// A tile's corners and the room inside them.
pub const TILE_RADIUS: f64 = 10.0;
pub const TILE_PAD: f64 = 12.0;

/// The surface of a tile at `r`, with the pointer's light on it (0 to 1) and whether it is held.
/// `outlined` plates are gray 3 under a hairline ring; the others are gray 4, as the keys of a
/// list of actions are.
pub fn plate(ui: &Ui, r: Rect, radius: f64, outlined: bool, lit: f64, pressed: bool) {
    if ui.dry() {
        return;
    }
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
pub fn press_plate(ui: &mut Ui, key: &str, r: Rect, radius: f64, outlined: bool, tip: Option<&str>, click: Option<Action>) -> f64 {
    let live = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    if let Some(tip) = tip {
        ui.tip(tip);
    }
    let lit = ui.lit(hover && live);
    plate(ui, r, radius, outlined, lit, pressed && live);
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

/// Keys in one line across a card's row, all the same width, under a hairline. Returns the height.
pub fn key_tiles(ui: &mut Ui, items: &[KeyTile], x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let n = items.len().max(1) as f64;
    let tw = (w - KEY_GAP * (n - 1.0)) / n;
    for (i, t) in items.iter().enumerate() {
        key_tile(ui, t, Rect::new(x + i as f64 * (tw + KEY_GAP), y + KEY_ROW_PAD, tw, KEY_TILE_H));
    }
    KEY_ROW_PAD + KEY_TILE_H + KEY_ROW_PAD
}

/// A key that is on or off, as a room is on a home panel: its icon at the top, mint while on, and
/// its name and figure at the foot. One that can't be changed now is drawn in the grays of a
/// disabled control.
fn key_tile(ui: &mut Ui, t: &KeyTile, r: Rect) {
    press_plate(ui, &t.key, r, TILE_RADIUS, true, t.tip, t.enabled.then(|| t.click.clone()));
    let (icon_ink, name_ink, value_ink) = match (t.enabled, t.on) {
        (false, _) => (palette::GRAY_7, palette::GRAY_8, palette::GRAY_7),
        (true, true) => (role::ACCENT, palette::GRAY_10, palette::GRAY_9),
        (true, false) => (palette::GRAY_8, palette::GRAY_9, palette::GRAY_8),
    };
    let ix = r.x + TILE_PAD;
    ui.p.symbol(t.symbol, icon::SIZE, icon_ink, Point::new(ix + icon::SIZE / 2.0, r.y + TILE_PAD + icon::SIZE / 2.0));
    let room = r.w - TILE_PAD * 2.0;
    write(ui, text::BODY.ink(name_ink), t.name, Rect::new(ix, r.max_y() - KEY_LINES, room, 20.0), Align::Left);
    write(ui, text::META.ink(value_ink), &t.value, Rect::new(ix, r.max_y() - KEY_LINES + 18.0, room, 16.0), Align::Left);
}

// MARK: Readouts

/// A reading: what it is and an icon, the figure, and a meter under it.
pub struct Readout {
    pub key: &'static str,
    pub label: String,
    pub symbol: &'static str,
    pub icon_ink: Color,
    pub figure: Figure,
    pub figure_ink: Color,
    /// How far the meter is filled, 0 to 1, and in what colour.
    pub meter: f64,
    pub meter_ink: Color,
    pub tip: Option<String>,
}

/// A readout tile's height.
pub const READOUT_H: f64 = 90.0;

/// `items` as equal tiles in one row at x, y across w. Returns the row's height.
pub fn readouts(ui: &mut Ui, items: &[Readout], x: f64, y: f64, w: f64) -> f64 {
    let n = items.len().max(1) as f64;
    let tw = (w - GUTTER * (n - 1.0)) / n;
    for (i, t) in items.iter().enumerate() {
        let r = Rect::new(x + i as f64 * (tw + GUTTER), y, tw, READOUT_H);
        if t.tip.is_some() {
            press_plate(ui, t.key, r, TILE_RADIUS, true, t.tip.as_deref(), None);
        } else {
            plate(ui, r, TILE_RADIUS, true, 0.0, false);
        }
        let (ix, room) = (r.x + TILE_PAD, r.w - TILE_PAD * 2.0);
        let top = r.y + TILE_PAD;
        write(ui, text::META, &t.label, Rect::new(ix, top, room - icon::SIZE - 6.0, 16.0), Align::Left);
        ui.p.symbol(t.symbol, icon::SIZE, t.icon_ink, Point::new(ix + room - icon::SIZE / 2.0, top + 8.0));
        draw_figure(ui, &t.figure, t.figure_ink, ix, top + 26.0);
        let my = top + 26.0 + 28.0 + 10.0;
        stack(ui, ix, my, room, 2.0, &[(t.meter.clamp(0.0, 1.0) * 100.0, t.meter_ink)]);
    }
    READOUT_H
}
