//! Tiles: raised plates, each a key. One surface serves them
//! all: lighter under the pointer and sunk while held when a click does something.

use crate::ui::num::fl;
use crate::kit::{hairline, GUTTER};
use crate::ui::ctx::{id, Action, Ui, lit};
use crate::ui::geom::{Point, Rect, Slot};
use crate::ui::paint::Align;
use crate::ui::theme::{icon, palette, role, size, text, Color, Width};
use crate::ui::widgets::{raised, sunken, write, write_width};

/// How a plate's surface reads: gray 3 under a hairline ring, or plain gray 4.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Plate {
    Outlined,
    Flat,
}

/// A tile that answers the pointer: its region, its tooltip, and its surface lit while the pointer
/// is on it and a click can run (`click` is None for one that can't), sunk while held. A flat plate is gray 4, as
/// the keys of a list of actions are.
fn press_plate(ui: &mut Ui, key: &str, r: Rect, radius: f64, style: Plate, tip: Option<&str>, click: Option<Action>) {
    let live = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    if let Some(tip) = tip {
        ui.tip(tip);
    }
    if ui.dry() {
        return;
    }
    let lit = lit(hover && live);
    let (base, up) = match style {
        Plate::Outlined => (palette::GRAY_3, palette::GRAY_4),
        Plate::Flat => (palette::GRAY_4, palette::GRAY_5),
    };
    if pressed && live {
        sunken(ui, r, radius, palette::GRAY_3);
    } else {
        raised(ui, r, radius, base.mix(up, lit));
    }
    if style == Plate::Outlined {
        ui.p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, palette::GRAY_4.mix(palette::GRAY_5, lit), 1.0);
    }
}

// MARK: Actions

/// What an action key's icon says: nothing, that it just ran (a mint check in place of its own),
/// or whether what it sets is on (its own icon, mint) or off (gray).
#[derive(Clone, Copy)]
pub enum KeyMark {
    Plain,
    Done,
    On(bool),
}

/// A key in a grid: its icon and its name, and what its icon says.
pub struct ActionKey<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub mark: KeyMark,
    pub name: &'a str,
    pub tip: Option<&'a str>,
    pub click: Action,
}

/// A key's height, the room inside it at either end, its corners, and the room above and below
/// the grid.
const ACTION_H: f64 = 36.0;
const ACTION_INSET: f64 = 12.0;
const ACTION_RADIUS: f64 = 8.0;
const ACTION_PAD: f64 = 12.0;

/// Action keys in `cols` even columns across w, `GUTTER` apart, under a hairline, from x, y. Every name is set in the one
/// style: body text, in the narrower widths of the face if the longest needs them to fit, so no
/// name is cut and none is set apart. Returns the grid's height, none without keys.
pub fn action_keys(ui: &mut Ui, items: &[ActionKey], cols: usize, at @ Slot { x, y, w }: Slot) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    hairline(ui, at);
    let key_w = (w - GUTTER * fl(cols - 1)) / fl(cols);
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
        let (col, row) = (at % cols, at / cols);
        let r = Rect::new(x + fl(col) * (key_w + GUTTER), y + ACTION_PAD + fl(row) * (ACTION_H + GUTTER), key_w, ACTION_H);
        press_plate(ui, &key.key, r, ACTION_RADIUS, Plate::Flat, key.tip, Some(key.click.clone()));
        // Once it has run, a check stands in for its icon a moment. A key that is off dims its
        // name with its icon, so on and off read from the whole key.
        let (symbol, ink) = match key.mark {
            KeyMark::Plain => (key.symbol, palette::GRAY_10),
            KeyMark::Done => ("checkmark", role::ACCENT),
            KeyMark::On(on) => (key.symbol, if on { role::ACCENT } else { palette::GRAY_8 }),
        };
        ui.p.symbol(symbol, icon::SIZE, ink, Point::new(r.x + ACTION_INSET + icon::SIZE / 2.0, r.mid_y()));
        let nx = r.x + ACTION_INSET + icon::SIZE + size::UNIT * 2.0;
        let name_ink = if matches!(key.mark, KeyMark::On(false)) { palette::GRAY_8 } else { style.ink };
        write(ui, text::Style { ink: name_ink, ..style }, key.name, Rect::new(nx, r.y, r.max_x() - ACTION_INSET - nx, r.h), Align::Left);
    }
    action_keys_height(items.len(), cols)
}

/// The height `action_keys` takes for `count` keys in `cols` columns.
pub fn action_keys_height(count: usize, cols: usize) -> f64 {
    if count == 0 {
        return 0.0;
    }
    ACTION_PAD + fl(count.div_ceil(cols)) * (ACTION_H + GUTTER) - GUTTER + ACTION_PAD
}

/// A round key holding one icon, `r` across: raised, lighter under the pointer, sunk while held.
/// `symbol` is drawn in `ink`.
pub fn icon_key(ui: &mut Ui, key: &str, r: Rect, symbol: &str, ink: Color, tip: &str, click: Action) {
    press_plate(ui, key, r, r.w / 2.0, Plate::Outlined, Some(tip), Some(click));
    ui.p.symbol(symbol, icon::SIZE, ink, Point::new(r.mid_x(), r.mid_y()));
}
