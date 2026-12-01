//! The controls and surfaces every page is built from.

use super::ctx::{id, Action, Ui};
use super::geom::{Point, Rect};
use super::paint::{line_height, Align, Truncate};
use super::theme::{metrics, shade, Color, Typo, Weight};

/// A card: a hairline-edged panel one shade lighter than the window.
pub fn card_surface(ui: &Ui, r: Rect, radius: f64) {
    ui.p.fill_round(r, radius, shade::CARD);
    ui.p.stroke_round(r, radius, shade::LINE, 1.0);
}

/// A card whose height is its content's: measured, then drawn. `content` gets the inner
/// rectangle's x, y and width and returns the height it used.
pub fn card(ui: &mut Ui, x: f64, y: f64, w: f64, min_h: f64, content: impl Fn(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let pad = metrics::CARD_PADDING;
    let inner = ui.measure(|ui| content(ui, x + pad, y + pad, w - pad * 2.0));
    let h = (inner + pad * 2.0).max(min_h);
    if !ui.dry() {
        card_surface(ui, Rect::new(x, y, w, h), metrics::CARD_RADIUS);
        content(ui, x + pad, y + pad, w - pad * 2.0);
    }
    h
}

/// The hairline divider.
pub fn rule(ui: &Ui, x: f64, y: f64, w: f64) {
    ui.p.hline(x, y, w, shade::LINE);
}

/// A small tag reporting a state: a dot in the state's colour, and its name.
pub fn chip(ui: &Ui, text: &str, dot: Color, x: f64, y: f64) {
    let tw = ui.p.text_width(text, Typo::CAPTION_STRONG);
    let h = line_height(Typo::CAPTION_STRONG) + 6.0;
    ui.p.fill_round(Rect::new(x, y, 25.0 + tw, h), metrics::CHIP_RADIUS, shade::RAISED);
    ui.p.circle(Point::new(x + 10.0, y + h / 2.0), 3.0, dot);
    ui.p.text(text, Typo::CAPTION_STRONG, shade::TEXT, x + 18.0, y + 3.0);
}

/// The width a pill button needs for its label.
pub fn pill_width(ui: &Ui, label: &str, small: bool) -> f64 {
    let typo = if small { Typo::CAPTION_STRONG } else { Typo::BODY_STRONG };
    ui.p.text_width(label, typo) + if small { 18.0 } else { 24.0 }
}

/// The standard button: a quiet raised key. Draws in `r`; returns whether it is hovered.
pub fn pill(ui: &mut Ui, key: &str, r: Rect, label: &str, small: bool, enabled: bool, click: Option<Action>) -> bool {
    let (hover, pressed) = ui.hit(id(key), r, if enabled { click } else { None });
    let lifted = (pressed || hover) && enabled;
    let fill = if pressed {
        shade::KEY_PRESSED
    } else if hover && enabled {
        shade::KEY_HOVER
    } else {
        shade::SELECTED
    };
    let alpha = if enabled { 1.0 } else { 0.4 };
    let rr = if pressed { r.inset(r.w * 0.015, r.h * 0.015) } else { r };
    ui.p.fill_round(rr, metrics::CONTROL_RADIUS, fill.alpha(alpha));
    ui.p.stroke_round(rr, metrics::CONTROL_RADIUS, (if lifted { shade::KEY_EDGE } else { shade::LINE_STRONG }).alpha(alpha), 1.0);
    let typo = if small { Typo::CAPTION_STRONG } else { Typo::BODY_STRONG };
    ui.p.text_in(label, typo, shade::TEXT.alpha(alpha), rr, Align::Center, Truncate::Tail);
    hover
}

/// A pill button holding an icon instead of words.
pub fn icon_pill(ui: &mut Ui, key: &str, r: Rect, symbol: &str, size: f64, click: Option<Action>) -> bool {
    let hover = pill(ui, key, r, "", true, true, click);
    ui.p.symbol(symbol, size, Weight::Medium, shade::TEXT, Point::new(r.mid_x(), r.mid_y()));
    hover
}

/// A small segmented control. Returns its width. `pick(i)` is the action for option `i`.
pub fn segments(ui: &mut Ui, key: &str, x: f64, y: f64, labels: &[String], selected: usize, enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    segment_track(ui, key, x, y, None, labels, |i| i == selected, enabled, pick)
}

/// A segmented control where any number of options can be on at once, stretched to `width`
/// when given (never narrower than its labels need). Returns its width.
pub fn multi_segments(ui: &mut Ui, key: &str, x: f64, y: f64, width: Option<f64>, labels: &[String], on: &[bool], enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    segment_track(ui, key, x, y, width, labels, |i| on.get(i).copied().unwrap_or(false), enabled, pick)
}

fn segment_track(ui: &mut Ui, key: &str, x: f64, y: f64, width: Option<f64>, labels: &[String], is_on: impl Fn(usize) -> bool, enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    let typo = Typo::CAPTION_STRONG;
    let natural = segments_width(ui, labels);
    let w = width.map_or(natural, |w| w.max(natural));
    // Any room beyond what the labels need is shared out evenly.
    let extra = (w - natural) / labels.len().max(1) as f64;
    let widths: Vec<f64> = labels.iter().map(|l| ui.p.text_width(l, typo) + 20.0 + extra).collect();
    let h = metrics::CONTROL_HEIGHT;
    let outer = Rect::new(x, y, w, h);
    ui.p.fill_round(outer, metrics::CONTROL_RADIUS, shade::RAISED);
    ui.p.stroke_round(outer, metrics::CONTROL_RADIUS, shade::LINE, 1.0);
    let mut cx = x + 2.0;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::new(cx, y + 2.0, widths[i], h - 4.0);
        let (hover, _) = ui.hit(id(&format!("{key}.{i}")), r, if enabled { Some(pick(i)) } else { None });
        let on = is_on(i);
        if on {
            ui.p.fill_round(r, metrics::CHIP_RADIUS, shade::SELECTED);
        }
        let color = if on || (hover && enabled) { shade::TEXT } else { shade::TEXT2 };
        ui.p.text_in(label, typo, color.alpha(if enabled { 1.0 } else { 0.4 }), r, Align::Center, Truncate::Tail);
        cx += widths[i] + 1.0;
    }
    w
}

/// The width a segmented control needs.
pub fn segments_width(ui: &Ui, labels: &[String]) -> f64 {
    labels.iter().map(|l| ui.p.text_width(l, Typo::CAPTION_STRONG) + 20.0).sum::<f64>() + (labels.len().saturating_sub(1)) as f64 + 4.0
}

/// An on/off switch in the app's own shades: a white track when on.
pub fn toggle(ui: &mut Ui, key: &str, x: f64, y: f64, on: bool, enabled: bool, click: Action) -> Rect {
    let r = Rect::new(x, y, 32.0, 19.0);
    let (hover, _) = ui.hit(id(key), r.inset(-6.0, -6.0), if enabled { Some(click) } else { None });
    let alpha = if enabled { 1.0 } else { 0.4 };
    if on {
        ui.p.fill_round(r, 9.5, shade::TEXT.alpha(alpha));
    } else {
        ui.p.fill_round(r, 9.5, shade::SWITCH_TRACK.alpha(alpha));
        ui.p.stroke_round(r, 9.5, (if hover { shade::KEY_EDGE } else { shade::SWITCH_EDGE }).alpha(alpha), 1.0);
    }
    let knob_x = if on { x + 13.0 + 3.0 } else { x + 3.0 };
    ui.p.circle(Point::new(knob_x + 6.5, y + 9.5), 6.5, (if on { shade::BASE } else { shade::TEXT2 }).alpha(alpha));
    r
}

/// A thin rounded meter.
pub fn meter(ui: &Ui, r: Rect, fraction: f64, color: Color) {
    let rad = r.h / 2.0;
    ui.p.fill_round(r, rad, shade::TRACK);
    let f = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    if f > 0.002 {
        ui.p.fill_round(Rect::new(r.x, r.y, (r.w * f).max(r.h), r.h), rad, color);
    }
}

/// One line of text, shrunk (to 70% at the least) until it fits its width.
pub fn fit_text(ui: &Ui, text: &str, typo: Typo, color: Color, r: Rect) {
    let mut t = typo;
    let mut tw = ui.p.text_width(text, t);
    while tw > r.w && t.size > typo.size * 0.7 {
        t = Typo::new(t.size - 0.5, t.weight);
        tw = ui.p.text_width(text, t);
    }
    let h = line_height(t);
    ui.p.text_in(text, t, color, Rect::new(r.x, r.y + (r.h - h) / 2.0, r.w, h), Align::Left, Truncate::Tail);
}

/// A full-width row that tints under the pointer and while pressed. Returns whether hovered.
pub fn row_button(ui: &mut Ui, key: &str, r: Rect, radius: f64, pressed_fill: Color, click: Option<Action>) -> bool {
    let enabled = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    if enabled {
        if pressed {
            ui.p.fill_round(r, radius, pressed_fill);
        } else if hover {
            ui.p.fill_round(r, radius, shade::HOVER);
        }
    }
    hover
}

/// A quiet link: grey, white under the pointer, greyer still when it does nothing. Returns its
/// width.
pub fn link(ui: &mut Ui, key: &str, label: &str, typo: Typo, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    let lw = ui.p.text_width(label, typo);
    let enabled = click.is_some();
    let (hover, _) = ui.hit(id(key), Rect::new(x, y - 3.0, lw, line_height(typo) + 6.0), click);
    if let Some(t) = tip {
        ui.tip(t);
    }
    let ink = if !enabled { shade::TEXT3 } else if hover { shade::TEXT } else { shade::TEXT2 };
    ui.p.text(label, typo, ink, x, y);
    lw
}

// MARK: Page

/// A row of a page's table: tints under the pointer, a little wider than the text it holds.
/// Returns whether it is hovered.
pub fn list_row(ui: &mut Ui, key: &str, x: f64, y: f64, w: f64, click: Option<Action>) -> bool {
    row_button(ui, key, Rect::new(x - 8.0, y, w + 16.0, metrics::LIST_ROW), metrics::CONTROL_RADIUS, shade::SELECTED, click)
}

/// The title block at the top of every page: the page's name, and its controls on the
/// trailing edge, drawn by `trailing`, which gets the right edge and the row's y; a control
/// `CONTROL_HEIGHT` tall drawn there sits level with the title. Returns `HEADER_H`.
pub fn page_header(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64, trailing: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    let h = metrics::CONTROL_HEIGHT;
    let th = line_height(Typo::TITLE);
    ui.p.text(title, Typo::TITLE, shade::TEXT, x, y + (h - th) / 2.0);
    trailing(ui, x + w, y);
    metrics::HEADER_H
}

/// `page_header` with nothing on the trailing edge.
pub fn page_title(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64) -> f64 {
    page_header(ui, title, x, y, w, |_, _, _| {})
}

/// A state's colour as a dot, lit softly from behind, as a page's verdict shows it.
pub fn glow_dot(ui: &Ui, center: Point, color: Color) {
    for (r, a) in [(13.0, 0.06), (10.0, 0.1), (7.0, 0.16)] {
        ui.p.circle(center, r, color.alpha(a));
    }
    ui.p.circle(center, 5.0, color);
}

/// The page's sentence: a lit dot, the headline, and under it up to two quieter lines in `ink`
/// saying why. With `link`, the block is a way to what it is about: the detail lights up under
/// the pointer and a chevron follows its last word. Returns the height.
pub fn verdict(ui: &mut Ui, headline: &str, detail: &str, dot: Color, ink: Color, link: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    const INDENT: f64 = 22.0;
    let hh = line_height(Typo::HERO);
    let dh = line_height(Typo::ROW);
    let linked = link.is_some();
    let chevron_room = if linked { 22.0 } else { 0.0 };
    // The detail often names the app to blame at its end: it gets a second line rather than
    // losing that end.
    let lines = if detail.is_empty() { Vec::new() } else { wrap(ui, detail, Typo::ROW, w - INDENT - chevron_room, 2) };
    let h = if lines.is_empty() { hh } else { hh + 6.0 + lines.len() as f64 * dh };
    let hover = link.is_some_and(|(key, click)| ui.hit(id(key), Rect::new(x, y, w, h), Some(click)).0);
    glow_dot(ui, Point::new(x + 5.0, y + hh / 2.0), dot);
    // A headline naming an app can be long: it shrinks a little before it is cut.
    fit_text(ui, headline, Typo::HERO, shade::TEXT, Rect::new(x + INDENT, y, w - INDENT, hh));
    let ink = if hover { shade::TEXT } else { ink };
    let (mut ly, mut lw) = (y + hh + 6.0, 0.0);
    for line in &lines {
        lw = ui.p.text_in(line, Typo::ROW, ink, Rect::new(x + INDENT, ly, w - INDENT - chevron_room, dh), Align::Left, Truncate::Tail);
        ly += dh;
    }
    if linked && !lines.is_empty() {
        ui.p.symbol("chevron.right", 9.0, Weight::Semibold, ink, Point::new(x + INDENT + lw + 10.0 + if hover { 2.0 } else { 0.0 }, ly - dh / 2.0));
    }
    h
}

/// Breaks text into at most `max_lines` lines of `w` at word boundaries; whatever is left over
/// joins the last line, which is cut with an ellipsis when drawn.
pub fn wrap(ui: &Ui, text: &str, typo: Typo, w: f64, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut words = text.split_whitespace().peekable();
    while words.peek().is_some() {
        if lines.len() + 1 == max_lines {
            lines.push(words.collect::<Vec<_>>().join(" "));
            break;
        }
        let mut line = String::new();
        while let Some(word) = words.peek() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && ui.p.text_width(&candidate, typo) > w {
                break;
            }
            line = candidate;
            words.next();
        }
        lines.push(line);
    }
    lines
}

/// A quiet line in place of a table's rows: what is being measured, or that there is nothing.
pub fn quiet_row(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    ui.p.text_in(text, Typo::BODY, shade::TEXT2, Rect::new(x, y, w, metrics::LIST_ROW), Align::Left, Truncate::Tail);
    metrics::LIST_ROW
}

// MARK: Layout

/// How a width splits into two columns of at least `min_col` each, `COLUMN_SPACE` apart: the
/// column width, and whether there are two.
pub fn two_columns(w: f64, min_col: f64) -> (f64, bool) {
    let gap = metrics::COLUMN_SPACE;
    if w >= min_col * 2.0 + gap { ((w - gap) / 2.0, true) } else { (w, false) }
}

/// Blocks laid into two columns when each has `min_col`, each going under the shorter column so
/// the two end about level; else one under the other, in order. A column is at most `max_col`
/// wide. Each block gets its x, y and width and returns its height. Returns the height.
pub fn flow_columns<B: FnOnce(&mut Ui, f64, f64, f64) -> f64>(ui: &mut Ui, x: f64, y: f64, w: f64, min_col: f64, max_col: f64, blocks: impl IntoIterator<Item = B>) -> f64 {
    let (cw, two) = two_columns(w, min_col);
    let cw = cw.min(max_col);
    let mut bottoms = [y, y];
    for block in blocks {
        let col = usize::from(two && bottoms[1] < bottoms[0]);
        let top = bottoms[col] + if bottoms[col] > y { metrics::SECTION_GAP } else { 0.0 };
        bottoms[col] = top + block(ui, x + col as f64 * (cw + metrics::COLUMN_SPACE), top, cw);
    }
    bottoms[0].max(bottoms[1]) - y
}


/// Two blocks side by side when each has `min_col`, else one under the other. Each gets its x,
/// y and width and returns its height. Returns the height.
pub fn beside(ui: &mut Ui, x: f64, y: f64, w: f64, min_col: f64, left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64, right: impl FnOnce(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let (cw, two) = two_columns(w, min_col);
    let left_h = left(ui, x, y, cw);
    if two {
        return left_h.max(right(ui, x + cw + metrics::COLUMN_SPACE, y, cw));
    }
    let top = if left_h > 0.0 { left_h + metrics::SECTION_GAP } else { 0.0 };
    top + right(ui, x, y + top, cw)
}

/// A block of a page: given its x, y and width, it draws itself and returns its height.
pub type Block<'a> = &'a dyn Fn(&mut Ui, f64, f64, f64) -> f64;

/// Blocks one under another, `SECTION_GAP` between those that drew anything. Returns the height.
pub fn stack(ui: &mut Ui, x: f64, y: f64, w: f64, blocks: &[Block]) -> f64 {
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
