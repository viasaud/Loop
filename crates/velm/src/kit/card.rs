//! A card: the surface every page section stands on, its head row, hairlines, a foot, the hover
//! tint of a row inside it, and two cards side by side.

use super::*;
use crate::ui::widgets::*;
use crate::ui::ctx::{Ui, id, Action};
use crate::ui::geom::{Rect, Point};
use crate::ui::paint::{Align, Path};
use crate::ui::theme::{palette, depth, icon, material, metrics, size, text};

/// The widest a settings page runs: past this a name and its control drift apart.
pub const MAX_W: f64 = 640.0;

/// Between one card and the next.
pub const GUTTER: f64 = 8.0;

/// A card's corners.
pub const RADIUS: f64 = 14.0;

/// A settings row, and a card's header, inside a card.
pub const CARD_ROW: f64 = 40.0;

/// A card's padding left and right of its rows.
pub const CARD_PAD: f64 = 14.0;

/// A row's hover tint sits this far in from the card on every side, its corners following the
/// card's; it reaches past the row's text by what is left of the card's padding.
pub const TINT_INSET: f64 = 4.0;

pub const TINT_RADIUS: f64 = RADIUS - TINT_INSET;

pub const CARD_TINT_OUT: f64 = CARD_PAD - TINT_INSET;

/// A card's surface: gray 2 in a one-point ring of gray 4, its head row (when `headed`) in gray 3,
/// drawn before what is in it.
pub fn card_frame(ui: &Ui, r: Rect, headed: bool) {
    if ui.dry() {
        return;
    }
    card_shadow(ui, r, RADIUS);
    ui.p.fill_round(r, RADIUS, palette::GRAY_2);
    if headed {
        // The head row is its own band, a step lighter, under the card's rounded top.
        ui.p.save();
        ui.p.clip_path(&Path::round(r, RADIUS));
        // It stands off the card: its shadow falls on the card below it.
        // It ends where `hairline` draws, on a whole point, so no sliver shows between them.
        let head = Rect::new(r.x, r.y, r.w, (r.y + CARD_ROW).round() - r.y);
        ui.p.shadow_round(head, 0.0, &depth::HEAD_SHADOW);
        ui.p.fill_rect(head, palette::GRAY_3);
        ui.p.restore();
    }
    ui.p.stroke_round(r.inset(-0.5, -0.5), RADIUS + 0.5, palette::GRAY_4, 1.0);
}

/// A card's header row from the card's x and y: its icon and its name, and a line of meta text at
/// its right when there is one.
pub fn card_head(ui: &Ui, symbol: &str, name: &str, meta: Option<&str>, x: f64, y: f64, w: f64) {
    let mid = y + CARD_ROW / 2.0;
    ui.p.symbol(symbol, icon::SIZE, palette::GRAY_9, Point::new(x + CARD_PAD + icon::SIZE / 2.0, mid));
    let nx = x + CARD_PAD + icon::SIZE + size::GAP_HALF - 2.0;
    let nw = write(ui, text::TITLE, name, Rect::new(nx, y, x + w - CARD_PAD - nx, CARD_ROW), Align::Left);
    if let Some(m) = meta {
        let left = nx + nw + size::GAP_HALF;
        let mw = write_width(ui, text::META, m).min(x + w - CARD_PAD - left);
        write(ui, text::META, m, Rect::new(x + w - CARD_PAD - mw, y, mw, CARD_ROW), Align::Right);
    }
}

/// A hairline across a card at y, from the card's inner edge x and width.
pub fn hairline(ui: &Ui, x: f64, y: f64, w: f64) {
    ui.p.hline(x - CARD_PAD, y, w + CARD_PAD * 2.0, palette::GRAY_4);
}

/// A row's hover tint inside a card, for a row of the given inner x, y and width.
pub fn tint_rect(x: f64, y: f64, w: f64) -> Rect {
    Rect::new(x - CARD_TINT_OUT, y + TINT_INSET, w + CARD_TINT_OUT * 2.0, CARD_ROW - TINT_INSET * 2.0)
}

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
    // A head with nothing under it is the whole card: no line under it at the card's edge.
    if !c.headless && body_h + foot_h > 0.0 {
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
pub fn surface_card(ui: &mut Ui, x: f64, y: f64, w: f64, min_h: f64, content: impl Fn(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let pad = metrics::CARD_PADDING;
    let inner = ui.measure(|ui| content(ui, x + pad, y + pad, w - pad * 2.0));
    let h = (inner + pad * 2.0).max(min_h);
    if !ui.dry() {
        card_surface(ui, Rect::new(x, y, w, h));
        content(ui, x + pad, y + pad, w - pad * 2.0);
    }
    h
}
