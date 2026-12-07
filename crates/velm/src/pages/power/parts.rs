//! What only the Power page is drawn with: a day of ticks, a battery, tiles that read one figure,
//! and the USB-C ports. The card, its rows, the ladder and the figures it shares with other pages
//! are in `pages::kit`.

use crate::pages::form::{CARD_ROW, GUTTER};
use crate::pages::kit::{card, draw_figure, fitted, rich, stack, Card, Figure};
use crate::ui::ctx::{id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::Align;
use crate::ui::theme::{icon, palette, text, Color};
use crate::ui::widgets::{raised, write};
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
