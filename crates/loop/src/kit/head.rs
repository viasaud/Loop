//! A page's head: its title row, the header with a summary line, a section heading, and the verdict
//! sentence.

use crate::ui::widgets::write;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{palette, metrics, size, text, Typo};

/// The page's header: its name, and under it a line of summary.
pub const TITLE_H: f64 = 34.0;

pub const SUMMARY_H: f64 = 16.0;

/// The width of a page's search field in its header.
pub const FILTER_W: f64 = 180.0;

/// A page's header: its name, and a line of summary under it, the room for a key at the right
/// left free when `key_room` is. Returns the height.
pub fn header(ui: &Ui, name: &str, summary: &str, x: f64, y: f64, w: f64, key_room: f64) -> f64 {
    write(ui, text::DISPLAY, name, Rect::new(x, y, w - key_room, TITLE_H), Align::Left);
    write(ui, text::META, summary, Rect::new(x, y + TITLE_H, w, SUMMARY_H), Align::Left);
    TITLE_H + SUMMARY_H
}

/// The title block at the top of every page: the page's name (`heading-24`), and its controls on
/// the trailing edge, drawn by `trailing`, which gets the right edge and the row's y; a small
/// control drawn there sits level with the title. Returns `HEADER_H`.
pub fn page_header(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64, trailing: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    // The title and the controls are pieces of one row, centred on its middle.
    ui.p.text_in(title, Typo::HEADING_24, palette::GRAY_10, Rect::new(x, y, w, size::SMALL), Align::Left, Truncate::Tail);
    trailing(ui, x + w, y);
    metrics::HEADER_H
}

/// `page_header` with nothing on the trailing edge.
pub fn page_title(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64) -> f64 {
    page_header(ui, title, x, y, w, |_, _, _| {})
}
