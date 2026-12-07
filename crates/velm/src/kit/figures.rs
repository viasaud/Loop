//! A big figure set in pieces, its number and its unit, and its width.

use crate::ui::widgets::*;
use crate::ui::ctx::Ui;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, baseline};
use crate::ui::theme::{palette, text, Color};

/// A figure: each number in FIGURE with its unit after it in META, as pairs of the two.
pub type Figure = Vec<(String, String)>;

/// A number and its unit from a formatted reading such as "12.0 W", "30°C" or "<1 KB/s".
pub fn split_unit(reading: &str) -> (String, String) {
    let at = reading.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '\u{2212}' | '-' | '<'))).unwrap_or(reading.len());
    (reading[..at].trim().to_string(), reading[at..].trim().to_string())
}

/// A reading as a figure's piece: its number and its unit, or words alone ("—", "Off") set as
/// the number.
pub fn split_reading(reading: &str) -> (String, String) {
    match split_unit(reading) {
        (n, _) if n.is_empty() => (reading.to_string(), String::new()),
        split => split,
    }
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

/// A battery drawn 52 by 26, its inside filled `fraction` of the way in gray 6. At x, y.
pub fn battery_glyph(ui: &Ui, x: f64, y: f64, fraction: f64) {
    ui.p.stroke_round(Rect::new(x + 1.6, y + 4.6, 42.8, 16.8), 3.4, palette::GRAY_8, 1.2);
    ui.p.fill_round(Rect::new(x + 4.0, y + 7.0, 37.0 * fraction.clamp(0.0, 1.0), 12.0), 2.0, palette::GRAY_6);
    ui.p.line(Point::new(x + 48.0, y + 10.0), Point::new(x + 48.0, y + 16.0), palette::GRAY_8, 2.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_with_no_number_is_set_whole() {
        assert_eq!(split_reading("12.72 GB"), ("12.72".to_string(), "GB".to_string()));
        assert_eq!(split_reading("2.52×"), ("2.52".to_string(), "×".to_string()));
        assert_eq!(split_reading("—"), ("—".to_string(), String::new()));
        assert_eq!(split_reading("Off"), ("Off".to_string(), String::new()));
    }
}
