//! What the pages that read like Power and Specs are drawn with, all of it Velm's own language: a
//! card (with a head or without, a foot and a minimum height, so two beside each other stand
//! equally high), its rows, a sheet of readings, tick meters, a chart of ticks, ladders and figures,
//! and lists: rows with columns under sortable heads, rows that open in place, strips of trends and facts.

use crate::pages::common::{app_icon, cells_width, draw_cells, figures_x, Cell as Column, Lead, COLUMN_GAP};
use crate::pages::form::{card_frame, card_head, hairline, tint_rect, CARD_PAD, CARD_ROW, CARD_TINT_OUT, GUTTER, TINT_INSET, TINT_RADIUS};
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

/// One end of a card's foot: its key, its name, its figure, and what it says on hover.
pub type FootEnd<'a> = (&'a str, &'a str, &'a str, Option<&'a str>);

/// A foot's row of two readings, one at each end: each its name in quiet words and its figure
/// in white, saying more on hover. At the row's inner x, y and width.
pub fn foot_ends(ui: &mut Ui, ends: [FootEnd; 2], x: f64, y: f64, w: f64) {
    let half = w / 2.0;
    for (i, (key, name, value, tip)) in ends.into_iter().enumerate() {
        let right = i == 1;
        let words = [(format!("{name} "), false), (value.to_string(), true)];
        rich(ui, &words, if right { x + w } else { x }, y, CARD_ROW, half, right);
        if let Some(tip) = tip {
            ui.hit(id(key), Rect::new(if right { x + half } else { x }, y, half, CARD_ROW), None);
            ui.tip(tip);
        }
    }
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

// MARK: Rows

/// What leads a row.
pub enum Mark<'a> {
    None,
    /// An app's icon, from its bundle.
    App(Option<&'a str>),
    /// An app's icon after a small square in a colour.
    Share(Option<&'a str>, Color),
}

impl Mark<'_> {
    /// How far in from the row's edge its name starts.
    fn inset(&self) -> f64 {
        match self {
            Mark::None => 0.0,
            Mark::App(_) => Lead::BOX + 10.0,
            Mark::Share(..) => 12.0 + Lead::BOX + 10.0,
        }
    }
}

/// A row of a card: a name, perhaps something quieter after it, and a value at the right.
pub struct Row<'a> {
    pub key: String,
    pub mark: Mark<'a>,
    pub name: &'a str,
    /// Quiet words after the name; left out, with the row's `cut_tip` saying them, if they don't fit.
    pub aside: Option<String>,
    pub value: String,
    /// A shorter value for when `value` can't fit even in the narrowest width.
    pub fallback: Option<String>,
    pub value_style: text::Style,
    /// What the row says on hover when all of it is drawn, and when something was left out.
    pub tip: Option<String>,
    pub cut_tip: Option<String>,
    pub click: Option<Action>,
    /// Whether the row draws the hairline over it.
    pub rule: bool,
}

impl<'a> Row<'a> {
    pub fn new(key: impl Into<String>, name: &'a str, value: impl Into<String>) -> Row<'a> {
        Row { key: key.into(), mark: Mark::None, name, aside: None, value: value.into(), fallback: None, value_style: text::MUTED, tip: None, cut_tip: None, click: None, rule: true }
    }
    pub fn tip(mut self, tip: impl Into<String>) -> Row<'a> {
        self.tip = Some(tip.into());
        self
    }
}

/// Draws `r` in a row `CARD_ROW` tall at x, y across w. Returns its height.
pub fn row(ui: &mut Ui, r: Row, x: f64, y: f64, w: f64) -> f64 {
    if r.rule {
        hairline(ui, x, y, w);
    }
    let area = tint_rect(x, y, w);
    if !ui.visible(area) {
        return CARD_ROW;
    }
    // The hover tint first, so the row's own content is drawn over it.
    if r.click.is_some() {
        row_button(ui, &r.key, area, TINT_RADIUS, r.click.clone());
    } else {
        ui.hit(id(&r.key), area, None);
    }
    // Chosen before drawing: the value in the first of its forms that fits, else the shortest.
    let name_w = write_width(ui, text::BODY, r.name);
    let lead = r.mark.inset();
    let room = w - lead - name_w - 16.0;
    let mut forms = vec![r.value.clone()];
    forms.extend(r.fallback.clone());
    let pick = forms.iter().position(|f| fits(ui, r.value_style, f, room)).unwrap_or(forms.len() - 1);
    let value = &forms[pick];
    let vstyle = fitted(ui, r.value_style, value, room.max(0.0));
    let vw = write_width(ui, vstyle, value);
    let mut cut = pick > 0;

    let mid = y + CARD_ROW / 2.0;
    match r.mark {
        Mark::None => {}
        Mark::App(bundle) => app_icon(ui, bundle, x, mid, Lead::BOX),
        Mark::Share(bundle, color) => {
            ui.p.fill_round(Rect::new(x, mid - crate::pages::common::TICK_H / 2.0, 2.0, crate::pages::common::TICK_H), 1.0, color);
            app_icon(ui, bundle, x + 12.0, mid, Lead::BOX);
        }
    }
    let nx = x + lead;
    let name_room = (w - lead - vw - 12.0).max(0.0);
    let nstyle = fitted(ui, text::BODY, r.name, name_room);
    let nw = ui.p.text_in(r.name, nstyle.typo, nstyle.ink, Rect::new(nx, y, name_room, CARD_ROW), Align::Left, Truncate::Tail);
    if let Some(aside) = &r.aside {
        let ax = nx + nw + 10.0;
        let aroom = x + w - vw - 12.0 - ax;
        if fits(ui, text::MUTED, aside, aroom) {
            let astyle = fitted(ui, text::MUTED, aside, aroom);
            write(ui, astyle, aside, Rect::new(ax, y, aroom, CARD_ROW), Align::Left);
        } else {
            cut = true;
        }
    }
    write(ui, vstyle, value, Rect::new(nx, y, x + w - nx, CARD_ROW), Align::Right);

    if let Some(tip) = if cut { r.cut_tip.or(r.tip) } else { r.tip } {
        ui.tip(&tip);
    }
    CARD_ROW
}

/// A row with only quiet words in it, under a hairline.
pub fn note(ui: &Ui, words: &str, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    write(ui, text::MUTED, words, Rect::new(x, y, w, CARD_ROW), Align::Left);
    CARD_ROW
}

/// `rows` in two columns of `CARD_ROW` rows, down the left column and then the right, with
/// hairlines between the rows and a line between the columns, at x, y across w. Returns the height.
pub fn row_columns(ui: &mut Ui, rows: Vec<Row>, x: f64, y: f64, w: f64) -> f64 {
    let per_column = rows.len().div_ceil(2);
    let cw = w / 2.0 - 14.0;
    for r in 1..per_column {
        hairline(ui, x, y + r as f64 * CARD_ROW, w);
    }
    for (i, mut line) in rows.into_iter().enumerate() {
        let (col, r) = (i / per_column, i % per_column);
        line.rule = false;
        row(ui, line, x + col as f64 * (w / 2.0 + 14.0), y + r as f64 * CARD_ROW, cw);
    }
    if per_column > 0 {
        ui.p.vline(x + w / 2.0, y, per_column as f64 * CARD_ROW, palette::GRAY_4);
    }
    per_column as f64 * CARD_ROW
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
    let _whole = crate::ui::guides::note_whole(Rect::new(left, top, n as f64 * 4.0 - 2.0, TICK_H), "meter");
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
    /// A tick meter under the figure, of parts as `stack` takes them.
    pub meter: Option<Vec<(f64, Color)>>,
    pub tip: Option<String>,
}

impl Cell {
    pub fn new(label: impl Into<String>, figure: Figure) -> Cell {
        Cell { label: label.into(), figure, ink: palette::GRAY_10, ladder: None, meter: None, tip: None }
    }
}

/// A cell's height.
pub const CELL_H: f64 = 72.0;
/// A cell's height in a sheet where a cell has a meter under its figure.
pub const METERED_CELL_H: f64 = 84.0;
const CELL_PAD: f64 = CARD_PAD;

/// `cells` in rows of `cols` between hairlines, edge to edge across a card whose inner x and
/// width are given, from y. Returns the height.
pub fn sheet(ui: &mut Ui, cells: &[Cell], cols: usize, x: f64, y: f64, w: f64) -> f64 {
    let cols = cols.clamp(1, cells.len().max(1));
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / cols as f64;
    let rows = cells.len().div_ceil(cols);
    let cell_h = if cells.iter().any(|c| c.meter.is_some()) { METERED_CELL_H } else { CELL_H };
    for (i, c) in cells.iter().enumerate() {
        let (col, row) = (i % cols, i / cols);
        let (cx, cy) = (left + col as f64 * cw, y + row as f64 * cell_h);
        if col > 0 {
            ui.p.vline(cx, cy, cell_h, palette::GRAY_4);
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
        if let Some(parts) = &c.meter {
            stack(ui, cx + CELL_PAD, cy + 62.0, room, crate::pages::common::TICK_H, parts);
        }
        if let Some(tip) = &c.tip {
            ui.hit(id(&format!("kit.cell.{}", c.label)), Rect::new(cx, cy, cw, cell_h), None);
            ui.tip(tip);
        }
    }
    for row in 0..rows {
        if row > 0 {
            ui.p.hline(left, y + row as f64 * cell_h, full, palette::GRAY_4);
        }
    }
    rows as f64 * cell_h
}

/// How many columns an even grid of `n` cells takes across w, none narrower than `min_w`: all
/// in one row when they fit, else as few rows as fit, each as full as the others.
pub fn even_columns(n: usize, w: f64, min_w: f64) -> usize {
    let fit = ((w / min_w).floor() as usize).max(1);
    if n <= fit {
        return n.max(1);
    }
    n.div_ceil(n.div_ceil(fit))
}

// MARK: Chart of ticks

/// How many of Velm's ticks, 2 points wide on a 4 point pitch, fit across w.
pub fn tick_count(w: f64) -> usize {
    ((w + 2.0) / 4.0).floor().max(1.0) as usize
}

/// One column of a tick chart: its parts from the bottom up, each a share of the chart's top
/// (0 to 1) and a colour; None where nothing was read.
pub type TickColumn = Option<Vec<(f64, Color)>>;

/// The room over a tick chart's ticks for the figure its top stands for.
pub const TICK_CHART_LABEL: f64 = 18.0;

/// A chart of ticks: a column of Velm's ticks for each of `columns` (as many as `tick_count`
/// gives for w), each a track as tall as the chart, lit from the bottom by its parts. `top` says
/// what the full height stands for, at the right over the ticks. Pointed at, the column under the
/// pointer stays lit and the others step back; returns that column, when it was read. At x, y,
/// w across and h tall, the label's row included.
#[allow(clippy::too_many_arguments)]
pub fn tick_chart(ui: &mut Ui, key: &str, columns: &[TickColumn], top: &str, x: f64, y: f64, w: f64, h: f64) -> Option<usize> {
    // Fainter than a meter's track: a chart is mostly track, and the readings must stand out of it.
    const TRACK: Color = palette::GRAY_3;
    let n = columns.len().max(1);
    let left = x + (w - (n as f64 * 4.0 - 2.0)) / 2.0;
    let (ty, th) = (y + TICK_CHART_LABEL, h - TICK_CHART_LABEL);
    write(ui, text::META, top, Rect::new(x, y, w, 14.0), Align::Right);
    let area = Rect::new(x, ty, w, th);
    let (hovered, _) = ui.hit(id(key), area, None);
    let _whole = crate::ui::guides::note_whole(Rect::new(left, ty, n as f64 * 4.0 - 2.0, th), "chart");
    let pointed = hovered.then(|| ui.mouse.map(|m| (((m.x - left + 1.0) / 4.0).floor().max(0.0) as usize).min(n - 1))).flatten();
    let pointed = pointed.filter(|&i| columns.get(i).is_some_and(|c| c.is_some()));
    let tick = |i: usize, from: f64, to: f64| Rect::new(left + i as f64 * 4.0, ty + th - to, 2.0, to - from);
    ui.p.fill_rounds(columns.iter().enumerate().filter(|(i, c)| c.is_some() && Some(*i) != pointed).map(|(i, _)| tick(i, 0.0, th)), 1.0, TRACK);
    if let Some(i) = pointed {
        ui.p.fill_round(tick(i, 0.0, th), 1.0, palette::GRAY_6);
    }
    for (i, parts) in columns.iter().enumerate() {
        let Some(parts) = parts else { continue };
        let dim = pointed.is_some_and(|p| p != i);
        let mut at = 0.0;
        for (share, color) in parts {
            if *share <= 0.0 {
                continue;
            }
            let to = (at + (share * th).max(2.0)).min(th);
            if to > at {
                ui.p.fill_round(tick(i, at, to), 1.0, if dim { color.alpha(0.4) } else { *color });
            }
            at = to;
        }
    }
    pointed
}

/// A stepped series (each point holding until the next, the last until `end`) as `n` equal
/// columns from `start` to `end`: each the mean of the readings that fall in it, or the reading
/// held over it, and None where nothing was read for longer than the readings' usual gap.
pub fn buckets(points: &[velm_core::history::TimedValue], start: f64, end: f64, n: usize) -> Vec<Option<f64>> {
    let gap = crate::ui::chart::gap_after(points);
    let span = (end - start) / n.max(1) as f64;
    let mut out = Vec::with_capacity(n);
    let mut next = points.partition_point(|p| p.date < start);
    for i in 0..n {
        let (a, b) = (start + i as f64 * span, start + (i + 1) as f64 * span);
        let from = next;
        while next < points.len() && points[next].date < b {
            next += 1;
        }
        let inside = &points[from..next];
        out.push(if !inside.is_empty() {
            Some(inside.iter().map(|p| p.value).sum::<f64>() / inside.len() as f64)
        } else {
            from.checked_sub(1).map(|j| &points[j]).filter(|p| a - p.date <= gap).map(|p| p.value)
        });
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::history::TimedValue;

    fn at(date: f64, value: f64) -> TimedValue {
        TimedValue { date, value }
    }

    #[test]
    fn a_column_is_the_mean_of_its_readings_or_the_one_held_over_it() {
        // Readings every 10 s; columns of 20 s from 0 to 100.
        let points: Vec<TimedValue> = (0..10).map(|i| at(i as f64 * 10.0, i as f64)).collect();
        let b = buckets(&points, 0.0, 100.0, 5);
        assert_eq!(b, vec![Some(0.5), Some(2.5), Some(4.5), Some(6.5), Some(8.5)]);
        // Finer columns than readings: one with none in it holds the reading before.
        let fine = buckets(&points, 0.0, 20.0, 4);
        assert_eq!(fine, vec![Some(0.0), Some(0.0), Some(1.0), Some(1.0)]);
    }

    #[test]
    fn a_long_silence_is_a_gap_not_a_held_reading() {
        // Minutes, then an hour with nothing, then minutes again.
        let mut points: Vec<TimedValue> = (0..5).map(|i| at(i as f64 * 60.0, 0.5)).collect();
        points.extend((0..5).map(|i| at(4000.0 + i as f64 * 60.0, 0.2)));
        let b = buckets(&points, 0.0, 4300.0, 43);
        assert_eq!(b[1], Some(0.5));
        assert_eq!(b[20], None);
        assert_eq!(b[41], Some(0.2));
        // Before the first reading there is nothing to hold.
        assert_eq!(buckets(&points, -1000.0, 0.0, 2), vec![None, None]);
    }

    #[test]
    fn an_even_grid_fills_its_rows_alike() {
        assert_eq!(even_columns(5, 612.0, 96.0), 5);
        assert_eq!(even_columns(8, 612.0, 96.0), 4);
        assert_eq!(even_columns(12, 612.0, 96.0), 6);
        assert_eq!(even_columns(5, 300.0, 96.0), 3);
        assert_eq!(even_columns(0, 300.0, 96.0), 1);
    }

    #[test]
    fn ticks_fit_on_their_pitch() {
        assert_eq!(tick_count(2.0), 1);
        assert_eq!(tick_count(6.0), 2);
        assert_eq!(tick_count(612.0), 153);
    }
}
