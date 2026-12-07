//! Tables: a titled list on the app list's grid, its head, rows with what leads them and columns at
//! their trailing edge, breakdowns by kind, and tables of facts.

use crate::ui::num::fl;
use super::{app_icon, TICK_H, MeterFigure, COLUMN_W, COLUMN_GAP, figure_cell, percent_text};
use crate::ui::ctx::{Ui, action, Action};
use crate::ui::geom::{Rect, Point};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{palette, icon, Color, Typo, kind};

/// What leads a table row, before its name.
#[derive(Clone, Copy, Debug)]
pub enum Lead<'a> {
    /// An app's icon, from its bundle; a quiet glyph when it has none.
    App(Option<&'a str>),
    /// A symbol for what the row is.
    Symbol(&'a str),
    /// A symbol after a tick in the colour of the part of a whole the row stands for, as a
    /// strip's key; with no colour, the tick's room is kept so the names still line up.
    Keyed(&'a str, Option<Color>),
    /// Nothing: the name starts at the row's edge. A breakdown's rows, and readings of a
    /// condition, need no mark before their names; each row's meter, lit in its part's colour or
    /// its state's, is already its key.
    Bare,
    /// A dot in a colour: the state of something running (live, idle, open to others).
    Dot(Color),
    /// An app's icon after a small square in a colour.
    Share(Option<&'a str>, Color),
    /// A tick in a colour alone, for a part of a whole drawn in that colour.
    Swatch(Color),
}

impl Lead<'_> {
    /// The box an icon or symbol is centred in at a row's leading edge: an app icon's 20 points,
    /// so a table mixing icons and symbols keeps one edge for its names.
    pub const BOX: f64 = 20.0;

    /// A state dot's width.
    pub const DOT: f64 = 6.0;

    /// The room a `Keyed` lead's tick takes before its symbol.
    pub const KEY: f64 = 12.0;

    /// How far in from the row's edge its name starts: past the box, or at the edge when nothing
    /// leads it, in line with the table's heading.
    pub fn name_inset(&self) -> f64 {
        match self {
            Lead::Bare => 0.0,
            Lead::Dot(_) => Self::DOT + 12.0,
            Lead::Share(..) => 12.0 + Self::BOX + 10.0,
            Lead::Swatch(_) => 12.0,
            Lead::Keyed(..) => Self::KEY + Self::BOX + 10.0,
            Lead::App(_) | Lead::Symbol(_) => Self::BOX + 10.0,
        }
    }

    /// Draws the lead in its box at the row's edge, centred on `mid`.
    pub fn draw(&self, ui: &Ui, x: f64, mid: f64) {
        let centre = Point::new(x + Self::BOX / 2.0, mid);
        match *self {
            Lead::App(bundle) => app_icon(ui, bundle, x, mid, Self::BOX),
            Lead::Symbol(s) => ui.p.symbol(s, icon::SIZE, palette::GRAY_9, centre),
            Lead::Keyed(s, color) => {
                if let Some(c) = color {
                    ui.p.fill_round(Rect::new(x, mid - TICK_H / 2.0, 2.0, TICK_H), 1.0, c);
                }
                ui.p.symbol(s, icon::SIZE, palette::GRAY_9, Point::new(centre.x + Self::KEY, mid));
            }
            Lead::Bare => {}
            Lead::Dot(ink) => ui.p.fill_round(Rect::new(x, mid - Self::DOT / 2.0, Self::DOT, Self::DOT), Self::DOT / 2.0, ink),
            Lead::Share(bundle, color) => {
                ui.p.fill_round(Rect::new(x, mid - TICK_H / 2.0, 2.0, TICK_H), 1.0, color);
                app_icon(ui, bundle, x + 12.0, mid, Self::BOX);
            }
            Lead::Swatch(color) => ui.p.fill_round(Rect::new(x, mid - TICK_H / 2.0, 2.0, TICK_H), 1.0, color),
        }
    }
}

/// A column at a row's trailing edge.
#[derive(Clone, Debug)]
pub enum Column {
    /// A figure column: its tick meter, then the figure.
    Figure(MeterFigure),
    /// Words or a figure on their own, right-aligned in a column this wide.
    Text(String, Color, f64),
    /// Words in two inks, right-aligned in a column this wide: quiet words, then the part that
    /// matters set strong in its colour (an address's host, then its port).
    Split(String, String, Color, f64),
}

impl Column {
    pub fn width(&self) -> f64 {
        match self {
            Column::Figure(_) => COLUMN_W,
            Column::Text(_, _, w) | Column::Split(_, _, _, w) => *w,
        }
    }
}

/// The room cells take, `gap` between each.
pub fn cells_width(cells: &[Column], gap: f64) -> f64 {
    cells.iter().map(Column::width).sum::<f64>() + gap * fl(cells.len().saturating_sub(1))
}

/// Where `n` figure columns begin, ending at the right edge of `x + w`.
pub fn figures_x(x: f64, w: f64, n: usize) -> f64 {
    x + w - (fl(n) * COLUMN_W + fl(n.saturating_sub(1)) * COLUMN_GAP)
}

/// Cells left to right from `x`, `gap` apart, in a row `h` tall at `y`, their figures in `typo`.
pub fn draw_cells(ui: &Ui, cells: &[Column], x: f64, y: f64, h: f64, gap: f64, typo: Typo) {
    let mut cx = x;
    for c in cells {
        match c {
            Column::Figure(f) => figure_cell(ui, f, cx, y + h / 2.0, typo),
            Column::Text(text, _, _) if text.is_empty() => {}
            Column::Text(text, ink, w) => {
                ui.p.text_in(text, typo, *ink, Rect::new(cx, y, *w, h), Align::Right, Truncate::Tail);
            }
            Column::Split(quiet, strong, ink, w) => {
                let sw = ui.p.text_in(strong, typo.strong(), *ink, Rect::new(cx, y, *w, h), Align::Right, Truncate::Tail);
                ui.p.text_in(quiet, typo, palette::GRAY_9, Rect::new(cx, y, (*w - sw).max(0.0), h), Align::Right, Truncate::Middle);
            }
        }
        cx += c.width() + gap;
    }
}

/// What something running costs, as two cells: its share of the whole processor, then its memory.
pub fn usage_cells(cpu_share: f64, memory: u64, ink: Color) -> Vec<Column> {
    vec![Column::Text(percent_text(cpu_share * 100.0), ink, USAGE_CPU_W), Column::Text(loop_core::format::bytes(memory), ink, USAGE_MEMORY_W)]
}

const USAGE_CPU_W: f64 = 56.0;

/// The width of `usage_cells`' memory figure, the last of them.
pub const USAGE_MEMORY_W: f64 = 80.0;

/// The width of `usage_cells`, side by side.
pub const USAGE_W: f64 = USAGE_CPU_W + USAGE_MEMORY_W;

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

/// One fact of a `fact_table` or a strip of `facts`: its name, its value, and on hover where the
/// value comes from or what it means (nothing, when empty).
pub struct Fact {
    pub name: String,
    pub value: String,
    pub tip: String,
    /// A shorter value, shown where the whole one doesn't fit (its tip then says the whole).
    pub short: Option<String>,
}

impl Fact {
    pub fn new(name: impl Into<String>, value: impl Into<String>, tip: impl Into<String>) -> Fact {
        Fact { name: name.into(), value: value.into(), tip: tip.into(), short: None }
    }
    pub fn short(mut self, short: impl Into<String>) -> Fact {
        self.short = Some(short.into());
        self
    }
}

/// A menu entry that shows `path` in Finder.
pub fn reveal_entry(label: &str, path: &str) -> (String, Option<Action>) {
    let path = path.to_string();
    (label.into(), Some(action(move |_| crate::app::reveal_in_finder(&path))))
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
