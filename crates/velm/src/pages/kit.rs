//! What the pages that read like Power and Specs are drawn with, all of it Velm's own language: a
//! card (with a head or without, a foot and a minimum height, so two beside each other stand
//! equally high), a sheet of readings, tick meters, ladders and figures.

use crate::pages::form::{card_frame, card_head, hairline, CARD_PAD, CARD_ROW, GUTTER};
use crate::ui::ctx::{id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{baseline, Align};
use crate::ui::theme::{palette, size, text, Color, Width};
use crate::ui::widgets::{write, write_width};

/// What a card is made of: the icon and name of its head, what the head says at its right, and
/// what stands at the foot, a row of its own pinned to the card's bottom.
pub struct Card<'a> {
    symbol: &'a str,
    name: &'a str,
    control: Option<&'a dyn Fn(&mut Ui, f64, f64)>,
    badge: bool,
    /// No head at all: the body starts at the card's top.
    headless: bool,
    /// A plain head's name in this style, within this room, when it must give way to what is beside it.
    fit: Option<(text::Style, f64)>,
    foot: Option<&'a dyn Fn(&mut Ui, f64, f64, f64)>,
}

impl<'a> Card<'a> {
    pub fn new(symbol: &'a str, name: &'a str) -> Card<'a> {
        Card { symbol, name, control: None, badge: false, headless: false, fit: None, foot: None }
    }
    /// A head of the name alone, with no icon.
    pub fn plain(name: &'a str) -> Card<'a> {
        Card::new("", name)
    }
    /// A plain head's name stepped down OpenMono's widths to fit `room`, so it never runs into
    /// what the head says at its right.
    pub fn fitted(mut self, ui: &Ui, room: f64) -> Card<'a> {
        self.fit = Some((fitted(ui, text::TITLE, self.name, room), room));
        self
    }
    /// No head: the card is what its body draws.
    pub fn headless() -> Card<'a> {
        Card { headless: true, ..Card::new("", "") }
    }
    /// A control at the head's right, drawn given the right edge and the head's middle.
    pub fn control(mut self, control: &'a dyn Fn(&mut Ui, f64, f64)) -> Card<'a> {
        self.control = Some(control);
        self
    }
    /// The icon in a ring, for the page's leading card.
    pub fn badge(mut self) -> Card<'a> {
        self.badge = true;
        self
    }
    /// A foot, drawn given the inner x, y and width of its row.
    pub fn foot(mut self, foot: &'a dyn Fn(&mut Ui, f64, f64, f64)) -> Card<'a> {
        self.foot = Some(foot);
        self
    }
}

/// A card at x, y across w, at least `min_h` tall: its head, a hairline under it, then what `body`
/// draws from the inner x, y and width (it returns its height), then the foot. Returns the height.
pub fn card(ui: &mut Ui, c: &Card, x: f64, y: f64, w: f64, min_h: f64, body: impl Fn(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let head_h = if c.headless { 0.0 } else { CARD_ROW };
    let (ix, iw, top) = (x + CARD_PAD, w - CARD_PAD * 2.0, y + head_h);
    let foot_h = if c.foot.is_some() { CARD_ROW } else { 0.0 };
    let h = (head_h + ui.measure(|ui| body(ui, ix, top, iw)) + foot_h).max(min_h);
    card_frame(ui, Rect::new(x, y, w, h), !c.headless);
    if c.badge {
        badge_head(ui, c.symbol, c.name, x, y);
    } else if c.symbol.is_empty() {
        if !c.headless {
            let (style, room) = c.fit.unwrap_or((text::TITLE, w - CARD_PAD * 2.0));
            write(ui, style, c.name, Rect::new(x + CARD_PAD, y, room, CARD_ROW), Align::Left);
        }
    } else {
        card_head(ui, c.symbol, c.name, None, x, y, w);
    }
    if let Some(control) = c.control {
        control(ui, x + w - CARD_PAD, y + CARD_ROW / 2.0);
    }
    if !c.headless {
        hairline(ui, ix, top, iw);
    }
    body(ui, ix, top, iw);
    if let Some(foot) = c.foot {
        let fy = y + h - CARD_ROW;
        hairline(ui, ix, fy, iw);
        foot(ui, ix, fy, iw);
    }
    h
}

/// A head whose icon sits in a 26 point ring.
fn badge_head(ui: &Ui, symbol: &str, name: &str, x: f64, y: f64) {
    let mid = y + CARD_ROW / 2.0;
    let centre = Point::new(x + CARD_PAD + 13.0, mid);
    ui.p.stroke_round(Rect::new(centre.x - 12.5, mid - 12.5, 25.0, 25.0), 12.5, palette::GRAY_5, 1.0);
    ui.p.symbol(symbol, 12.0, palette::GRAY_9, centre);
    let nx = x + CARD_PAD + 26.0 + size::GAP_HALF - 2.0;
    write(ui, text::TITLE, name, Rect::new(nx, y, 240.0, CARD_ROW), Align::Left);
}

/// A foot's words: each piece in META, the ones marked in white at weight 500. Stepped down the
/// face's widths if they don't fit `room`. `right`: x is the right edge, not the left.
pub fn rich(ui: &Ui, pieces: &[(String, bool)], x: f64, y: f64, h: f64, room: f64, right: bool) -> f64 {
    let total = |narrow: Option<Width>| -> f64 { pieces.iter().map(|(p, b)| write_width(ui, piece_style(*b, narrow), p)).sum() };
    let narrow = if total(None) <= room {
        None
    } else if total(Some(Width::SemiCondensed)) <= room {
        Some(Width::SemiCondensed)
    } else {
        Some(Width::Condensed)
    };
    let mut cx = if right { x - total(narrow) } else { x };
    for (p, b) in pieces {
        cx += write(ui, piece_style(*b, narrow), p, Rect::new(cx, y, room, h), Align::Left);
    }
    total(narrow)
}

/// META at weight 500 in `ink`: a figure in a line of quiet words.
pub fn bold(ink: Color) -> text::Style {
    let mut s = text::META.ink(ink);
    s.typo.weight = 500;
    s
}

fn piece_style(bold_piece: bool, width: Option<Width>) -> text::Style {
    let mut s = if bold_piece { bold(palette::GRAY_10) } else { text::META };
    if let Some(w) = width {
        s.typo.width = w;
    }
    s
}

/// `style` stepped down OpenMono's widths until `words` fit `room`, so a long text is never cut.
pub fn fitted(ui: &Ui, mut style: text::Style, words: &str, room: f64) -> text::Style {
    for width in [Width::SemiCondensed, Width::Condensed] {
        if write_width(ui, style, words) <= room {
            break;
        }
        style.typo.width = width;
    }
    style
}

/// Whether `words` fit `room` in `style` once stepped down as far as they can.
pub fn fits(ui: &Ui, style: text::Style, words: &str, room: f64) -> bool {
    let mut narrow = style;
    narrow.typo.width = Width::Condensed;
    write_width(ui, narrow, words) <= room
}

// MARK: Bars, ladders and figures

/// A bar `h` points tall with round ends in gray 4, filled from the left by `parts` (a share of
/// 100 and a colour each). At x, y across w.
pub fn stack(ui: &Ui, x: f64, y: f64, w: f64, h: f64, parts: &[(f64, Color)]) {
    use crate::pages::common::{TICK_H, TRACK};
    // Velm's meter: ticks 2 pt wide on a 4 pt pitch, as tall as a row meter's, centred where a
    // bar of height h would sit. Each part lights its share of them, at least one if it has any.
    let n = ((w + 2.0) / 4.0).floor().max(1.0) as usize;
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let top = y + h / 2.0 - TICK_H / 2.0;
    let tick = |i: usize| Rect::new(left + i as f64 * 4.0, top, 2.0, TICK_H);
    let mut at = 0usize;
    let mut sum = 0.0;
    for (v, color) in parts {
        if *v <= 0.0 {
            continue;
        }
        sum += v;
        let end = ((sum / 100.0 * n as f64).round() as usize).max(at + 1).min(n);
        ui.p.fill_rounds((at..end).map(tick), 1.0, *color);
        at = end;
    }
    ui.p.fill_rounds((at..n).map(tick), 1.0, TRACK);
}

/// A ladder of ten steps, 8 by 2 points with two between, climbing from y_bottom, `filled` of them
/// in `ink` and the rest in gray 5. Its height is `LADDER_H`.
pub fn ladder(ui: &Ui, x: f64, y_bottom: f64, filled: usize, ink: Color) {
    for i in 0..10 {
        let r = Rect::new(x, y_bottom - 2.0 - i as f64 * 4.0, 8.0, 2.0);
        ui.p.fill_round(r, 1.0, if i < filled { ink } else { palette::GRAY_5 });
    }
}
pub const LADDER_H: f64 = 38.0;

/// A figure: each number in FIGURE with its unit after it in META, as pairs of the two.
pub type Figure = Vec<(String, String)>;

/// A number and its unit from a formatted reading such as "12.0 W" or "30°C".
pub fn split_unit(reading: &str) -> (String, String) {
    let at = reading.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '\u{2212}' | '-'))).unwrap_or(reading.len());
    (reading[..at].trim().to_string(), reading[at..].trim().to_string())
}

/// How wide `figure` draws.
pub fn figure_width(ui: &Ui, figure: &Figure) -> f64 {
    let parts: Vec<f64> = figure.iter().map(|(n, u)| write_width(ui, text::FIGURE, n) + if u.is_empty() { 0.0 } else { 3.0 + write_width(ui, text::META, u) }).collect();
    parts.iter().sum::<f64>() + 6.0 * figure.len().saturating_sub(1) as f64
}

/// Draws `figure` with the top of its 28 point line at y, from x. Returns its width.
pub fn draw_figure(ui: &Ui, figure: &Figure, ink: Color, x: f64, y: f64) -> f64 {
    let lift = baseline(text::FIGURE.typo) - baseline(text::META.typo);
    let mut cx = x;
    for (i, (n, u)) in figure.iter().enumerate() {
        if i > 0 {
            cx += 6.0;
        }
        cx += write(ui, text::FIGURE.ink(ink), n, Rect::new(cx, y, 200.0, 28.0), Align::Left);
        if !u.is_empty() {
            cx += 3.0 + write(ui, text::META, u, Rect::new(cx + 3.0, y + lift, 240.0, 16.0), Align::Left);
        }
    }
    cx - x
}

// MARK: Rows of cards

/// A card that fills a pair's half: given x, y, the width and the least height.
pub type Half<'a> = Box<dyn Fn(&mut Ui, f64, f64, f64, f64) -> f64 + 'a>;

/// One or two cards in a row, equally high; one alone takes the whole row. Returns the height.
pub fn pair(ui: &mut Ui, halves: &[Half], x: f64, y: f64, w: f64) -> f64 {
    match halves {
        [a, b] => {
            let half = (w - GUTTER) / 2.0;
            let h = ui.measure(|ui| a(ui, x, y, half, 0.0)).max(ui.measure(|ui| b(ui, x + half + GUTTER, y, half, 0.0)));
            a(ui, x, y, half, h);
            b(ui, x + half + GUTTER, y, half, h);
            h
        }
        [a] => a(ui, x, y, w, 0.0),
        _ => 0.0,
    }
}

/// Words at a card head's right in `style`, ending at `right`, centred on `mid`.
pub fn aside(ui: &Ui, style: text::Style, words: &str, right: f64, mid: f64) {
    let room = 260.0;
    let style = fitted(ui, style, words, room);
    write(ui, style, words, Rect::new(right - room, mid - CARD_ROW / 2.0, room, CARD_ROW), Align::Right);
}

// MARK: Sheet

/// One reading of a sheet: what it is, its figure, and perhaps a ladder at its right.
pub struct Cell {
    pub label: String,
    pub figure: Figure,
    pub ink: Color,
    /// Steps lit on a ladder, and its colour.
    pub ladder: Option<(usize, Color)>,
    pub tip: Option<String>,
}

impl Cell {
    pub fn new(label: impl Into<String>, figure: Figure) -> Cell {
        Cell { label: label.into(), figure, ink: palette::GRAY_10, ladder: None, tip: None }
    }
}

/// A cell's height.
pub const CELL_H: f64 = 72.0;
const CELL_PAD: f64 = CARD_PAD;

/// `cells` in rows of `cols` between hairlines, edge to edge across a card whose inner x and
/// width are given, from y. Returns the height.
pub fn sheet(ui: &mut Ui, cells: &[Cell], cols: usize, x: f64, y: f64, w: f64) -> f64 {
    let cols = cols.clamp(1, cells.len().max(1));
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / cols as f64;
    let rows = cells.len().div_ceil(cols);
    for (i, c) in cells.iter().enumerate() {
        let (col, row) = (i % cols, i / cols);
        let (cx, cy) = (left + col as f64 * cw, y + row as f64 * CELL_H);
        if col > 0 {
            ui.p.vline(cx, cy, CELL_H, palette::GRAY_4);
        }
        let room = cw - CELL_PAD * 2.0;
        let label_room = if c.ladder.is_some() { room - 14.0 } else { room };
        write(ui, fitted(ui, text::META, &c.label, label_room), &c.label, Rect::new(cx + CELL_PAD, cy + 12.0, label_room, 16.0), Align::Left);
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
        if let Some(tip) = &c.tip {
            ui.hit(id(&format!("kit.cell.{}", c.label)), Rect::new(cx, cy, cw, CELL_H), None);
            ui.tip(tip);
        }
    }
    for row in 0..rows {
        if row > 0 {
            ui.p.hline(left, y + row as f64 * CELL_H, full, palette::GRAY_4);
        }
    }
    rows as f64 * CELL_H
}
