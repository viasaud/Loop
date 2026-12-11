//! The notice slot on a page's title row: the one thing that needs saying now, in a place that is
//! always there, so its arrival moves nothing.

use super::TINT_RADIUS;
use crate::ui::ctx::{Action, Ui};
use crate::ui::geom::{Point, Rect, Slot};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{icon, metrics, palette, size, text, Color, Typo};
use crate::ui::widgets::{row_button, write, write_width};

/// What the slot says: a symbol and words in an ink, how many more are going on besides, and what
/// a click opens.
pub struct Notice<'a> {
    pub key: &'a str,
    pub symbol: Option<&'a str>,
    pub words: &'a str,
    pub ink: Color,
    pub more: usize,
    pub click: Option<Action>,
}

/// The slot's width: the same whether it says something or not, so the title never gives room up
/// when a notice arrives.
fn slot_width(w: f64) -> f64 {
    (w * 0.4).min(240.0)
}

const SLOT_GAP: f64 = 12.0;
const SLOT_PAD: f64 = 8.0;

/// `page_header` with the notice slot on the trailing edge: the title takes what is left of the
/// row beside the slot, and `notice` right-aligned in it, its words cut to fit. Returns the
/// header's height, which a notice never changes.
pub fn titled_header(ui: &mut Ui, title: &str, Slot { x, y, w }: Slot, notice: Option<&Notice>) -> f64 {
    let slot = slot_width(w);
    ui.p.text_in(title, Typo::HEADING_24, palette::GRAY_10, Rect::new(x, y, (w - slot - SLOT_GAP).max(0.0), size::SMALL), Align::Left, Truncate::Tail);
    if let Some(n) = notice {
        draw(ui, n, x + w, y, slot);
    }
    metrics::HEADER_H
}

fn draw(ui: &mut Ui, n: &Notice, right: f64, y: f64, slot: f64) {
    let more = if n.more > 0 { format!("+{}", n.more) } else { String::new() };
    let more_w = if more.is_empty() { 0.0 } else { write_width(ui, text::META, &more) + 6.0 };
    let lead = if n.symbol.is_some() { icon::SIZE + 6.0 } else { 0.0 };
    let words_room = (slot - SLOT_PAD * 2.0 - lead - more_w).max(0.0);
    let style = text::BODY.ink(n.ink);
    let words_w = write_width(ui, style, n.words).min(words_room);
    let content = lead + words_w + more_w;
    let left = right - content - SLOT_PAD * 2.0;
    let area = Rect::new(left, y, content + SLOT_PAD * 2.0, size::SMALL);
    row_button(ui, n.key, area, TINT_RADIUS, n.click.clone());
    let mid = y + size::SMALL / 2.0;
    let mut cx = left + SLOT_PAD;
    if let Some(s) = n.symbol {
        ui.p.symbol(s, icon::SIZE, n.ink, Point::new(cx + icon::SIZE / 2.0, mid));
        cx += lead;
    }
    ui.p.text_in(n.words, style.typo, style.ink, Rect::new(cx, y, words_w + 1.0, size::SMALL), Align::Left, Truncate::Middle);
    if !more.is_empty() {
        write(ui, text::META, &more, Rect::new(cx + words_w + 6.0, y, more_w, size::SMALL), Align::Left);
    }
}
