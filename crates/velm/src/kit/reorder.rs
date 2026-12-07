//! A card that is a list to put in order: a tick for each row, its icon, its name and a grip to
//! drag it by.

use crate::ui::num::{fl, index};
use crate::kit::{card_frame, card_head, hairline, tint_rect, CARD_PAD, CARD_ROW, CARD_TINT_OUT, TINT_RADIUS};
use crate::ui::ctx::{id, Action, Ui, lit};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion;
use crate::ui::paint::Align;
use crate::ui::theme::{icon, palette, size, text};
use crate::ui::widgets::{checkbox, raised, write, write_width};
use std::cell::Cell;

/// One row of the list: what it is called, whether it is ticked, what ticking does, and the
/// group it stays among when dragged.
pub struct ReorderRow<'a> {
    pub key: String,
    pub symbol: &'a str,
    pub name: &'a str,
    pub ticked: bool,
    /// Its icon is drawn a step quieter.
    pub quiet: bool,
    pub group: usize,
    pub tick: Action,
}

/// The list: its card's icon and title, the note at the head's right, and the rows.
pub struct Reorder<'a> {
    pub key: &'a str,
    pub symbol: &'a str,
    pub title: &'a str,
    pub note: &'a str,
    pub rows: Vec<ReorderRow<'a>>,
}

thread_local! {
    /// While a row is dragged: its place, and how far down it the pointer took it.
    static DRAG: Cell<Option<(usize, f64)>> = const { Cell::new(None) };
}

/// The width of a row's grip.
const GRIP: f64 = 8.0;

/// The list as a card, rows in order, which a row dragged to another place changes: `place` gives
/// the action that moves row `from` onto row `onto` (after it when `after`). A click on a row,
/// without dragging, ticks it. Returns the card's height.
///
/// Every row's region shares one id, so a press on one row and a release on another runs the
/// second's click (`app::pointer`); each click was made while the drag was drawn, so it knows
/// which row was taken. While dragging, the row taken follows the pointer, lifted, and the rest
/// slide to open its place.
pub fn reorder_list(ui: &mut Ui, list: &Reorder, place: &dyn Fn(usize, usize, bool) -> Action, x: f64, y: f64, w: f64) -> f64 {
    let rows = &list.rows;
    let count = rows.len();
    let (left, width, top) = (x + CARD_PAD, w - CARD_PAD * 2.0, y + CARD_ROW);
    let height = CARD_ROW + fl(count) * CARD_ROW;
    card_frame(ui, Rect::new(x, y, w, height), true);
    card_head(ui, list.symbol, list.title, None, x, y, w);
    let note_w = write_width(ui, text::META, list.note);
    write(ui, text::META, list.note, Rect::new(left + width - note_w, y, note_w, CARD_ROW), Align::Right);
    if count == 0 {
        return CARD_ROW;
    }
    for at in 0..count {
        hairline(ui, left, top + fl(at) * CARD_ROW, width);
    }
    let drag_id = id(&format!("{}.drag", list.key));
    let taken = taken_row(ui, drag_id, top, count);
    let from = taken.map(|(row, _)| row);
    // A row stays among its own kind.
    let kind = from.and_then(|row| {
        let group = rows.get(row)?.group;
        let same = || rows.iter().enumerate().filter(move |(_, other)| other.group == group).map(|(at, _)| at);
        Some((same().next()?, same().next_back()?))
    });
    let to = kind.zip(ui.mouse).map(|((lo, hi), m)| slot_at(m.y, top, count).clamp(lo, hi));

    // One region a slot, its click a drop there, or a tick when it is where the press began.
    for (at, row) in rows.iter().enumerate() {
        let target = kind.map_or(at, |(lo, hi)| at.clamp(lo, hi));
        let click = match from {
            Some(taken) if taken != at => place(taken, target, at > taken),
            _ => row.tick.clone(),
        };
        ui.hit(drag_id, Rect::new(left - CARD_TINT_OUT, top + fl(at) * CARD_ROW, width + CARD_TINT_OUT * 2.0, CARD_ROW), Some(click));
    }

    // Where each row is drawn: in order, or with the one taken moved to where it would drop.
    let mut shown: Vec<(usize, &ReorderRow)> = rows.iter().enumerate().collect();
    if let (Some(row), Some(to)) = (from, to) {
        let item = shown.remove(row);
        shown.insert(to, item);
    }
    for (slot, &(at, row)) in shown.iter().enumerate() {
        if from == Some(at) {
            continue;
        }
        let slot_y = top + fl(slot) * CARD_ROW;
        let row_y = ui.glide(id(&format!("{}.y.{}", list.key, row.key)), slot_y, motion::CONTROL);
        let hovered = taken.is_none() && ui.mouse.is_some_and(|m| m.y >= slot_y && m.y < slot_y + CARD_ROW && m.x >= left - CARD_TINT_OUT && m.x <= left + width + CARD_TINT_OUT);
        let light = lit(hovered);
        if light > 0.0 {
            ui.p.fill_round(tint_rect(left, row_y, width), TINT_RADIUS, palette::GRAY_4.alpha(light));
        }
        reorder_row(ui, list.key, row, taken.is_none(), left, row_y, width);
    }
    // The row taken, over the rest, kept within the list.
    if let (Some((_, grab)), Some(m), Some(row)) = (taken, ui.mouse, taken.and_then(|(at, _)| rows.get(at))) {
        let row_y = (m.y - grab).clamp(top, top + fl(count - 1) * CARD_ROW);
        // Placed at once when it is let go, rather than gliding back from where it was.
        let _ = ui.glide(id(&format!("{}.y.{}", list.key, row.key)), row_y, 0.0);
        raised(ui, tint_rect(left, row_y, width), TINT_RADIUS, palette::GRAY_4);
        reorder_row(ui, list.key, row, false, left, row_y, width);
    }
    height
}

/// The row of `count`, the first at `top`, that `py` is on; the nearest end's when it is past them.
fn slot_at(py: f64, top: f64, count: usize) -> usize {
    index((py - top) / CARD_ROW).min(count - 1)
}

/// The row taken and where on it, while a press that began on a row is held.
fn taken_row(ui: &Ui, drag_id: u64, top: f64, count: usize) -> Option<(usize, f64)> {
    let held = ui.pressed == Some(drag_id);
    let taken = if held {
        DRAG.with(Cell::get).or_else(|| ui.mouse.map(|m| (slot_at(m.y, top, count), m.y - top - fl(slot_at(m.y, top, count)) * CARD_ROW)))
    } else {
        None
    };
    DRAG.with(|drag| drag.set(taken));
    taken
}

/// One row at y: its tick, its icon, its name, and the grip it is dragged by. The tick takes its
/// own click only where the row isn't being carried.
fn reorder_row(ui: &mut Ui, list: &str, row: &ReorderRow, live: bool, x: f64, y: f64, w: f64) {
    let mid = y + CARD_ROW / 2.0;
    let before = ui.hits.len();
    checkbox(ui, &format!("{list}.tick.{}", row.key), x, mid - size::TINY / 2.0, "", row.ticked, true, row.tick.clone());
    if !live {
        // Carried, its tick would sit under the pointer and take the drop: it is only drawn.
        ui.hits.truncate(before);
    }
    let ix = x + size::GAP + icon::SIZE / 2.0;
    ui.p.symbol(row.symbol, icon::SIZE, if row.quiet { palette::GRAY_9 } else { palette::GRAY_10 }, Point::new(ix, mid));
    let nx = ix + icon::SIZE / 2.0 + size::GAP_HALF - 2.0;
    write(ui, text::BODY, row.name, Rect::new(nx, y, x + w - GRIP - size::GAP_HALF - nx, CARD_ROW), Align::Left);
    grip(ui, x + w - GRIP, mid);
}

/// Six dots in two columns, `GRIP` wide from x, centred on `mid`: the place a row is dragged by.
fn grip(ui: &Ui, x: f64, mid: f64) {
    for (c, r) in (0..2).flat_map(|c| (0..3).map(move |r| (c, r))) {
        let center = Point::new(x + 1.5 + f64::from(c) * 5.0, mid - 5.0 + f64::from(r) * 5.0);
        ui.p.circle(center, 1.25, palette::GRAY_8);
    }
}
