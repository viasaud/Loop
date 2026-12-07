//! Tables: a titled list on the app list's grid, its head, rows with what leads them and columns at
//! their trailing edge, breakdowns by kind, and tables of facts.

use super::*;
use crate::ui::widgets::*;
use crate::store::AppMetric;
use crate::ui::ctx::{Ui, action, id, Action};
use crate::ui::geom::{Rect, Point};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{palette, icon, metrics, Color, Typo, kind};

/// What leads a table row, before its name.
#[derive(Clone, Copy, Debug)]
pub enum Lead<'a> {
    /// An app's icon, from its bundle; a quiet glyph when it has none.
    App(Option<&'a str>),
    /// A symbol for what the row is.
    Symbol(&'a str),
    /// Nothing: the name starts at the row's edge. A breakdown's rows, and readings of a
    /// condition, need no mark before their names; each row's meter, lit in its part's colour or
    /// its state's, is already its key.
    Bare,
}

impl Lead<'_> {
    /// The box an icon or symbol is centred in at a row's leading edge: an app icon's 20 points,
    /// so a table mixing icons and symbols keeps one edge for its names.
    pub const BOX: f64 = 20.0;

    /// How far in from the row's edge its name starts: past the box, or at the edge when nothing
    /// leads it, in line with the table's heading.
    pub fn name_inset(&self) -> f64 {
        match self {
            Lead::Bare => 0.0,
            _ => Self::BOX + 10.0,
        }
    }

    /// Draws the lead in its box at the row's edge, centred on `mid`.
    pub fn draw(&self, ui: &Ui, x: f64, mid: f64) {
        let centre = Point::new(x + Self::BOX / 2.0, mid);
        match *self {
            Lead::App(bundle) => app_icon(ui, bundle, x, mid, Self::BOX),
            Lead::Symbol(s) => ui.p.symbol(s, icon::SIZE, palette::GRAY_9, centre),
            Lead::Bare => {}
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
}

impl Column {
    pub fn width(&self) -> f64 {
        match self {
            Column::Figure(_) => COLUMN_W,
            Column::Text(_, _, w) => *w,
        }
    }
}

/// The room cells take, `gap` between each.
pub fn cells_width(cells: &[Column], gap: f64) -> f64 {
    cells.iter().map(Column::width).sum::<f64>() + gap * cells.len().saturating_sub(1) as f64
}

/// Where `n` figure columns begin, ending at the right edge of `x + w`.
pub fn figures_x(x: f64, w: f64, n: usize) -> f64 {
    x + w - (n as f64 * COLUMN_W + n.saturating_sub(1) as f64 * COLUMN_GAP)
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
        }
        cx += c.width() + gap;
    }
}

/// What something running costs, as two cells: its share of the whole processor, then its memory.
pub fn usage_cells(cpu_share: f64, memory: u64, ink: Color) -> Vec<Column> {
    vec![Column::Text(percent_text(cpu_share * 100.0), ink, USAGE_CPU_W), Column::Text(velm_core::format::bytes(memory), ink, USAGE_MEMORY_W)]
}

const USAGE_CPU_W: f64 = 56.0;

/// The width of `usage_cells`' memory figure, the last of them.
pub const USAGE_MEMORY_W: f64 = 80.0;

/// The width of `usage_cells`, side by side.
pub const USAGE_W: f64 = USAGE_CPU_W + USAGE_MEMORY_W;

/// One row of a page's table: what leads it, its name and something quieter after it, and its
/// cells at the trailing edge, `trailing` in from it to leave room for controls the row's page
/// draws itself.
pub struct TableRow<'a> {
    pub key: String,
    pub lead: Lead<'a>,
    pub name: &'a str,
    pub name_ink: Color,
    pub aside: String,
    pub aside_ink: Color,
    pub cells: Vec<Column>,
    pub gap: f64,
    pub trailing: f64,
    pub tip: Option<String>,
    pub click: Option<Action>,
    pub menu: Option<Action>,
}

impl Default for TableRow<'_> {
    fn default() -> Self {
        TableRow {
            key: String::new(),
            lead: Lead::App(None),
            name: "",
            name_ink: palette::GRAY_10,
            aside: String::new(),
            aside_ink: palette::GRAY_9,
            cells: Vec::new(),
            gap: COLUMN_GAP,
            trailing: 0.0,
            tip: None,
            click: None,
            menu: None,
        }
    }
}

/// Draws a table row (see `TableRow`), `LIST_ROW` tall: it tints under the pointer when it does
/// something. On hover the name and aside say themselves in full when cut short, then the tip,
/// which says only what the row doesn't. Returns where its cells begin.
pub fn table_row(ui: &mut Ui, row: TableRow, x: f64, y: f64, w: f64) -> f64 {
    let rh = metrics::LIST_ROW;
    let mid = y + rh / 2.0;
    list_row(ui, &row.key, x, y, w, row.click);
    let name_x = x + row.lead.name_inset();
    let right = x + w - row.trailing;
    let cells_x = right - cells_width(&row.cells, row.gap);
    // A leading words cell is right-aligned in its column: the name and the aside may run on
    // until its words begin, not only to the column's edge.
    let slack = match row.cells.first() {
        Some(Column::Text(text, _, cw)) => (cw - ui.p.text_width(text, Typo::LABEL_14)).max(0.0),
        _ => 0.0,
    };
    let room = if row.cells.is_empty() && row.trailing == 0.0 { right - name_x } else { cells_x + slack - name_x - COLUMN_GAP };
    let cut = cut_from_row(ui, row.name, &row.aside, room);
    match (cut, row.tip.filter(|t| !t.is_empty())) {
        (Some(c), Some(t)) => ui.tip(&format!("{c}\n{t}")),
        (Some(t), None) | (None, Some(t)) => ui.tip(&t),
        (None, None) => {}
    }
    if let Some(m) = row.menu {
        ui.menu(m);
    }
    row.lead.draw(ui, x, mid);
    name_and_aside(ui, row.name, row.name_ink, &row.aside, row.aside_ink, name_x, y, room);
    draw_cells(ui, &row.cells, cells_x, y, rh, row.gap, Typo::LABEL_14);
    cells_x
}

/// The head of a table of apps by their figures: "Name" over the names (at `name_x`), and each
/// figure's name over its column, sorting the table by it when clicked. With `name`, the names
/// sort it too: whether they do now, and how to make them. Returns `TABLE_HEAD_H`.
pub fn metric_heads(ui: &mut Ui, key: &str, name_x: f64, name: Option<(bool, Action)>, sorted: Option<AppMetric>, pick: impl Fn(AppMetric) -> Action, x: f64, y: f64, w: f64) -> f64 {
    let cols_x = figures_x(x, w, COLUMNS.len());
    match name {
        Some((by_name, click)) => {
            sort_head(ui, &format!("{key}.name"), "Name", by_name, true, name_x, y, click);
        }
        None => {
            ui.p.text_in("Name", Typo::LABEL_13, palette::GRAY_9, Rect::new(name_x, y, (cols_x - COLUMN_GAP - name_x).max(0.0), HEAD_ROW), Align::Left, Truncate::Tail);
        }
    }
    for (i, c) in COLUMNS.iter().enumerate() {
        // Ending where the column's meter ends, its one straight edge.
        sort_head_right(ui, &format!("{key}.{i}"), column_title(*c), sorted == Some(*c), false, cols_x + i as f64 * (COLUMN_W + COLUMN_GAP) + COLUMN_W, y, pick(*c));
    }
    rule(ui, x, y + 20.0 + 6.0, w);
    TABLE_HEAD_H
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

/// A breakdown as a table: its head, then each kind as a row, or `empty`
/// quietly when there are none. Given `whole`, the parts follow as one long tick meter in a row
/// of their own (see `tick_strip`). Returns the height.
pub fn kind_table(ui: &mut Ui, key: &str, title: &str, right: Option<&str>, empty: &str, kinds: &[Kind], whole: Option<&[(f64, Color)]>, x: f64, y: f64, w: f64) -> f64 {
    let head = table_head(ui, title, right, x, y, w);
    head + if kinds.is_empty() && !empty.is_empty() { quiet_row(ui, empty, x, y + head, w) } else { kind_rows(ui, key, kinds, whole, x, y + head, w) }
}

/// `kind_table` without its head.
pub fn kind_rows(ui: &mut Ui, key: &str, kinds: &[Kind], whole: Option<&[(f64, Color)]>, x: f64, y: f64, w: f64) -> f64 {
    // Each kind: its dot (hollow when it has none), the name, the amount, then its share.
    let mut h = rows(ui, kinds, y, |ui, k, ry| {
        let cells = vec![Column::Text(k.amount.clone(), palette::GRAY_9, 110.0), Column::Figure(k.figure.clone())];
        table_row(ui, TableRow { key: format!("{key}.{}", k.name), lead: Lead::Bare, name: &k.name, cells, tip: Some(k.tip.clone()), ..Default::default() }, x, ry, w);
    });
    if let Some(parts) = whole {
        // Level with the next row of the app list.
        let top = y + h + if kinds.is_empty() { 0.0 } else { metrics::LIST_PITCH - metrics::LIST_ROW };
        tick_strip(ui, parts, x, top + metrics::LIST_ROW / 2.0, w);
        h = top + metrics::LIST_ROW - y;
    }
    h
}

/// The height of a `table_head`.
/// Its names' middle then sits `LIST_PITCH` above the first row's, on the rows' own grid, so a
/// head lines up with the rows of a list under it.
pub const TABLE_HEAD_H: f64 = HEAD_ROW + 6.0 + 1.0 + 5.0;

/// A table's head, as the Apps page and the Overview draw it: quiet column names over a
/// hairline. `right` names the figure column of an `app_list`. Returns `TABLE_HEAD_H`.
pub fn table_head(ui: &Ui, left: &str, right: Option<&str>, x: f64, y: f64, w: f64) -> f64 {
    let h = HEAD_ROW;
    let typo = Typo::LABEL_13;
    let left_w = if right.is_some() { w - COLUMN_W - COLUMN_GAP } else { w };
    ui.p.text_in(left, typo, palette::GRAY_9, Rect::new(x, y, left_w.max(0.0), h), Align::Left, Truncate::Tail);
    if let Some(r) = right {
        // Ending where the figure column's meter ends, as the Apps page's heads do.
        ui.p.text_in(r, typo, palette::GRAY_9, Rect::new(x + w - COLUMN_W, y, COLUMN_W, h), Align::Right, Truncate::Tail);
    }
    rule(ui, x, y + h + 6.0, w);
    TABLE_HEAD_H
}

/// The row a table's column names are centred in, at the top of a `table_head`.
pub const HEAD_ROW: f64 = 20.0;

/// A table's rows, one per item, `LIST_ROW` tall and `LIST_PITCH` apart; `row` draws one at
/// its y. Returns their height: none for no items.
pub fn rows<T>(ui: &mut Ui, items: impl IntoIterator<Item = T>, y: f64, mut row: impl FnMut(&mut Ui, T, f64)) -> f64 {
    let mut cy = y;
    for item in items {
        row(ui, item, cy);
        cy += metrics::LIST_PITCH;
    }
    if cy > y { cy - y - (metrics::LIST_PITCH - metrics::LIST_ROW) } else { 0.0 }
}

/// A whole table: its head, then a row per item (see `rows`), or `empty` quietly in their
/// place when there are none. Returns the height.
pub fn table<T>(ui: &mut Ui, title: &str, right: Option<&str>, empty: &str, items: impl IntoIterator<Item = T>, x: f64, y: f64, w: f64, row: impl FnMut(&mut Ui, T, f64)) -> f64 {
    let head = table_head(ui, title, right, x, y, w);
    let body = rows(ui, items, y + head, row);
    head + if body > 0.0 || empty.is_empty() { body } else { quiet_row(ui, empty, x, y + head, w) }
}

/// Blocks one under another, `SECTION_GAP` apart, an empty one leaving no gap. Returns the height.
pub fn table_stack(ui: &mut Ui, x: f64, y: f64, w: f64, blocks: &[Block]) -> f64 {
    let mut cy = y;
    for block in blocks {
        let top = if cy > y { cy + metrics::SECTION_GAP } else { cy };
        let h = block(ui, x, top, w);
        if h > 0.0 {
            cy = top + h;
        }
    }
    cy - y
}

/// Facts as a table on the app list's grid: each name quiet on the left, its value on the right.
pub fn fact_rows(ui: &mut Ui, title: &str, facts: &[(String, String)], x: f64, y: f64, w: f64) -> f64 {
    table(ui, title, None, "", facts, x, y, w, |ui, (name, value), cy| fact_row(ui, name, value, x, cy, w))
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

/// `fact_rows` whose rows each say on hover where their value comes from. Nothing, for no facts.
pub fn fact_table(ui: &mut Ui, key: &str, title: &str, facts: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    if facts.is_empty() {
        return 0.0;
    }
    table(ui, title, None, "", facts, x, y, w, |ui, f, cy| {
        fact_row(ui, &f.name, &f.value, x, cy, w);
        if !f.tip.is_empty() {
            ui.hit(id(&format!("{key}.{}", f.name)), Rect::new(x, cy, w, metrics::LIST_ROW), None);
            ui.tip(&f.tip);
        }
    })
}

/// The tables under a page's top: `first` when there is one, then each section's facts under its
/// title (a section is its key, title and facts), one under another. A
/// section without facts is left out. Returns their height with the gap above, or 0 for none.
pub fn tables_below(ui: &mut Ui, x: f64, y: f64, w: f64, first: Option<Block>, sections: &[(&str, &str, Vec<Fact>)]) -> f64 {
    let tables: Vec<_> = sections.iter().map(|(key, title, facts)| move |ui: &mut Ui, x, y, w| fact_table(ui, key, title, facts, x, y, w)).collect();
    let blocks = first.into_iter().chain(tables.iter().map(|t| t as Block));
    let blocks: Vec<Block> = blocks.collect();
    let h = table_stack(ui, x, y + metrics::SECTION_GAP, w, &blocks);
    if h > 0.0 { metrics::SECTION_GAP + h } else { 0.0 }
}

/// A fact's row: its name quiet on the left, its value on the right.
fn fact_row(ui: &mut Ui, name: &str, value: &str, x: f64, cy: f64, w: f64) {
    let rh = metrics::LIST_ROW;
    let nw = ui.p.text_width(name, Typo::LABEL_14).min(w * 0.4);
    ui.p.text_in(name, Typo::LABEL_14, palette::GRAY_9, Rect::new(x, cy, nw, rh), Align::Left, Truncate::Tail);
    let vx = x + nw + 16.0;
    ui.p.text_in(value, Typo::LABEL_14, palette::GRAY_10, Rect::new(vx, cy, x + w - vx, rh), Align::Right, Truncate::Middle);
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
            parts.push((bytes as f64 / total, color));
        }
        rows.push(Kind::share(name, amount(bytes), tip, color, bytes as f64, total));
    }
    (rows, parts)
}

/// A block of a page: given its x, y and width, it draws itself and returns its height.
pub type Block<'a> = &'a dyn Fn(&mut Ui, f64, f64, f64) -> f64;
