//! A page's head: its title row, with its controls on the trailing edge. A page carries no
//! subtitle, tagline or summary under its title: what it needs to say goes in its cards.

use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{palette, metrics, size, Typo};

/// The height of a line of words under a page's title: a condition macOS reports, never a summary.
pub const SUMMARY_H: f64 = 16.0;

/// The width of a page's search field in its header.
pub const FILTER_W: f64 = 180.0;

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
