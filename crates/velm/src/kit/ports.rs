//! The USB-C card: a column for each port with its state over a socket over its name.

use crate::kit::{card, fitted, rich, Card, CARD_ROW};
use crate::ui::ctx::{id, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text};
use crate::ui::widgets::write;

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
