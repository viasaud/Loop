//! A sheet of readings: cells in even columns, each a name over a figure, and words set beside a
//! figure; and a whole split into kinds, each a row with its share.

use crate::ui::num::{fl, index};
use super::{card, split_reading, Card, Fact, Lead, percent_text, MeterFigure, fitted, CARD_ROW, Figure, CARD_PAD, TINT_INSET, TINT_RADIUS, TICK_H, figure_width, draw_figure, stack};
use crate::ui::widgets::{write, row_button};
use crate::ui::ctx::{Ui, id, Action};
use crate::ui::geom::Rect;
use crate::ui::paint::{baseline, Align};
use crate::ui::theme::{kind, palette, text, Color};

/// Words at a card head's right in `style`, ending at `right`, centred on `mid`.
pub fn aside(ui: &Ui, style: text::Style, words: &str, right: f64, mid: f64) {
    let room = 260.0;
    let style = fitted(ui, style, words, room);
    write(ui, style, words, Rect::new(right - room, mid - CARD_ROW / 2.0, room, CARD_ROW), Align::Right);
}

/// One reading of a sheet: what it is, its figure, and perhaps a meter under it.
pub struct SheetCell {
    pub label: String,
    pub figure: Figure,
    pub ink: Color,
    /// A tick meter under the figure, of parts as `stack` takes them.
    pub meter: Option<Vec<(f64, Color)>>,
    pub tip: Option<String>,
    /// A tick in the colour of the part the cell stands for, before its label, as a row's
    /// `Lead::Swatch`: the key to a strip of parts drawn with the sheet.
    pub swatch: Option<Color>,
    /// What a click on the cell does: the whole cell is then a button, tinted under the pointer.
    pub click: Option<Action>,
}

impl SheetCell {
    pub fn new(label: impl Into<String>, figure: Figure) -> SheetCell {
        SheetCell { label: label.into(), figure, ink: palette::GRAY_10, meter: None, tip: None, swatch: None, click: None }
    }

    /// What it says on hover.
    pub fn tip(mut self, tip: impl Into<String>) -> SheetCell {
        self.tip = Some(tip.into());
        self
    }

    /// What it says on hover, when it says anything.
    pub fn maybe_tip(mut self, tip: Option<String>) -> SheetCell {
        self.tip = tip;
        self
    }

    /// The figure's ink.
    pub fn ink(mut self, ink: Color) -> SheetCell {
        self.ink = ink;
        self
    }

    /// A tick in `color` before the label.
    pub fn swatch(mut self, color: Color) -> SheetCell {
        self.swatch = Some(color);
        self
    }

    /// A meter of one part under the figure, lit `percent` of the way in `color`.
    pub fn meter(mut self, percent: f64, color: Color) -> SheetCell {
        self.meter = Some(vec![(percent, color)]);
        self
    }
}

/// The narrowest a figure's cell gets before a sheet takes another row.
pub const CELL_MIN: f64 = 128.0;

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
        let label_room = room - lead;
        if let Some(color) = c.swatch {
            Lead::Swatch(color).draw(ui, cx + CELL_PAD, cy + 20.0);
        }
        write(ui, fitted(ui, text::META, &c.label, label_room), &c.label, Rect::new(cx + CELL_PAD + lead, cy + 12.0, label_room, 16.0), Align::Left);
        // The figure's size is decided by the widest it can be (`FIGURE_DIGITS` digits to a number,
        // units included), not by the value on show, so a live value never flips the size; a
        // figure too wide for its cell steps down, its units kept, and never runs into the next.
        let fit = room - 6.0;
        let scale = (fit / figure_width(ui, &widest(&c.figure))).clamp(0.5, 1.0);
        if scale >= 1.0 {
            draw_figure(ui, &c.figure, c.ink, cx + CELL_PAD, cy + 30.0);
        } else {
            draw_figure_scaled(ui, &c.figure, c.ink, cx + CELL_PAD, cy + 30.0, scale);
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

/// The digits a cell's number is reckoned at, when it has fewer: monospaced, so a template of
/// zeros is as wide as any number of that length.
const FIGURE_DIGITS: usize = 5;

/// `figure` with each number padded to `FIGURE_DIGITS` characters: the widest it will be drawn.
fn widest(figure: &Figure) -> Figure {
    figure.iter().map(|(n, u)| ("0".repeat(n.chars().count().max(FIGURE_DIGITS)), u.clone())).collect()
}

/// `draw_figure` with both type sizes multiplied by `scale`.
fn draw_figure_scaled(ui: &Ui, figure: &Figure, ink: Color, x: f64, y: f64, scale: f64) {
    let (mut number, mut unit) = (text::FIGURE.ink(ink), text::META);
    number.typo.size *= scale;
    unit.typo.size *= scale;
    let lift = baseline(number.typo) - baseline(unit.typo);
    let mut cx = x;
    for (i, (n, u)) in figure.iter().enumerate() {
        if i > 0 {
            cx += 6.0;
        }
        cx += write(ui, number, n, Rect::new(cx, y, 200.0, 28.0), Align::Left);
        if !u.is_empty() {
            cx += 3.0 + write(ui, unit, u, Rect::new(cx + 3.0, y + lift, 240.0, 16.0), Align::Left);
        }
    }
}

/// A card of `cells` under `head`, in even columns none narrower than `min_w`, at least `min_h`
/// tall. Returns the height.
pub fn sheet_card(ui: &mut Ui, head: &Card, cells: &[SheetCell], min_w: f64, min_h: f64, x: f64, y: f64, w: f64) -> f64 {
    card(ui, head, x, y, w, min_h, |ui, x, y, w| sheet(ui, cells, even_columns(cells.len(), w, min_w), x, y, w))
}

impl From<&Fact> for SheetCell {
    /// A fact as a cell: its figure split from its unit, and its tip.
    fn from(f: &Fact) -> SheetCell {
        SheetCell { tip: Some(f.tip.clone()), ..SheetCell::new(&f.name, vec![split_reading(&f.value)]) }
    }
}

/// How many columns an even grid of `n` cells takes across w, none narrower than `min_w`: all
/// in one row when they fit, else rows that fill alike (8 cells as two rows of 4, or four of 2,
/// never 3, 3 and 2) as long as that keeps at least half the columns that fit; failing that, as
/// few rows as fit, each as full as the others.
pub fn even_columns(n: usize, w: f64, min_w: f64) -> usize {
    let fit = index(w / min_w).max(1);
    if n <= fit {
        return n.max(1);
    }
    (fit.div_ceil(2).max(2)..=fit).rev().find(|c| n.is_multiple_of(*c)).unwrap_or_else(|| n.div_ceil(n.div_ceil(fit)))
}

/// One row of a breakdown: what it is, how much, what that means on hover, and its share as a
/// figure column shows it, the meter lit in the part's colour as the row's key.
pub struct Kind {
    pub name: String,
    pub amount: String,
    pub tip: String,
    pub figure: MeterFigure,
}

impl Kind {
    pub fn new(name: impl Into<String>, amount: impl Into<String>, tip: impl Into<String>, figure: MeterFigure) -> Kind {
        Kind { name: name.into(), amount: amount.into(), tip: tip.into(), figure }
    }

    /// A kind that is a share of a whole: its figure the share, lit in the kind's colour.
    pub fn share(name: &str, amount: String, tip: impl Into<String>, color: Color, part: f64, whole: f64) -> Kind {
        let fraction = (part / whole).min(1.0);
        Kind::new(name, amount, tip, MeterFigure { text: percent_text(fraction * 100.0), fraction, active: part > 0.0, color })
    }
}

/// One kind of a breakdown: its name, its bytes, its colour and what it means on hover.
pub struct Space {
    pub name: &'static str,
    pub bytes: u64,
    color: Color,
    tip: String,
    /// Space nothing holds: it has a row but no tick in the whole's meter.
    free: bool,
}

impl Space {
    pub fn used(name: &'static str, bytes: u64, color: Color, tip: impl Into<String>) -> Space {
        Space { name, bytes, color, tip: tip.into(), free: false }
    }

    /// The "Free" kind: what is left.
    pub fn free(bytes: u64, tip: impl Into<String>) -> Space {
        Space { name: "Free", bytes, color: kind::FREE, tip: tip.into(), free: true }
    }
}

/// A breakdown's rows, each kind with its share of `total` and a dot in its colour, and under
/// them, the whole as one long tick meter: each tick in the colour of the kind it falls in, the
/// free space left unlit.
pub fn breakdown(kinds: impl IntoIterator<Item = Space>, total: f64, amount: fn(u64) -> String) -> (Vec<Kind>, Vec<(f64, Color)>) {
    let mut rows = Vec::new();
    let mut parts = Vec::new();
    for Space { name, bytes, color, tip, free } in kinds {
        if !free {
            parts.push((fl(bytes) / total, color));
        }
        rows.push(Kind::share(name, amount(bytes), tip, color, fl(bytes), total));
    }
    (rows, parts)
}
