//! A page's head: its title row, the header with a summary line, a section heading, and the verdict
//! sentence.

use super::*;
use crate::ui::widgets::*;
use crate::ui::ctx::{Ui, id, Action};
use crate::ui::geom::{Rect, Point};
use crate::ui::paint::{Align, baseline, line_height, Truncate};
use crate::ui::theme::{palette, icon, metrics, role, size, text, Color, Typo};

/// The page's header: its name, and under it a line of summary.
pub const TITLE_H: f64 = 34.0;

pub const SUMMARY_H: f64 = 16.0;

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

/// A section's heading (`heading-16`), and a count after it in secondary text. Returns its height.
pub fn heading(ui: &Ui, title: &str, count: Option<&str>, x: f64, y: f64) -> f64 {
    let tw = ui.p.text(title, Typo::HEADING_16, palette::GRAY_10, x, y);
    if let Some(c) = count {
        // Read on from the title in a smaller size: on the title's baseline.
        let at = Rect::new(x + tw + 8.0, y, ui.p.text_width(c, Typo::LABEL_14), 0.0);
        ui.p.text_at_baseline(c, Typo::LABEL_14, palette::GRAY_9, at, y + baseline(Typo::HEADING_16), Align::Left, Truncate::Tail);
    }
    line_height(Typo::HEADING_16)
}

/// The page's sentence: the headline, in its state's colour (`heading-32`, stepping down to fit), and
/// under it up to two lines (`copy-14`, the size of a hardware page's line under its figure) in
/// `ink` saying why. With `link`, the block is a way to
/// what it is about: the detail lights up under the pointer and a chevron follows its last word.
/// Returns the height.
pub fn verdict(ui: &mut Ui, headline: &str, detail: &str, state: Color, ink: Color, link: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    // Nothing before it: the headline says the state in its colour, as a page's figure does.
    // Medium, not the class's semibold: a sentence of OpenMono at 32 points in semibold is a
    // block of heavy strokes louder than anything it says. Figures keep semibold (`lead`).
    verdict_in(ui, Typo { weight: 500, ..Typo::HEADING_32 }, headline, detail, state, ink, link, x, y, w)
}

/// `verdict` with the headline in `head`: a smaller class for a headline that names a thing
/// rather than says a state.
pub fn verdict_in(ui: &mut Ui, head: Typo, headline: &str, detail: &str, state: Color, ink: Color, link: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    let body = Typo::COPY_14;
    let hh = line_height(head);
    let dh = line_height(body);
    let linked = link.is_some();
    let chevron_room = if linked { 22.0 } else { 0.0 };
    // The detail often names the app to blame at its end: it gets a second line rather than
    // losing that end.
    let lines = if detail.is_empty() { Vec::new() } else { wrap(ui, detail, body, w - chevron_room, 2) };
    let gap = size::UNIT;
    let h = if lines.is_empty() { hh } else { hh + gap + lines.len() as f64 * dh };
    let hover = link.is_some_and(|(key, click)| ui.hit(id(key), Rect::new(x, y, w, h), Some(click)).0);
    // Idle, waiting or only worth knowing, it is plain text: the quiet gray is too faint for a
    // headline, and a note's ink is the text's own.
    let head_ink = if state == role::QUIET || state == role::INFO { palette::GRAY_10 } else { state };
    // A headline naming an app can be long: it steps down Geist's headings before it is cut.
    fit_text(ui, headline, head, head_ink, Rect::new(x, y, w, hh));
    let ink = if hover { palette::GRAY_10 } else { ink };
    // The lines under the headline stack on their baselines, a line's height apart.
    let (mut ly, mut lw) = (y + hh + gap, 0.0);
    for line in &lines {
        lw = ui.p.text_at_baseline(line, body, ink, Rect::new(x, ly, w - chevron_room, dh), ly + baseline(body), Align::Left, Truncate::Tail);
        ly += dh;
    }
    if linked && !lines.is_empty() {
        // After the last word, on the middle of its capitals.
        let mid = ly - dh + baseline(body) - crate::ui::paint::cap_height(body) / 2.0;
        ui.p.symbol("chevron.right", icon::SIZE, ink, Point::new(x + lw + 10.0 + if hover { 2.0 } else { 0.0 }, mid));
    }
    h
}
