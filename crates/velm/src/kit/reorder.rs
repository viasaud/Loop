//! A card that is a list to put in order: a tick for each row, its icon, its name and a grip to
//! drag it by.

use crate::ui::num::fl;
use crate::kit::{card_frame, card_head, hairline, tint_rect, CARD_PAD, CARD_ROW, CARD_TINT_OUT, TINT_RADIUS};
use crate::ui::ctx::{id, Action, Ui};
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
pub fn reorder_list(ui: &mut Ui, list: &Reorder, place: &dyn Fn(usize, usize, bool) -> Action, cx: f64, cy: f64, cw: f64) -> f64 {
    let rows = &list.rows;
    let n = rows.len();
    let (x, w, top) = (cx + CARD_PAD, cw - CARD_PAD * 2.0, cy + CARD_ROW);
    let h = CARD_ROW + fl(n) * CARD_ROW;
    card_frame(ui, Rect::new(cx, cy, cw, h), true);
    card_head(ui, list.symbol, list.title, None, cx, cy, cw);
    let nw = write_width(ui, text::META, list.note);
    write(ui, text::META, list.note, Rect::new(x + w - nw, cy, nw, CARD_ROW), Align::Right);
    if n == 0 {
        return CARD_ROW;
    }
    for k in 0..n {
        hairline(ui, x, top + fl(k) * CARD_ROW, w);
    }
    let drag_id = id(&format!("{}.drag", list.key));
    let taken = taken_row(ui, drag_id, top, n);
    let from = taken.map(|(f, _)| f);
    // A row stays among its own kind.
    let kind = from.map(|f| {
        let same: Vec<usize> = (0..n).filter(|&i| rows[i].group == rows[f].group).collect();
        (same[0], same[same.len() - 1])
    });
    let to = kind.zip(ui.mouse).map(|((lo, hi), m)| slot_at(m.y, top, n).clamp(lo, hi));

    // One region a slot, its click a drop there, or a tick when it is where the press began.
    for (k, row) in rows.iter().enumerate() {
        let target = kind.map_or(k, |(lo, hi)| k.clamp(lo, hi));
        let click = match from {
            Some(f) if f != k => place(f, target, k > f),
            _ => row.tick.clone(),
        };
        ui.hit(drag_id, Rect::new(x - CARD_TINT_OUT, top + fl(k) * CARD_ROW, w + CARD_TINT_OUT * 2.0, CARD_ROW), Some(click));
    }

    // Where each row is drawn: in order, or with the one taken moved to where it would drop.
    let mut shown_order: Vec<usize> = (0..n).collect();
    if let (Some(f), Some(to)) = (from, to) {
        let item = shown_order.remove(f);
        shown_order.insert(to, item);
    }
    for (slot, &i) in shown_order.iter().enumerate() {
        if from == Some(i) {
            continue;
        }
        let slot_y = top + fl(slot) * CARD_ROW;
        let ry = ui.glide(id(&format!("{}.y.{}", list.key, rows[i].key)), slot_y, motion::CONTROL);
        let hovered = taken.is_none() && ui.mouse.is_some_and(|m| m.y >= slot_y && m.y < slot_y + CARD_ROW && m.x >= x - CARD_TINT_OUT && m.x <= x + w + CARD_TINT_OUT);
        let lit = ui.lit(hovered);
        if lit > 0.0 {
            ui.p.fill_round(tint_rect(x, ry, w), TINT_RADIUS, palette::GRAY_4.alpha(lit));
        }
        reorder_row(ui, list.key, &rows[i], taken.is_none(), x, ry, w);
    }
    // The row taken, over the rest, kept within the list.
    if let (Some((f, grab)), Some(m)) = (taken, ui.mouse) {
        let ry = (m.y - grab).clamp(top, top + fl(n - 1) * CARD_ROW);
        // Placed at once when it is let go, rather than gliding back from where it was.
        let _ = ui.glide(id(&format!("{}.y.{}", list.key, rows[f].key)), ry, 0.0);
        raised(ui, tint_rect(x, ry, w), TINT_RADIUS, palette::GRAY_4);
        reorder_row(ui, list.key, &rows[f], false, x, ry, w);
    }
    h
}

/// The row of `n`, the first at `top`, that `py` is on; the nearest end's when it is past them.
fn slot_at(py: f64, top: f64, n: usize) -> usize {
    (((py - top) / CARD_ROW).floor().max(0.0) as usize).min(n - 1)
}

/// The row taken and where on it, while a press that began on a row is held.
fn taken_row(ui: &Ui, drag_id: u64, top: f64, n: usize) -> Option<(usize, f64)> {
    let held = ui.pressed == Some(drag_id);
    let taken = if held {
        DRAG.with(Cell::get).or_else(|| ui.mouse.map(|m| (slot_at(m.y, top, n), m.y - top - fl(slot_at(m.y, top, n)) * CARD_ROW)))
    } else {
        None
    };
    DRAG.with(|d| d.set(taken));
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
