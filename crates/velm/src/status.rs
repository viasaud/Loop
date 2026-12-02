//! The menu bar item, drawn as an image: three letters and a gauge per reading, or the app's
//! mark.

use crate::settings::MenuBarReading;
use crate::store::Store;
use crate::ui::font::font;
use crate::mark;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{attributed, Align, Painter, Path};
use crate::ui::theme::{Color, Typo, Weight};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSAttributedStringNSStringDrawing, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage};
use objc2_foundation::NSSize;
use velm_core::format as fmt;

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

/// Green while there is nothing to see, orange when getting on, red near the limit. On a dark
/// menu bar these are the palette's mint, peach and coral; a light one needs stronger colours,
/// which pastels would vanish against.
fn level(r: MenuBarReading, f: f64, dark: bool) -> Color {
    use crate::ui::theme::status;
    let (green, orange, red) = if dark {
        (status::GOOD, status::WARNING, status::CRITICAL)
    } else {
        (Color::rgba(0.20, 0.80, 0.35, 1.0), Color::rgba(1.00, 0.62, 0.04, 1.0), Color::rgba(1.00, 0.27, 0.23, 1.0))
    };
    if r == MenuBarReading::Battery {
        return if f <= 0.2 {
            red
        } else if f <= 0.4 {
            orange
        } else {
            green
        };
    }
    if f >= 0.85 {
        red
    } else if f >= 0.6 {
        orange
    } else {
        green
    }
}

pub fn accessibility_label(store: &Store) -> String {
    let paused = if store.paused { ", paused" } else { "" };
    let spoken: Vec<String> = if store.has_data { readings(store).into_iter().map(|r| r.1).collect() } else { Vec::new() };
    let Some(first) = spoken.first() else { return format!("Velm{paused}. {}.", store.health.headline) };
    let mut c = first.chars();
    let lead: String = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    let mut all = vec![lead];
    all.extend(spoken[1..].iter().cloned());
    format!("Velm{paused}. {}. {}.", all.join(", "), store.health.headline)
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
                    key.push_str(&format!("|{letters}{}:{:.3},{:.3},{:.3},{:.3}", filled(*fraction), fill.r, fill.g, fill.b, fill.a));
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
        pieces.push(Piece::Tile { letters: letters(*r, store), fraction: f, fill: level(*r, f, dark) });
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

/// Draws a look.
pub fn image(look: &Look) -> Retained<NSImage> {
    let Look { pieces, paused, faint_from, dark } = look;
    let (paused, faint_from) = (*paused, *faint_from);
    let ink = if *dark { Color::WHITE } else { Color::BLACK };
    let total: f64 = pieces.iter().map(Piece::width).sum();
    let size = NSSize::new(total.ceil(), HEIGHT);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    let label_typo = Typo::new(7.0, Weight::Bold);
    let label_font = font(label_typo);
    for scale in [1.0, 2.0] {
        let Some(rep) = (unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                (size.width * scale) as isize,
                (size.height * scale) as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                0,
                0,
            )
        }) else {
            continue;
        };
        rep.setSize(size);
        let Some(ctx) = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep) else { continue };
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        // Drawn upside down to the canvas convention: this context's origin is bottom-left.
        let p = Painter::new(false);
        let mut cursor = 0.0;
        for (i, piece) in pieces.iter().enumerate() {
            let alpha = if paused && i >= faint_from { 0.45 } else { 1.0 };
            let line = ink.alpha(alpha);
            match piece {
                Piece::Pause => {
                    let y = (HEIGHT - 8.0) / 2.0;
                    p.fill_round(Rect::new(cursor + 1.0, y, 2.5, 8.0), 1.0, line);
                    p.fill_round(Rect::new(cursor + 4.5, y, 2.5, 8.0), 1.0, line);
                }
                Piece::Tile { letters, fraction, fill } => {
                    let bottom = (HEIGHT - GAUGE_H) / 2.0;
                    let column = SIDE - GAUGE_W - 3.0;
                    let pitch = (GAUGE_H - label_font.capHeight()) / 2.0;
                    for (li, ch) in letters.chars().take(3).enumerate() {
                        let s = attributed(&ch.to_string(), label_typo, line, None, Align::Left);
                        let w = s.size().width;
                        let baseline = bottom + (2 - li) as f64 * pitch;
                        s.drawAtPoint(objc2_foundation::NSPoint::new(cursor + (column - w) / 2.0, baseline + label_font.descender()));
                    }
                    let outline = Rect::new(cursor + SIDE - GAUGE_W, bottom, GAUGE_W, GAUGE_H).inset(0.5, 0.5);
                    let border = Path::round(outline, 2.5);
                    p.stroke(&border, line, 1.0);
                    let room = outline.inset(1.5, 1.5);
                    let filled = filled(*fraction);
                    if filled > 0.0 {
                        p.fill_round(Rect::new(room.x, room.y, room.w, filled.max(1.0)), 1.0, fill.alpha(alpha));
                    }
                }
                Piece::Mark => {
                    // The app icon's spark, 16 points across. This context's y grows upwards.
                    let (cx, cy) = (cursor + 8.0, HEIGHT / 2.0);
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
                Piece::Space(_) => {}
            }
            cursor += piece.width();
        }
        NSGraphicsContext::restoreGraphicsState_class();
        image.addRepresentation(&rep);
    }
    image
}
