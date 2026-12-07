//! A big figure set in pieces, its number and its unit, and its width.

use crate::ui::widgets::*;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, baseline};
use crate::ui::theme::{text, Color};

/// A figure: each number in FIGURE with its unit after it in META, as pairs of the two.
pub type Figure = Vec<(String, String)>;

/// A number and its unit from a formatted reading such as "12.0 W", "30°C" or "<1 KB/s".
pub fn split_unit(reading: &str) -> (String, String) {
    let at = reading.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '\u{2212}' | '-' | '<'))).unwrap_or(reading.len());
    (reading[..at].trim().to_string(), reading[at..].trim().to_string())
}

/// How wide `figure` draws.
pub fn figure_width(ui: &Ui, figure: &Figure) -> f64 {
    let parts: Vec<f64> = figure.iter().map(|(n, u)| write_width(ui, text::FIGURE, n) + if u.is_empty() { 0.0 } else { 3.0 + write_width(ui, text::META, u) }).collect();
    parts.iter().sum::<f64>() + 6.0 * figure.len().saturating_sub(1) as f64
}

/// Draws `figure` with the top of its 28 point line at y, from x. Returns its width.
pub fn draw_figure(ui: &Ui, figure: &Figure, ink: Color, x: f64, y: f64) -> f64 {
    let lift = baseline(text::FIGURE.typo) - baseline(text::META.typo);
    let mut cx = x;
    for (i, (n, u)) in figure.iter().enumerate() {
        if i > 0 {
            cx += 6.0;
        }
        cx += write(ui, text::FIGURE.ink(ink), n, Rect::new(cx, y, 200.0, 28.0), Align::Left);
        if !u.is_empty() {
            cx += 3.0 + write(ui, text::META, u, Rect::new(cx + 3.0, y + lift, 240.0, 16.0), Align::Left);
        }
    }
    cx - x
}
