//! The controls and surfaces every page is built from, each one a Geist component (see
//! `theme`): material surfaces, the status dot, the badge, buttons, the switch, the select,
//! the input, checkboxes, the toggle, and the rows, heads and lines tables are made of.

use super::ctx::{id, Action, Ui};
use super::geom::{Point, Rect};
use super::paint::{baseline, line_height, Align, Truncate};
use super::theme::{badge, depth, palette, icon, material, metrics, role, size, text, Color, Typo};

/// A one-point ring just outside a rounded rectangle, as Geist draws a control's edge
/// (`box-shadow: 0 0 0 1px`).
fn ring(ui: &Ui, r: Rect, radius: f64, color: Color) {
    // Just outside what it edges, whose own box stands for both in the guides.
    let _mute = super::guides::mute();
    ui.p.stroke_round(r.inset(-0.5, -0.5), radius + 0.5, color, 1.0);
}

/// The border every Geist material is drawn with: a one-point ring just outside the surface,
/// then one in the page's darkest shade just outside that (`--ds-shadow-border`).
pub fn material_border(ui: &Ui, r: Rect, radius: f64) {
    let _mute = super::guides::mute();
    ring(ui, r, radius, material::BORDER);
    ui.p.stroke_round(r.inset(-1.5, -1.5), radius + 1.5, material::OUTER_BORDER, 1.0);
}

/// A card's shadow on the page, drawn before its face.
pub fn card_shadow(ui: &Ui, r: Rect, radius: f64) {
    ui.p.shadow_round(r, radius, &depth::CARD_SHADOW);
}

/// `material-base`: a surface for everyday use, the page's own background inside its border.
pub fn card_surface(ui: &Ui, r: Rect) {
    card_shadow(ui, r, material::BASE_RADIUS);
    ui.p.fill_round(r, material::BASE_RADIUS, palette::GRAY_2);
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

/// Words in one of the type system's roles (`theme::text`), in `r`: centred on its middle, cut at
/// the tail if they run past it. Returns their width.
pub fn write(ui: &Ui, style: text::Style, words: &str, r: Rect, align: Align) -> f64 {
    ui.p.text_in(words, style.typo, style.ink, r, align, Truncate::Tail)
}

/// The width `write` draws `words` at.
pub fn write_width(ui: &Ui, style: text::Style, words: &str) -> f64 {
    ui.p.text_width(words, style.typo)
}

/// A raised control in `r` (`theme::depth`): `fill`, flat, a faint shadow under it and a hairline
/// of light along its top edge.
pub fn raised(ui: &Ui, r: Rect, radius: f64, fill: Color) {
    if ui.dry() {
        return;
    }
    for (dy, alpha) in depth::SHADOW {
        ui.p.fill_round(Rect::new(r.x, r.y + dy, r.w, r.h), radius, Color::BLACK.alpha(alpha));
    }
    edged(ui, r, radius, fill, depth::HIGHLIGHT);
}

/// A sunken control in `r`: `fill`, flat, with a hairline of shade along its top edge. A raised
/// control held down is drawn this way.
pub fn sunken(ui: &Ui, r: Rect, radius: f64, fill: Color) {
    if ui.dry() {
        return;
    }
    edged(ui, r, radius, fill, depth::INNER_SHADE);
}

/// `r` in `fill`, with `edge` over it showing only along its top: the shape in the edge's mix,
/// then the fill again a point lower, clipped to the shape.
fn edged(ui: &Ui, r: Rect, radius: f64, fill: Color, edge: Color) {
    let [er, eg, eb, ea] = edge.components();
    ui.p.fill_round(r, radius, fill.mix(Color::rgba(er, eg, eb, 1.0), ea));
    let _mute = super::guides::mute();
    ui.p.save();
    ui.p.clip_path(&super::paint::Path::round(r, radius));
    ui.p.fill_round(Rect::new(r.x, r.y + 1.0, r.w, r.h), radius, fill);
    ui.p.restore();
}

/// A divider.
pub fn rule(ui: &Ui, x: f64, y: f64, w: f64) {
    ui.p.hline(x, y, w, material::DIVIDER);
}

// MARK: Marks

/// The icon that says a state, by its colour (`role`): a warning sign for a warning or an error,
/// a clock while waiting or idle, and a check while all is well or there is only something worth
/// knowing. Velm marks a state with this, in the state's colour, never a dot.
pub fn state_symbol(color: Color) -> &'static str {
    if color == role::WARNING || color == role::ERROR {
        "exclamationmark.triangle"
    } else if color == role::QUIET {
        "clock"
    } else {
        "checkmark.circle"
    }
}

/// A state's icon, `side` points across, in its colour.
pub fn state_mark(ui: &Ui, center: Point, color: Color, side: f64) {
    ui.p.symbol(state_symbol(color), side, color, center);
}

/// The chevron of something that opens in place: down while open, right while closed.
pub fn chevron(ui: &Ui, open: bool, x: f64, cy: f64, ink: Color) {
    ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, icon::SMALL, ink, Point::new(x, cy));
}

/// The hues a Geist badge comes in, each in its subtle variant: an accent's tint behind text in
/// the accent. The colour is the meaning; a badge carries no icon to repeat it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Gray,
    Warning,
}

impl Tone {
    /// (background, text): Geist's subtle badge (`theme::badge`).
    fn colors(self) -> (Color, Color) {
        match self {
            Tone::Gray => (badge::GRAY_FILL, palette::GRAY_10),
            Tone::Warning => (badge::WARNING_FILL, role::WARNING),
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
/// on hover; the icon is in `hue` when the figure is a reading of one. Returns its
/// width.
pub fn tag(ui: &mut Ui, key: &str, symbol: &str, hue: Option<Color>, value: &str, tip: &str, x: f64, y: f64) -> f64 {
    let h = size::TINY;
    let vw = ui.p.text_width(value, BADGE_TYPO);
    let w = BADGE_PAD - 4.0 + 14.0 + 5.0 + vw + BADGE_PAD;
    let r = Rect::new(x, y, w, h);
    let (bg, ink) = Tone::Gray.colors();
    ui.p.fill_round(r, h / 2.0, bg);
    ui.p.symbol(symbol, icon::SMALL, hue.unwrap_or(palette::GRAY_9), Point::new(x + BADGE_PAD - 4.0 + 7.0, y + h / 2.0));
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

/// Geist's secondary button, small: a raised gray 4 inside a gray 5 ring, gray 5
/// under the pointer, gray 4 sunken while held; disabled, gray 2 with gray 8 words. Draws in `r`; returns whether it is hovered.
pub fn button(ui: &mut Ui, key: &str, r: Rect, label: &str, enabled: bool, click: Option<Action>) -> bool {
    button_icon(ui, key, r, None, label, enabled, click)
}

/// A secondary button with an icon before its label (`prefix`), such as a lock on one that asks
/// for a password.
pub fn button_icon(ui: &mut Ui, key: &str, r: Rect, symbol: Option<&str>, label: &str, enabled: bool, click: Option<Action>) -> bool {
    let (hover, pressed) = ui.hit(id(key), r, if enabled { click } else { None });
    let lit = ui.lit(hover && enabled);
    button_frame(ui, r, enabled, lit, pressed);
    let _whole = super::guides::note_whole(r, "button");
    let ink = if enabled { palette::GRAY_10 } else { palette::GRAY_8 };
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

/// A secondary button's fill and ring, `lit` (0 to 1) as far as the pointer has lit it.
fn button_frame(ui: &Ui, r: Rect, enabled: bool, lit: f64, pressed: bool) {
    // A raised surface, lighter under the pointer and lighter again while held.
    if !enabled {
        ui.p.fill_round(r, material::BASE_RADIUS, palette::GRAY_2);
    } else if pressed {
        sunken(ui, r, material::BASE_RADIUS, palette::GRAY_4);
    } else {
        raised(ui, r, material::BASE_RADIUS, palette::GRAY_4.mix(palette::GRAY_5, lit));
    }
    ring(ui, r, material::BASE_RADIUS, palette::GRAY_5);
}

/// A secondary button holding only an icon (`svgOnly`): square, the icon at Geist's 16 points.
pub fn icon_only_button(ui: &mut Ui, key: &str, r: Rect, symbol: &str, click: Option<Action>) -> bool {
    let enabled = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    let lit = ui.lit(hover && enabled);
    button_frame(ui, r, enabled, lit, pressed);
    ui.p.symbol(symbol, icon::SIZE, palette::GRAY_10, Point::new(r.mid_x(), r.mid_y()));
    hover
}

/// The side of an `icon_button`: Geist's tiny button.
pub const ICON_BUTTON: f64 = size::TINY;

/// Geist's tertiary button, icon only: no frame, gray 4 under the pointer. Its icon is in
/// the secondary gray until hovered, and gray 8 when there is nothing it can do. Drawn after its
/// row, so it takes the click.
pub fn icon_button(ui: &mut Ui, key: &str, r: Rect, symbol: &str, tip: &str, click: Option<Action>) {
    let center = Point::new(r.mid_x(), r.mid_y());
    if click.is_none() {
        ui.p.symbol(symbol, icon::SIZE, palette::GRAY_8, center);
        return;
    }
    let (hover, pressed) = ui.hit(id(key), r, click);
    ui.tip(tip);
    let lit = ui.lit(hover);
    if pressed {
        ui.p.fill_round(r, material::BASE_RADIUS, palette::GRAY_4);
    } else if lit > 0.0 {
        ui.p.fill_round(r, material::BASE_RADIUS, palette::GRAY_4.alpha(lit));
    }
    ui.p.symbol(symbol, icon::SIZE, palette::GRAY_9.mix(palette::GRAY_10, lit), center);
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
/// The tray's corners, a key's; the chosen option's sit inside them.
const SEGMENTS_RADIUS: f64 = 8.0;

/// Segments: one of a few options (a setting, a chart's range) in a tray set into the surface,
/// the chosen one on a raised gray 4 key in the accent, the rest in secondary text that lights
/// under the pointer. Returns its width. Ends at `right`, centred on `mid`. `pick(i)` is the action for option `i`.
pub fn segments_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], selected: usize, pick: impl Fn(usize) -> Action) -> f64 {
    let widths: Vec<f64> = labels.iter().map(|l| ui.p.text_width(l, SWITCH_TYPO) + SWITCH_PAD * 2.0).collect();
    let w = widths.iter().sum::<f64>() + SWITCH_INSET * 2.0;
    let (x, y, h) = (right - w, mid - size::SMALL / 2.0, size::SMALL);
    let outer = Rect::new(x, y, w, h);
    let _whole = super::guides::note_whole(outer, "switch");
    sunken(ui, outer, SEGMENTS_RADIUS, palette::GRAY_1);
    let mut options = Vec::with_capacity(labels.len());
    let mut cx = x + SWITCH_INSET;
    for width in &widths {
        let r = Rect::new(cx, y + SWITCH_INSET, *width, h - SWITCH_INSET * 2.0);
        options.push(r);
        cx += r.w;
    }
    // The chosen option's ground slides to an option clicked: where it is, as a fraction of the
    // way through the options, between two of them.
    let at = ui.glide(super::motion::key(id(key), "choice"), selected as f64, super::motion::CONTROL);
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    if let (Some(a), Some(b)) = (options.get(lo.min(options.len().saturating_sub(1))), options.get(hi.min(options.len().saturating_sub(1)))) {
        let t = at - at.floor();
        let ground = Rect::new(a.x + (b.x - a.x) * t, a.y, a.w + (b.w - a.w) * t, a.h);
        raised(ui, ground, SEGMENTS_RADIUS - SWITCH_INSET, palette::GRAY_4);
    }
    for (i, (label, r)) in labels.iter().zip(options).enumerate() {
        let (hover, _) = ui.hit(id(&format!("{key}.{i}")), r, Some(pick(i)));
        let lit = ui.lit(hover);
        // Primary as the ground arrives, and under the pointer.
        let chosen = (1.0 - (at - i as f64).abs()).max(0.0);
        // The chosen one in the accent; another lights to primary under the pointer.
        let ink = palette::GRAY_9.mix(palette::GRAY_10, lit).mix(role::ACCENT, chosen);
        ui.p.text_in(label, SWITCH_TYPO, ink, r, Align::Center, Truncate::Tail);
    }
    w
}

// MARK: Select

/// The least width of a select: room for a short value such as "30 days".
const SELECT_W: f64 = 104.0;
/// A select's corners, those of a key.
const SELECT_RADIUS: f64 = 8.0;

/// A select: the chosen value in body text on a raised gray 4 key (gray 5 under the pointer), a
/// chevron at its end. A click opens the choices just under it, the current one ticked. Ends at
/// `right`, centred on `mid`. Returns its width.
pub fn select_at_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[String], selected: usize, pick: impl Fn(usize) -> Action) -> f64 {
    let typo = text::BODY.typo;
    // As wide as its longest choice, so it keeps its size whichever is chosen (`px-3 pr-9`).
    // At least `SELECT_W`, so selects stacked in a form share their leading edge too.
    let w = (labels.iter().map(|l| ui.p.text_width(l, typo)).fold(0.0, f64::max) + 12.0 + 36.0).max(SELECT_W);
    let r = Rect::new(right - w, mid - size::SMALL / 2.0, w, size::SMALL);
    let entries: Vec<(String, bool, Action)> = labels.iter().enumerate().map(|(i, l)| (l.clone(), i == selected, pick(i))).collect();
    let open: Action = std::rc::Rc::new(move |_: &mut crate::app::App| crate::app::choice_menu_under(entries.clone(), r));
    let (hover, pressed) = ui.hit(id(key), r, Some(open));
    let lit = ui.lit(hover);
    let _whole = super::guides::note_whole(r, "select");
    if pressed {
        sunken(ui, r, SELECT_RADIUS, palette::GRAY_3);
    } else {
        raised(ui, r, SELECT_RADIUS, palette::GRAY_4.mix(palette::GRAY_5, lit));
    }
    let label = labels.get(selected).map_or("", String::as_str);
    ui.p.text_in(label, typo, palette::GRAY_10, Rect::new(r.x + 12.0, r.y, w - 48.0, r.h), Align::Left, Truncate::Tail);
    ui.p.symbol("chevron.down", icon::SIZE, palette::GRAY_9.mix(palette::GRAY_10, lit), Point::new(r.max_x() - 12.0 - 8.0, r.mid_y()));
    w
}

// MARK: Input

/// Geist's input, small, with a search icon before the text: the page's background inside a
/// gray 4 ring (gray 6 under the pointer), rounded like a button; typing in it, a gray 7 ring
/// and a 4-point halo, white at 24%. Returns where the
/// text goes.
pub fn input(ui: &mut Ui, key: &str, r: Rect, focused: bool) -> Rect {
    let radius = material::BASE_RADIUS;
    // A region of its own, so the ring is drawn again as the pointer comes and goes.
    let (hover, _) = ui.hit(id(key), r, None);
    let lit = ui.lit(hover);
    if !ui.dry() {
        sunken(ui, r, radius, palette::GRAY_3);
        if focused {
            let halo = Color::WHITE.alpha(0.24);
            ui.p.stroke_round(r.inset(-3.0, -3.0), radius + 3.0, halo, 4.0);
        }
        let edge = if focused { palette::GRAY_7 } else { palette::GRAY_4.mix(palette::GRAY_6, lit) };
        ring(ui, r, radius, edge);
        ui.p.symbol("magnifyingglass", icon::SIZE, palette::GRAY_8, Point::new(r.x + 12.0 + icon::SIZE / 2.0, r.mid_y()));
    }
    // The text after the icon (`px-3`, `gap-2`), a line tall, its capitals centred on the
    // input's middle as `text_in` centres them, level with the icon and the page's title: the
    // native search field draws its baseline a point short of an ascender below its frame's top
    // (measured from a snapshot).
    let x = r.x + 12.0 + icon::SIZE + 8.0;
    let typo = Typo::LABEL_14;
    let top = super::paint::centred_baseline(r, typo) - (super::paint::ascender(typo) - 1.0);
    Rect::new(x, top, (r.max_x() - 4.0 - x).max(0.0), line_height(typo))
}

// MARK: Checkbox

/// A checkbox's box, 16 across.
const CHECKBOX: f64 = 16.0;

/// The width of a `checkbox`: its box, the gap after it, and its label.
pub fn checkbox_width(ui: &Ui, label: &str) -> f64 {
    CHECKBOX + 8.0 + ui.p.text_width(label, Typo::LABEL_13)
}

/// Geist's checkbox, for choosing any number of options, in a line `size::TINY` tall at (x, y):
/// a box 16 across, rounded 4, edged in gray 7 (gray 4 inside under the pointer), filled in the accent
/// with a check when on, and its label (13 points) 8 after it.
pub fn checkbox(ui: &mut Ui, key: &str, x: f64, y: f64, label: &str, checked: bool, enabled: bool, click: Action) {
    let line = size::TINY;
    let iw = checkbox_width(ui, label);
    let (hover, _) = ui.hit(id(key), Rect::new(x, y, iw, line), enabled.then_some(click));
    let lit = ui.lit(hover && enabled);
    // How far it has filled, as it is ticked or cleared.
    let on = ui.fade(super::motion::key(id(key), "checked"), if checked { 1.0 } else { 0.0 }, super::motion::CONTROL);
    let b = Rect::new(x, y + (line - CHECKBOX) / 2.0, CHECKBOX, CHECKBOX);
    let (fill, edge) = if enabled {
        (palette::GRAY_3.mix(palette::GRAY_4, lit).mix(role::ACCENT, on), palette::GRAY_7.mix(role::ACCENT, on))
    } else if checked {
        (palette::GRAY_6, palette::GRAY_6)
    } else {
        (palette::GRAY_2, palette::GRAY_5)
    };
    {
        let _whole = super::guides::note_whole(b, "round");
        // Ticked, a flat accent; empty, a small well.
        if on > 0.5 {
            ui.p.fill_round(b, 4.0, fill);
        } else {
            sunken(ui, b, 4.0, fill);
        }
        ui.p.stroke_round(b.inset(0.5, 0.5), 3.5, edge, 1.0);
        if on > 0.0 {
            // Geist's check, drawn on a 20-point grid in the box (M14 7 L8.5 12.5 L6 10).
            let at = |px: f64, py: f64| Point::new(b.x + px * CHECKBOX / 20.0, b.y + py * CHECKBOX / 20.0);
            let check = super::paint::Path::new();
            check.move_to(at(14.0, 7.0));
            check.line_to(at(8.5, 12.5));
            check.line_to(at(6.0, 10.0));
            ui.p.stroke(&check, palette::GRAY_0.alpha(on), 2.0 * CHECKBOX / 20.0);
        }
    }
    let text = Rect::new(x + CHECKBOX + 8.0, y, iw - CHECKBOX - 8.0, line);
    ui.p.text_in(label, Typo::LABEL_13, if enabled { palette::GRAY_10 } else { palette::GRAY_8 }, text, Align::Left, Truncate::Tail);
}

// MARK: Toggle

/// Geist's toggle, its middle size: a track 36 by 20 and a thumb 17 across.
pub const TOGGLE_W: f64 = 36.0;
const TOGGLE_H: f64 = 20.0;
const THUMB: f64 = 17.0;

/// Geist's toggle: a gray 5 track, the accent (mint) when on, and a thumb in white at 84% with a gray 6
/// edge, dark once on; disabled, gray 4 or gray 5 under a dimmer thumb.
pub fn toggle(ui: &mut Ui, key: &str, x: f64, y: f64, on: bool, enabled: bool, click: Action) -> Rect {
    let r = Rect::new(x, y, TOGGLE_W, TOGGLE_H);
    ui.hit(id(key), r.inset(-6.0, -6.0), if enabled { Some(click) } else { None });
    // How far across the thumb is, as it is switched.
    let across = ui.glide(super::motion::key(id(key), "on"), if on { 1.0 } else { 0.0 }, super::motion::CONTROL);
    let _whole = super::guides::note_whole(r, "toggle");
    let live_thumb = palette::GRAY_10.alpha(0.84);
    let (track, thumb) = match (enabled, on) {
        // On in the interface's accent; the thumb darkens as it crosses.
        (true, _) => (palette::GRAY_5.mix(role::ACCENT, across), live_thumb.mix(palette::GRAY_0, across)),
        (false, true) => (palette::GRAY_5, palette::GRAY_6),
        (false, false) => (palette::GRAY_4, palette::GRAY_5),
    };
    // A well while off; once on, a flat accent.
    if across < 0.5 { sunken(ui, r, TOGGLE_H / 2.0, track) } else { ui.p.fill_round(r, TOGGLE_H / 2.0, track) }
    let knob_x = x + 1.5 + across * (TOGGLE_W - THUMB - 3.0);
    let center = Point::new(knob_x + THUMB / 2.0, y + TOGGLE_H / 2.0);
    let knob = Rect::new(center.x - THUMB / 2.0, center.y - THUMB / 2.0, THUMB, THUMB);
    if enabled { raised(ui, knob, THUMB / 2.0, thumb) } else { ui.p.circle(center, THUMB / 2.0, thumb) }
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

/// A row that tints under the pointer, as Geist tints a component on the page: gray 4 under the
/// pointer, gray 5 while held. Returns whether hovered.
pub fn row_button(ui: &mut Ui, key: &str, r: Rect, radius: f64, click: Option<Action>) -> bool {
    let enabled = click.is_some();
    let (hover, pressed) = ui.hit(id(key), r, click);
    let lit = ui.lit(hover && enabled);
    if pressed && enabled {
        ui.p.fill_round(r, radius, palette::GRAY_5);
    } else if lit > 0.0 {
        ui.p.fill_round(r, radius, palette::GRAY_4.alpha(lit));
    }
    hover
}

/// A quiet link: secondary text, primary under the pointer, gray 8 when it does nothing.
/// Returns its width.
pub fn link(ui: &mut Ui, key: &str, label: &str, typo: Typo, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    link_in(ui, key, label, typo, palette::GRAY_9, x, y, tip, click)
}

/// `link` resting in `ink` rather than the secondary gray.
pub fn link_in(ui: &mut Ui, key: &str, label: &str, typo: Typo, ink: Color, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    let lw = ui.p.text_width(label, typo);
    let ink = link_ink(ui, key, Rect::new(x, y, lw, line_height(typo)), ink, tip, click);
    ui.p.text(label, typo, ink, x, y);
    lw
}

/// A quiet `link` as a piece of a row: starting at `r`'s leading edge and centred on its middle,
/// as the row's icons, controls and other text centre. Returns its width.
pub fn link_at(ui: &mut Ui, key: &str, label: &str, typo: Typo, r: Rect, tip: Option<&str>, click: Option<Action>) -> f64 {
    let lw = ui.p.text_width(label, typo);
    let lh = line_height(typo);
    let ink = link_ink(ui, key, Rect::new(r.x, r.mid_y() - lh / 2.0, lw, lh), palette::GRAY_9, tip, click);
    ui.p.text_in(label, typo, ink, Rect::new(r.x, r.y, lw, r.h), Align::Left, Truncate::Tail)
}

/// A link's region (its line, a little taller to be easy to hit) and tip; returns its ink:
/// `ink` at rest, primary under the pointer, gray 8 when it does nothing.
fn link_ink(ui: &mut Ui, key: &str, line: Rect, ink: Color, tip: Option<&str>, click: Option<Action>) -> Color {
    let enabled = click.is_some();
    let (hover, _) = ui.hit(id(key), line.inset(0.0, -3.0), click);
    if let Some(t) = tip {
        ui.tip(t);
    }
    let lit = ui.lit(hover && enabled);
    if enabled { ink.mix(palette::GRAY_10, lit) } else { palette::GRAY_8 }
}

/// The one step only System Settings can take, as a link in the warning's text colour. Returns
/// its width.
pub fn allow_link(ui: &mut Ui, key: &str, label: &str, x: f64, y: f64, tip: Option<&str>, click: Action) -> f64 {
    link_in(ui, key, label, Typo::LABEL_14.strong(), role::WARNING, x, y, tip, Some(click))
}

/// The way to the rest of a long list, or back to fewer, on a line of its own at (x, y). Returns
/// its height.
pub fn show_more(ui: &mut Ui, key: &str, total: usize, all_shown: bool, x: f64, y: f64, click: Action) -> f64 {
    let h = line_height(Typo::LABEL_14);
    show_more_in(ui, key, total, all_shown, Rect::new(x, y, 0.0, h), click);
    h
}

/// `show_more` as a piece of a row `r`, centred on its middle (`link_at`).
pub fn show_more_in(ui: &mut Ui, key: &str, total: usize, all_shown: bool, r: Rect, click: Action) {
    let label = if all_shown { "Show fewer".to_string() } else { format!("Show all {total}") };
    link_at(ui, key, &label, Typo::LABEL_14, r, None, Some(click));
}

/// A table's column head that sorts it: `label-13` in secondary text, primary while the table is
/// sorted by it or under the pointer, with an arrow for the direction. Sits in a row 20 tall at
/// `y`. Returns its width.
pub fn sort_head(ui: &mut Ui, key: &str, title: &str, sorted: bool, ascending: bool, x: f64, y: f64, click: Action) -> f64 {
    let typo = Typo::LABEL_13;
    let tw = ui.p.text_width(title, typo);
    let (hover, _) = ui.hit(id(key), Rect::new(x, y, tw + 16.0, 20.0), Some(click));
    let lit = ui.lit(hover);
    let ink = if sorted { palette::GRAY_10 } else { palette::GRAY_9.mix(palette::GRAY_10, lit) };
    // The name and its arrow are pieces of the head's row: both centred on its middle.
    ui.p.text_in(title, typo, ink, Rect::new(x, y, tw, 20.0), Align::Left, Truncate::Tail);
    if sorted {
        ui.p.symbol(if ascending { "chevron.up" } else { "chevron.down" }, icon::SMALL, ink, Point::new(x + tw + 10.0, y + 10.0));
    }
    tw
}

/// `sort_head` for a column whose figures are right-aligned: the name ends at `right`, and the
/// arrow goes before it, so the name stays put whichever way the table is sorted.
pub fn sort_head_right(ui: &mut Ui, key: &str, title: &str, sorted: bool, ascending: bool, right: f64, y: f64, click: Action) {
    let typo = Typo::LABEL_13;
    let tw = ui.p.text_width(title, typo);
    let x = right - tw;
    let (hover, _) = ui.hit(id(key), Rect::new(x - 16.0, y, tw + 16.0, 20.0), Some(click));
    let lit = ui.lit(hover);
    let ink = if sorted { palette::GRAY_10 } else { palette::GRAY_9.mix(palette::GRAY_10, lit) };
    ui.p.text_in(title, typo, ink, Rect::new(x, y, tw, 20.0), Align::Right, Truncate::Tail);
    if sorted {
        ui.p.symbol(if ascending { "chevron.up" } else { "chevron.down" }, icon::SMALL, ink, Point::new(x - 10.0, y + 10.0));
    }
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
    let lit = ui.lit(hover);
    // The label, its count (the same size) and the chevron all centre on the row's middle.
    ui.p.text_in(label, typo, palette::GRAY_10, Rect::new(x, y, lw, h), Align::Left, Truncate::Tail);
    if let Some(c) = count {
        ui.p.text_in(c, Typo::LABEL_14, palette::GRAY_9, Rect::new(x + lw + 6.0, y, cw - 6.0, h), Align::Left, Truncate::Tail);
    }
    if foldable {
        chevron(ui, open, x + lw + cw + 12.0, y + h / 2.0, palette::GRAY_9.mix(palette::GRAY_10, lit));
    }
    w
}

/// A section's heading (`heading-16`), and a count after it in secondary text. Returns its height.
pub fn heading(ui: &Ui, title: &str, count: Option<&str>, x: f64, y: f64) -> f64 {
    let tw = ui.p.text(title, Typo::HEADING_16, palette::GRAY_10, x, y);
    if let Some(c) = count {
        // Read on from the title in a smaller size: on the title's baseline.
        let at = Rect::new(x + tw + 8.0, y, ui.p.text_width(c, Typo::LABEL_14), 0.0);
        ui.p.text_at_baseline(c, Typo::LABEL_14, palette::GRAY_9, at, y + baseline(Typo::HEADING_16), Align::Left, Truncate::Tail);
    }
    line_height(Typo::HEADING_16)
}

/// A part of a `dotted_line`.
pub enum Bit<'a> {
    Text(&'a str),
    /// Words that say more on hover: (key, text, tip).
    Tip(&'a str, &'a str, &'a str),
    /// (key, label, tip, action).
    Link(&'a str, &'a str, Option<&'a str>, Action),
}

/// One line of bits in secondary text, a dot between each, after an optional lead in, on a line
/// of its own at (x, y). Bits that would run past the width are left off. Returns its height.
pub fn dotted_line(ui: &mut Ui, typo: Typo, lead: Option<&str>, bits: Vec<Bit>, x: f64, y: f64, w: f64) -> f64 {
    let h = line_height(typo);
    dotted_line_in(ui, typo, lead, bits, Rect::new(x, y, w, h));
    h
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
            Bit::Text(t) | Bit::Tip(_, t, _) | Bit::Link(_, t, _, _) => *t,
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
            Bit::Tip(key, t, tip) => {
                let tw = piece(ui, t, cx);
                ui.hit(id(key), Rect::new(cx, r.y, tw, r.h), None);
                ui.tip(tip);
                tw
            }
            Bit::Link(key, label, tip, click) => link_at(ui, key, label, typo, Rect::new(cx, r.y, 0.0, r.h), tip, Some(click)),
        };
    }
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
        ui.p.text_in(figure, typo, palette::GRAY_9, Rect::new(x + w - fw, y, fw, DETAIL_LINE), Align::Right, Truncate::Tail);
    }
    DETAIL_LINE
}

/// A line of an opened row in secondary text: what is going on, or that there is nothing.
/// Returns `DETAIL_LINE`.
pub fn quiet_line(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    detail_line(ui, text, palette::GRAY_9, "", Truncate::Tail, x, y, w)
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

/// A row's name, then something quieter after it, both `label-14`: the aside is set apart by its
/// gray, as Geist sets secondary text apart, not by shrinking it. In a row `LIST_ROW` tall, the
/// name keeps most of the room; the rest goes to the aside, cut in its middle.
pub fn name_and_aside(ui: &Ui, name: &str, name_ink: Color, aside: &str, aside_ink: Color, x: f64, y: f64, w: f64) {
    let rh = metrics::LIST_ROW;
    if aside.is_empty() {
        ui.p.text_in(name, Typo::LABEL_14, name_ink, Rect::new(x, y, w.max(0.0), rh), Align::Left, Truncate::Middle);
        return;
    }
    let nw = ui.p.text_in(name, Typo::LABEL_14, name_ink, Rect::new(x, y, name_room(w), rh), Align::Left, Truncate::Tail);
    let ax = x + nw + 10.0;
    if x + w - ax > 30.0 {
        ui.p.text_in(aside, Typo::LABEL_14, aside_ink, Rect::new(ax, y, x + w - ax, rh), Align::Left, Truncate::Middle);
    }
}

/// The room a name beside an aside gets in `w`.
fn name_room(w: f64) -> f64 {
    (w * 0.6).max(w - 140.0).min(w).max(0.0)
}

/// What `name_and_aside` cuts short in `w`, in full, a line each: what a row's tooltip says
/// before anything else, since the rest of a tip never repeats the row.
pub fn cut_from_row(ui: &Ui, name: &str, aside: &str, w: f64) -> Option<String> {
    let width = |t: &str| ui.p.text_width(t, Typo::LABEL_14);
    let name_w = if aside.is_empty() { w.max(0.0) } else { name_room(w) };
    let mut cut = Vec::new();
    if width(name) > name_w {
        cut.push(name);
    }
    if !aside.is_empty() && width(aside) > w - width(name).min(name_w) - 10.0 {
        cut.push(aside);
    }
    (!cut.is_empty()).then(|| cut.join("\n"))
}

// MARK: Surfaces

/// `material-menu`: a panel floating over the page, with the menu's radius, the material border
/// and `--ds-shadow-menu` under it.
pub fn popover_surface(ui: &Ui, r: Rect) {
    let radius = material::MEDIUM_RADIUS;
    ui.p.shadow_round(r, radius, &material::MENU_SHADOW);
    ui.p.fill_round(r, radius, palette::GRAY_3);
    material_border(ui, r, radius);
}

/// Geist's empty state, in place of a list that came out empty: what happened (`heading-16`),
/// what to do about it (`copy-14`, secondary), and at most one button that does it, all centred.
/// Returns the height.
pub fn empty_state(ui: &mut Ui, key: &str, title: &str, detail: &str, action: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    // Two lines stacked on their baselines, then the button.
    let mut cy = y;
    ui.p.text_at_baseline(title, Typo::HEADING_16, palette::GRAY_10, Rect::new(x, cy, w, 0.0), cy + baseline(Typo::HEADING_16), Align::Center, Truncate::Middle);
    cy += line_height(Typo::HEADING_16) + size::UNIT * 2.0;
    ui.p.text_at_baseline(detail, Typo::COPY_14, palette::GRAY_9, Rect::new(x, cy, w, 0.0), cy + baseline(Typo::COPY_14), Align::Center, Truncate::Tail);
    cy += line_height(Typo::COPY_14) + size::GAP;
    if let Some((label, click)) = action {
        let bw = button_width(ui, label);
        button(ui, key, Rect::new(x + (w - bw) / 2.0, cy, bw, size::SMALL), label, true, Some(click));
        cy += size::SMALL;
    }
    cy - y
}

// MARK: Forms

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
    // The title and the controls are pieces of one row, centred on its middle.
    ui.p.text_in(title, Typo::HEADING_24, palette::GRAY_10, Rect::new(x, y, w, size::SMALL), Align::Left, Truncate::Tail);
    trailing(ui, x + w, y);
    metrics::HEADER_H
}

/// `page_header` with nothing on the trailing edge.
pub fn page_title(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64) -> f64 {
    page_header(ui, title, x, y, w, |_, _, _| {})
}

/// The page's sentence: the headline, in its state's colour (`heading-32`, stepping down to fit), and
/// under it up to two lines (`copy-14`, the size of a hardware page's line under its figure) in
/// `ink` saying why. With `link`, the block is a way to
/// what it is about: the detail lights up under the pointer and a chevron follows its last word.
/// Returns the height.
pub fn verdict(ui: &mut Ui, headline: &str, detail: &str, state: Color, ink: Color, link: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    // Nothing before it: the headline says the state in its colour, as a page's figure does.
    // Medium, not the class's semibold: a sentence of OpenMono at 32 points in semibold is a
    // block of heavy strokes louder than anything it says. Figures keep semibold (`lead`).
    verdict_in(ui, Typo { weight: 500, ..Typo::HEADING_32 }, headline, detail, state, ink, link, x, y, w)
}

/// `verdict` with the headline in `head`: a smaller class for a headline that names a thing
/// rather than says a state.
pub fn verdict_in(ui: &mut Ui, head: Typo, headline: &str, detail: &str, state: Color, ink: Color, link: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    let body = Typo::COPY_14;
    let hh = line_height(head);
    let dh = line_height(body);
    let linked = link.is_some();
    let chevron_room = if linked { 22.0 } else { 0.0 };
    // The detail often names the app to blame at its end: it gets a second line rather than
    // losing that end.
    let lines = if detail.is_empty() { Vec::new() } else { wrap(ui, detail, body, w - chevron_room, 2) };
    let gap = size::UNIT;
    let h = if lines.is_empty() { hh } else { hh + gap + lines.len() as f64 * dh };
    let hover = link.is_some_and(|(key, click)| ui.hit(id(key), Rect::new(x, y, w, h), Some(click)).0);
    // Idle, waiting or only worth knowing, it is plain text: the quiet gray is too faint for a
    // headline, and a note's ink is the text's own.
    let head_ink = if state == role::QUIET || state == role::INFO { palette::GRAY_10 } else { state };
    // A headline naming an app can be long: it steps down Geist's headings before it is cut.
    fit_text(ui, headline, head, head_ink, Rect::new(x, y, w, hh));
    let ink = if hover { palette::GRAY_10 } else { ink };
    // The lines under the headline stack on their baselines, a line's height apart.
    let (mut ly, mut lw) = (y + hh + gap, 0.0);
    for line in &lines {
        lw = ui.p.text_at_baseline(line, body, ink, Rect::new(x, ly, w - chevron_room, dh), ly + baseline(body), Align::Left, Truncate::Tail);
        ly += dh;
    }
    if linked && !lines.is_empty() {
        // After the last word, on the middle of its capitals.
        let mid = ly - dh + baseline(body) - super::paint::cap_height(body) / 2.0;
        ui.p.symbol("chevron.right", icon::SIZE, ink, Point::new(x + lw + 10.0 + if hover { 2.0 } else { 0.0 }, mid));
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
    ui.p.text_in(text, Typo::LABEL_14, palette::GRAY_9, Rect::new(x, y, w, metrics::LIST_ROW), Align::Left, Truncate::Tail);
    metrics::LIST_ROW
}

// MARK: Layout

/// A block of a page: given its x, y and width, it draws itself and returns its height.
pub type Block<'a> = &'a dyn Fn(&mut Ui, f64, f64, f64) -> f64;
