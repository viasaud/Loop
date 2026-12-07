//! Charts: time series with a hover readout, and the stepped lines of an app's open row, with the
//! zones that colour a reading by how high it runs.

use super::num::fl;
use super::ctx::{id, Ui};
use super::geom::{Point, Rect};
use super::paint::{Align, Path, Truncate};
use super::theme::{palette, material, role, Color, Typo};
use velm_core::history::TimedValue;
use velm_core::models::ThermalLevel;
use velm_core::sys;

/// The strength of the wash under a line, at its top: firmer than a gray line's tint would be,
/// because a hue at the same alpha all but vanishes into a dark page.
pub const WASH: f64 = 0.2;

/// An axis's figures and a chart's series names: Geist's smallest label.
pub(crate) const AXIS: Typo = Typo::LABEL_12;

/// Which zone a value falls in: the last whose start it has reached.
pub fn zone_of(zones: &[(f64, Color)], value: f64) -> usize {
    zones.iter().rposition(|z| value >= z.0).unwrap_or(0)
}

pub fn zone_color(zones: &[(f64, Color)], value: f64) -> Color {
    zones.get(zone_of(zones, value)).map_or(palette::GRAY_8, |z| z.1)
}

/// Rounds up to 1, 2 or 5 times a power of `base` so axis labels read cleanly.
pub fn nice_ceiling(value: f64, base: f64) -> f64 {
    if !(value > 0.0 && value.is_finite()) {
        return 1.0;
    }
    let exponent = (value.ln() / base.ln()).floor();
    let magnitude = base.powf(exponent);
    let fraction = value / magnitude;
    let steps: &[f64] = if base.total_cmp(&1024.0).is_eq() {
        &[1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0, 128.0, 192.0, 256.0, 384.0, 512.0, 768.0, 1024.0]
    } else {
        &[1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
    };
    steps.iter().copied().find(|&s| fraction <= s).unwrap_or(base) * magnitude
}

/// When a reading was taken: seconds on the short ranges; the date (2026-11-30) too when it was
/// not today.
pub fn time_label(date: f64, window: f64) -> String {
    let time = velm_core::time::format(date, if window > 3600.0 { "%H:%M" } else { "%H:%M:%S" });
    if velm_core::time::same_day(date, sys::now()) {
        return time;
    }
    format!("{} {time}", velm_core::time::format(date, "%Y-%m-%d"))
}

/// How long a line can go without a reading before the time between is a gap rather than one
/// reading holding: three and a half of its usual steps, and never under 150 seconds.
pub fn gap_after(points: &[TimedValue]) -> f64 {
    (median_spacing(points).unwrap_or(0.0) * 3.5).max(150.0)
}

/// The average of a line over time, and the area under it. A stretch with no readings counts
/// for nothing rather than being bridged.
pub fn time_weighted(points: &[TimedValue]) -> Option<(f64, f64)> {
    if points.len() <= 1 {
        return points.first().map(|p| (p.value, 0.0));
    }
    let gap = (median_spacing(points)? * 3.5).max(150.0);
    let (mut area, mut covered) = (0.0, 0.0);
    for (from, to) in points.iter().zip(points.iter().skip(1)) {
        let span = to.date - from.date;
        if span <= 0.0 || span > gap {
            continue;
        }
        area += f64::midpoint(from.value, to.value) * span;
        covered += span;
    }
    if covered > 0.0 { Some((area / covered, area)) } else { None }
}

/// The temperature axis: room temperature at the bottom and round numbers in the unit in use.
pub fn temperature_bounds(fahrenheit: bool, peak: Option<f64>) -> (f64, f64) {
    if fahrenheit {
        let high = peak.unwrap_or(0.0) * 9.0 / 5.0 + 32.0;
        let top = (((high + 10.0) / 20.0).ceil() * 20.0).clamp(100.0, 260.0);
        return ((60.0 - 32.0) * 5.0 / 9.0, (top - 32.0) * 5.0 / 9.0);
    }
    (20.0, (((peak.unwrap_or(0.0) + 5.0) / 10.0).ceil() * 10.0).clamp(40.0, 120.0))
}

/// The middle spacing between readings, or None for fewer than two.
fn median_spacing(points: &[TimedValue]) -> Option<f64> {
    let mut spacings: Vec<f64> = points.iter().zip(points.iter().skip(1)).map(|(from, to)| to.date - from.date).collect();
    spacings.sort_by(f64::total_cmp);
    spacings.get(spacings.len() / 2).copied()
}

/// Scale bounds for a sparkline: the range this window of readings would be drawn over alone.
pub fn spark_target(values: &[f64], min_span: f64) -> Option<(f64, f64)> {
    if values.len() <= 1 {
        return None;
    }
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (high - low).max(min_span);
    let middle = f64::midpoint(high, low);
    let bottom = (middle - span * 0.7).max(0.0);
    Some((bottom, bottom + span * 1.4))
}

/// The next range to draw over, given the one drawn last: snaps out when a reading would leave
/// the frame, otherwise eases a fifth of the way per reading.
pub fn spark_settle(current: Option<(f64, f64)>, target: (f64, f64), low: f64, high: f64) -> (f64, f64) {
    let Some((bottom, top)) = current else { return target };
    let margin = (top - bottom) * 0.08;
    if high > top - margin || low < bottom + margin {
        return target;
    }
    (bottom + (target.0 - bottom) * 0.2, top + (target.1 - top) * 0.2)
}

pub fn settled_bounds(ui: &mut Ui, key: u64, values: &[f64], min_span: f64) -> Option<(f64, f64)> {
    let target = spark_target(values, min_span)?;
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let current = ui.state.bounds.get(&key).copied();
    let next = if ui.dry() { current.unwrap_or(target) } else { spark_settle(current, target, low, high) };
    if !ui.dry() {
        ui.state.bounds.insert(key, next);
    }
    Some(next)
}

/// A load's zones from the bottom up as shares of `full`: the healthy colour (`normal`), a warning
/// from 60% and an error from 90%.
pub fn load_zones(normal: Color, full: f64) -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, normal), (0.6 * full, role::WARNING), (0.9 * full, role::ERROR)]
}

/// A load's colour at a share, in the healthy colour until a threshold: its line, its meter's lit
/// ticks and its dot.
pub fn load_color(normal: Color, fraction: f64) -> Color {
    zone_color(&load_zones(normal, 1.0), fraction)
}

/// A temperature's zones from the bottom up, in °C: a condition, so healthy mint while the chip
/// is comfortable, a warning from 70, an error as it nears the point where macOS starts holding
/// it back.
pub fn heat_zones() -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, role::HEALTHY), (70.0, role::WARNING), (95.0, role::ERROR)]
}

/// A temperature's colour: its line, its meter's lit ticks and its dot.
pub fn heat_color(celsius: f64) -> Color {
    zone_color(&heat_zones(), celsius)
}

/// The sensors page's dot: the hotter of what the sensors read and what macOS says of it, so a
/// Mac being held back never shows calm, and the dot always matches a colour of the line.
pub fn sensors_dot(celsius: f64, thermal: ThermalLevel) -> Color {
    let zones = heat_zones();
    let by_heat = if celsius.is_nan() { 0 } else { zone_of(&zones, celsius) };
    // macOS's word as the zone it matches: fair a warning, serious or critical an error.
    let by_state = match thermal {
        ThermalLevel::Nominal => 0,
        ThermalLevel::Fair => 1,
        ThermalLevel::Serious | ThermalLevel::Critical => 2,
    };
    zones.get(by_heat.max(by_state)).or(zones.last()).map_or(role::HEALTHY, |zone| zone.1)
}

/// The charge's zones from empty up: a condition, so an error under 10%, a warning under 20%,
/// healthy mint above.
pub fn charge_zones() -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, role::ERROR), (0.10, role::WARNING), (0.20, role::HEALTHY)]
}

/// The charge's colour: its line, its dot and the menu bar's gauge.
pub fn charge_color(percent: f64) -> Color {
    zone_color(&charge_zones(), percent / 100.0)
}

/// A stepped line over the last readings, with a marker at the latest carrying its figure and a
/// dashed guide running on from it.
pub fn step_chart(ui: &mut Ui, key: &str, values: &[f64], label: &str, hue: Color, full: f64, min_span: f64, slots: usize, r: Rect) {
    let values: Vec<f64> = values.iter().rev().take(slots).rev().copied().collect();
    let bounds = settled_bounds(ui, id(key), &values, min_span);
    if ui.dry() {
        return;
    }
    let _whole = crate::ui::guides::note_whole(r, "step chart");
    let label_h = 20.0;
    let plot_top = r.y + label_h + 4.0;
    let plot_h = (r.max_y() - plot_top - 1.0).max(1.0);
    let marker_x = r.x + (r.w * 0.86).round();
    let step = (marker_x - r.x) / fl(slots.max(2) - 1);
    let fy = |v: f64| match bounds {
        Some((b, t)) => (plot_top + plot_h - (v - b) / (t - b).max(f64::EPSILON) * plot_h).round() + 0.5,
        None => plot_top + plot_h,
    };
    ui.p.hline(r.x, r.max_y() - 1.0, r.w, material::DIVIDER);
    let last_y = values.last().map_or(plot_top + plot_h, |v| fy(*v));
    if values.len() > 1 {
        let origin = marker_x - fl(values.len() - 1) * step;
        for (at, (&before, &after)) in values.iter().zip(values.iter().skip(1)).enumerate() {
            let (x0, x1) = (origin + fl(at) * step, origin + fl(at + 1) * step);
            let (held, next) = (fy(before), fy(after));
            let ink = load_color(hue, before / full);
            ui.p.fill_gradient(&Path::rect(Rect::new(x0, held, x1 - x0, r.max_y() - held)), ink.alpha(WASH), ink.alpha(0.0), plot_top, r.max_y());
            ui.p.line(Point::new(x0, held), Point::new(x1, held), ink, 1.5);
            ui.p.line(Point::new(x1, held), Point::new(x1, next), load_color(hue, before.max(after) / full), 1.5);
        }
    }
    let guide = Path::new();
    guide.move_to(Point::new(marker_x, last_y));
    guide.line_to(Point::new(r.max_x(), last_y));
    ui.p.stroke_dashed(&guide, palette::GRAY_6, 1.0, &[2.0, 3.0]);
    ui.p.vline(marker_x, r.y + label_h, r.h - label_h, palette::GRAY_7);
    let lw = ui.p.text_width(label, AXIS.strong());
    let lx = (marker_x - lw / 2.0).clamp(r.x, r.max_x() - lw);
    ui.p.text_in(label, AXIS.strong(), palette::GRAY_10, Rect::new(lx, r.y, lw + 2.0, label_h), Align::Left, Truncate::Tail);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones() -> Vec<(f64, Color)> {
        vec![(f64::NEG_INFINITY, Color::rgba(0.0, 1.0, 0.0, 1.0)), (0.6, Color::rgba(1.0, 1.0, 0.0, 1.0)), (0.75, Color::rgba(1.0, 0.5, 0.0, 1.0)), (0.9, Color::rgba(1.0, 0.0, 0.0, 1.0))]
    }

    #[test]
    fn values_fall_in_their_zone() {
        let z = zones();
        assert_eq!(zone_of(&z, 0.0), 0);
        assert_eq!(zone_of(&z, 0.59), 0);
        assert_eq!(zone_of(&z, 0.6), 1);
        assert_eq!(zone_of(&z, 0.8), 2);
        assert_eq!(zone_of(&z, 0.98), 3);
        assert_eq!(zone_of(&z, -1.0), 0);
    }

    /// Mint while the chip is comfortable, yellow from 70 °C, red from 95 °C, at exactly those
    /// figures.
    #[test]
    fn heat_takes_its_state_colour_at_its_thresholds() {
        assert_eq!(heat_color(69.99), role::HEALTHY);
        assert_eq!(heat_color(70.0), role::WARNING);
        assert_eq!(heat_color(94.99), role::WARNING);
        assert_eq!(heat_color(95.0), role::ERROR);
        assert_eq!(heat_color(-5.0), role::HEALTHY);
    }

    /// The dot is the worse of the heat and macOS's word for it, so a Mac being held back never
    /// shows calm; with no reading it is macOS's word alone.
    #[test]
    fn the_dot_is_the_worse_of_heat_and_state() {
        assert_eq!(sensors_dot(50.0, ThermalLevel::Nominal), role::HEALTHY);
        assert_eq!(sensors_dot(50.0, ThermalLevel::Fair), role::WARNING);
        assert_eq!(sensors_dot(50.0, ThermalLevel::Serious), role::ERROR);
        assert_eq!(sensors_dot(50.0, ThermalLevel::Critical), role::ERROR);
        assert_eq!(sensors_dot(80.0, ThermalLevel::Nominal), role::WARNING);
        assert_eq!(sensors_dot(99.0, ThermalLevel::Fair), role::ERROR);
        assert_eq!(sensors_dot(f64::NAN, ThermalLevel::Nominal), role::HEALTHY);
        assert_eq!(sensors_dot(f64::NAN, ThermalLevel::Serious), role::ERROR);
    }

    #[test]
    fn charge_colours_follow_the_level() {
        assert_eq!(charge_color(4.0), role::ERROR);
        assert_eq!(charge_color(10.0), role::WARNING);
        assert_eq!(charge_color(19.0), role::WARNING);
        assert_eq!(charge_color(20.0), role::HEALTHY);
        assert_eq!(charge_color(100.0), role::HEALTHY);
    }
}
