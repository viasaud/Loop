//! The controls and surfaces every page is built from.

use super::ctx::{id, Action, Ui};
use super::geom::{Point, Rect};
use super::paint::{ascender, line_height, Align, Truncate};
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

// MARK: Marks

/// The radius of a state's dot, wherever one stands for a state.
pub const DOT: f64 = 3.5;

/// A state's dot, in its colour; hollow, a ring in the quietest grey, when it has none.
pub fn dot(ui: &Ui, center: Point, color: Option<Color>) {
    match color {
        Some(c) => ui.p.circle(center, DOT, c),
        None => {
            ui.p.circle(center, DOT, shade::TEXT3);
            ui.p.circle(center, DOT - 1.0, shade::BASE);
        }
    }
}

/// The chevron of something that opens in place: down while open, right while closed.
pub fn chevron(ui: &Ui, open: bool, x: f64, cy: f64, ink: Color) {
    ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, 8.0, Weight::Semibold, ink, Point::new(x, cy));
}

/// A small tag reporting a state: a dot in the state's colour, and its name.
pub fn chip(ui: &Ui, text: &str, color: Color, x: f64, y: f64) {
    let tw = ui.p.text_width(text, Typo::CAPTION_STRONG);
    let h = line_height(Typo::CAPTION_STRONG) + 6.0;
    ui.p.fill_round(Rect::new(x, y, 25.0 + tw, h), metrics::CHIP_RADIUS, shade::RAISED);
    dot(ui, Point::new(x + 10.0, y + h / 2.0), Some(color));
    ui.p.text(text, Typo::CAPTION_STRONG, shade::TEXT, x + 18.0, y + 3.0);
}

/// The width a `chip` takes.
pub fn chip_width(ui: &Ui, text: &str) -> f64 {
    25.0 + ui.p.text_width(text, Typo::CAPTION_STRONG)
}

/// A figure in a capsule with its symbol before it, saying what it is on hover. Returns its width.
pub fn tag(ui: &mut Ui, key: &str, symbol: &str, value: &str, tip: &str, x: f64, y: f64) -> f64 {
    let h = metrics::SMALL_CONTROL;
    let vw = ui.p.text_width(value, Typo::BODY);
    let w = 9.0 + 14.0 + 6.0 + vw + 9.0;
    let r = Rect::new(x, y, w, h);
    ui.p.fill_round(r, h / 2.0, shade::RAISED);
    ui.p.stroke_round(r, h / 2.0, shade::LINE, 1.0);
    ui.p.symbol(symbol, 11.0, Weight::Regular, shade::TEXT3, Point::new(x + 16.0, y + h / 2.0));
    ui.p.text_in(value, Typo::BODY, shade::TEXT, Rect::new(x + 29.0, y, vw + 2.0, h), Align::Left, Truncate::Tail);
    ui.hit(id(key), r, None);
    ui.tip(tip);
    w
}

// MARK: Buttons

fn pill_typo(small: bool) -> Typo {
    if small { Typo::CAPTION_STRONG } else { Typo::BODY_STRONG }
}

/// The width a pill button needs for its label.
pub fn pill_width(ui: &Ui, label: &str, small: bool) -> f64 {
    ui.p.text_width(label, pill_typo(small)) + if small { 18.0 } else { 24.0 }
}

/// The width a `pill_icon` needs.
pub fn pill_icon_width(ui: &Ui, label: &str, small: bool) -> f64 {
    pill_width(ui, label, small) + 14.0
}

/// The standard button: a quiet raised key. Draws in `r`; returns whether it is hovered.
pub fn pill(ui: &mut Ui, key: &str, r: Rect, label: &str, small: bool, enabled: bool, click: Option<Action>) -> bool {
    key_button(ui, key, r, None, label, small, enabled, click)
}

/// A pill button with a small symbol before its label, such as a lock on one that asks for a
/// password.
pub fn pill_icon(ui: &mut Ui, key: &str, r: Rect, symbol: &str, label: &str, small: bool, enabled: bool, click: Option<Action>) -> bool {
    key_button(ui, key, r, Some(symbol), label, small, enabled, click)
}

fn key_button(ui: &mut Ui, key: &str, r: Rect, symbol: Option<&str>, label: &str, small: bool, enabled: bool, click: Option<Action>) -> bool {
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
    let ink = shade::TEXT.alpha(alpha);
    match symbol {
        Some(s) => {
            ui.p.symbol(s, 9.0, Weight::Regular, ink, Point::new(rr.x + 12.0, rr.mid_y()));
            ui.p.text_in(label, pill_typo(small), ink, Rect::new(rr.x + 20.0, rr.y, rr.w - 24.0, rr.h), Align::Center, Truncate::Tail);
        }
        None => {
            ui.p.text_in(label, pill_typo(small), ink, rr, Align::Center, Truncate::Tail);
        }
    }
    hover
}

/// A pill button holding an icon instead of words.
pub fn icon_pill(ui: &mut Ui, key: &str, r: Rect, symbol: &str, size: f64, click: Option<Action>) -> bool {
    let hover = pill(ui, key, r, "", true, true, click);
    ui.p.symbol(symbol, size, Weight::Medium, shade::TEXT, Point::new(r.mid_x(), r.mid_y()));
    hover
}

/// The side of an `icon_button`.
pub const ICON_BUTTON: f64 = 26.0;

/// An icon button with no frame: a quiet glyph that lights up, on a soft round, under the
/// pointer, and fades when there is nothing it can do. Drawn after its row, so it takes the click.
pub fn icon_button(ui: &mut Ui, key: &str, r: Rect, symbol: &str, tip: &str, click: Option<Action>) {
    let center = Point::new(r.mid_x(), r.mid_y());
    if click.is_none() {
        ui.p.symbol(symbol, 13.0, Weight::Medium, shade::TEXT3.alpha(0.4), center);
        return;
    }
    let (hover, pressed) = ui.hit(id(key), r, click);
    ui.tip(tip);
    if pressed {
        ui.p.fill_round(r, metrics::CONTROL_RADIUS, shade::KEY_PRESSED);
    } else if hover {
        ui.p.fill_round(r, metrics::CONTROL_RADIUS, shade::KEY_HOVER);
    }
    ui.p.symbol(symbol, 13.0, Weight::Medium, if hover { shade::TEXT } else { shade::TEXT3 }, center);
}

/// The slot for the `i`th icon button from a row's trailing edge (0 the last), centred on `mid`.
pub fn icon_slot(x: f64, w: f64, mid: f64, i: usize) -> Rect {
    let s = ICON_BUTTON;
    Rect::new(x + w - s + 4.0 - i as f64 * (s + 2.0), mid - s / 2.0, s, s)
}

/// The room `n` icon buttons take at a row's trailing edge.
pub const fn icon_slots_width(n: usize) -> f64 {
    if n == 0 { 0.0 } else { n as f64 * (ICON_BUTTON + 2.0) - 2.0 - 4.0 }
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

/// `segments` ending at `right`, centred on `mid`. Returns its width.
pub fn segments_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], selected: usize, enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    let w = segments_width(ui, labels);
    segments(ui, key, right - w, mid - metrics::CONTROL_HEIGHT / 2.0, labels, selected, enabled, pick)
}

/// `multi_segments` at its natural width, ending at `right`, centred on `mid`. Returns its width.
pub fn multi_segments_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], on: &[bool], enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    let w = segments_width(ui, labels);
    multi_segments(ui, key, right - w, mid - metrics::CONTROL_HEIGHT / 2.0, None, labels, on, enabled, pick)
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

/// The width of a `toggle`.
pub const TOGGLE_W: f64 = 32.0;

/// A `toggle` ending at `right`, centred on `mid`.
pub fn toggle_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, on: bool, enabled: bool, click: Action) -> Rect {
    toggle(ui, key, right - TOGGLE_W, mid - 9.5, on, enabled, click)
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
    link_in(ui, key, label, typo, shade::TEXT2, x, y, tip, click)
}

/// `link` resting in `ink` rather than grey.
pub fn link_in(ui: &mut Ui, key: &str, label: &str, typo: Typo, ink: Color, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    let lw = ui.p.text_width(label, typo);
    let enabled = click.is_some();
    let (hover, _) = ui.hit(id(key), Rect::new(x, y - 3.0, lw, line_height(typo) + 6.0), click);
    if let Some(t) = tip {
        ui.tip(t);
    }
    let ink = if !enabled { shade::TEXT3 } else if hover { shade::TEXT } else { ink };
    ui.p.text(label, typo, ink, x, y);
    lw
}

/// The one step only System Settings can take, as a link in the warning's colour. Returns its width.
pub fn allow_link(ui: &mut Ui, key: &str, label: &str, x: f64, y: f64, tip: Option<&str>, click: Action) -> f64 {
    link_in(ui, key, label, Typo::BODY_STRONG, super::theme::status::WARNING, x, y, tip, Some(click))
}

/// The way to the rest of a long list, or back to fewer. Returns its height.
pub fn show_more(ui: &mut Ui, key: &str, total: usize, all_shown: bool, x: f64, y: f64, click: Action) -> f64 {
    let label = if all_shown { "Show fewer".to_string() } else { format!("Show all {total}") };
    link(ui, key, &label, Typo::BODY, x, y, None, Some(click));
    line_height(Typo::BODY)
}

/// A column's name that sorts its table: grey, lit while the table is sorted by it, with an
/// arrow for the direction. Sits in a row 20 tall at `y`. Returns its width.
pub fn sort_head(ui: &mut Ui, key: &str, title: &str, sorted: bool, ascending: bool, x: f64, y: f64, click: Action) -> f64 {
    let typo = Typo::CAPTION_STRONG;
    let tw = ui.p.text_width(title, typo);
    let (hover, _) = ui.hit(id(key), Rect::new(x, y, tw + 16.0, 20.0), Some(click));
    let ink = if sorted || hover { shade::TEXT } else { shade::TEXT3 };
    ui.p.text(title, typo, ink, x, y + (20.0 - line_height(typo)) / 2.0);
    if sorted {
        ui.p.symbol(if ascending { "chevron.up" } else { "chevron.down" }, 7.0, Weight::Bold, ink, Point::new(x + tw + 8.0, y + 10.0));
    }
    tw
}

/// A heading that opens and closes what is under it: its name, a quiet count after it, and a
/// chevron, lit under the pointer. Without `click` it only names what is under it. Centred in a
/// row `h` tall. Returns its width.
pub fn disclosure(ui: &mut Ui, key: &str, label: &str, count: Option<&str>, open: bool, x: f64, y: f64, h: f64, click: Option<Action>) -> f64 {
    let typo = Typo::CAPTION_STRONG;
    let lw = ui.p.text_width(label, typo);
    let cw = count.map_or(0.0, |c| 7.0 + ui.p.text_width(c, Typo::CAPTION));
    let foldable = click.is_some();
    let w = lw + cw + if foldable { 18.0 } else { 0.0 };
    let (hover, _) = ui.hit(id(key), Rect::new(x, y, w + 8.0, h), click);
    let ink = if hover && foldable { shade::TEXT } else { shade::TEXT2 };
    ui.p.text(label, typo, ink, x, y + (h - line_height(typo)) / 2.0);
    if let Some(c) = count {
        ui.p.text(c, Typo::CAPTION, shade::TEXT3, x + lw + 7.0, y + (h - line_height(Typo::CAPTION)) / 2.0);
    }
    if foldable {
        chevron(ui, open, x + lw + cw + 10.0, y + h / 2.0, ink);
    }
    w
}

/// A card's heading, and a quiet count after it. Returns its height.
pub fn heading(ui: &Ui, title: &str, count: Option<&str>, x: f64, y: f64) -> f64 {
    let tw = ui.p.text(title, Typo::HEADING, shade::TEXT, x, y);
    let hh = line_height(Typo::HEADING);
    if let Some(c) = count {
        ui.p.text(c, Typo::CAPTION, shade::TEXT3, x + tw + 7.0, y + hh - line_height(Typo::CAPTION));
    }
    hh
}

/// A part of a `dotted_line`.
pub enum Bit<'a> {
    Text(&'a str),
    /// Words that say more on hover: (key, text, tip).
    Tip(&'a str, &'a str, &'a str),
    /// (key, label, tip, action).
    Link(&'a str, &'a str, Option<&'a str>, Action),
}

/// One quiet line of bits, a dot between each, after an optional lead in. Bits that would run
/// past the width are left off. Returns its height.
pub fn dotted_line(ui: &mut Ui, typo: Typo, lead: Option<&str>, bits: Vec<Bit>, x: f64, y: f64, w: f64) -> f64 {
    let mut cx = x;
    if let Some(l) = lead {
        cx += ui.p.text(l, typo, shade::TEXT3, cx, y) + 8.0;
    }
    let dot_w = ui.p.text_width("·", typo) + 16.0;
    for (i, bit) in bits.into_iter().enumerate() {
        let label = match &bit {
            Bit::Text(t) | Bit::Tip(_, t, _) | Bit::Link(_, t, _, _) => *t,
        };
        let sep = if i > 0 { dot_w } else { 0.0 };
        if cx + sep + ui.p.text_width(label, typo) > x + w {
            break;
        }
        if i > 0 {
            ui.p.text("·", typo, shade::TEXT3, cx + 8.0, y);
            cx += sep;
        }
        cx += match bit {
            Bit::Text(t) => ui.p.text(t, typo, shade::TEXT3, cx, y),
            Bit::Tip(key, t, tip) => {
                let tw = ui.p.text(t, typo, shade::TEXT3, cx, y);
                ui.hit(id(key), Rect::new(cx, y, tw, line_height(typo)), None);
                ui.tip(tip);
                tw
            }
            Bit::Link(key, label, tip, click) => link(ui, key, label, typo, cx, y, tip, Some(click)),
        };
    }
    line_height(typo)
}

// MARK: Lines

/// A small line of an opened row, as tall as a `detail_line`.
pub const DETAIL_LINE: f64 = 24.0;

/// A small line of an opened row: a name on the left in `ink`, its figure quietly on the right.
/// Returns `DETAIL_LINE`.
pub fn detail_line(ui: &Ui, name: &str, ink: Color, figure: &str, truncate: Truncate, x: f64, y: f64, w: f64) -> f64 {
    let fw = if figure.is_empty() { 0.0 } else { ui.p.text_width(figure, Typo::BODY).min(w * 0.4) };
    ui.p.text_in(name, Typo::BODY, ink, Rect::new(x, y, w - fw - if fw > 0.0 { 16.0 } else { 0.0 }, DETAIL_LINE), Align::Left, truncate);
    if fw > 0.0 {
        ui.p.text_in(figure, Typo::BODY, shade::TEXT3, Rect::new(x + w - fw, y, fw, DETAIL_LINE), Align::Right, Truncate::Tail);
    }
    DETAIL_LINE
}

/// A quiet line of an opened row: what is going on, or that there is nothing. Returns `DETAIL_LINE`.
pub fn quiet_line(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    detail_line(ui, text, shade::TEXT3, "", Truncate::Tail, x, y, w)
}

/// How something went, on a line under its row: a dot in its state's colour and a few words,
/// with more on hover when `tip` says more. Returns `DETAIL_LINE`.
pub fn status_note(ui: &mut Ui, key: &str, color: Color, text: &str, tip: &str, x: f64, y: f64, w: f64) -> f64 {
    dot(ui, Point::new(x + 3.0, y + DETAIL_LINE / 2.0), Some(color));
    let tw = ui.p.text_in(text, Typo::BODY, shade::TEXT2, Rect::new(x + 14.0, y, w - 14.0, DETAIL_LINE), Align::Left, Truncate::Tail);
    if !tip.is_empty() && tip != text {
        ui.hit(id(key), Rect::new(x, y, 14.0 + tw, DETAIL_LINE), None);
        ui.tip(tip);
    }
    DETAIL_LINE
}

/// Where smaller text goes in a row, `x` to `x + w`, to sit on the baseline of the row's name
/// (in `name_typo`, centred in the row as `text_in` centres it) rather than merely beside it.
pub fn on_baseline(ui: &Ui, row_y: f64, row_h: f64, name_typo: Typo, typo: Typo, x: f64, w: f64) -> Rect {
    let name_h = ui.p.measure("Ag", name_typo).1;
    let small_h = ui.p.measure("Ag", typo).1;
    let name_top = row_y + ((row_h - name_h) / 2.0).round();
    Rect::new(x, name_top + ascender(name_typo) - ascender(typo), w, small_h)
}

/// A row's name, then something quieter after it, in a row `LIST_ROW` tall. The name keeps most
/// of the room; the rest goes to the aside, cut in its middle.
pub fn name_and_aside(ui: &Ui, name: &str, name_ink: Color, aside: &str, aside_ink: Color, x: f64, y: f64, w: f64) {
    let rh = metrics::LIST_ROW;
    if aside.is_empty() {
        ui.p.text_in(name, Typo::ROW, name_ink, Rect::new(x, y, w.max(0.0), rh), Align::Left, Truncate::Middle);
        return;
    }
    let nw = ui.p.text_in(name, Typo::ROW, name_ink, Rect::new(x, y, (w * 0.6).max(w - 140.0).min(w).max(0.0), rh), Align::Left, Truncate::Tail);
    let ax = x + nw + 10.0;
    if x + w - ax > 30.0 {
        ui.p.text_in(aside, Typo::BODY, aside_ink, on_baseline(ui, y, rh, Typo::ROW, Typo::BODY, ax, x + w - ax), Align::Left, Truncate::Middle);
    }
}

// MARK: Surfaces

/// A panel that floats over the page: a card's shade, a firmer edge, and a soft shadow.
pub fn popover_surface(ui: &Ui, r: Rect) {
    for i in 0..6 {
        let s = 2.0 + i as f64 * 2.0;
        ui.p.fill_round(r.offset(0.0, 4.0).inset(-s, -s), metrics::INNER_RADIUS + s, Color::BLACK.alpha(0.06));
    }
    ui.p.fill_round(r, metrics::INNER_RADIUS, shade::CARD);
    ui.p.stroke_round(r, metrics::INNER_RADIUS, shade::LINE_STRONG, 1.0);
}

/// In place of a list that came out empty: what happened, a quieter line on what to do, and
/// optionally a button that does it, all centred. Returns the height.
pub fn empty_state(ui: &mut Ui, key: &str, title: &str, detail: &str, button: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    ui.p.text_in(title, Typo::BODY_STRONG, shade::TEXT, Rect::new(x, cy, w, 20.0), Align::Center, Truncate::Middle);
    cy += 26.0;
    ui.p.text_in(detail, Typo::BODY, shade::TEXT2, Rect::new(x, cy, w, 20.0), Align::Center, Truncate::Tail);
    cy += 26.0;
    if let Some((label, click)) = button {
        let bw = pill_width(ui, label, false);
        pill(ui, key, Rect::new(x + (w - bw) / 2.0, cy, bw, metrics::CONTROL_HEIGHT), label, false, true, Some(click));
        cy += metrics::CONTROL_HEIGHT;
    }
    cy - y
}

// MARK: Forms

/// The least height of a `form_row`.
pub const FORM_ROW: f64 = 42.0;

/// A setting, the way a fact is listed: its name on the left in grey, its control on the right
/// (drawn by `control` against the right edge and the row's middle), and under the name an
/// optional note in its own colour. Hovering the name shows `tip`. Returns the row's height.
pub fn form_row(ui: &mut Ui, title: &str, tip: Option<&str>, note: Option<(&str, Color)>, x: f64, y: f64, w: f64, control: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    let th = line_height(Typo::ROW);
    let nh = note.map(|(n, c)| ui.measure(|ui| ui.p.paragraph(n, Typo::CAPTION, c, 0.0, 0.0, w * 0.55, 0)));
    let content = th + nh.map_or(0.0, |h| 3.0 + h);
    let h = (content + 14.0).max(FORM_ROW);
    let ty = y + (h - content) / 2.0;
    let tw = ui.p.text_width(title, Typo::ROW);
    if let Some(t) = tip {
        ui.hit(id(&format!("form.tip.{title}")), Rect::new(x, ty, tw, th), None);
        ui.tip(t);
    }
    ui.p.text(title, Typo::ROW, shade::TEXT2, x, ty);
    if let Some((n, c)) = note {
        ui.p.paragraph(n, Typo::CAPTION, c, x, ty + th + 3.0, w * 0.55, 0);
    }
    control(ui, x + w, y + h / 2.0);
    h
}

// MARK: Navigation

/// The height of a `nav_row`, and the step to the next.
pub const NAV_ROW: f64 = 28.0;

/// A group's name over the rows of a navigation list. Returns its height.
pub fn nav_head(ui: &Ui, title: &str, x: f64, y: f64) -> f64 {
    ui.p.text(title, Typo::CAPTION_STRONG, shade::TEXT3, x + 9.0, y);
    line_height(Typo::CAPTION_STRONG) + 5.0
}

/// A place in a navigation list: its symbol, its name, and a live figure quietly at the end;
/// on the selected shade while it is the one on show.
pub fn nav_row(ui: &mut Ui, key: &str, r: Rect, symbol: &str, title: &str, value: &str, selected: bool, click: Action) {
    if selected {
        ui.p.fill_round(r, metrics::CONTROL_RADIUS, shade::SELECTED);
    }
    row_button(ui, key, r, metrics::CONTROL_RADIUS, shade::ROW_PRESSED, Some(click));
    ui.p.symbol(symbol, 12.0, Weight::Regular, if selected { shade::TEXT } else { shade::TEXT2 }, Point::new(r.x + 17.0, r.mid_y()));
    let vw = if value.is_empty() { 0.0 } else { ui.p.text_width(value, Typo::CAPTION) };
    ui.p.text_in(title, Typo::ROW, shade::TEXT, Rect::new(r.x + 33.0, r.y, r.w - 42.0 - vw - 6.0, r.h), Align::Left, Truncate::Tail);
    if !value.is_empty() {
        ui.p.text_in(value, Typo::CAPTION, shade::TEXT2, Rect::new(r.max_x() - 9.0 - vw, r.y, vw, r.h), Align::Right, Truncate::Tail);
    }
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
