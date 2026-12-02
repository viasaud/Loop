//! The menu bar item, drawn as an image: three letters and a gauge per reading, or the app's
//! mark.

use crate::pages::text::capitalized;
use crate::settings::MenuBarReading;
use crate::store::Store;
use crate::ui::font::font;
use crate::mark;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{attributed, bitmap, Align, Painter, Path};
use crate::pages::hardware::sensors_dot;
use crate::pages::power::charge_color;
use crate::ui::chart::load_state;
use crate::ui::theme::{pressure_severity, role, severity_color, with_appearance, Appearance, Color, Typo};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSAttributedStringNSStringDrawing, NSImage};
use objc2_foundation::NSSize;
use velm_core::format as fmt;
use velm_core::insights::Severity;

const HEIGHT: f64 = 22.0;
const SIDE: f64 = 18.0;
const GAUGE_W: f64 = 9.0;
const GAUGE_H: f64 = 18.0;
const GAP: f64 = 8.0;

enum Piece {
    Pause,
    Tile { letters: &'static str, fraction: f64, fill: Color },
    Mark,
    Space(f64),
}

impl Piece {
    fn width(&self) -> f64 {
        match self {
            Piece::Pause => 8.0,
            Piece::Tile { .. } => SIDE,
            Piece::Mark => 16.0,
            Piece::Space(w) => *w,
        }
    }
}

/// What each reading says, in the order the menu bar shows them.
fn readings(store: &Store) -> Vec<(MenuBarReading, String)> {
    let s = &store.snapshot;
    let mut out = Vec::new();
    for r in &store.settings.menu_bar_readings {
        match r {
            MenuBarReading::Cpu => out.push((*r, format!("CPU {}", fmt::percent(s.cpu.total())))),
            MenuBarReading::Memory => out.push((*r, format!("memory {}", fmt::percent(s.memory.used_fraction())))),
            MenuBarReading::Gpu if s.gpu.available => out.push((*r, format!("GPU {}", fmt::percent(s.gpu.utilization)))),
            MenuBarReading::Network => out.push((
                *r,
                format!("network {} down, {} up", fmt::net_rate(s.network.down_rate), fmt::net_rate(s.network.up_rate)),
            )),
            MenuBarReading::Temperature => {
                if let Some(h) = s.sensors.hottest() {
                    out.push((*r, format!("temperature {}", fmt::temperature(h.celsius, store.settings.fahrenheit))));
                }
            }
            MenuBarReading::Battery if s.battery.present => out.push((
                *r,
                format!("battery {}%{}", s.battery.percent, if s.battery.is_charging { ", charging" } else { "" }),
            )),
            MenuBarReading::Power => {
                if let Some(p) = s.battery.system_power {
                    out.push((*r, format!("power {} watts", fmt::whole(p))));
                }
            }
            _ => {}
        }
    }
    out
}

fn letters(r: MenuBarReading, store: &Store) -> &'static str {
    match r {
        MenuBarReading::Cpu => "CPU",
        MenuBarReading::Memory => "RAM",
        MenuBarReading::Gpu => "GPU",
        MenuBarReading::Network => "NET",
        MenuBarReading::Temperature => "TMP",
        MenuBarReading::Battery => {
            if store.snapshot.battery.is_charging {
                "CHG"
            } else {
                "BAT"
            }
        }
        MenuBarReading::Power => "PWR",
    }
}

/// How full a reading's gauge is, from 0 to 1.
fn fraction(r: MenuBarReading, store: &Store) -> f64 {
    let s = &store.snapshot;
    match r {
        MenuBarReading::Cpu => s.cpu.total(),
        MenuBarReading::Memory => s.memory.used_fraction(),
        MenuBarReading::Gpu => s.gpu.utilization,
        MenuBarReading::Battery => s.battery.percent as f64 / 100.0,
        // From a cool 30 °C to a hot 100 °C.
        MenuBarReading::Temperature => (s.sensors.hottest().map_or(30.0, |h| h.celsius) - 30.0) / 70.0,
        // Of what the charger can give, or of a laptop's usual most when that is not known.
        MenuBarReading::Power => s.battery.system_power.unwrap_or(0.0) / (s.battery.adapter_watts.unwrap_or(0).max(60) as f64),
        // Each tenfold step is a fifth of the gauge: 1 KB/s is empty and 100 MB/s is full.
        MenuBarReading::Network => {
            let rate = s.network.down_rate + s.network.up_rate;
            if rate > 1024.0 { (rate / 1024.0).log10() / 5.0 } else { 0.0 }
        }
    }
}

/// A gauge's fill: the menu bar's own ink while there is nothing to see, as other items in it
/// are drawn, and Geist's warning amber or error red at the same points the window turns them:
/// a load past 60% and 90%, memory under pressure, the chip's heat or macOS's thermal state as
/// the Sensors page's dot, the battery under 20% and 10%. Rates have no limit, so network and
/// power stay calm, as their pages do.
fn level(r: MenuBarReading, store: &Store, f: f64, dark: bool) -> Color {
    let calm = if dark { Color::WHITE } else { Color::BLACK };
    let s = &store.snapshot;
    let state = match r {
        MenuBarReading::Cpu | MenuBarReading::Gpu => load_state(f),
        MenuBarReading::Memory => match pressure_severity(s.memory.pressure) {
            Severity::Good => role::QUIET,
            severity => severity_color(severity),
        },
        MenuBarReading::Temperature => sensors_dot(s.sensors.hottest().map_or(f64::NAN, |h| h.celsius), s.sensors.thermal),
        MenuBarReading::Battery => charge_color(s.battery.percent as f64),
        MenuBarReading::Network | MenuBarReading::Power => role::QUIET,
    };
    if state == role::QUIET { calm } else { state }
}

pub fn accessibility_label(store: &Store) -> String {
    let paused = if store.paused { ", paused" } else { "" };
    let spoken: Vec<String> = if store.has_data { readings(store).into_iter().map(|r| r.1).collect() } else { Vec::new() };
    if spoken.is_empty() {
        return format!("Velm{paused}. {}.", store.health.headline);
    }
    format!("Velm{paused}. {}. {}.", capitalized(&spoken.join(", ")), store.health.headline)
}

/// What the item shows for a menu bar of one shade: worked out once, then compared by its key
/// and drawn by `image`.
pub struct Look {
    pieces: Vec<Piece>,
    paused: bool,
    faint_from: usize,
    dark: bool,
}

/// The height of a gauge's fill, in points: in half-point steps, as it is drawn.
fn filled(fraction: f64) -> f64 {
    let f = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    // The gauge's outline less its stroke and its inner margin.
    let room = GAUGE_H - 1.0 - 3.0;
    (room * f * 2.0).round() / 2.0
}

impl Look {
    /// Exactly what is drawn: two looks with the same key give the same pixels. The spoken
    /// label says more (every figure to its digits), so it changes every reading while the
    /// image, a gauge in half-point steps, mostly doesn't, and is then left as it is.
    pub fn key(&self) -> String {
        let mut key = format!("{}{}{}", self.dark, self.paused, self.faint_from);
        for piece in &self.pieces {
            match piece {
                Piece::Pause => key.push_str("|pause"),
                Piece::Mark => key.push_str("|mark"),
                Piece::Space(w) => key.push_str(&format!("|{w}")),
                Piece::Tile { letters, fraction, fill } => {
                    key.push_str(&format!("|{letters}{}:{:.3},{:.3},{:.3},{:.3}", filled(*fraction), fill.now()[0], fill.now()[1], fill.now()[2], fill.now()[3]));
                }
            }
        }
        key
    }
}

/// What the item shows now, in real colours for a dark or a light menu bar.
pub fn look(store: &Store, dark: bool) -> Look {
    let mut pieces: Vec<Piece> = Vec::new();
    let shown = if store.has_data { readings(store) } else { Vec::new() };
    for (r, _) in &shown {
        if !pieces.is_empty() {
            pieces.push(Piece::Space(GAP));
        }
        let f = fraction(*r, store);
        pieces.push(Piece::Tile { letters: letters(*r, store), fraction: f, fill: level(*r, store, f, dark) });
    }
    if pieces.is_empty() {
        pieces.push(Piece::Mark);
    }
    let paused = store.paused;
    let mut faint_from = 0;
    if paused {
        pieces.insert(0, Piece::Space(4.0));
        pieces.insert(0, Piece::Pause);
        faint_from = 2;
    }
    Look { pieces, paused, faint_from, dark }
}

/// Draws a look, at 1x and 2x.
pub fn image(look: &Look) -> Retained<NSImage> {
    // In the menu bar's own theme, whatever the window's.
    let appearance = if look.dark { Appearance::Dark } else { Appearance::Light };
    with_appearance(appearance, || image_now(look))
}

fn image_now(look: &Look) -> Retained<NSImage> {
    let ink = if look.dark { Color::WHITE } else { Color::BLACK };
    let size = NSSize::new(look.pieces.iter().map(Piece::width).sum::<f64>().ceil(), HEIGHT);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    for scale in [1.0, 2.0] {
        let rep = bitmap((size.width * scale) as isize, (size.height * scale) as isize, Some(size), |_| {
            // Drawn upside down to the canvas convention: this context's origin is bottom-left.
            let p = Painter::new(false);
            let mut cursor = 0.0;
            for (i, piece) in look.pieces.iter().enumerate() {
                // While paused, everything after the pause bars is drawn faint.
                let alpha = if look.paused && i >= look.faint_from { 0.45 } else { 1.0 };
                let line = ink.alpha(alpha);
                match piece {
                    Piece::Pause => {
                        let y = (HEIGHT - 8.0) / 2.0;
                        p.fill_round(Rect::new(cursor + 1.0, y, 2.5, 8.0), 1.0, line);
                        p.fill_round(Rect::new(cursor + 4.5, y, 2.5, 8.0), 1.0, line);
                    }
                    Piece::Tile { letters, fraction, fill } => draw_tile(&p, cursor, letters, *fraction, line, fill.alpha(alpha)),
                    Piece::Mark => draw_mark(&p, cursor, line),
                    Piece::Space(_) => {}
                }
                cursor += piece.width();
            }
        });
        if let Some(rep) = rep {
            image.addRepresentation(&rep);
        }
    }
    image
}

/// A reading's tile: up to three letters stacked down its left, and a gauge filled to its
/// fraction on the right.
fn draw_tile(p: &Painter, x: f64, letters: &str, fraction: f64, line: Color, fill: Color) {
    // The menu bar's 22 points leave room for letters smaller than any Geist class: Geist Mono
    // at its bold weight, the one place Velm steps outside the type scale.
    let typo = Typo { size: 7.0, line: 7.0, weight: 700, ..Typo::LABEL_12_MONO };
    let label_font = font(typo);
    let bottom = (HEIGHT - GAUGE_H) / 2.0;
    let column = SIDE - GAUGE_W - 3.0;
    let pitch = (GAUGE_H - label_font.capHeight()) / 2.0;
    for (li, ch) in letters.chars().take(3).enumerate() {
        let s = attributed(&ch.to_string(), typo, line, None, Align::Left);
        let baseline = bottom + (2 - li) as f64 * pitch;
        s.drawAtPoint(objc2_foundation::NSPoint::new(x + (column - s.size().width) / 2.0, baseline + label_font.descender()));
    }
    let outline = Rect::new(x + SIDE - GAUGE_W, bottom, GAUGE_W, GAUGE_H).inset(0.5, 0.5);
    p.stroke(&Path::round(outline, 2.5), line, 1.0);
    let room = outline.inset(1.5, 1.5);
    let height = filled(fraction);
    if height > 0.0 {
        p.fill_round(Rect::new(room.x, room.y, room.w, height.max(1.0)), 1.0, fill);
    }
}

/// The app icon's spark, 16 points across. This context's y grows upwards.
fn draw_mark(p: &Painter, x: f64, line: Color) {
    let (cx, cy) = (x + 8.0, HEIGHT / 2.0);
    let scale = 8.0 / mark::REACH;
    let (sin, cos) = mark::TURN_DEGREES.to_radians().sin_cos();
    let place = |(x, y): (f64, f64)| {
        let (dx, dy) = (x - 512.0, y - 512.0);
        Point::new(cx + (dx * cos - dy * sin) * scale, cy - (dx * sin + dy * cos) * scale)
    };
    for (stroke, width) in mark::strokes() {
        let path = Path::new();
        path.move_to(place(stroke[0]));
        for &corner in &stroke[1..] {
            path.line_to(place(corner));
        }
        p.stroke_square(&path, line, width * scale);
    }
}
