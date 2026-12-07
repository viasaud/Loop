//! What only the Power page is drawn with: a 40 pt row under a hairline, a day of ticks, a battery,
//! tiles that read one figure, and the USB-C ports. The card, ladder and figures it shares with
//! Specs are in `pages::kit`.

use crate::pages::common::{app_icon, Lead};
use crate::pages::form::{hairline, tint_rect, CARD_ROW, GUTTER, TINT_RADIUS};
use crate::pages::kit::{card, draw_figure, fitted, fits, rich, stack, Card, Figure};
use crate::ui::ctx::{id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{icon, palette, text, Color};
use crate::ui::widgets::{raised, row_button, write, write_width};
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


// MARK: Ticks

/// A day as one row of Velm's ticks, oldest at the left and now at the right: each tick a slice
/// of the day, lit in mint where the Mac slept through most of it, the track gray where it was
/// awake. `asleep` holds the day in equal slots, resampled to the ticks that fit across w. At
/// x, y; returns where the ticks start and how wide they run, for the axis under them.
pub fn day_ticks(ui: &Ui, x: f64, y: f64, w: f64, asleep: &[bool]) -> (f64, f64) {
    let n = ((w + 2.0) / 4.0).floor().max(1.0) as usize;
    let span = n as f64 * 4.0 - 2.0;
    let left = x + (w - span) / 2.0;
    let lit = |i: usize| !asleep.is_empty() && asleep[((i as f64 + 0.5) / n as f64 * asleep.len() as f64) as usize];
    let tick = |i: usize| Rect::new(left + i as f64 * 4.0, y, 2.0, DAY_TICK_H);
    ui.p.fill_rounds((0..n).filter(|&i| lit(i)).map(tick), 1.0, palette::MINT);
    ui.p.fill_rounds((0..n).filter(|&i| !lit(i)).map(tick), 1.0, crate::pages::common::TRACK);
    (left, span)
}
pub const DAY_TICK_H: f64 = 24.0;


/// A battery drawn 52 by 26, its inside filled `fraction` of the way in gray 6. At x, y.
pub fn battery_glyph(ui: &Ui, x: f64, y: f64, fraction: f64) {
    ui.p.stroke_round(Rect::new(x + 1.6, y + 4.6, 42.8, 16.8), 3.4, palette::GRAY_8, 1.2);
    ui.p.fill_round(Rect::new(x + 4.0, y + 7.0, 37.0 * fraction.clamp(0.0, 1.0), 12.0), 2.0, palette::GRAY_6);
    ui.p.line(Point::new(x + 48.0, y + 10.0), Point::new(x + 48.0, y + 16.0), palette::GRAY_8, 2.0);
}


/// A tile's height, corners and padding.
pub const READOUT_H: f64 = 90.0;
const TILE_RADIUS: f64 = 10.0;
const TILE_PAD: f64 = 12.0;

/// The surface of a tile, as the Settings page raises its menu bar tiles.
fn surface(ui: &Ui, r: Rect) {
    if ui.dry() {
        return;
    }
    raised(ui, r, TILE_RADIUS, palette::GRAY_3);
    ui.p.stroke_round(r.inset(0.5, 0.5), TILE_RADIUS - 0.5, palette::GRAY_4, 1.0);
}

/// A reading: what it is and an icon, the figure, and a meter under it.
pub struct Readout {
    pub key: &'static str,
    pub label: String,
    pub symbol: &'static str,
    pub icon_ink: Color,
    pub figure: Figure,
    pub figure_ink: Color,
    /// How far the meter is filled, 0 to 1, and in what colour.
    pub meter: f64,
    pub meter_ink: Color,
    pub tip: Option<String>,
}

/// `items` as equal tiles in one row at x, y across w. Returns the row's height.
pub fn readouts(ui: &mut Ui, items: &[Readout], x: f64, y: f64, w: f64) -> f64 {
    let n = items.len().max(1) as f64;
    let tw = (w - GUTTER * (n - 1.0)) / n;
    for (i, t) in items.iter().enumerate() {
        let r = Rect::new(x + i as f64 * (tw + GUTTER), y, tw, READOUT_H);
        surface(ui, r);
        if let Some(tip) = &t.tip {
            ui.hit(id(t.key), r, None);
            ui.tip(tip);
        }
        let (ix, room) = (r.x + TILE_PAD, r.w - TILE_PAD * 2.0);
        let top = r.y + TILE_PAD;
        write(ui, text::META, &t.label, Rect::new(ix, top, room - icon::SIZE - 6.0, 16.0), Align::Left);
        ui.p.symbol(t.symbol, icon::SIZE, t.icon_ink, Point::new(ix + room - icon::SIZE / 2.0, top + 8.0));
        draw_figure(ui, &t.figure, t.figure_ink, ix, top + 26.0);
        let my = top + 26.0 + 28.0 + 10.0;
        stack(ui, ix, my, room, 2.0, &[(t.meter.clamp(0.0, 1.0) * 100.0, t.meter_ink)]);
    }
    READOUT_H
}

// MARK: Ports

/// A USB-C port: its name and, while power flows, what it carries.
pub struct Port {
    pub key: String,
    pub name: String,
    pub state: String,
    pub live: bool,
    pub tip: Option<String>,
}

/// What stands under the ports: the live port's name and what it is plugged into, the watts
/// first and in white.
pub struct PortFoot {
    pub name: String,
    pub watts: String,
    pub partner: String,
}

/// The USB-C card: a column for each port with its state over a socket over its name, the live one
/// lifted; under them a rule, and a foot about the live port.
pub fn ports_card(ui: &mut Ui, items: &[Port], foot: Option<&PortFoot>, x: f64, y: f64, w: f64) -> f64 {
    let head = Card::new("powerplug", "USB-C");
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let cw = w / items.len().max(1) as f64;
        // The line of what flows is there only while a port has something to say.
        let value_h = if items.iter().any(|p| p.live) { 26.0 } else { 0.0 };
        for (i, p) in items.iter().enumerate() {
            let cx = x + i as f64 * cw;
            let lift = if p.live { -6.0 } else { 0.0 };
            let top = y + 20.0 + lift;
            let ink = palette::MINT;
            if p.live {
                write(ui, fitted(ui, text::META.ink(ink), &p.state, cw), &p.state, Rect::new(cx, top, cw, 16.0), Align::Center);
            }
            let socket = Rect::new(cx + (cw - 30.0) / 2.0, top + value_h, 30.0, 12.0);
            let line = if p.live { palette::MINT } else { palette::GRAY_6 };
            ui.p.stroke_round(socket.inset(0.75, 0.75), 5.25, line, 1.5);
            ui.p.fill_round(Rect::new(socket.x + 8.0, socket.y + 4.75, 14.0, 2.5), 1.25, line);
            let name = if p.live { text::BODY } else { text::MUTED };
            write(ui, name, &p.name, Rect::new(cx, top + value_h + 22.0, cw, 20.0), Align::Center);
            if let Some(tip) = &p.tip {
                ui.hit(id(&p.key), Rect::new(cx, y + 6.0, cw, 56.0 + value_h), None);
                ui.tip(tip);
            }
        }
        let mut h = 76.0 + value_h;
        if let Some(f) = foot {
            ui.p.hline(x, y + h, w, palette::GRAY_7);
            write(ui, text::META, &f.name, Rect::new(x, y + h + 1.0, w / 2.0, CARD_ROW - 1.0), Align::Left);
            let pieces = [(f.watts.clone(), true), (format!(" {}", f.partner), false)];
            rich(ui, &pieces, x + w, y + h + 1.0, CARD_ROW - 1.0, w / 2.0 + 20.0, true);
            h += CARD_ROW;
        }
        h
    })
}
