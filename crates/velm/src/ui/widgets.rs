//! The controls and surfaces every page is built from, each one a Geist component (see
//! `theme`): material surfaces, the status dot, the badge, buttons, the switch, tabs, the select,
//! the input, checkboxes, the toggle, and the rows, heads and lines tables are made of.

use super::ctx::{id, Action, Ui};
use super::geom::{Point, Rect};
use super::paint::{ascender, line_height, Align, Truncate};
use super::theme::{ds, icon, material, metrics, size, Color, Typo};

/// A one-point ring just outside a rounded rectangle, as Geist draws a control's edge
/// (`box-shadow: 0 0 0 1px`).
fn ring(ui: &Ui, r: Rect, radius: f64, color: Color) {
    ui.p.stroke_round(r.inset(-0.5, -0.5), radius + 0.5, color, 1.0);
}

/// The border every Geist material is drawn with: a one-point ring just outside the surface,
/// then one in the page's darkest shade just outside that (`--ds-shadow-border`).
pub fn material_border(ui: &Ui, r: Rect, radius: f64) {
    ring(ui, r, radius, material::BORDER);
    ui.p.stroke_round(r.inset(-1.5, -1.5), radius + 1.5, material::OUTER_BORDER, 1.0);
}

/// `material-base`: a surface for everyday use, the page's own background inside its border.
pub fn card_surface(ui: &Ui, r: Rect) {
    ui.p.fill_round(r, material::BASE_RADIUS, ds::BACKGROUND_100);
    material_border(ui, r, material::BASE_RADIUS);
}

/// A card whose height is its content's: measured, then drawn. `content` gets the inner
/// rectangle's x, y and width and returns the height it used.
pub fn card(ui: &mut Ui, x: f64, y: f64, w: f64, min_h: f64, content: impl Fn(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let pad = metrics::CARD_PADDING;
    let inner = ui.measure(|ui| content(ui, x + pad, y + pad, w - pad * 2.0));
    let h = (inner + pad * 2.0).max(min_h);
    if !ui.dry() {
        card_surface(ui, Rect::new(x, y, w, h));
        content(ui, x + pad, y + pad, w - pad * 2.0);
    }
    h
}

/// A divider.
pub fn rule(ui: &Ui, x: f64, y: f64, w: f64) {
    ui.p.hline(x, y, w, material::DIVIDER);
}

// MARK: Marks

/// The radius of Geist's status dot (`size-2.5`), wherever a dot stands for a state.
pub const DOT: f64 = 5.0;

/// Geist's status dot, in its state's colour; in Geist's queued gray when it has none.
pub fn dot(ui: &Ui, center: Point, color: Option<Color>) {
    ui.p.circle(center, DOT, color.unwrap_or(ds::GRAY_500));
}

/// The chevron of something that opens in place: down while open, right while closed.
pub fn chevron(ui: &Ui, open: bool, x: f64, cy: f64, ink: Color) {
    ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, icon::SMALL, ink, Point::new(x, cy));
}

/// The hues a Geist badge comes in, each in its subtle variant: a dark tint behind text in the
/// hue's text step. The colour is the meaning; a badge carries no icon to repeat it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Gray,
    Amber,
}

impl Tone {
    /// (background, text). The background is Geist's subtle tint, worked out as vercel.com works
    /// it out, since that is a formula rather than a token: the 200 step at oklch lightness 0.94
    /// (light) or 0.27 (dark) and 1.3 times the chroma, multiplied over the page in the light
    /// theme and screened over it in the dark.
    fn colors(self) -> (Color, Color) {
        match self {
            Tone::Gray => (Color::themed([0.9215, 0.9215, 0.9215, 1.0], [0.1843, 0.1843, 0.1843, 1.0]), ds::GRAY_1000),
            Tone::Amber => (Color::themed([0.9656, 0.9214, 0.7834, 1.0], [0.2534, 0.1557, 0.0634, 1.0]), ds::AMBER_900),
        }
    }
}

/// A badge's type: 12 points, medium, tabular (`text-[12px]/[24px] font-medium`).
const BADGE_TYPO: Typo = Typo::LABEL_12.strong();
/// A badge's padding either side (`px-3`).
const BADGE_PAD: f64 = 12.0;

/// Geist's badge: short metadata on a pill `h-6` tall. Returns its width.
pub fn badge(ui: &Ui, text: &str, tone: Tone, x: f64, y: f64) -> f64 {
    let w = badge_width(ui, text);
    let (bg, ink) = tone.colors();
    let r = Rect::new(x, y, w, size::TINY);
    ui.p.fill_round(r, r.h / 2.0, bg);
    ui.p.text_in(text, BADGE_TYPO, ink, r, Align::Center, Truncate::Tail);
    w
}

/// The width a `badge` takes.
pub fn badge_width(ui: &Ui, text: &str) -> f64 {
    BADGE_PAD * 2.0 + ui.p.text_width(text, BADGE_TYPO)
}

/// A figure on a gray badge with an icon before it (`size-3.5`, `gap-1.25`), saying what it is
/// on hover. Returns its width.
pub fn tag(ui: &mut Ui, key: &str, symbol: &str, value: &str, tip: &str, x: f64, y: f64) -> f64 {
    let h = size::TINY;
    let vw = ui.p.text_width(value, BADGE_TYPO);
    let w = BADGE_PAD - 4.0 + 14.0 + 5.0 + vw + BADGE_PAD;
    let r = Rect::new(x, y, w, h);
    let (bg, ink) = Tone::Gray.colors();
    ui.p.fill_round(r, h / 2.0, bg);
    ui.p.symbol(symbol, icon::SMALL, ds::GRAY_900, Point::new(x + BADGE_PAD - 4.0 + 7.0, y + h / 2.0));
    ui.p.text_in(value, BADGE_TYPO, ink, Rect::new(x + BADGE_PAD - 4.0 + 19.0, y, vw + 2.0, h), Align::Left, Truncate::Tail);
    ui.hit(id(key), r, None);
    ui.tip(tip);
    w
}

// MARK: Buttons

/// A small button's padding either side of its label: the button's own (`--x-padding: 6px`) and
/// its label's (`px-1.5`).
const BUTTON_PAD: f64 = 6.0 + 6.0;

/// The width a button needs for its label.
pub fn button_width(ui: &Ui, label: &str) -> f64 {
    ui.p.text_width(label, Typo::BUTTON_14) + BUTTON_PAD * 2.0
}

/// The width a `button_icon` needs.
pub fn button_icon_width(ui: &Ui, label: &str) -> f64 {
    button_width(ui, label) + icon::SIZE + 4.0
}

/// Geist's secondary button, small: the page's background inside a gray 400 ring, gray 100
/// (light) or 200 (dark) under the pointer, gray 300 while held; disabled, gray 100 with gray 700
/// words. Draws in `r`; returns whether it is hovered.
pub fn button(ui: &mut Ui, key: &str, r: Rect, label: &str, enabled: bool, click: Option<Action>) -> bool {
    button_icon(ui, key, r, None, label, enabled, click)
}

/// A secondary button with an icon before its label (`prefix`), such as a lock on one that asks
/// for a password.
pub fn button_icon(ui: &mut Ui, key: &str, r: Rect, symbol: Option<&str>, label: &str, enabled: bool, click: Option<Action>) -> bool {
    let (hover, pressed) = ui.hit(id(key), r, if enabled { click } else { None });
    button_frame(ui, r, enabled, hover, pressed);
    let ink = if enabled { ds::GRAY_1000 } else { ds::GRAY_700 };
    match symbol {
        Some(s) => {
            let lw = ui.p.text_width(label, Typo::BUTTON_14);
            let x = r.mid_x() - (icon::SIZE + 4.0 + lw) / 2.0;
            ui.p.symbol(s, icon::SIZE, ink, Point::new(x + icon::SIZE / 2.0, r.mid_y()));
            let tx = x + icon::SIZE + 4.0;
            ui.p.text_in(label, Typo::BUTTON_14, ink, Rect::new(tx, r.y, (r.max_x() - BUTTON_PAD - tx).max(0.0), r.h), Align::Left, Truncate::Tail);
        }
        None => {
            ui.p.text_in(label, Typo::BUTTON_14, ink, r.inset(BUTTON_PAD - 6.0, 0.0), Align::Center, Truncate::Tail);
        }
    }
    hover
}

fn button_frame(ui: &Ui, r: Rect, enabled: bool, hover: bool, pressed: bool) {
    // Under the pointer: gray 100 in the light theme, gray 200 in the dark (`dark-theme:`).
    let hover_fill = if super::theme::is_dark() { ds::GRAY_200 } else { ds::GRAY_100 };
    let fill = if !enabled {
        ds::GRAY_100
    } else if pressed {
        ds::GRAY_300
    } else if hover {
        hover_fill
    } else {
        ds::BACKGROUND_100
    };
    ui.p.fill_round(r, material::BASE_RADIUS, fill);
    ring(ui, r, material::BASE_RADIUS, ds::GRAY_400);
}

/// A secondary button holding only an icon (`svgOnly`): square, the icon at Geist's 16 points.
pub fn icon_only_button(ui: &mut Ui, key: &str, r: Rect, symbol: &str, click: Option<Action>) -> bool {
    let enabled = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    button_frame(ui, r, enabled, hover, pressed);
    ui.p.symbol(symbol, icon::SIZE, ds::GRAY_1000, Point::new(r.mid_x(), r.mid_y()));
    hover
}

/// The side of an `icon_button`: Geist's tiny button.
pub const ICON_BUTTON: f64 = size::TINY;

/// Geist's tertiary button, icon only: no frame, gray alpha 200 under the pointer. Its icon is in
/// the secondary gray until hovered, and gray 700 when there is nothing it can do. Drawn after its
/// row, so it takes the click.
pub fn icon_button(ui: &mut Ui, key: &str, r: Rect, symbol: &str, tip: &str, click: Option<Action>) {
    let center = Point::new(r.mid_x(), r.mid_y());
    if click.is_none() {
        ui.p.symbol(symbol, icon::SIZE, ds::GRAY_700, center);
        return;
    }
    let (hover, pressed) = ui.hit(id(key), r, click);
    ui.tip(tip);
    if pressed {
        ui.p.fill_round(r, material::BASE_RADIUS, ds::GRAY_ALPHA_300);
    } else if hover {
        ui.p.fill_round(r, material::BASE_RADIUS, ds::GRAY_ALPHA_200);
    }
    ui.p.symbol(symbol, icon::SIZE, if hover { ds::GRAY_1000 } else { ds::GRAY_900 }, center);
}

/// The slot for the `i`th icon button from a row's trailing edge (0 the last), centred on `mid`.
pub fn icon_slot(x: f64, w: f64, mid: f64, i: usize) -> Rect {
    let s = ICON_BUTTON;
    Rect::new(x + w - s + 4.0 - i as f64 * (s + size::UNIT), mid - s / 2.0, s, s)
}

/// The room `n` icon buttons take at a row's trailing edge.
pub const fn icon_slots_width(n: usize) -> f64 {
    if n == 0 { 0.0 } else { n as f64 * (ICON_BUTTON + size::UNIT) - size::UNIT - 4.0 }
}

// MARK: Switch

/// The type of a switch's options: 14 points, medium.
const SWITCH_TYPO: Typo = Typo::BUTTON_14;
/// An option's padding either side (`p-[0_12px]`), and the track's own padding (`p-1`).
const SWITCH_PAD: f64 = 12.0;
const SWITCH_INSET: f64 = 4.0;

/// Geist's switch, small: one of two or three options, the chosen one on gray 100 in primary text,
/// the rest in secondary text that lights under the pointer. Returns its width. `pick(i)` is the
/// action for option `i`.
fn segments(ui: &mut Ui, key: &str, x: f64, y: f64, labels: &[String], selected: usize, pick: impl Fn(usize) -> Action) -> f64 {
    let w = segments_width(ui, labels);
    let h = size::SMALL;
    let outer = Rect::new(x, y, w, h);
    ui.p.fill_round(outer, material::BASE_RADIUS, ds::BACKGROUND_100);
    ring(ui, outer, material::BASE_RADIUS, ds::GRAY_ALPHA_400);
    let mut cx = x + SWITCH_INSET;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::new(cx, y + SWITCH_INSET, ui.p.text_width(label, SWITCH_TYPO) + SWITCH_PAD * 2.0, h - SWITCH_INSET * 2.0);
        let (hover, _) = ui.hit(id(&format!("{key}.{i}")), r, Some(pick(i)));
        let on = i == selected;
        if on {
            ui.p.fill_round(r, material::SWITCH_OPTION_RADIUS, ds::GRAY_100);
        }
        ui.p.text_in(label, SWITCH_TYPO, if on || hover { ds::GRAY_1000 } else { ds::GRAY_900 }, r, Align::Center, Truncate::Tail);
        cx += r.w;
    }
    w
}

/// The width a switch needs.
fn segments_width(ui: &Ui, labels: &[String]) -> f64 {
    labels.iter().map(|l| ui.p.text_width(l, SWITCH_TYPO) + SWITCH_PAD * 2.0).sum::<f64>() + SWITCH_INSET * 2.0
}

/// `segments` ending at `right`, centred on `mid`. Returns its width.
pub fn segments_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], selected: usize, pick: impl Fn(usize) -> Action) -> f64 {
    let w = segments_width(ui, labels);
    segments(ui, key, right - w, mid - size::SMALL / 2.0, labels, selected, pick)
}

// MARK: Tabs

/// A tab's type and padding either side (`text-label-13`, `px-3`).
const TAB_TYPO: Typo = Typo::LABEL_13;
const TAB_PAD: f64 = 12.0;

/// Geist's tabs, secondary: sibling views of what a page shows, side by side with no frame, the
/// chosen one on gray 200 in primary text, the rest in secondary text that lights under the
/// pointer. Ends at `right`, centred on `mid`. Returns its width.
pub fn tabs_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], selected: usize, pick: impl Fn(usize) -> Action) -> f64 {
    let widths: Vec<f64> = labels.iter().map(|l| ui.p.text_width(l, TAB_TYPO) + TAB_PAD * 2.0).collect();
    let w: f64 = widths.iter().sum();
    let mut cx = right - w;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::new(cx, mid - size::SMALL / 2.0, widths[i], size::SMALL);
        let (hover, _) = ui.hit(id(&format!("{key}.{i}")), r, Some(pick(i)));
        let on = i == selected;
        if on {
            ui.p.fill_round(r, material::BASE_RADIUS, ds::GRAY_200);
        }
        ui.p.text_in(label, TAB_TYPO, if on || hover { ds::GRAY_1000 } else { ds::GRAY_900 }, r, Align::Center, Truncate::Tail);
        cx += r.w;
    }
    w
}

// MARK: Select

/// Geist's select, small: the chosen value in primary text (14 points) inside a gray alpha 400
/// ring (500 under the pointer), a chevron at its end. A click opens the choices as a menu. Ends
/// at `right`, centred on `mid`. Returns its width.
pub fn select_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], selected: usize, pick: impl Fn(usize) -> Action) -> f64 {
    let typo = Typo::LABEL_14;
    // As wide as its longest choice, so it keeps its size whichever is chosen (`px-3 pr-9`).
    let w = labels.iter().map(|l| ui.p.text_width(l, typo)).fold(0.0, f64::max) + 12.0 + 36.0;
    let r = Rect::new(right - w, mid - size::SMALL / 2.0, w, size::SMALL);
    let entries: Vec<(String, bool, Action)> = labels.iter().enumerate().map(|(i, l)| (l.clone(), i == selected, pick(i))).collect();
    let open: Action = std::rc::Rc::new(move |_: &mut crate::app::App| crate::app::choice_menu(entries.clone()));
    let (hover, _) = ui.hit(id(key), r, Some(open));
    ui.p.fill_round(r, material::BASE_RADIUS, ds::BACKGROUND_100);
    ring(ui, r, material::BASE_RADIUS, if hover { ds::GRAY_ALPHA_500 } else { ds::GRAY_ALPHA_400 });
    let label = labels.get(selected).map_or("", String::as_str);
    ui.p.text_in(label, typo, ds::GRAY_1000, Rect::new(r.x + 12.0, r.y, w - 48.0, r.h), Align::Left, Truncate::Tail);
    ui.p.symbol("chevron.down", icon::SIZE, if hover { ds::GRAY_1000 } else { ds::GRAY_700 }, Point::new(r.max_x() - 12.0 - 8.0, r.mid_y()));
    w
}

// MARK: Input

/// Geist's input, small, with a search icon before the text: the page's background inside a
/// gray alpha 400 ring (500 under the pointer), rounded like a button; typing in it, a gray alpha
/// 600 ring and a 4-point halo, black at 16% (light) or white at 24% (dark). Returns where the
/// text goes.
pub fn input(ui: &mut Ui, key: &str, r: Rect, focused: bool) -> Rect {
    let radius = material::BASE_RADIUS;
    // A region of its own, so the ring is drawn again as the pointer comes and goes.
    let (hover, _) = ui.hit(id(key), r, None);
    if !ui.dry() {
        ui.p.fill_round(r, radius, ds::BACKGROUND_100);
        if focused {
            let halo = if super::theme::is_dark() { Color::WHITE.alpha(0.24) } else { Color::BLACK.alpha(0.16) };
            ui.p.stroke_round(r.inset(-3.0, -3.0), radius + 3.0, halo, 4.0);
        }
        let edge = if focused {
            ds::GRAY_ALPHA_600
        } else if hover {
            ds::GRAY_ALPHA_500
        } else {
            ds::GRAY_ALPHA_400
        };
        ring(ui, r, radius, edge);
        ui.p.symbol("magnifyingglass", icon::SIZE, ds::GRAY_700, Point::new(r.x + 12.0 + icon::SIZE / 2.0, r.mid_y()));
    }
    // The text after the icon (`px-3`, `gap-2`), a line tall, in the middle.
    let x = r.x + 12.0 + icon::SIZE + 8.0;
    let h = line_height(Typo::LABEL_14);
    Rect::new(x, r.mid_y() - h / 2.0, (r.max_x() - 4.0 - x).max(0.0), h)
}

// MARK: Checkbox

/// Geist's checkboxes, for choosing any number of options: each a box 16 across, rounded 4,
/// edged in gray 700 (gray 200 inside under the pointer), filled gray 1000 with a check when on,
/// and its label (13 points) 8 after it. They run across `w` and wrap. Returns the height.
pub fn checkboxes(ui: &mut Ui, key: &str, x: f64, y: f64, w: f64, labels: &[String], on: &[bool], enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    const BOX: f64 = 16.0;
    let typo = Typo::LABEL_13;
    let line = size::TINY;
    let (mut cx, mut cy) = (x, y);
    for (i, label) in labels.iter().enumerate() {
        let iw = BOX + 8.0 + ui.p.text_width(label, typo);
        if cx > x && cx + iw > x + w {
            cx = x;
            cy += line + size::UNIT * 2.0;
        }
        let hit = Rect::new(cx, cy, iw, line);
        let (hover, _) = ui.hit(id(&format!("{key}.{i}")), hit, if enabled { Some(pick(i)) } else { None });
        let b = Rect::new(cx, cy + (line - BOX) / 2.0, BOX, BOX);
        let checked = on.get(i).copied().unwrap_or(false);
        let (fill, edge) = match (enabled, checked) {
            (true, true) => (ds::GRAY_1000, ds::GRAY_1000),
            (true, false) => (if hover { ds::GRAY_200 } else { ds::BACKGROUND_100 }, ds::GRAY_700),
            (false, true) => (ds::GRAY_600, ds::GRAY_600),
            (false, false) => (ds::GRAY_100, ds::GRAY_500),
        };
        ui.p.fill_round(b, 4.0, fill);
        ui.p.stroke_round(b.inset(0.5, 0.5), 3.5, edge, 1.0);
        if checked {
            // Geist's check, drawn on a 20-point grid in the box (M14 7 L8.5 12.5 L6 10).
            let at = |px: f64, py: f64| Point::new(b.x + px * BOX / 20.0, b.y + py * BOX / 20.0);
            let check = super::paint::Path::new();
            check.move_to(at(14.0, 7.0));
            check.line_to(at(8.5, 12.5));
            check.line_to(at(6.0, 10.0));
            ui.p.stroke(&check, ds::GEIST_BACKGROUND, 2.0 * BOX / 20.0);
        }
        ui.p.text_in(label, typo, if enabled { ds::GRAY_1000 } else { ds::GRAY_500 }, Rect::new(cx + BOX + 8.0, cy, iw - BOX - 8.0, line), Align::Left, Truncate::Tail);
        cx += iw + size::GAP;
    }
    cy + line - y
}

// MARK: Toggle

/// Geist's toggle, its middle size: a track 36 by 20 and a thumb 17 across.
pub const TOGGLE_W: f64 = 36.0;
const TOGGLE_H: f64 = 20.0;
const THUMB: f64 = 17.0;

/// Geist's toggle: a gray 400 track, blue (Geist's success) when on, and a thumb in the page's
/// white (light theme, with its small shadow) or gray 1000 at 84% with a gray alpha 600 edge
/// (dark); disabled, gray 200 or gray 500 under a dimmer thumb.
pub fn toggle(ui: &mut Ui, key: &str, x: f64, y: f64, on: bool, enabled: bool, click: Action) -> Rect {
    let r = Rect::new(x, y, TOGGLE_W, TOGGLE_H);
    ui.hit(id(key), r.inset(-6.0, -6.0), if enabled { Some(click) } else { None });
    let dark = super::theme::is_dark();
    let live_thumb = if dark { ds::GRAY_1000.alpha(0.84) } else { ds::BACKGROUND_100 };
    let (track, thumb) = match (enabled, on) {
        (true, true) => (ds::BLUE_700, live_thumb),
        (true, false) => (ds::GRAY_400, live_thumb),
        (false, true) => (ds::GRAY_500, if dark { ds::GRAY_600 } else { ds::GRAY_100 }),
        (false, false) => (ds::GRAY_200, if dark { ds::GRAY_500 } else { ds::BACKGROUND_200 }),
    };
    ui.p.fill_round(r, TOGGLE_H / 2.0, track);
    let knob_x = x + 1.5 + if on { TOGGLE_W - THUMB - 3.0 } else { 0.0 };
    let center = Point::new(knob_x + THUMB / 2.0, y + TOGGLE_H / 2.0);
    if enabled && !dark {
        // `0 0 3px -1px #0000003d, 0 0 .5px #00000029, -.5px 2px 3px -2px #0000005c`, as rings.
        ui.p.circle(Point::new(center.x - 0.5, center.y + 1.0), THUMB / 2.0 + 0.5, Color::BLACK.alpha(0.12));
        ui.p.circle(center, THUMB / 2.0 + 0.5, Color::BLACK.alpha(0.16));
    }
    ui.p.circle(center, THUMB / 2.0, thumb);
    if enabled && dark {
        ui.p.stroke_round(Rect::new(center.x - THUMB / 2.0 + 0.5, center.y - THUMB / 2.0 + 0.5, THUMB - 1.0, THUMB - 1.0), THUMB / 2.0, ds::GRAY_ALPHA_600, 1.0);
    }
    r
}

/// A `toggle` ending at `right`, centred on `mid`.
pub fn toggle_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, on: bool, enabled: bool, click: Action) -> Rect {
    toggle(ui, key, right - TOGGLE_W, mid - TOGGLE_H / 2.0, on, enabled, click)
}

/// One line of text, stepped down Geist's heading classes (as far as half its size) until it fits
/// its width, then cut.
pub fn fit_text(ui: &Ui, text: &str, typo: Typo, color: Color, r: Rect) {
    let mut t = typo;
    while ui.p.text_width(text, t) > r.w {
        match t.smaller_heading() {
            Some(next) if next.size >= typo.size / 2.0 => t = next,
            _ => break,
        }
    }
    let h = line_height(t);
    ui.p.text_in(text, t, color, Rect::new(r.x, r.y + (r.h - h) / 2.0, r.w, h), Align::Left, Truncate::Tail);
}

/// A row that tints under the pointer, as Geist tints a component on the page: gray 100 under the
/// pointer, gray 200 while held. Returns whether hovered.
pub fn row_button(ui: &mut Ui, key: &str, r: Rect, radius: f64, click: Option<Action>) -> bool {
    let enabled = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    if enabled {
        if pressed {
            ui.p.fill_round(r, radius, ds::GRAY_200);
        } else if hover {
            ui.p.fill_round(r, radius, ds::GRAY_100);
        }
    }
    hover
}

/// A quiet link: secondary text, primary under the pointer, gray 700 when it does nothing.
/// Returns its width.
pub fn link(ui: &mut Ui, key: &str, label: &str, typo: Typo, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    link_in(ui, key, label, typo, ds::GRAY_900, x, y, tip, click)
}

/// `link` resting in `ink` rather than the secondary gray.
pub fn link_in(ui: &mut Ui, key: &str, label: &str, typo: Typo, ink: Color, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    let lw = ui.p.text_width(label, typo);
    let enabled = click.is_some();
    let (hover, _) = ui.hit(id(key), Rect::new(x, y - 3.0, lw, line_height(typo) + 6.0), click);
    if let Some(t) = tip {
        ui.tip(t);
    }
    let ink = if !enabled { ds::GRAY_700 } else if hover { ds::GRAY_1000 } else { ink };
    ui.p.text(label, typo, ink, x, y);
    lw
}

/// The one step only System Settings can take, as a link in the warning's text colour. Returns
/// its width.
pub fn allow_link(ui: &mut Ui, key: &str, label: &str, x: f64, y: f64, tip: Option<&str>, click: Action) -> f64 {
    link_in(ui, key, label, Typo::LABEL_14.strong(), ds::AMBER_900, x, y, tip, Some(click))
}

/// The way to the rest of a long list, or back to fewer. Returns its height.
pub fn show_more(ui: &mut Ui, key: &str, total: usize, all_shown: bool, x: f64, y: f64, click: Action) -> f64 {
    let label = if all_shown { "Show fewer".to_string() } else { format!("Show all {total}") };
    link(ui, key, &label, Typo::LABEL_14, x, y, None, Some(click));
    line_height(Typo::LABEL_14)
}

/// A table's column head that sorts it: `label-13` in secondary text, primary while the table is
/// sorted by it or under the pointer, with an arrow for the direction. Sits in a row 20 tall at
/// `y`. Returns its width.
pub fn sort_head(ui: &mut Ui, key: &str, title: &str, sorted: bool, ascending: bool, x: f64, y: f64, click: Action) -> f64 {
    let typo = Typo::LABEL_13;
    let tw = ui.p.text_width(title, typo);
    let (hover, _) = ui.hit(id(key), Rect::new(x, y, tw + 16.0, 20.0), Some(click));
    let ink = if sorted || hover { ds::GRAY_1000 } else { ds::GRAY_900 };
    ui.p.text(title, typo, ink, x, y + (20.0 - line_height(typo)) / 2.0);
    if sorted {
        ui.p.symbol(if ascending { "chevron.up" } else { "chevron.down" }, icon::SMALL, ink, Point::new(x + tw + 10.0, y + 10.0));
    }
    tw
}

/// A heading that opens and closes what is under it: `label-14` Strong, a count after it in
/// secondary text, and a chevron that lights under the pointer. Without `click` it only names what
/// is under it. Centred in a row `h` tall. Returns its width.
pub fn disclosure(ui: &mut Ui, key: &str, label: &str, count: Option<&str>, open: bool, x: f64, y: f64, h: f64, click: Option<Action>) -> f64 {
    let typo = Typo::LABEL_14.strong();
    let lw = ui.p.text_width(label, typo);
    let cw = count.map_or(0.0, |c| 6.0 + ui.p.text_width(c, Typo::LABEL_14));
    let foldable = click.is_some();
    let w = lw + cw + if foldable { 20.0 } else { 0.0 };
    let (hover, _) = ui.hit(id(key), Rect::new(x, y, w + 8.0, h), click);
    ui.p.text(label, typo, ds::GRAY_1000, x, y + (h - line_height(typo)) / 2.0);
    if let Some(c) = count {
        ui.p.text(c, Typo::LABEL_14, ds::GRAY_900, x + lw + 6.0, y + (h - line_height(Typo::LABEL_14)) / 2.0);
    }
    if foldable {
        chevron(ui, open, x + lw + cw + 12.0, y + h / 2.0, if hover { ds::GRAY_1000 } else { ds::GRAY_900 });
    }
    w
}

/// A section's heading (`heading-16`), and a count after it in secondary text. Returns its height.
pub fn heading(ui: &Ui, title: &str, count: Option<&str>, x: f64, y: f64) -> f64 {
    let tw = ui.p.text(title, Typo::HEADING_16, ds::GRAY_1000, x, y);
    let hh = line_height(Typo::HEADING_16);
    if let Some(c) = count {
        ui.p.text(c, Typo::LABEL_14, ds::GRAY_900, x + tw + 8.0, y + (hh - line_height(Typo::LABEL_14)) / 2.0);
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

/// One line of bits in secondary text, a dot between each, after an optional lead in. Bits that
/// would run past the width are left off. Returns its height.
pub fn dotted_line(ui: &mut Ui, typo: Typo, lead: Option<&str>, bits: Vec<Bit>, x: f64, y: f64, w: f64) -> f64 {
    let ink = ds::GRAY_900;
    let mut cx = x;
    if let Some(l) = lead {
        cx += ui.p.text(l, typo, ink, cx, y) + 8.0;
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
            ui.p.text("·", typo, ink, cx + 8.0, y);
            cx += sep;
        }
        cx += match bit {
            Bit::Text(t) => ui.p.text(t, typo, ink, cx, y),
            Bit::Tip(key, t, tip) => {
                let tw = ui.p.text(t, typo, ink, cx, y);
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

/// A small line of an opened row, as tall as a `detail_line`: Geist's tiny height.
pub const DETAIL_LINE: f64 = size::TINY;

/// A small line of an opened row (`label-13`): a name on the left in `ink`, its figure on the
/// right in secondary text. Returns `DETAIL_LINE`.
pub fn detail_line(ui: &Ui, name: &str, ink: Color, figure: &str, truncate: Truncate, x: f64, y: f64, w: f64) -> f64 {
    let typo = Typo::LABEL_13;
    let fw = if figure.is_empty() { 0.0 } else { ui.p.text_width(figure, typo).min(w * 0.4) };
    ui.p.text_in(name, typo, ink, Rect::new(x, y, w - fw - if fw > 0.0 { 16.0 } else { 0.0 }, DETAIL_LINE), Align::Left, truncate);
    if fw > 0.0 {
        ui.p.text_in(figure, typo, ds::GRAY_900, Rect::new(x + w - fw, y, fw, DETAIL_LINE), Align::Right, Truncate::Tail);
    }
    DETAIL_LINE
}

/// A line of an opened row in secondary text: what is going on, or that there is nothing.
/// Returns `DETAIL_LINE`.
pub fn quiet_line(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    detail_line(ui, text, ds::GRAY_900, "", Truncate::Tail, x, y, w)
}

/// How something went, on a line under its row: a status dot and a few words, with more on hover
/// when `tip` says more. Returns `DETAIL_LINE`.
pub fn status_note(ui: &mut Ui, key: &str, color: Color, text: &str, tip: &str, x: f64, y: f64, w: f64) -> f64 {
    dot(ui, Point::new(x + DOT, y + DETAIL_LINE / 2.0), Some(color));
    let tx = DOT * 2.0 + 8.0;
    let tw = ui.p.text_in(text, Typo::LABEL_13, ds::GRAY_900, Rect::new(x + tx, y, w - tx, DETAIL_LINE), Align::Left, Truncate::Tail);
    if !tip.is_empty() && tip != text {
        ui.hit(id(key), Rect::new(x, y, tx + tw, DETAIL_LINE), None);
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

/// A row's name, then something quieter after it, both `label-14`: the aside is set apart by its
/// gray, as Geist sets secondary text apart, not by shrinking it. In a row `LIST_ROW` tall, the
/// name keeps most of the room; the rest goes to the aside, cut in its middle.
pub fn name_and_aside(ui: &Ui, name: &str, name_ink: Color, aside: &str, aside_ink: Color, x: f64, y: f64, w: f64) {
    let rh = metrics::LIST_ROW;
    if aside.is_empty() {
        ui.p.text_in(name, Typo::LABEL_14, name_ink, Rect::new(x, y, w.max(0.0), rh), Align::Left, Truncate::Middle);
        return;
    }
    let nw = ui.p.text_in(name, Typo::LABEL_14, name_ink, Rect::new(x, y, (w * 0.6).max(w - 140.0).min(w).max(0.0), rh), Align::Left, Truncate::Tail);
    let ax = x + nw + 10.0;
    if x + w - ax > 30.0 {
        ui.p.text_in(aside, Typo::LABEL_14, aside_ink, Rect::new(ax, y, x + w - ax, rh), Align::Left, Truncate::Middle);
    }
}

// MARK: Surfaces

/// `material-menu`: a panel floating over the page, with the menu's radius, the material border
/// and `--ds-shadow-menu` under it.
pub fn popover_surface(ui: &Ui, r: Rect) {
    let radius = material::MEDIUM_RADIUS;
    ui.p.shadow_round(r, radius, &material::MENU_SHADOW);
    ui.p.fill_round(r, radius, ds::BACKGROUND_100);
    material_border(ui, r, radius);
}

/// Geist's empty state, in place of a list that came out empty: what happened (`heading-16`),
/// what to do about it (`copy-14`, secondary), and at most one button that does it, all centred.
/// Returns the height.
pub fn empty_state(ui: &mut Ui, key: &str, title: &str, detail: &str, action: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    ui.p.text_in(title, Typo::HEADING_16, ds::GRAY_1000, Rect::new(x, cy, w, line_height(Typo::HEADING_16)), Align::Center, Truncate::Middle);
    cy += line_height(Typo::HEADING_16) + size::UNIT * 2.0;
    ui.p.text_in(detail, Typo::COPY_14, ds::GRAY_900, Rect::new(x, cy, w, line_height(Typo::COPY_14)), Align::Center, Truncate::Tail);
    cy += line_height(Typo::COPY_14) + size::GAP;
    if let Some((label, click)) = action {
        let bw = button_width(ui, label);
        button(ui, key, Rect::new(x + (w - bw) / 2.0, cy, bw, size::SMALL), label, true, Some(click));
        cy += size::SMALL;
    }
    cy - y
}

// MARK: Forms

/// The least height of a `form_row`.
pub const FORM_ROW: f64 = size::UNIT * 12.0;

/// A setting: its name (`label-14`) on the left, its control on the right (drawn by `control`
/// against the right edge and the row's middle), and under the name an optional note (`copy-13`)
/// in its own colour. Hovering the name shows `tip`. Returns the row's height.
pub fn form_row(ui: &mut Ui, title: &str, tip: Option<&str>, note: Option<(&str, Color)>, x: f64, y: f64, w: f64, control: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    let th = line_height(Typo::LABEL_14);
    let nh = note.map(|(n, c)| ui.measure(|ui| ui.p.paragraph(n, Typo::COPY_13, c, 0.0, 0.0, w * 0.55, 0)));
    let content = th + nh.map_or(0.0, |h| size::UNIT + h);
    let h = (content + size::GAP_HALF * 2.0).max(FORM_ROW);
    let ty = y + (h - content) / 2.0;
    let tw = ui.p.text_width(title, Typo::LABEL_14);
    if let Some(t) = tip {
        ui.hit(id(&format!("form.tip.{title}")), Rect::new(x, ty, tw, th), None);
        ui.tip(t);
    }
    ui.p.text(title, Typo::LABEL_14, ds::GRAY_1000, x, ty);
    if let Some((n, c)) = note {
        ui.p.paragraph(n, Typo::COPY_13, c, x, ty + th + size::UNIT, w * 0.55, 0);
    }
    control(ui, x + w, y + h / 2.0);
    h
}

// MARK: Navigation

/// The height of a `nav_row`, and the step to the next: Geist's small height.
pub const NAV_ROW: f64 = size::SMALL;

/// A group's name over the rows of a navigation list (`label-12`, secondary). Returns its height.
pub fn nav_head(ui: &Ui, title: &str, x: f64, y: f64) -> f64 {
    ui.p.text(title, Typo::LABEL_12, ds::GRAY_900, x + 10.0, y);
    line_height(Typo::LABEL_12) + size::UNIT * 2.0
}

/// A place in a navigation list: its icon, its name (`label-14`) and a live figure (`label-13`)
/// at the end, in secondary text until it is the one on show, which sits on gray 200.
pub fn nav_row(ui: &mut Ui, key: &str, r: Rect, symbol: &str, title: &str, value: &str, selected: bool, click: Action) {
    if selected {
        ui.p.fill_round(r, material::BASE_RADIUS, ds::GRAY_200);
    }
    // The page on show keeps its gray 200 under the pointer; a click on it still goes there.
    let hover = if selected { ui.hit(id(key), r, Some(click)).0 } else { row_button(ui, key, r, material::BASE_RADIUS, Some(click)) };
    let ink = if selected || hover { ds::GRAY_1000 } else { ds::GRAY_900 };
    ui.p.symbol(symbol, icon::SIZE, ink, Point::new(r.x + 18.0, r.mid_y()));
    let vw = if value.is_empty() { 0.0 } else { ui.p.text_width(value, Typo::LABEL_13) };
    ui.p.text_in(title, Typo::LABEL_14, ink, Rect::new(r.x + 36.0, r.y, r.w - 46.0 - vw - 6.0, r.h), Align::Left, Truncate::Tail);
    if !value.is_empty() {
        ui.p.text_in(value, Typo::LABEL_13, ds::GRAY_900, Rect::new(r.max_x() - 10.0 - vw, r.y, vw, r.h), Align::Right, Truncate::Tail);
    }
}

// MARK: Page

/// A row of a page's table: tints under the pointer, a little wider than the text it holds.
/// Returns whether it is hovered.
pub fn list_row(ui: &mut Ui, key: &str, x: f64, y: f64, w: f64, click: Option<Action>) -> bool {
    row_button(ui, key, Rect::new(x - 8.0, y, w + 16.0, metrics::LIST_ROW), material::BASE_RADIUS, click)
}

/// The title block at the top of every page: the page's name (`heading-24`), and its controls on
/// the trailing edge, drawn by `trailing`, which gets the right edge and the row's y; a small
/// control drawn there sits level with the title. Returns `HEADER_H`.
pub fn page_header(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64, trailing: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    let h = size::SMALL;
    let th = line_height(Typo::HEADING_24);
    ui.p.text(title, Typo::HEADING_24, ds::GRAY_1000, x, y + (h - th) / 2.0);
    trailing(ui, x + w, y);
    metrics::HEADER_H
}

/// `page_header` with nothing on the trailing edge.
pub fn page_title(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64) -> f64 {
    page_header(ui, title, x, y, w, |_, _, _| {})
}

/// The page's sentence: a status dot, the headline (`heading-32`, stepping down to fit), and
/// under it up to two lines (`copy-16`) in `ink` saying why. With `link`, the block is a way to
/// what it is about: the detail lights up under the pointer and a chevron follows its last word.
/// Returns the height.
pub fn verdict(ui: &mut Ui, headline: &str, detail: &str, dot_color: Color, ink: Color, link: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    const INDENT: f64 = DOT * 2.0 + size::GAP_HALF;
    let head = Typo::HEADING_32;
    let body = Typo::COPY_16;
    let hh = line_height(head);
    let dh = line_height(body);
    let linked = link.is_some();
    let chevron_room = if linked { 22.0 } else { 0.0 };
    // The detail often names the app to blame at its end: it gets a second line rather than
    // losing that end.
    let lines = if detail.is_empty() { Vec::new() } else { wrap(ui, detail, body, w - INDENT - chevron_room, 2) };
    let gap = size::UNIT;
    let h = if lines.is_empty() { hh } else { hh + gap + lines.len() as f64 * dh };
    let hover = link.is_some_and(|(key, click)| ui.hit(id(key), Rect::new(x, y, w, h), Some(click)).0);
    dot(ui, Point::new(x + DOT, y + hh / 2.0), Some(dot_color));
    // A headline naming an app can be long: it steps down Geist's headings before it is cut.
    fit_text(ui, headline, head, ds::GRAY_1000, Rect::new(x + INDENT, y, w - INDENT, hh));
    let ink = if hover { ds::GRAY_1000 } else { ink };
    let (mut ly, mut lw) = (y + hh + gap, 0.0);
    for line in &lines {
        lw = ui.p.text_in(line, body, ink, Rect::new(x + INDENT, ly, w - INDENT - chevron_room, dh), Align::Left, Truncate::Tail);
        ly += dh;
    }
    if linked && !lines.is_empty() {
        ui.p.symbol("chevron.right", icon::SIZE, ink, Point::new(x + INDENT + lw + 10.0 + if hover { 2.0 } else { 0.0 }, ly - dh / 2.0));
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

/// A line in place of a table's rows, in secondary text: what is being measured, or that there
/// is nothing.
pub fn quiet_row(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    ui.p.text_in(text, Typo::LABEL_14, ds::GRAY_900, Rect::new(x, y, w, metrics::LIST_ROW), Align::Left, Truncate::Tail);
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
