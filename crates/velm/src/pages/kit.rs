//! What the pages that read like Power and Specs are drawn with, all of it Velm's own language: a
//! card (with a head or without, a foot and a minimum height, so two beside each other stand
//! equally high), a sheet of readings, tick meters, ladders and figures, and lists: rows with
//! columns under sortable heads, rows that open in place, strips of trends and facts.

use crate::pages::common::{cells_width, draw_cells, figures_x, Cell as Column, Lead, COLUMN_GAP};
use crate::pages::form::{card_frame, card_head, hairline, CARD_PAD, CARD_ROW, CARD_TINT_OUT, GUTTER, TINT_INSET, TINT_RADIUS};
use crate::ui::chart::step_chart;
use crate::ui::ctx::{id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion;
use crate::ui::paint::{baseline, centred_baseline, Align, Truncate};
use crate::ui::theme::{palette, size, text, Color, Typo, Width};
use crate::ui::widgets::{badge, badge_width, button, button_width, chevron, popover_surface, row_button, sort_head_right, write, write_width, Tone};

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
    /// A count after a plain head's name.
    count: Option<&'a str>,
    /// Whether the card is open, and what folds or opens it: a chevron follows the head's name,
    /// and shut, the card is its head alone.
    fold: Option<(bool, Action)>,
    /// A key for the head's hit area, when it folds.
    key: &'a str,
}

impl<'a> Card<'a> {
    pub fn new(symbol: &'a str, name: &'a str) -> Card<'a> {
        Card { symbol, name, control: None, badge: false, headless: false, fit: None, foot: None, count: None, fold: None, key: "" }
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
    /// A count after a plain head's name, in quieter text.
    pub fn count(mut self, count: &'a str) -> Card<'a> {
        self.count = Some(count);
        self
    }
    /// A head that folds the card: `open` now, `click` to fold or open it. `key` names its hit area.
    pub fn fold(mut self, key: &'a str, open: bool, click: Option<Action>) -> Card<'a> {
        self.key = key;
        self.fold = click.map(|c| (open, c));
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
    let shut = matches!(c.fold, Some((false, _)));
    let foot_h = if c.foot.is_some() && !shut { CARD_ROW } else { 0.0 };
    let body_h = if shut { 0.0 } else { ui.measure(|ui| body(ui, ix, top, iw)) };
    let h = (head_h + body_h + foot_h).max(min_h);
    card_frame(ui, Rect::new(x, y, w, h), !c.headless);
    if c.badge {
        badge_head(ui, c.symbol, c.name, x, y);
    } else if c.symbol.is_empty() && (c.count.is_some() || c.fold.is_some()) {
        fold_head(ui, c, x, y);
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
    if shut {
        return h;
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

/// A plain head's name, its count after it, and the chevron of a head that folds, which lights
/// with the name under the pointer.
fn fold_head(ui: &mut Ui, c: &Card, x: f64, y: f64) {
    let nx = x + CARD_PAD;
    let nw = write_width(ui, text::TITLE, c.name);
    let cw = c.count.map_or(0.0, |n| 8.0 + write_width(ui, text::MUTED, n));
    let chevron_w = if c.fold.is_some() { 20.0 } else { 0.0 };
    let lit = match &c.fold {
        Some((_, click)) => {
            let (hover, _) = ui.hit(id(c.key), Rect::new(x, y, CARD_PAD + nw + cw + chevron_w + 8.0, CARD_ROW), Some(click.clone()));
            ui.lit(hover)
        }
        None => 0.0,
    };
    write(ui, text::TITLE, c.name, Rect::new(nx, y, nw + 1.0, CARD_ROW), Align::Left);
    if let Some(n) = c.count {
        write(ui, text::MUTED, n, Rect::new(nx + nw + 8.0, y, cw, CARD_ROW), Align::Left);
    }
    if let Some((open, _)) = &c.fold {
        chevron(ui, *open, nx + nw + cw + 12.0, y + CARD_ROW / 2.0, palette::GRAY_8.mix(palette::GRAY_10, lit));
    }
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

// MARK: Lists

/// A column's name at a card head's right, ending where its column ends; with `click`, it sorts
/// the list by that column, `sorted` when it does now.
pub struct Head<'a> {
    pub name: &'a str,
    pub right: f64,
    pub sorted: bool,
    pub click: Action,
    pub tip: Option<String>,
}

/// Column names in a card's head, centred on the head's middle `mid`.
pub fn column_heads(ui: &mut Ui, key: &str, heads: Vec<Head>, mid: f64) {
    for (i, h) in heads.into_iter().enumerate() {
        sort_head_right(ui, &format!("{key}.{i}"), h.name, h.sorted, false, h.right, mid - 10.0, h.click);
        if let Some(t) = &h.tip {
            ui.tip(t);
        }
    }
}

/// One row of a list in a card: what leads it, its name and quieter words after it, a badge, a
/// second line under the name, and columns at its right edge.
pub struct Line<'a> {
    pub key: String,
    pub lead: Lead<'a>,
    pub name: &'a str,
    pub name_style: text::Style,
    /// Quiet words on the name's line, after it: a number, a kind.
    pub aside: Option<String>,
    pub badge: Option<(&'a str, Tone)>,
    /// A line under the name.
    pub note: Option<String>,
    pub cells: Vec<Column>,
    pub cell_typo: Typo,
    pub h: f64,
    /// Whether the row draws the hairline over it.
    pub rule: bool,
    /// Keeps its tint: the row chosen.
    pub chosen: bool,
    pub click: Option<Action>,
    pub menu: Option<Action>,
    /// What the row says on hover, after its name when that is cut short.
    pub tip: Option<String>,
}

impl<'a> Line<'a> {
    pub fn new(key: impl Into<String>, lead: Lead<'a>, name: &'a str) -> Line<'a> {
        Line {
            key: key.into(),
            lead,
            name,
            name_style: text::BODY,
            aside: None,
            badge: None,
            note: None,
            cells: Vec::new(),
            cell_typo: Typo::LABEL_14,
            h: CARD_ROW,
            rule: true,
            chosen: false,
            click: None,
            menu: None,
            tip: None,
        }
    }
}

/// Where a line's columns begin: `n` figure columns ending at the line's right edge.
pub fn columns_x(x: f64, w: f64, n: usize) -> f64 {
    figures_x(x, w, n)
}

/// Words set where figure columns set their figures, one column each: under a list's figures, in
/// a row that has no meters (a member of a row above, say).
pub fn under_figures(words: Vec<(String, Color)>) -> Vec<Column> {
    use crate::pages::common::{METER_GAP, METER_W, VALUE_W};
    let mut cells = Vec::new();
    for (i, (w, ink)) in words.into_iter().enumerate() {
        if i > 0 {
            // The rest of the column before: its meter, less the gap cells already keep.
            cells.push(Column::Text(String::new(), ink, METER_GAP + METER_W - COLUMN_GAP));
        }
        cells.push(Column::Text(w, ink, VALUE_W));
    }
    if !cells.is_empty() {
        cells.push(Column::Text(String::new(), palette::GRAY_8, METER_GAP + METER_W - COLUMN_GAP));
    }
    cells
}

/// Draws `l` at x, y across w (the card's inner edge and width). Returns its height.
pub fn line(ui: &mut Ui, l: Line, x: f64, y: f64, w: f64) -> f64 {
    if l.rule {
        hairline(ui, x, y, w);
    }
    let area = Rect::new(x - CARD_TINT_OUT, y + TINT_INSET, w + CARD_TINT_OUT * 2.0, l.h - TINT_INSET * 2.0);
    if !ui.visible(area) {
        return l.h;
    }
    if l.click.is_some() {
        row_button(ui, &l.key, area, TINT_RADIUS, l.click.clone());
    } else {
        ui.hit(id(&l.key), area, None);
    }
    if l.chosen && !ui.dry() {
        ui.p.fill_round(area, TINT_RADIUS, palette::GRAY_3);
    }
    let mid = y + l.h / 2.0;
    l.lead.draw(ui, x, mid);
    let name_x = x + l.lead.name_inset();
    let cells_x = x + w - cells_width(&l.cells, COLUMN_GAP);
    let room = if l.cells.is_empty() { x + w - name_x } else { cells_x - COLUMN_GAP - name_x };
    let aside_w = l.aside.as_ref().map_or(0.0, |a| 8.0 + write_width(ui, text::META, a));
    let badge_w = l.badge.map_or(0.0, |(b, _)| 8.0 + badge_width(ui, b));
    // A name that would be cut beside its badge keeps the room, and the badge's words take the
    // line under it instead.
    let whole = |r: f64| fits(ui, l.name_style, l.name, r);
    let badge_below = l.badge.is_some() && l.note.is_none() && !whole(room - aside_w - badge_w) ;
    let name_room = (room - aside_w - if badge_below { 0.0 } else { badge_w }).max(24.0);
    let note = match (badge_below, l.badge) {
        (true, Some((b, tone))) => Some((b.to_string(), tone.ink())),
        _ => l.note.clone().map(|n| (n, palette::GRAY_9)),
    };
    let style = fitted(ui, l.name_style, l.name, name_room);
    if let Some(m) = l.menu {
        ui.menu(m);
    }
    let lh = style.typo.line;
    let note_h = text::META.typo.line;
    let top = if note.is_some() { mid - (lh + note_h) / 2.0 } else { mid - lh / 2.0 };
    let line_r = Rect::new(name_x, top, name_room, lh);
    let nw = ui.p.text_in(l.name, style.typo, style.ink, line_r, Align::Left, Truncate::Middle);
    // What was cut short where it is drawn is said in full on hover, then the row's own tip.
    let cut = ui.p.text_width(l.name, style.typo) > name_room + 1.0;
    let note_cut = note.as_ref().is_some_and(|(n, _)| !fits(ui, text::META, n, room));
    let mut tip: Vec<&str> = Vec::new();
    if cut {
        tip.push(l.name);
    }
    if note_cut && !badge_below {
        tip.push(l.note.as_deref().unwrap_or_default());
    }
    if let Some(t) = l.tip.as_deref().filter(|t| !t.is_empty()) {
        tip.push(t);
    }
    if !tip.is_empty() {
        ui.tip(&tip.join("\n"));
    }
    let mut ax = name_x + nw + 8.0;
    if let Some(a) = &l.aside {
        let aw = write_width(ui, text::META, a);
        ui.p.text_at_baseline(a, text::META.typo, text::META.ink, Rect::new(ax, top, aw + 1.0, lh), centred_baseline(line_r, style.typo), Align::Left, Truncate::Tail);
        ax += aw + 8.0;
    }
    if let Some((b, tone)) = l.badge.filter(|_| !badge_below) {
        badge(ui, b, tone, ax, top + (lh - size::TINY) / 2.0);
    }
    if let Some((n, ink)) = &note {
        write(ui, fitted(ui, text::META.ink(*ink), n, room), n, Rect::new(name_x, top + lh, room, note_h), Align::Left);
    }
    draw_cells(ui, &l.cells, cells_x, y, l.h, COLUMN_GAP, l.cell_typo);
    l.h
}

/// Something that opens in place: `draw` draws it shut (given false) or open (given true) and
/// returns its height. As it opens or closes it grows from the one height to the other, showing
/// only as much as it has grown, within `x` and `w` from `y`. Returns the height now, and how
/// far open it is (0 to 1).
pub fn unfold(ui: &mut Ui, key: &str, open: bool, x: f64, y: f64, w: f64, draw: impl Fn(&mut Ui, bool) -> f64) -> (f64, f64) {
    let opened = ui.glide(motion::key(id(key), "open"), if open { 1.0 } else { 0.0 }, motion::OPEN);
    if opened == 0.0 {
        return (draw(ui, false), 0.0);
    }
    let closed = ui.measure(|ui| draw(ui, false));
    let full = ui.measure(|ui| draw(ui, true));
    let h = closed + (full - closed) * opened;
    if !ui.dry() {
        let part = opened < 1.0;
        if part {
            ui.p.save();
            ui.p.clip(Rect::new(x, y, w, h));
        }
        draw(ui, true);
        if part {
            ui.p.restore();
        }
    }
    (h, opened)
}

/// One trend of a strip: its name, its figure now, and the readings it has moved through.
pub struct Trend {
    pub label: String,
    pub value: String,
    pub values: Vec<f64>,
    pub hue: Color,
    /// What fills the chart's height, and the least span it shows.
    pub full: f64,
    pub min_span: f64,
}

pub const TRENDS_H: f64 = 84.0;

/// Trends side by side, edge to edge across a card (inner x and width given) between hairlines,
/// each its name and a step chart that sets its figure at its marker. Returns the height.
pub fn trends(ui: &mut Ui, key: &str, items: &[Trend], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / items.len() as f64;
    for (i, t) in items.iter().enumerate() {
        let cx = left + i as f64 * cw;
        if i > 0 {
            ui.p.vline(cx, y, TRENDS_H, palette::GRAY_4);
        }
        let r = Rect::new(cx + CARD_PAD, y + 10.0, cw - CARD_PAD * 2.0, TRENDS_H - 20.0);
        step_chart(ui, &format!("{key}.{}", t.label), &t.values, &t.value, t.hue, t.full, t.min_span, 60, r);
        write(ui, text::META, &t.label, Rect::new(r.x, r.y, r.w * 0.6, 20.0), Align::Left);
    }
    TRENDS_H
}

/// One fact of a strip: what it is, its value, and what it means on hover.
pub struct Fact {
    pub label: String,
    pub value: String,
    pub tip: Option<String>,
}

/// Facts side by side in one row `CARD_ROW` tall, edge to edge across a card, each its name and
/// its value after it, a hairline over the row. Returns the height.
pub fn facts(ui: &mut Ui, key: &str, items: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    hairline(ui, x, y, w);
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / items.len() as f64;
    for (i, f) in items.iter().enumerate() {
        let cx = left + i as f64 * cw;
        if i > 0 {
            ui.p.vline(cx, y, CARD_ROW, palette::GRAY_4);
        }
        let room = cw - CARD_PAD * 2.0;
        let pieces = [(format!("{} ", f.label), false), (f.value.clone(), true)];
        rich(ui, &pieces, cx + CARD_PAD, y, CARD_ROW, room, false);
        if let Some(t) = &f.tip {
            ui.hit(id(&format!("{key}.{}", f.label)), Rect::new(cx, y, cw, CARD_ROW), None);
            ui.tip(t);
        }
    }
    CARD_ROW
}

/// A card that says there is nothing to list: its words in the middle, and a button under them.
pub fn nothing(ui: &mut Ui, key: &str, words: &str, button_label: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    card(ui, &Card::headless(), x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y + 28.0;
        write(ui, fitted(ui, text::MUTED, words, w), words, Rect::new(x, cy, w, 20.0), Align::Center);
        cy += 20.0;
        if let Some((label, click)) = &button_label {
            cy += 14.0;
            let bw = button_width(ui, label);
            button(ui, key, Rect::new(x + (w - bw) / 2.0, cy, bw, size::SMALL), label, true, Some(click.clone()));
            cy += size::SMALL;
        }
        cy + 28.0 - y
    })
}

/// A popover of examples that can be clicked, each row's examples then what they do, and a line
/// under them. A click outside it calls `close`. At x, y, `w` wide; `page` is the page's x and
/// width, which the outside spans.
pub fn examples(ui: &mut Ui, key: &str, rows: &[(&[&str], &str)], foot: &str, x: f64, y: f64, w: f64, page: (f64, f64), pick: impl Fn(&str) -> Action, close: Action) {
    let row_h = size::SMALL;
    let pad = CARD_PAD;
    let h = pad + rows.len() as f64 * (row_h + 6.0) - 6.0 + pad + 1.0 + CARD_ROW - 8.0;
    ui.hit(id(&format!("{key}.outside")), Rect::new(page.0 - 30.0, -10000.0, page.1 + 60.0, 30000.0), Some(close));
    let r = Rect::new(x, y, w, h);
    popover_surface(ui, r);
    ui.hit(id(&format!("{key}.card")), r, Some(crate::ui::ctx::action(|_| {})));
    let mut cy = y + pad;
    for (terms, words) in rows {
        let mut bx = x + pad;
        for t in *terms {
            let bw = button_width(ui, t);
            button(ui, &format!("{key}.{t}"), Rect::new(bx, cy, bw, row_h), t, true, Some(pick(t)));
            bx += bw + 6.0;
        }
        let room = x + w - pad - bx - 8.0;
        write(ui, fitted(ui, text::META.ink(palette::GRAY_9), words, room), words, Rect::new(bx + 8.0, cy, room, row_h), Align::Right);
        cy += row_h + 6.0;
    }
    cy += pad - 6.0;
    ui.p.hline(x, cy, w, palette::GRAY_4);
    write(ui, fitted(ui, text::META, foot, w - pad * 2.0), foot, Rect::new(x + pad, cy, w - pad * 2.0, CARD_ROW - 8.0), Align::Left);
}
