//! A card: the surface every page section stands on, its head row, hairlines, a foot, the hover
//! tint of a row inside it, two cards side by side, and a page's title row above them.

use super::{fitted, rich};
use crate::ui::widgets::{ring, write, write_width, chevron, button_width, button};
use crate::ui::ctx::{Ui, id, Action, lit};
use crate::ui::geom::{Rect, Point};
use crate::ui::paint::{Align, Path, Truncate};
use crate::ui::theme::{palette, depth, icon, material, metrics, size, text, Typo};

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
    ui.p.shadow_round(r, RADIUS, &depth::CARD_SHADOW);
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

/// `material-menu`: a panel floating over the page, with the menu's radius, the material border
/// and `--ds-shadow-menu` under it.
pub fn popover_surface(ui: &Ui, r: Rect) {
    let radius = material::MEDIUM_RADIUS;
    ui.p.shadow_round(r, radius, &material::MENU_SHADOW);
    ui.p.fill_round(r, radius, palette::GRAY_3);
    // The material border: a one-point ring just outside the surface, then one in the page's
    // darkest shade just outside that (`--ds-shadow-border`).
    let _mute = crate::ui::guides::mute();
    ring(ui, r, radius, material::BORDER);
    ui.p.stroke_round(r.inset(-1.5, -1.5), radius + 1.5, material::OUTER_BORDER, 1.0);
}

/// A card's header row from the card's x and y: its icon and its name.
pub fn card_head(ui: &Ui, symbol: &str, name: &str, x: f64, y: f64, w: f64) {
    let mid = y + CARD_ROW / 2.0;
    ui.p.symbol(symbol, icon::SIZE, palette::GRAY_9, Point::new(x + CARD_PAD + icon::SIZE / 2.0, mid));
    let nx = x + CARD_PAD + icon::SIZE + size::GAP_HALF - 2.0;
    write(ui, text::TITLE, name, Rect::new(nx, y, x + w - CARD_PAD - nx, CARD_ROW), Align::Left);
}

/// A hairline across a card at y, from the card's inner edge x and width.
pub fn hairline(ui: &Ui, x: f64, y: f64, w: f64) {
    ui.p.hline(x - CARD_PAD, y, w + CARD_PAD * 2.0, palette::GRAY_4);
}

/// A row's hover tint inside a card, for a row of the given inner x, y and width.
pub fn tint_rect(x: f64, y: f64, w: f64) -> Rect {
    Rect::new(x - CARD_TINT_OUT, y + TINT_INSET, w + CARD_TINT_OUT * 2.0, CARD_ROW - TINT_INSET * 2.0)
}

/// Where a card stood in a layout pass: a hash of its name, its top and its bottom.
pub type Placed = (u64, f64, f64);

thread_local! {
    /// The cards of the layout pass under way, in the order they were drawn.
    static PLACED: std::cell::RefCell<Vec<Placed>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Starts a layout pass's record of where each named card stands.
pub fn begin_placing() {
    PLACED.with(|p| p.borrow_mut().clear());
}

/// The cards the pass since `begin_placing` placed, top to bottom: what the window keeps the
/// scroll position by, so a card changing height above what is read doesn't move it.
pub fn take_placed() -> Vec<Placed> {
    PLACED.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

/// What folds a card: whether it is open, what opens or shuts it, and a key for its head's hit area.
struct Fold<'a> {
    key: &'a str,
    open: bool,
    click: Action,
}

/// A card's head: none, an icon and a name, the icon in a ring, or a name alone with a count after
/// it and a chevron that folds the card.
enum Head<'a> {
    None,
    Icon(&'a str),
    Badge(&'a str),
    /// A name alone; stepped down to fit `fit`'s room when it must give way to what is beside it.
    Plain { fit: Option<(text::Style, f64)>, count: Option<&'a str>, fold: Option<Fold<'a>> },
}

/// What a card is made of: its head, what the head says at its right, and what stands at the
/// foot, a row of its own pinned to the card's bottom.
pub struct Card<'a> {
    name: &'a str,
    head: Head<'a>,
    control: Option<&'a dyn Fn(&mut Ui, f64, f64)>,
    /// Quiet words at the head's right, and with them what a hit area over them says on hover.
    tag: Option<(&'a str, Option<(&'a str, &'a str)>)>,
    foot: Option<&'a dyn Fn(&mut Ui, f64, f64, f64)>,
}

impl<'a> Card<'a> {
    /// A head of an icon and the name; an empty icon is a head of the name alone.
    pub fn new(symbol: &'a str, name: &'a str) -> Card<'a> {
        let head = if symbol.is_empty() { Head::Plain { fit: None, count: None, fold: None } } else { Head::Icon(symbol) };
        Card { name, head, control: None, tag: None, foot: None }
    }
    /// A head of the name alone, with no icon.
    pub fn plain(name: &'a str) -> Card<'a> {
        Card::new("", name)
    }
    /// No head: the card is what its body draws.
    pub fn headless() -> Card<'a> {
        Card { head: Head::None, ..Card::new("", "") }
    }
    /// A plain head's name stepped down `OpenMono`'s widths to fit `room`, so it never runs into
    /// what the head says at its right.
    pub fn fitted(mut self, ui: &Ui, room: f64) -> Card<'a> {
        if let Head::Plain { fit, .. } = &mut self.head {
            *fit = Some((fitted(ui, text::TITLE, self.name, room), room));
        }
        self
    }
    /// A control at the head's right, drawn given the right edge and the head's middle.
    pub fn control(mut self, control: &'a dyn Fn(&mut Ui, f64, f64)) -> Card<'a> {
        self.control = Some(control);
        self
    }
    /// Quiet words at the head's right; with `tip` (a hit area's key and what it says), they
    /// say it on hover.
    pub fn tag(mut self, words: &'a str, tip: Option<(&'a str, &'a str)>) -> Card<'a> {
        self.tag = Some((words, tip));
        self
    }
    /// The icon in a ring, for the page's leading card.
    pub fn badge(mut self) -> Card<'a> {
        if let Head::Icon(symbol) = self.head {
            self.head = Head::Badge(symbol);
        }
        self
    }
    /// A count after a plain head's name, in quieter text.
    pub fn count(mut self, words: &'a str) -> Card<'a> {
        if let Head::Plain { count, .. } = &mut self.head {
            *count = Some(words);
        }
        self
    }
    /// A plain head that folds the card: `open` now, `click` to fold or open it. `key` names its
    /// hit area.
    pub fn fold(mut self, key: &'a str, open: bool, click: Option<Action>) -> Card<'a> {
        if let Head::Plain { fold, .. } = &mut self.head {
            *fold = click.map(|click| Fold { key, open, click });
        }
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
pub fn card(ui: &mut Ui, spec: &Card, x: f64, y: f64, w: f64, min_h: f64, body: impl Fn(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let headed = !matches!(spec.head, Head::None);
    let head_h = if headed { CARD_ROW } else { 0.0 };
    let (ix, iw, top) = (x + CARD_PAD, w - CARD_PAD * 2.0, y + head_h);
    let shut = matches!(spec.head, Head::Plain { fold: Some(Fold { open: false, .. }), .. });
    let foot_h = if spec.foot.is_some() && !shut { CARD_ROW } else { 0.0 };
    let body_h = if shut { 0.0 } else { ui.measure(|ui| body(ui, ix, top, iw)) };
    let h = (head_h + body_h + foot_h).max(min_h);
    if ui.dry() && !spec.name.is_empty() {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        spec.name.hash(&mut hasher);
        PLACED.with(|p| p.borrow_mut().push((hasher.finish(), y, y + h)));
    }
    card_frame(ui, Rect::new(x, y, w, h), headed);
    let mid = y + CARD_ROW / 2.0;
    match &spec.head {
        Head::None => {}
        Head::Icon(symbol) => card_head(ui, symbol, spec.name, x, y, w),
        Head::Badge(symbol) => {
            // The icon sits in a 26 point ring.
            let centre = Point::new(ix + 13.0, mid);
            ui.p.stroke_round(Rect::new(centre.x - 12.5, mid - 12.5, 25.0, 25.0), 12.5, palette::GRAY_5, 1.0);
            ui.p.symbol(symbol, 12.0, palette::GRAY_9, centre);
            write(ui, text::TITLE, spec.name, Rect::new(ix + 26.0 + size::GAP_HALF - 2.0, y, 240.0, CARD_ROW), Align::Left);
        }
        Head::Plain { count: None, fold: None, fit } => {
            let (style, room) = fit.unwrap_or((text::TITLE, iw));
            write(ui, style, spec.name, Rect::new(ix, y, room, CARD_ROW), Align::Left);
        }
        // The name, its count after it, and the chevron of a head that folds, which lights with
        // the name under the pointer.
        Head::Plain { count, fold, .. } => {
            let nw = write_width(ui, text::TITLE, spec.name);
            let cw = count.map_or(0.0, |words| 8.0 + write_width(ui, text::MUTED, words));
            let chevron_w = if fold.is_some() { 20.0 } else { 0.0 };
            let lit = fold.as_ref().map_or(0.0, |fold| {
                let (hover, _) = ui.hit(id(fold.key), Rect::new(x, y, CARD_PAD + nw + cw + chevron_w + 8.0, CARD_ROW), Some(fold.click.clone()));
                lit(hover)
            });
            write(ui, text::TITLE, spec.name, Rect::new(ix, y, nw + 1.0, CARD_ROW), Align::Left);
            if let Some(words) = count {
                write(ui, text::MUTED, words, Rect::new(ix + nw + 8.0, y, cw, CARD_ROW), Align::Left);
            }
            if let Some(fold) = fold {
                chevron(ui, fold.open, ix + nw + cw + 12.0, mid, palette::GRAY_8.mix(palette::GRAY_10, lit));
            }
        }
    }
    let right = x + w - CARD_PAD;
    if let Some((words, tip)) = spec.tag {
        super::aside(ui, text::MUTED, words, right, mid);
        if let Some((key, tip)) = tip {
            let tw = write_width(ui, text::MUTED, words);
            ui.hit(id(key), Rect::new(right - tw, mid - CARD_ROW / 2.0, tw, CARD_ROW), None);
            ui.tip(tip);
        }
    }
    if let Some(control) = spec.control {
        control(ui, right, mid);
    }
    if shut {
        return h;
    }
    // A head with nothing under it is the whole card: no line under it at the card's edge.
    if headed && body_h + foot_h > 0.0 {
        hairline(ui, ix, top, iw);
    }
    body(ui, ix, top, iw);
    if let Some(foot) = spec.foot {
        let foot_y = y + h - CARD_ROW;
        hairline(ui, ix, foot_y, iw);
        foot(ui, ix, foot_y, iw);
    }
    h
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
        [left, right] => {
            let half = (w - GUTTER) / 2.0;
            let height = ui.measure(|ui| left(ui, x, y, half, 0.0)).max(ui.measure(|ui| right(ui, x + half + GUTTER, y, half, 0.0)));
            left(ui, x, y, half, height);
            right(ui, x + half + GUTTER, y, half, height);
            height
        }
        [only] => only(ui, x, y, w, 0.0),
        _ => 0.0,
    }
}

/// A card that says there is nothing to list: its words in the middle, and a button under them.
pub fn nothing(ui: &mut Ui, key: &str, words: &str, button_label: Option<(&str, Action)>, x: f64, y: f64, w: f64) -> f64 {
    card(ui, &Card::headless(), x, y, w, 0.0, move |ui, left, top, width| {
        let mut at = top + 28.0;
        write(ui, fitted(ui, text::MUTED, words, width), words, Rect::new(left, at, width, 20.0), Align::Center);
        at += 20.0;
        if let Some((label, click)) = &button_label {
            at += 14.0;
            let button_w = button_width(ui, None, label);
            button(ui, key, Rect::new(left + (width - button_w) / 2.0, at, button_w, size::SMALL), None, label, Some(click.clone()));
            at += size::SMALL;
        }
        at + 28.0 - top
    })
}

/// The width of a page's search field in its header.
pub const FILTER_W: f64 = 180.0;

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
