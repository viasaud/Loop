//! The menu bar item, drawn as an image: three letters and a gauge per reading, or the app's
//! mark.

use crate::kit::{capitalized};
use crate::settings::MenuBarReading;
use crate::store::Store;
use crate::ui::font::font;
use crate::mark;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{attributed, bitmap, Align, Painter, Path};
use crate::kit::{charge_color, load_color, sensors_dot};
use crate::ui::theme::{palette, pressure_color, role, severity_color, HEALTHY_HUE, Color, Typo};
use loop_core::insights::Severity;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSAttributedStringNSStringDrawing, NSImage};
use objc2_foundation::NSSize;
use loop_core::format as fmt;

const HEIGHT: f64 = 22.0;
const SIDE: f64 = 18.0;
const GAUGE_W: f64 = 9.0;
const GAUGE_H: f64 = 18.0;
const GAP: f64 = 8.0;
/// The mark's width, its link drawn edge to edge across it.
const MARK_W: f64 = 19.0;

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
            Piece::Mark => MARK_W,
            Piece::Space(w) => *w,
        }
    }
}

/// What one reading shows: what is said of it, its letters, how full its gauge is (0 to 1),
/// and the window's level for it. None while it has nothing to show (no GPU, no battery, no
/// sensor, no system power).
struct Shown {
    spoken: String,
    letters: &'static str,
    fraction: f64,
    /// The window's colour for the reading, of which the menu bar shows only the states: the
    /// palette's warning yellow or error red at the same points the window turns them (a load past 60% and
    /// 90%, memory under pressure, the chip's heat or macOS's thermal state as the Sensors
    /// page's dot, the battery under 20% and 10%). Rates have no limit, so network and power
    /// stay calm, as their pages do.
    level: Color,
}

fn shown(r: MenuBarReading, store: &Store) -> Option<Shown> {
    let s = &store.snapshot;
    let (spoken, letters, fraction, level) = match r {
        MenuBarReading::Cpu => {
            let f = s.cpu.total();
            (format!("CPU {}", fmt::percent(f)), "CPU", f, load_color(HEALTHY_HUE.main, f))
        }
        MenuBarReading::Memory => {
            let f = s.memory.used_fraction();
            (format!("memory {}", fmt::percent(f)), "RAM", f, pressure_color(s.memory.pressure))
        }
        MenuBarReading::Gpu if s.gpu.available => {
            let f = s.gpu.utilization;
            (format!("GPU {}", fmt::percent(f)), "GPU", f, load_color(HEALTHY_HUE.main, f))
        }
        // Each tenfold step is a fifth of the gauge: 1 KB/s is empty and 100 MB/s is full.
        MenuBarReading::Network => {
            let rate = s.network.down_rate + s.network.up_rate;
            let f = if rate > 1024.0 { (rate / 1024.0).log10() / 5.0 } else { 0.0 };
            (format!("network {} down and {} up", fmt::net_rate(s.network.down_rate), fmt::net_rate(s.network.up_rate)), "NET", f, role::QUIET)
        }
        MenuBarReading::Temperature => {
            let h = s.sensors.hottest()?;
            // From a cool 30 °C to a hot 100 °C.
            let f = (h.celsius - 30.0) / 70.0;
            (format!("temperature {}", fmt::temperature(h.celsius, store.settings.fahrenheit)), "TMP", f, sensors_dot(h.celsius, s.sensors.thermal))
        }
        MenuBarReading::Battery if s.battery.present => {
            let b = &s.battery;
            let spoken = format!("battery {}%{}", b.percent, if b.is_charging { " and charging" } else { "" });
            (spoken, if b.is_charging { "CHG" } else { "BAT" }, b.percent as f64 / 100.0, charge_color(b.percent as f64))
        }
        MenuBarReading::Power => {
            let p = s.battery.system_power?;
            // Of what the charger can give, or of a laptop's usual most when that is not known.
            (format!("power {} watts", fmt::whole(p)), "PWR", p / (s.battery.adapter_watts.unwrap_or(0).max(60) as f64), role::QUIET)
        }
        MenuBarReading::Gpu | MenuBarReading::Battery => return None,
    };
    Some(Shown { spoken, letters, fraction, level })
}

pub fn accessibility_label(store: &Store) -> String {
    let paused = if store.paused { ", paused" } else { "" };
    let spoken: Vec<String> = if store.has_data { store.settings.menu_bar_readings.iter().filter_map(|r| shown(*r, store)).map(|r| r.spoken).collect() } else { Vec::new() };
    if spoken.is_empty() {
        return format!("Loop{paused}. {}.", store.health.headline);
    }
    format!("Loop{paused}. {}. {}.", capitalized(&spoken.join(", ")), store.health.headline)
}

/// What the item shows for a menu bar of one shade: worked out once, then compared by its key
/// and drawn by `image`.
pub struct Look {
    pieces: Vec<Piece>,
    paused: bool,
    faint_from: usize,
    dark: bool,
    /// The item's ink: letters, outlines, the mark and a calm gauge's fill.
    ink: Color,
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
        let [r, g, b, _] = self.ink.components();
        let mut key = format!("{}{}{}:{r:.3},{g:.3},{b:.3}", self.dark, self.paused, self.faint_from);
        for piece in &self.pieces {
            match piece {
                Piece::Pause => key.push_str("|pause"),
                Piece::Mark => key.push_str("|mark"),
                Piece::Space(w) => key.push_str(&format!("|{w}")),
                Piece::Tile { letters, fraction, fill } => {
                    key.push_str(&format!("|{letters}{}:{:.3},{:.3},{:.3},{:.3}", filled(*fraction), fill.components()[0], fill.components()[1], fill.components()[2], fill.components()[3]));
                }
            }
        }
        key
    }
}

/// A state's colour as the menu bar shows it: the palette's pastel on a dark menu bar, darkened
/// on a light one, where it would wash out.
fn on_bar(state: Color, dark: bool) -> Color {
    if dark { state } else { state.mix(Color::BLACK, 0.5) }
}

/// The item's ink: an open alert's colour (yellow for a warning, red past it), else peach while
/// Keep Awake holds the Mac awake, else the menu bar's own white or black.
fn ink(store: &Store, bar: Bar) -> Color {
    let Bar { dark, awake } = bar;
    let severity = store.health.severity;
    if store.has_data && severity >= Severity::Warning {
        on_bar(severity_color(severity), dark)
    } else if awake {
        on_bar(palette::PEACH, dark)
    } else if dark {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

/// What the menu bar is like: dark or light, and whether Keep Awake holds the Mac awake.
#[derive(Clone, Copy)]
pub struct Bar {
    pub dark: bool,
    pub awake: bool,
}

/// What the item shows now, in its ink.
pub fn look(store: &Store, bar: Bar) -> Look {
    let dark = bar.dark;
    let mut pieces: Vec<Piece> = Vec::new();
    let calm = ink(store, bar);
    let readings = store.settings.menu_bar_readings.iter().filter_map(|r| shown(*r, store)).filter(|_| store.has_data);
    for r in readings {
        if !pieces.is_empty() {
            pieces.push(Piece::Space(GAP));
        }
        // The item's ink while the reading has nothing to say, else its state.
        let state = role::state(r.level);
        let fill = if state == role::QUIET { calm } else { on_bar(state, dark) };
        pieces.push(Piece::Tile { letters: r.letters, fraction: r.fraction, fill });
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
    Look { pieces, paused, faint_from, dark, ink: calm }
}

/// Draws a look, at 1x and 2x.
pub fn image(look: &Look) -> Retained<NSImage> {
    let ink = look.ink;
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
    // The menu bar's 22 points leave room for letters smaller than any Geist class: bold, the
    // one place Loop steps outside the type scale.
    let typo = Typo { size: 7.0, line: 7.0, weight: 700, ..Typo::LABEL_12 };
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

/// The app icon's link, `MARK_W` points across. This context's y grows upwards.
fn draw_mark(p: &Painter, x: f64, line: Color) {
    let (cx, cy) = (x + MARK_W / 2.0, HEIGHT / 2.0);
    let outlines = mark::outlines();
    let scale = MARK_W / 2.0 / mark::half_width(&outlines);
    let place = |(x, y): (f64, f64)| Point::new(cx + (x - mark::CENTRE) * scale, cy - (y - mark::CENTRE) * scale);
    let path = Path::new();
    for outline in outlines.iter().filter(|o| !o.is_empty()) {
        path.move_to(place(outline[0]));
        for &corner in &outline[1..] {
            path.line_to(place(corner));
        }
        path.close();
    }
    path.even_odd();
    p.fill(&path, line);
}
