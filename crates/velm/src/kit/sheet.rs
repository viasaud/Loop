//! A sheet of readings: cells in even columns, each a name over a figure, and words set beside a
//! figure.

use crate::ui::num::fl;
use super::{fitted, CARD_ROW, Figure, CARD_PAD, TINT_INSET, TINT_RADIUS, TICK_H, figure_width, draw_figure, ladder, stack};
use crate::ui::widgets::{write, row_button};
use crate::ui::ctx::{Ui, id, Action};
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text, Color};

/// Words at a card head's right in `style`, ending at `right`, centred on `mid`.
pub fn aside(ui: &Ui, style: text::Style, words: &str, right: f64, mid: f64) {
    let room = 260.0;
    let style = fitted(ui, style, words, room);
    write(ui, style, words, Rect::new(right - room, mid - CARD_ROW / 2.0, room, CARD_ROW), Align::Right);
}

/// One reading of a sheet: what it is, its figure, and perhaps a ladder at its right.
pub struct SheetCell {
    pub label: String,
    pub figure: Figure,
    pub ink: Color,
    /// Steps lit on a ladder, and its colour.
    pub ladder: Option<(usize, Color)>,
    /// A tick meter under the figure, of parts as `stack` takes them.
    pub meter: Option<Vec<(f64, Color)>>,
    pub tip: Option<String>,
    /// A tick in the colour of the part the cell stands for, before its label, as a row's
    /// `Mark::Swatch`: the key to a strip of parts drawn with the sheet.
    pub swatch: Option<Color>,
    /// What a click on the cell does: the whole cell is then a button, tinted under the pointer.
    pub click: Option<Action>,
}

impl SheetCell {
    pub fn new(label: impl Into<String>, figure: Figure) -> SheetCell {
        SheetCell { label: label.into(), figure, ink: palette::GRAY_10, ladder: None, meter: None, tip: None, swatch: None, click: None }
    }
}

/// A cell's height.
pub const CELL_H: f64 = 72.0;

/// A cell's height in a sheet where a cell has a meter under its figure.
pub const METERED_CELL_H: f64 = 84.0;

const CELL_PAD: f64 = CARD_PAD;

/// `cells` in rows of `cols` between hairlines, edge to edge across a card whose inner x and
/// width are given, from y. Returns the height.
pub fn sheet(ui: &mut Ui, cells: &[SheetCell], cols: usize, x: f64, y: f64, w: f64) -> f64 {
    let cols = cols.clamp(1, cells.len().max(1));
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / fl(cols);
    let rows = cells.len().div_ceil(cols);
    let cell_h = if cells.iter().any(|c| c.meter.is_some()) { METERED_CELL_H } else { CELL_H };
    for (i, c) in cells.iter().enumerate() {
        let (col, row) = (i % cols, i / cols);
        let (cx, cy) = (left + fl(col) * cw, y + fl(row) * cell_h);
        if col > 0 {
            ui.p.vline(cx, cy, cell_h, palette::GRAY_4);
        }
        let key = format!("kit.cell.{}", c.label);
        if c.click.is_some() {
            // The tint keeps off the hairlines, its corners those of a row's tint in a card.
            let tint = Rect::new(cx, cy, cw, cell_h).inset(TINT_INSET, TINT_INSET);
            row_button(ui, &key, tint, TINT_RADIUS, c.click.clone());
        }
        let room = cw - CELL_PAD * 2.0;
        let lead = if c.swatch.is_some() { 8.0 } else { 0.0 };
        let label_room = if c.ladder.is_some() { room - 14.0 } else { room } - lead;
        if let Some(color) = c.swatch {
            ui.p.fill_round(Rect::new(cx + CELL_PAD, cy + 20.0 - TICK_H / 2.0, 2.0, TICK_H), 1.0, color);
        }
        write(ui, fitted(ui, text::META, &c.label, label_room), &c.label, Rect::new(cx + CELL_PAD + lead, cy + 12.0, label_room, 16.0), Align::Left);
        // A figure too wide for its cell gives up its units, then steps its size down; it never
        // runs into the next cell.
        let fit = room - 6.0;
        let bare: Figure = c.figure.iter().map(|(n, _)| (n.clone(), String::new())).collect();
        if figure_width(ui, &c.figure) <= fit {
            draw_figure(ui, &c.figure, c.ink, cx + CELL_PAD, cy + 30.0);
        } else if figure_width(ui, &bare) <= fit {
            draw_figure(ui, &bare, c.ink, cx + CELL_PAD, cy + 30.0);
        } else {
            let words = bare.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(" ");
            let mut style = text::FIGURE.ink(c.ink);
            style.typo.size *= (fit / figure_width(ui, &bare)).max(0.5);
            write(ui, style, &words, Rect::new(cx + CELL_PAD, cy + 30.0, fit, 28.0), Align::Left);
        }
        if let Some((steps, ink)) = c.ladder {
            ladder(ui, cx + cw - CELL_PAD - 8.0, cy + CELL_H - 12.0, steps, ink);
        }
        if let Some(parts) = &c.meter {
            stack(ui, cx + CELL_PAD, cy + 62.0, room, TICK_H, parts);
        }
        if let Some(tip) = &c.tip {
            if c.click.is_none() {
                ui.hit(id(&key), Rect::new(cx, cy, cw, cell_h), None);
            }
            ui.tip(tip);
        }
    }
    for row in 0..rows {
        if row > 0 {
            ui.p.hline(left, y + fl(row) * cell_h, full, palette::GRAY_4);
        }
    }
    fl(rows) * cell_h
}

/// How many columns an even grid of `n` cells takes across w, none narrower than `min_w`: all
/// in one row when they fit, else rows that fill alike (8 cells as two rows of 4, or four of 2,
/// never 3, 3 and 2) as long as that keeps at least half the columns that fit; failing that, as
/// few rows as fit, each as full as the others.
pub fn even_columns(n: usize, w: f64, min_w: f64) -> usize {
    let fit = ((w / min_w).floor() as usize).max(1);
    if n <= fit {
        return n.max(1);
    }
    (fit.div_ceil(2).max(2)..=fit).rev().find(|c| n.is_multiple_of(*c)).unwrap_or_else(|| n.div_ceil(n.div_ceil(fit)))
}
