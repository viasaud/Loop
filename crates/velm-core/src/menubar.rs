//! The arithmetic behind the menu bar item, kept apart from the drawing so it can be tested.

/// The height of one bar in the mini CPU graph.
///
/// The scale is a square root: a Mac spends most of its life under 15%, where a straight scale
/// would draw every bar the same stub. Here 4% is a fifth of the height, 25% is half and 100% is
/// all of it, and nothing is ever shorter than a visible point.
pub fn bar_height(fraction: f64, full: f64) -> f64 {
    let clamped = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    (clamped.sqrt() * full).round().max(1.0)
}

/// The graph's bars from recent readings: `count` bars, each the busiest of `per_bar` readings,
/// newest last, with empty bars on the left until there are enough readings.
pub fn bars(values: &[f64], count: usize, per_bar: usize) -> Vec<f64> {
    let size = per_bar.max(1);
    let mut peaks: Vec<f64> = Vec::new();
    let mut index = values.len();
    while index > 0 && peaks.len() < count {
        let from = index.saturating_sub(size);
        let slice = &values[from..index];
        peaks.insert(0, slice.iter().copied().fold(slice[0], f64::max));
        index = from;
    }
    let mut out = vec![0.0; count.saturating_sub(peaks.len())];
    out.extend(peaks);
    out
}

/// How many readings go into each bar so the graph always spans a minute, whatever the
/// update interval.
pub fn readings_per_bar(interval: f64, count: usize) -> usize {
    ((60.0 / count.max(1) as f64 / interval.max(0.5)).round() as usize).max(1)
}
