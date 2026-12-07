//! Rows: a card row with a mark, a name and its value, lines with columns under sortable heads,
//! rows that open in place, a strip of facts, and the quiet lines and dotted lines lists are made
//! of.

use super::{popover_surface, METER_GAP, METER_W, VALUE_W, Lead, hairline, tint_rect, CARD_ROW, TINT_RADIUS, fits, fitted, Fact, Column, figures_x, COLUMNS, COLUMN_GAP, COLUMN_W, CARD_TINT_OUT, TINT_INSET, cells_width, draw_cells, GUTTER, bold, CARD_PAD, rich, Ticks, SPREAD_H, TRACK};
use crate::ui::guides::note_whole;
use crate::ui::num::{fl, index};
use crate::ui::widgets::{row_button, write_width, write, Tone, badge_width, badge, button_width, button, link_at, state_mark, allow_link, chevron, button_icon_width, icon_only_button, button_icon};
use crate::ui::motion;
use crate::store::AppMetric;
use crate::ui::ctx::{Ui, id, Action, lit};
use crate::ui::geom::{Rect, Point};
use crate::ui::paint::{Align, line_height, Truncate, centred_baseline};
use crate::ui::theme::{palette, icon, metrics, role, size, text, Color, Typo};

/// A row of a card: a name, perhaps something quieter after it, and a value at the right.
pub struct Row<'a> {
    pub key: String,
    pub mark: Lead<'a>,
    pub name: &'a str,
    /// The name's style: white as a list's item, quieter as the name of a fact beside its value.
    pub name_style: text::Style,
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
        Row { key: key.into(), mark: Lead::Bare, name, name_style: text::BODY, aside: None, value: value.into(), fallback: None, value_style: text::MUTED, tip: None, cut_tip: None, click: None, rule: true }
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
    let name_w = write_width(ui, r.name_style, r.name);
    let lead = r.mark.name_inset();
    let room = w - lead - name_w - 16.0;
    let fallback = r.fallback.as_ref().filter(|_| !fits(ui, r.value_style, &r.value, room));
    let value = fallback.unwrap_or(&r.value);
    let vstyle = fitted(ui, r.value_style, value, room.max(0.0));
    let vw = write_width(ui, vstyle, value);
    let mut cut = fallback.is_some();

    let mid = y + CARD_ROW / 2.0;
    r.mark.draw(ui, x, mid);
    let nx = x + lead;
    let name_room = (w - lead - vw - 12.0).max(0.0);
    let nstyle = fitted(ui, r.name_style, r.name, name_room);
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
        hairline(ui, x, y + fl(r) * CARD_ROW, w);
    }
    for (i, mut line) in rows.into_iter().enumerate() {
        let (col, r) = (i / per_column, i % per_column);
        line.rule = false;
        row(ui, line, x + fl(col) * (w / 2.0 + 14.0), y + fl(r) * CARD_ROW, cw);
    }
    if per_column > 0 {
        ui.p.vline(x + w / 2.0, y, fl(per_column) * CARD_ROW, palette::GRAY_4);
    }
    fl(per_column) * CARD_ROW
}

/// Facts as card rows in two columns under a hairline, each its name in quiet words and its value
/// in white, saying more on hover; a value too long for its row gives way to its short form,
/// and the tip then ends with the whole value.
/// Nothing, for no facts. Returns the height.
pub fn fact_columns(ui: &mut Ui, key: &str, facts: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    if facts.is_empty() {
        return 0.0;
    }
    let rows = facts
        .iter()
        .map(|f| {
            let mut row = Row::new(format!("{key}.{}", f.name), &f.name, f.value.clone());
            row.name_style = text::MUTED;
            row.value_style = text::BODY;
            row.fallback.clone_from(&f.short);
            row.tip = (!f.tip.is_empty()).then(|| f.tip.clone());
            row.cut_tip = Some(if f.tip.is_empty() { f.value.clone() } else { format!("{}: {}", f.tip, f.value) });
            row
        })
        .collect();
    hairline(ui, x, y, w);
    row_columns(ui, rows, x, y, w)
}

/// A column's name at a card head's right, ending where its column ends; with `click`, it sorts
/// the list by that column, `sorted` when it does now.
pub struct Head<'a> {
    pub name: &'a str,
    pub right: f64,
    pub sorted: bool,
    pub click: Action,
    pub tip: Option<String>,
}

/// Column names in a card's head, centred on the head's middle `mid`: `label-13` in secondary
/// text, primary while the list is sorted by it or under the pointer. A name ends at its `right`
/// and the arrow for the direction goes before it, so the name stays put whichever way the list
/// is sorted.
pub fn column_heads(ui: &mut Ui, key: &str, heads: Vec<Head>, mid: f64) {
    let (typo, y) = (Typo::LABEL_13, mid - 10.0);
    for (i, h) in heads.into_iter().enumerate() {
        let tw = ui.p.text_width(h.name, typo);
        let x = h.right - tw;
        let (hover, _) = ui.hit(id(&format!("{key}.{i}")), Rect::new(x - 16.0, y, tw + 16.0, 20.0), Some(h.click));
        let ink = if h.sorted { palette::GRAY_10 } else { palette::GRAY_9.mix(palette::GRAY_10, lit(hover)) };
        ui.p.text_in(h.name, typo, ink, Rect::new(x, y, tw, 20.0), Align::Right, Truncate::Tail);
        if h.sorted {
            ui.p.symbol("arrow.down", icon::SMALL, ink, Point::new(x - 10.0, y + 10.0));
        }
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
    /// What the aside is, said on hover when it gives way to the name: "Process 812".
    pub aside_tip: Option<String>,
    pub badge: Option<(&'a str, Tone)>,
    /// A line under the name, and its ink: secondary text, or a state's colour.
    pub note: Option<String>,
    /// The note's colour: secondary text, or a state's colour for how something went.
    pub note_ink: Color,
    pub cells: Vec<Column>,
    pub cell_typo: Typo,
    /// Room kept clear at the right edge, past the cells, for a control the caller draws over
    /// the row afterwards (a switch): the row still tints and takes clicks across it.
    pub trail: f64,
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
            aside_tip: None,
            badge: None,
            note: None,
            note_ink: palette::GRAY_9,
            cells: Vec::new(),
            cell_typo: Typo::LABEL_14,
            trail: 0.0,
            h: CARD_ROW,
            rule: true,
            chosen: false,
            click: None,
            menu: None,
            tip: None,
        }
    }
}

/// The least room a list's figure columns leave an app's name.
const NAME_ROOM: f64 = 110.0;

/// The figure columns a list of apps shows in a card `w` wide inside: all of them, less those
/// that would crowd the names, from the right, never the one the list is sorted by.
pub fn fitting_columns(sorted: Option<AppMetric>, w: f64) -> Vec<AppMetric> {
    let mut cols = COLUMNS.to_vec();
    let room = |n: usize| figures_x(0.0, w, n) - COLUMN_GAP - Lead::App(None).name_inset();
    while cols.len() > 1 && room(cols.len()) < NAME_ROOM {
        let Some(i) = cols.iter().rposition(|c| Some(*c) != sorted) else { break };
        cols.remove(i);
    }
    cols
}

/// The right edge of each of `n` figure columns' numbers, where its head ends, in a card's inner x and width.
pub fn column_rights(x: f64, w: f64, n: usize) -> Vec<f64> {
    let cols_x = figures_x(x, w, n);
    (0..n).map(|i| cols_x + fl(i) * (COLUMN_W + COLUMN_GAP) + VALUE_W).collect()
}

/// Words set where figure columns set their figures, one column each: under a list's figures, in
/// a row that has no meters (a member of a row above, say).
pub fn under_figures(words: Vec<(String, Color)>) -> Vec<Column> {
    use {METER_GAP, METER_W, VALUE_W};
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
pub fn line(ui: &mut Ui, spec: Line, x: f64, y: f64, w: f64) -> f64 {
    if spec.rule {
        hairline(ui, x, y, w);
    }
    let area = Rect::new(x - CARD_TINT_OUT, y + TINT_INSET, w + CARD_TINT_OUT * 2.0, spec.h - TINT_INSET * 2.0);
    if !ui.visible(area) {
        return spec.h;
    }
    if spec.click.is_some() {
        row_button(ui, &spec.key, area, TINT_RADIUS, spec.click.clone());
    } else {
        ui.hit(id(&spec.key), area, None);
    }
    if spec.chosen && !ui.dry() {
        ui.p.fill_round(area, TINT_RADIUS, palette::GRAY_3);
    }
    let mid = y + spec.h / 2.0;
    spec.lead.draw(ui, x, mid);
    let name_x = x + spec.lead.name_inset();
    let right = x + w - spec.trail;
    let cells_x = right - cells_width(&spec.cells, COLUMN_GAP);
    let room = if spec.cells.is_empty() { right - name_x } else { cells_x - COLUMN_GAP - name_x };
    let whole = |within: f64| fits(ui, spec.name_style, spec.name, within);
    // A name that would be cut beside its quiet words keeps the room: they are said on hover.
    let aside = spec.aside.as_ref().filter(|words| whole(room - 8.0 - write_width(ui, text::META, words)));
    let aside_w = aside.map_or(0.0, |words| 8.0 + write_width(ui, text::META, words));
    let badge_w = spec.badge.map_or(0.0, |(label, _)| 8.0 + badge_width(ui, label));
    // A name that would be cut beside its badge keeps the room, and the badge's words take the
    // line under it instead.
    let badge_below = spec.badge.is_some() && spec.note.is_none() && !whole(room - aside_w - badge_w) ;
    let name_room = (room - aside_w - if badge_below { 0.0 } else { badge_w }).max(24.0);
    let note = match (badge_below, spec.badge) {
        (true, Some((label, tone))) => Some((label.to_string(), tone.ink())),
        _ => spec.note.clone().map(|words| (words, spec.note_ink)),
    };
    let style = fitted(ui, spec.name_style, spec.name, name_room);
    if let Some(menu) = spec.menu {
        ui.menu(menu);
    }
    let lh = style.typo.line;
    let note_h = text::META.typo.line;
    let top = if note.is_some() { mid - f64::midpoint(lh, note_h) } else { mid - lh / 2.0 };
    let line_r = Rect::new(name_x, top, name_room, lh);
    let nw = ui.p.text_in(spec.name, style.typo, style.ink, line_r, Align::Left, Truncate::Middle);
    // What was cut short where it is drawn is said in full on hover, then the row's own tip.
    let cut = ui.p.text_width(spec.name, style.typo) > name_room + 1.0;
    let note_cut = note.as_ref().is_some_and(|(words, _)| !fits(ui, text::META, words, room));
    let mut tip: Vec<&str> = Vec::new();
    if cut {
        tip.push(spec.name);
    }
    if let Some(a) = spec.aside.as_deref().filter(|_| aside.is_none()) {
        tip.push(spec.aside_tip.as_deref().unwrap_or(a));
    }
    if note_cut && !badge_below {
        tip.push(spec.note.as_deref().unwrap_or_default());
    }
    if let Some(t) = spec.tip.as_deref().filter(|tip| !tip.is_empty()) {
        tip.push(t);
    }
    if !tip.is_empty() {
        ui.tip(&tip.join("\n"));
    }
    let mut ax = name_x + nw + 8.0;
    if let Some(words) = aside {
        let aw = write_width(ui, text::META, words);
        ui.p.text_at_baseline(words, text::META.typo, text::META.ink, Rect::new(ax, top, aw + 1.0, lh), centred_baseline(line_r, style.typo), Align::Left, Truncate::Tail);
        ax += aw + 8.0;
    }
    if let Some((label, tone)) = spec.badge.filter(|_| !badge_below) {
        badge(ui, label, tone, ax, top + (lh - size::TINY) / 2.0);
    }
    if let Some((words, ink)) = &note {
        write(ui, fitted(ui, text::META.ink(*ink), words, room), words, Rect::new(name_x, top + lh, room, note_h), Align::Left);
    }
    draw_cells(ui, &spec.cells, cells_x, y, spec.h, COLUMN_GAP, spec.cell_typo);
    spec.h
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
    let full = ui.measure(|ui| draw(ui, true));
    // Fully open it is as tall as it is open: the closed height is only needed on the way.
    let h = if opened < 1.0 {
        let closed = ui.measure(|ui| draw(ui, false));
        closed + (full - closed) * opened
    } else {
        full
    };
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

/// A row of a list in a card, as `line` makes it, opening in place to what `detail` draws under
/// it. Returns its height.
pub fn opening_row<'a>(ui: &mut Ui, key: &str, open: bool, make: impl Fn() -> Line<'a>, detail: impl Fn(&mut Ui, f64, f64, f64) -> f64, x: f64, y: f64, w: f64) -> f64 {
    let (h, _) = unfold(ui, key, open, x - CARD_PAD, y, w + CARD_PAD * 2.0, |ui, full| {
        let mut hy = y + line(ui, make(), x, y, w);
        if full {
            hy += detail(ui, x, hy, w);
        }
        hy - y
    });
    h
}

/// A fact's row in `fact_grid`.
const FACT_ROW: f64 = 20.0;
/// The least width of a column of facts.
const FACT_W: f64 = 120.0;

/// Facts in two columns, read across, or one when `w` is too narrow for two: each its name, and
/// its value where the column's values line up. Centred in `h` from `y`, or as tall as they
/// need. Returns the height.
pub fn fact_grid(ui: &mut Ui, key: &str, items: &[Fact], x: f64, y: f64, w: f64, h: f64) -> f64 {
    let per_row = if w >= FACT_W * 2.0 + GUTTER { 2 } else { 1 };
    let rows = items.len().div_ceil(per_row);
    let need = fl(rows) * FACT_ROW;
    let full = h.max(need + 24.0);
    let top = y + ((full - need) / 2.0).round();
    // Kept near each other in a wide space, to be read as one group.
    let cw = ((w - GUTTER * fl(per_row - 1)) / fl(per_row)).min(FACT_W * 1.75);
    let value_at: Vec<f64> = (0..per_row).map(|col| items.iter().skip(col).step_by(per_row).map(|f| write_width(ui, text::META, &f.name)).fold(0.0, f64::max) + 8.0).collect();
    for (i, f) in items.iter().enumerate() {
        let (cx, cy) = (x + fl(i % per_row) * (cw + GUTTER), top + fl(i / per_row) * FACT_ROW);
        let vx = value_at.get(i % per_row).copied().unwrap_or(8.0);
        write(ui, text::META, &f.name, Rect::new(cx, cy, vx, FACT_ROW), Align::Left);
        let value = bold(palette::GRAY_10);
        let vw = write(ui, fitted(ui, value, &f.value, cw - vx), &f.value, Rect::new(cx + vx, cy, cw - vx, FACT_ROW), Align::Left);
        if !f.tip.is_empty() {
            ui.hit(id(&format!("{key}.{}", f.name)), Rect::new(cx, cy, (vx + vw).min(cw), FACT_ROW), None);
            ui.tip(&f.tip);
        }
    }
    full
}

/// Facts side by side in one row `CARD_ROW` tall, edge to edge across a card, each its name and
/// its value after it, a hairline over the row, and what it means on hover. Returns the height.
pub fn facts(ui: &mut Ui, key: &str, items: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    hairline(ui, x, y, w);
    let (left, full) = (x - CARD_PAD, w + CARD_PAD * 2.0);
    let cw = full / fl(items.len());
    for (at, fact) in items.iter().enumerate() {
        let cx = left + fl(at) * cw;
        if at > 0 {
            ui.p.vline(cx, y, CARD_ROW, palette::GRAY_4);
        }
        let room = cw - CARD_PAD * 2.0;
        // A value that won't fit even at the narrowest width gives way to its short form, and
        // its tip then says the whole.
        let name = format!("{} ", fact.name);
        let narrowest = |value: &str| {
            let (mut quiet, mut strong) = (text::META, bold(palette::GRAY_10));
            quiet.typo.width = crate::ui::theme::Width::Condensed;
            strong.typo.width = crate::ui::theme::Width::Condensed;
            write_width(ui, quiet, &name) + write_width(ui, strong, value)
        };
        let short = fact.short.as_ref().filter(|_| narrowest(&fact.value) > room);
        let pieces = [(name.clone(), false), (short.unwrap_or(&fact.value).clone(), true)];
        rich(ui, &pieces, cx + CARD_PAD, y, CARD_ROW, room, false);
        let tip = match short {
            Some(_) if fact.tip.is_empty() => fact.value.clone(),
            Some(_) => format!("{}\n{}", fact.value, fact.tip),
            None => fact.tip.clone(),
        };
        if !tip.is_empty() {
            ui.hit(id(&format!("{key}.{}", fact.name)), Rect::new(cx, y, cw, CARD_ROW), None);
            ui.tip(&tip);
        }
    }
    CARD_ROW
}

/// A popover of examples that can be clicked, each row's examples then what they do, and a line
/// under them. A click outside it calls `close`. At x, y, `w` wide; `page` is the page's x and
/// width, which the outside spans.
pub fn examples(ui: &mut Ui, key: &str, rows: &[(&[&str], &str)], x: f64, y: f64, w: f64, page: (f64, f64), pick: impl Fn(&str) -> Action, close: Action) {
    let row_h = size::SMALL;
    let pad = CARD_PAD;
    let height = pad + fl(rows.len()) * (row_h + 6.0) - 6.0 + pad;
    ui.hit(id(&format!("{key}.outside")), Rect::new(page.0 - 30.0, -10000.0, page.1 + 60.0, 30000.0), Some(close));
    let card = Rect::new(x, y, w, height);
    popover_surface(ui, card);
    ui.hit(id(&format!("{key}.card")), card, Some(crate::ui::ctx::action(|_| {})));
    let mut cy = y + pad;
    for (terms, words) in rows {
        let mut bx = x + pad;
        for term in *terms {
            let bw = button_width(ui, term);
            button(ui, &format!("{key}.{term}"), Rect::new(bx, cy, bw, row_h), term, true, Some(pick(term)));
            bx += bw + 6.0;
        }
        let room = x + w - pad - bx - 8.0;
        write(ui, fitted(ui, text::META.ink(palette::GRAY_9), words, room), words, Rect::new(bx + 8.0, cy, room, row_h), Align::Right);
        cy += row_h + 6.0;
    }
    let _ = cy;
}

/// One line of a list inside an opened row: a name, its figure at the right, quieter when `dim`,
/// what it says on hover (after the name, when that is cut short) and its menu.
pub struct Item {
    pub key: String,
    pub name: String,
    pub figure: String,
    pub dim: bool,
    pub tip: Option<String>,
    pub menu: Option<Action>,
}

impl Item {
    pub fn new(key: impl Into<String>, name: impl Into<String>, figure: impl Into<String>) -> Item {
        Item { key: key.into(), name: name.into(), figure: figure.into(), dim: false, tip: None, menu: None }
    }
}

/// A list inside an opened row: a heading in small quiet words when there is one, then its items,
/// `DETAIL_LINE` each, their names cut where `truncate` says. Returns the height.
pub fn item_list(ui: &mut Ui, heading: Option<&str>, items: &[Item], truncate: Truncate, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    if let Some(words) = heading {
        write(ui, fitted(ui, text::META, words, w), words, Rect::new(x, cy, w, DETAIL_LINE), Align::Left);
        cy += DETAIL_LINE;
    }
    for it in items {
        let line = Rect::new(x, cy, w, DETAIL_LINE);
        // A name cut short is said in full on hover, before the item's own tip.
        let typo = Typo::LABEL_13;
        let fw = figure_width(ui, &it.figure, typo, w);
        let cut = ui.p.text_width(&it.name, typo) > w - fw - if fw > 0.0 { FIGURE_GAP } else { 0.0 } + 0.5;
        let tip = match (cut, &it.tip) {
            (true, Some(more)) => Some(format!("{}\n{more}", it.name)),
            (true, None) => Some(it.name.clone()),
            (false, tip) => tip.clone(),
        };
        if tip.is_some() || it.menu.is_some() {
            ui.hit(id(&it.key), line, None);
            if let Some(tip) = &tip {
                ui.tip(tip);
            }
            if let Some(menu) = &it.menu {
                ui.menu(menu.clone());
            }
        }
        detail_line(ui, &it.name, if it.dim { palette::GRAY_8 } else { palette::GRAY_10 }, &it.figure, truncate, x, cy, w);
        cy += DETAIL_LINE;
    }
    cy - y
}

/// A row that closes an opened row: quiet words on the left and one button at the right, under a
/// hairline. Returns `CARD_ROW`.
pub fn button_row(ui: &mut Ui, key: &str, words: &str, label: &str, click: Option<Action>, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let bw = button_width(ui, label);
    let room = (w - bw - size::GAP_HALF).max(0.0);
    write(ui, fitted(ui, text::MUTED, words, room), words, Rect::new(x, y, room, CARD_ROW), Align::Left);
    let sh = size::TINY;
    button(ui, key, Rect::new(x + w - bw, y + (CARD_ROW - sh) / 2.0, bw, sh), label, click.is_some(), click);
    CARD_ROW
}

/// A line in place of a table's rows, in secondary text: what is being measured, or that there
/// is nothing.
pub fn quiet_row(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    ui.p.text_in(text, Typo::LABEL_14, palette::GRAY_9, Rect::new(x, y, w, metrics::LIST_ROW), Align::Left, Truncate::Tail);
    metrics::LIST_ROW
}

/// A line of an opened row in secondary text: what is going on, or that there is nothing.
/// Returns `DETAIL_LINE`.
pub fn quiet_line(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    detail_line(ui, text, palette::GRAY_9, "", Truncate::Tail, x, y, w)
}

/// A small line of an opened row, as tall as a `detail_line`: Geist's tiny height.
pub const DETAIL_LINE: f64 = size::TINY;

/// The room between a detail line's name and its figure.
const FIGURE_GAP: f64 = 16.0;

/// How wide a detail line's figure runs: its text, at most two fifths of the line.
fn figure_width(ui: &Ui, figure: &str, typo: Typo, w: f64) -> f64 {
    if figure.is_empty() { 0.0 } else { ui.p.text_width(figure, typo).min(w * 0.4) }
}

/// A small line of an opened row (`label-13`): a name on the left in `ink`, its figure on the
/// right in secondary text. Returns `DETAIL_LINE`.
pub fn detail_line(ui: &Ui, name: &str, ink: Color, figure: &str, truncate: Truncate, x: f64, y: f64, w: f64) -> f64 {
    let typo = Typo::LABEL_13;
    let fw = figure_width(ui, figure, typo, w);
    ui.p.text_in(name, typo, ink, Rect::new(x, y, w - fw - if fw > 0.0 { FIGURE_GAP } else { 0.0 }, DETAIL_LINE), Align::Left, truncate);
    if fw > 0.0 {
        ui.p.text_in(figure, typo, palette::GRAY_9, Rect::new(x + w - fw, y, fw, DETAIL_LINE), Align::Right, Truncate::Tail);
    }
    DETAIL_LINE
}

/// A part of a `dotted_line`.
pub enum Bit<'a> {
    Text(&'a str),
    /// (key, label, tip, action).
    Link(&'a str, &'a str, Option<&'a str>, Action),
}

/// `dotted_line` across a row `r`, every piece centred on its middle as the row's other pieces
/// centre.
pub fn dotted_line_in(ui: &mut Ui, typo: Typo, lead: Option<&str>, bits: Vec<Bit>, r: Rect) {
    let ink = palette::GRAY_9;
    let piece = |ui: &Ui, text: &str, x: f64| ui.p.text_in(text, typo, ink, Rect::new(x, r.y, ui.p.text_width(text, typo), r.h), Align::Left, Truncate::Tail);
    let mut cx = r.x;
    if let Some(l) = lead {
        cx += piece(ui, l, cx) + 8.0;
    }
    let dot_w = ui.p.text_width("·", typo) + 16.0;
    for (i, bit) in bits.into_iter().enumerate() {
        let label = match &bit {
            Bit::Text(t) | Bit::Link(_, t, _, _) => *t,
        };
        let sep = if i > 0 { dot_w } else { 0.0 };
        if cx + sep + ui.p.text_width(label, typo) > r.max_x() {
            break;
        }
        if i > 0 {
            piece(ui, "·", cx + 8.0);
            cx += sep;
        }
        cx += match bit {
            Bit::Text(t) => piece(ui, t, cx),
            Bit::Link(key, label, tip, click) => link_at(ui, key, label, typo, Rect::new(cx, r.y, 0.0, r.h), tip, click),
        };
    }
}

/// How something went, on a line under its row: its state's icon and a few words, with more on
/// hover when `tip` says more. Returns `DETAIL_LINE`.
pub fn status_note(ui: &mut Ui, key: &str, color: Color, text: &str, tip: &str, x: f64, y: f64, w: f64) -> f64 {
    state_mark(ui, Point::new(x + icon::SMALL / 2.0, y + DETAIL_LINE / 2.0), color, icon::SMALL);
    let tx = icon::SMALL + 6.0;
    let tw = ui.p.text_in(text, Typo::LABEL_13, palette::GRAY_9, Rect::new(x + tx, y, w - tx, DETAIL_LINE), Align::Left, Truncate::Tail);
    if !tip.is_empty() && tip != text {
        ui.hit(id(key), Rect::new(x, y, tx + tw, DETAIL_LINE), None);
        ui.tip(tip);
    }
    DETAIL_LINE
}

/// A row of a card saying what macOS keeps from Loop until it is allowed: a warning mark and the
/// words on the left, and at the right the link to the one switch in System Settings that allows
/// it, saying how on hover. Draws no hairline: put one over it when it follows a row. Returns
/// `CARD_ROW`.
pub fn allow_row(ui: &mut Ui, key: &str, words: &str, link: &str, tip: &str, click: Action, x: f64, y: f64, w: f64) -> f64 {
    let mid = y + CARD_ROW / 2.0;
    state_mark(ui, Point::new(x + icon::SMALL / 2.0, mid), role::WARNING, icon::SMALL);
    let tx = x + icon::SMALL + size::UNIT * 2.0;
    let link_typo = Typo::LABEL_14.strong();
    let lw = ui.p.text_width(link, link_typo);
    let room = (x + w - lw - size::GAP_HALF - tx).max(0.0);
    write(ui, fitted(ui, text::MUTED, words, room), words, Rect::new(tx, y, room, CARD_ROW), Align::Left);
    allow_link(ui, key, link, x + w - lw, mid - line_height(link_typo) / 2.0, Some(tip), click);
    CARD_ROW
}

/// A row of readings on one scale: a name with quiet words after it, the readings as a
/// `tick_spread`, and a figure at the right; it opens in place when it has a `click`.
pub struct SpreadRow<'a> {
    pub key: String,
    pub name: &'a str,
    pub aside: String,
    pub values: Vec<f64>,
    /// The reading the row's figure stands for, drawn as the spread's needle.
    pub needle: Option<f64>,
    pub value: String,
    /// Whether it is open, when it opens: a chevron then follows the name.
    pub open: Option<bool>,
    pub click: Option<Action>,
    pub tip: Option<String>,
}

/// Where a spread row's spread starts in from the row's left, and how wide it is, across w.
pub fn spread_span(w: f64) -> (f64, f64) {
    let lead = (w * 0.36).clamp(150.0, 220.0);
    (lead, (w - lead - VALUE_W - 16.0).max(40.0))
}

/// How a spread row's ticks are read: the scale they stand on, from its left end to its right, the
/// ink of a tick given the highest reading on it, and what a tick says on hover given the span of
/// the scale it covers.
pub struct Scale<'a> {
    pub range: (f64, f64),
    pub ink: &'a dyn Fn(f64) -> Color,
    pub tip: &'a dyn Fn(f64, f64) -> String,
}

/// Draws `r` in a row `CARD_ROW` tall at x, y across w, under a hairline unless it is the first,
/// its readings as a ruler of Loop's ticks on `scale`, rising from a baseline: a tick a reading
/// falls on stands up, taller the more readings share it, lit in the ink of the highest of them;
/// the needle's tick stands the full `SPREAD_H`. Pointed at, the nearest lit tick stays lit, the
/// others step back, and the scale's `tip` says what is on it; a click does the row's. Returns
/// the row's height.
pub fn spread_row(ui: &mut Ui, r: &SpreadRow, scale: &Scale, first: bool, x: f64, y: f64, w: f64) -> f64 {
    if !first {
        hairline(ui, x, y, w);
    }
    let area = tint_rect(x, y, w);
    if !ui.visible(area) {
        return CARD_ROW;
    }
    let hover = if r.click.is_some() { row_button(ui, &r.key, area, TINT_RADIUS, r.click.clone()) } else { ui.hit(id(&r.key), area, None).0 };
    if let Some(t) = &r.tip {
        ui.tip(t);
    }
    let (lead, span) = spread_span(w);
    let mid = y + CARD_ROW / 2.0;
    let chevron_w = if r.open.is_some() { 18.0 } else { 0.0 };
    let name_room = lead - 16.0 - chevron_w;
    let nstyle = fitted(ui, text::BODY, r.name, name_room);
    let nw = write(ui, nstyle, r.name, Rect::new(x, y, name_room, CARD_ROW), Align::Left);
    // The name, its aside, then what opens it, as an opening card's head reads.
    let mut ax = x + nw + 8.0;
    let aroom = x + lead - 16.0 - chevron_w - ax;
    if !r.aside.is_empty() && fits(ui, text::META, &r.aside, aroom) {
        ax += write(ui, text::META, &r.aside, Rect::new(ax, y, aroom, CARD_ROW), Align::Left) + 8.0;
    }
    if let Some(open) = r.open {
        chevron(ui, open, ax + 4.0, mid, palette::GRAY_8.mix(palette::GRAY_10, lit(hover)));
    }
    let ticks = Ticks::across(x + lead, span);
    let bottom = mid + SPREAD_H / 2.0;
    let (lo, hi) = (scale.range.0, scale.range.1.max(scale.range.0 + 1e-9));
    let step = (hi - lo) / fl(ticks.n);
    let bin = |v: f64| index((v - lo) / step).min(ticks.n - 1);
    // Each tick's count and the highest reading on it.
    let mut standing: Vec<(usize, f64)> = vec![(0, f64::NEG_INFINITY); ticks.n];
    for &v in r.values.iter().filter(|v| v.is_finite()) {
        if let Some(t) = standing.get_mut(bin(v)) {
            *t = (t.0 + 1, t.1.max(v));
        }
    }
    let needle = r.needle.filter(|v| v.is_finite()).map(bin);
    let spread = Rect::new(ticks.left - 2.0, bottom - SPREAD_H - 4.0, fl(ticks.n) * 4.0 + 2.0, SPREAD_H + 8.0);
    let _whole = note_whole(Rect::new(ticks.left, bottom - SPREAD_H, ticks.span(), SPREAD_H), "spread");
    let (spread_hover, _) = ui.hit(id(&format!("{}.spread", r.key)), spread, r.click.clone());
    // The lit tick nearest the pointer, within a few ticks of it.
    let pointed = ui.mouse.filter(|_| spread_hover).and_then(|m| {
        let at = ticks.place(m.x);
        let near = |i: usize| (fl(i) - at).abs();
        standing.iter().enumerate().filter(|(_, t)| t.0 > 0).map(|(i, _)| i).min_by(|&a, &b| near(a).total_cmp(&near(b))).filter(|&i| near(i) <= 3.0)
    });
    // On a row's hover tint, the track a step lighter, so it stays in sight.
    let track = if hover && r.click.is_some() { palette::GRAY_5 } else { TRACK };
    ui.p.fill_rounds(standing.iter().enumerate().filter(|(_, t)| t.0 == 0).map(|(i, _)| ticks.rect(i, bottom, 4.0)), 1.0, track);
    for (i, &(count, top)) in standing.iter().enumerate().filter(|(_, t)| t.0 > 0) {
        let tall = if needle == Some(i) { SPREAD_H } else { (6.0 + 2.0 * fl(count)).min(SPREAD_H - 4.0) };
        let color = (scale.ink)(top);
        ui.p.fill_round(ticks.rect(i, bottom, tall), 1.0, if pointed.is_some_and(|p| p != i) { color.alpha(0.4) } else { color });
    }
    if let Some(i) = pointed {
        let from = lo + fl(i) * step;
        ui.tip(&(scale.tip)(from, from + step));
    }
    write(ui, text::BODY, &r.value, Rect::new(x + w - VALUE_W, y, VALUE_W, CARD_ROW), Align::Right);
    CARD_ROW
}

/// Small lines (`detail_line`s: a name in its ink and a figure) down as many columns as fit, up
/// to `cols`: fewer when a line would be cut short. Each column fills before the next, a gap
/// between them, at x, y across w. Returns the height.
pub fn detail_columns(ui: &Ui, lines: &[(String, Color, String)], cols: usize, x: f64, y: f64, w: f64) -> f64 {
    let gap = 28.0;
    let width = |cols: usize| (w - gap * fl(cols - 1)) / fl(cols);
    let typo = Typo::LABEL_13;
    let fits = |cw: f64| lines.iter().all(|(n, _, f)| ui.p.text_width(n, typo) + 16.0 + ui.p.text_width(f, typo) <= cw);
    let cols = (1..=cols.max(1)).rev().find(|&c| fits(width(c))).unwrap_or(1);
    let per = lines.len().div_ceil(cols);
    let cw = width(cols);
    for (i, (name, ink, figure)) in lines.iter().enumerate() {
        let (col, row) = (i / per.max(1), i % per.max(1));
        detail_line(ui, name, *ink, figure, Truncate::Tail, x + fl(col) * (cw + gap), y + fl(row) * DETAIL_LINE, cw);
    }
    fl(per) * DETAIL_LINE
}

/// One button of an `action_row`: its icon, its label (the icon alone when it has none), what it
/// says on hover, and what it does.
pub struct RowAction<'a> {
    pub key: String,
    pub symbol: Option<&'a str>,
    pub label: Option<&'a str>,
    pub tip: Option<String>,
    pub click: Option<Action>,
}

/// The foot of a row opened in place: quiet words at the left (where it runs from, say), cut in
/// the middle when the buttons leave too little room and said in full on hover, and its buttons
/// at the right, left to right as given. A hairline over it. Returns its height, `CARD_ROW`.
pub fn action_row(ui: &mut Ui, key: &str, words: &str, actions: &[RowAction], x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let sh = size::TINY;
    let top = y + (CARD_ROW - sh) / 2.0;
    let mut right = x + w;
    for act in actions.iter().rev() {
        let at = |bw: f64| Rect::new(right - bw, top, bw, sh);
        let bw = match (act.symbol, act.label) {
            (None, None) => continue,
            (Some(symbol), None) => {
                icon_only_button(ui, &act.key, at(sh), symbol, act.click.clone());
                sh
            }
            (symbol, Some(label)) => {
                let bw = if symbol.is_some() { button_icon_width(ui, label) } else { button_width(ui, label) };
                button_icon(ui, &act.key, at(bw), symbol, label, act.click.is_some(), act.click.clone());
                bw
            }
        };
        if let Some(tip) = &act.tip {
            ui.tip(tip);
        }
        right -= bw + 6.0;
    }
    let room = right - 10.0 - x;
    if !words.is_empty() && room > 24.0 {
        let at = Rect::new(x, y, room, CARD_ROW);
        ui.p.text_in(words, text::MUTED.typo, text::MUTED.ink, at, Align::Left, Truncate::Middle);
        if ui.p.text_width(words, text::MUTED.typo) > room + 1.0 {
            ui.hit(id(&format!("{key}.words")), at, None);
            ui.tip(words);
        }
    }
    CARD_ROW
}
