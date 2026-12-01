//! Charts: time series with a hover readout, sparklines, stepped lines and segmented bars.

use super::ctx::{id, Ui};
use super::geom::{Point, Rect};
use super::paint::{line_height, Align, Path, Truncate};
use super::theme::{shade, Color, Typo};
use velm_core::history::TimedValue;
use velm_core::{format as fmt, sys};

#[derive(Clone)]
pub struct Series {
    pub name: String,
    pub color: Color,
    pub points: Vec<TimedValue>,
    /// An unfilled series is drawn as a line only.
    pub filled: bool,
}

impl Series {
    pub fn new(name: &str, color: Color, points: Vec<TimedValue>) -> Series {
        Series { name: name.into(), color, points, filled: true }
    }
}

#[derive(Clone, Copy)]
pub enum Scale {
    /// A fixed top, e.g. 1 for a percentage that should always read against 100%.
    Fixed(f64),
    /// Grows to fit the data: never below `floor`, never above `cap`, rounded up to a tidy number.
    Auto { floor: f64, cap: f64 },
}

/// What a chart holds still while the pointer is over it.
#[derive(Clone, Default)]
pub struct Hold {
    pub end: f64,
    pub series: Vec<Series>,
    pub top: f64,
    pub legend: Option<Vec<String>>,
    pub window: f64,
}

pub struct TimeChart<'a> {
    pub key: &'a str,
    pub series: Vec<Series>,
    /// Seconds of history the plot spans, ending at `end`.
    pub window: f64,
    pub end: f64,
    pub scale: Scale,
    /// The value at the bottom of the plot.
    pub baseline: f64,
    /// Two series either side of a centre line: the first above it, the second below.
    pub mirrored: bool,
    /// Byte-style quantities pick axis steps on powers of 1024.
    pub binary: bool,
    pub format: &'a dyn Fn(f64) -> String,
    /// Values to show in the legend instead of each series' own latest, when they must add up.
    pub legend: Option<Vec<String>>,
    pub empty_text: &'a str,
    /// Said over the plot when every reading in view sits on the floor, so a resting line is
    /// not taken for a missing one. Empty says nothing.
    pub quiet_text: &'a str,
    pub height: f64,
    /// Just the line: no legend row, no axis labels but the top one, no time labels. What is
    /// under the pointer is handed back by `render` for the page to show.
    pub bare: bool,
    /// Each reading holds level until the next, corners softly rounded, as the Overview draws
    /// its lines.
    pub stepped: bool,
    /// Colours by value, from the bottom up: (the value a colour starts at, the colour). When
    /// set, each stretch of the line takes the colour of its own reading, so only the part of
    /// the line that ran high turns red.
    pub zones: Vec<(f64, Color)>,
    /// Lines drawn over one another: every series after the first is filled solidly, so its
    /// area reads apart from the one behind it.
    pub layered: bool,
}

fn percent_format(v: f64) -> String {
    fmt::percent(v)
}

impl<'a> TimeChart<'a> {
    pub fn new(key: &'a str, series: Vec<Series>, window: f64, end: f64) -> TimeChart<'a> {
        TimeChart {
            key,
            series,
            window,
            end,
            scale: Scale::Auto { floor: 0.2, cap: 1.0 },
            baseline: 0.0,
            mirrored: false,
            binary: false,
            format: &percent_format,
            legend: None,
            empty_text: "No readings yet",
            quiet_text: "",
            height: 170.0,
            bare: false,
            stepped: false,
            zones: Vec::new(),
            layered: false,
        }
    }
}

/// Which zone a value falls in: the last whose start it has reached.
pub fn zone_of(zones: &[(f64, Color)], value: f64) -> usize {
    zones.iter().rposition(|z| value >= z.0).unwrap_or(0)
}

pub fn zone_color(zones: &[(f64, Color)], value: f64) -> Color {
    zones.get(zone_of(zones, value)).map_or(shade::TEXT3, |z| z.1)
}

/// A line split into stretches of one zone each, as (left, right, zone) across the page. The
/// reading at `xs[i]` holds until `xs[i + 1]` (the last until `right`). Where the zone changes,
/// the edge between belongs to the higher zone, so a spike is drawn whole in its own colour.
pub fn zone_runs(xs: &[f64], zones: &[usize], left: f64, right: f64) -> Vec<(f64, f64, usize)> {
    let mut runs: Vec<(f64, f64, usize)> = Vec::new();
    for (i, &z) in zones.iter().enumerate() {
        match runs.last_mut() {
            Some(last) if last.2 == z => {}
            Some(last) => {
                let edge = if z > last.2 { xs[i] - 2.0 } else { xs[i] + 2.0 };
                last.1 = edge;
                runs.push((edge, right, z));
            }
            None => runs.push((left, right, z)),
        }
    }
    runs
}

/// Rounds up to 1, 2 or 5 times a power of `base` so axis labels read cleanly.
pub fn nice_ceiling(value: f64, base: f64) -> f64 {
    if !(value > 0.0 && value.is_finite()) {
        return 1.0;
    }
    let exponent = (value.ln() / base.ln()).floor();
    let magnitude = base.powf(exponent);
    let fraction = value / magnitude;
    let steps: &[f64] = if base == 1024.0 {
        &[1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0, 128.0, 192.0, 256.0, 384.0, 512.0, 768.0, 1024.0]
    } else {
        &[1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
    };
    steps.iter().copied().find(|&s| fraction <= s).unwrap_or(base) * magnitude
}

/// Axis ticks are round numbers, so they are written round.
pub fn axis_label(text: &str, is_zero: bool) -> String {
    if is_zero {
        return "0".into();
    }
    let end = text.char_indices().find(|(_, c)| !(c.is_numeric() || *c == '.' || *c == '−' || *c == '-')).map_or(text.len(), |(i, _)| i);
    let mut number = text[..end].to_string();
    if !number.contains('.') {
        return text.into();
    }
    while number.ends_with('0') {
        number.pop();
    }
    if number.ends_with('.') {
        number.pop();
    }
    format!("{}{}", number, &text[end..])
}

/// How many equal parts to split the time axis into so every label is a round number.
pub fn divisions(window: f64) -> usize {
    if window >= 360.0 * 86400.0 {
        return 4;
    }
    let round = [
        5.0, 10.0, 15.0, 20.0, 30.0, 60.0, 120.0, 180.0, 300.0, 600.0, 900.0, 1200.0, 1800.0, 3600.0, 7200.0, 10800.0, 14400.0,
        21600.0, 43200.0, 86400.0, 2.0 * 86400.0, 5.0 * 86400.0, 10.0 * 86400.0, 30.0 * 86400.0,
    ];
    for count in [4usize, 5, 3, 6, 7] {
        if round.contains(&(window / count as f64)) {
            return count;
        }
    }
    2
}

/// A length of time as an axis label, in the unit its whole axis is counted in.
pub fn span(raw: f64, window: f64) -> String {
    let seconds = raw.round();
    if window >= 360.0 * 86400.0 {
        return format!("{}mo", (seconds / (window / 12.0)).round() as i64);
    }
    if window > 0.0 {
        let step = window / divisions(window) as f64;
        if step < 60.0 {
            return format!("{}s", seconds as i64);
        }
        if step < 3600.0 {
            return format!("{}m", (seconds / 60.0).round() as i64);
        }
        if step < 86400.0 {
            return format!("{}h", (seconds / 3600.0).round() as i64);
        }
        return format!("{}d", (seconds / 86400.0).round() as i64);
    }
    let unit = |v: f64, u: &str| if v == v.round() { format!("{}{u}", v as i64) } else { format!("{:.1}{u}", v) };
    if seconds >= 86400.0 {
        return unit(seconds / 86400.0, "d");
    }
    if seconds >= 3600.0 {
        return unit(seconds / 3600.0, "h");
    }
    if seconds >= 60.0 {
        return unit(seconds / 60.0, "m");
    }
    format!("{}s", seconds as i64)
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

/// The average of a line over time, and the area under it. A stretch with no readings counts
/// for nothing rather than being bridged.
pub fn time_weighted(points: &[TimedValue]) -> Option<(f64, f64)> {
    if points.len() <= 1 {
        return points.first().map(|p| (p.value, 0.0));
    }
    let mut spacings: Vec<f64> = points.windows(2).map(|w| w[1].date - w[0].date).collect();
    spacings.sort_by(f64::total_cmp);
    let median = spacings[spacings.len() / 2];
    let gap = (median * 3.5).max(150.0);
    let (mut area, mut covered) = (0.0, 0.0);
    for w in points.windows(2) {
        let s = w[1].date - w[0].date;
        if s <= 0.0 || s > gap {
            continue;
        }
        area += (w[0].value + w[1].value) / 2.0 * s;
        covered += s;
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

/// The key beside a series' name: a dot for one drawn filled, a short stroke for a bare line.
pub fn series_key(ui: &Ui, color: Color, filled: bool, x: f64, cy: f64) -> f64 {
    if filled {
        ui.p.circle(Point::new(x + 3.0, cy), 3.0, color);
        6.0
    } else {
        ui.p.fill_round(Rect::new(x, cy - 1.0, 10.0, 2.0), 1.0, color);
        10.0
    }
}

struct Reading {
    x: f64,
    date: f64,
    values: Vec<f64>,
}

impl TimeChart<'_> {
    /// A series' colour at a value: its zone's, when the chart has zones.
    fn ink(&self, _index: usize, s: &Series, value: f64) -> Color {
        if self.zones.is_empty() { s.color } else { zone_color(&self.zones, value) }
    }

    fn top_value(&self, series: &[Series]) -> f64 {
        match self.scale {
            Scale::Fixed(t) => t,
            Scale::Auto { floor, cap } => {
                let maximum = series.iter().flat_map(|s| &s.points).map(|p| p.value).fold(floor, f64::max);
                cap.min(nice_ceiling(maximum, if self.binary { 1024.0 } else { 10.0 }))
            }
        }
    }

    fn gap_threshold(&self, series: &[Series]) -> f64 {
        let mut spacings: Vec<f64> = series.first().map(|s| s.points.windows(2).map(|w| w[1].date - w[0].date).collect()).unwrap_or_default();
        spacings.sort_by(f64::total_cmp);
        let median = spacings.get(spacings.len() / 2).copied().unwrap_or(2.0);
        // Saved minutes, which fill in before the live readings, are a minute apart: no range
        // breaks its line between them.
        (median * 3.5).max(self.window / 40.0).max(if self.window >= 300.0 { 150.0 } else { 65.0 })
    }

    /// Draws the chart and returns the height used, with the reading under the pointer: its
    /// time and each series' value.
    pub fn render(&self, ui: &mut Ui, x: f64, y: f64, w: f64) -> (f64, Option<(f64, Vec<f64>)>) {
        let bare = self.bare;
        let caption_h = line_height(Typo::CAPTION);
        let (legend_h, legend_gap) = if bare { (0.0, 0.0) } else { (14.0, 10.0) };
        let total = legend_h + legend_gap + self.height;
        if ui.dry() {
            return (total, None);
        }
        let (gutter, footer, top_pad) = if bare { (0.0, 0.0, caption_h + 6.0) } else { (58.0, 18.0, 4.0) };
        let area = Rect::new(x, y + legend_h + legend_gap, w, self.height);
        // A marker is ringed in whatever it sits on: the page for a bare chart, else a card.
        let halo = if bare { shade::BASE } else { shade::CARD };
        let plot = Rect::new(area.x, area.y + top_pad, (area.w - gutter).max(1.0), (area.h - footer - top_pad).max(1.0));
        let key = id(self.key);
        let hovering = ui.hovered(area);

        // While the pointer is over it, the chart holds still.
        if !hovering {
            ui.state.charts.remove(&key);
        }
        let held = ui.state.charts.get(&key).filter(|h| h.window == self.window).cloned();
        let series: Vec<Series> = held.as_ref().map(|h| h.series.clone()).unwrap_or_else(|| self.series.clone());
        let top = held.as_ref().map(|h| h.top).unwrap_or_else(|| self.top_value(&series));
        let end = held.as_ref().map(|h| h.end).unwrap_or(self.end);
        let legend_values = if held.is_some() { held.as_ref().and_then(|h| h.legend.clone()) } else { self.legend.clone() };
        let start = end - self.window;
        let threshold = self.gap_threshold(&series);
        let fx = |date: f64| plot.x + (date - start) / self.window * plot.w;
        let baseline = self.baseline;
        let mirrored = self.mirrored;
        let fy = |value: f64, index: usize| {
            let span = (top - baseline).max(f64::MIN_POSITIVE);
            let f = ((value - baseline) / span).clamp(0.0, 1.0);
            if !mirrored {
                plot.max_y() - f * plot.h
            } else if index == 0 {
                plot.mid_y() - f * plot.h / 2.0
            } else {
                plot.mid_y() + f * plot.h / 2.0
            }
        };

        // What is under the pointer.
        let reading = ui.mouse.filter(|_| hovering).and_then(|m| {
            let reference = &series.first()?.points;
            if reference.is_empty() || m.x > plot.max_x() + 6.0 {
                return None;
            }
            let target = start + (m.x - plot.x) / plot.w * self.window;
            // Off either end of the line there is nothing to read, however near a reading is.
            let mut spacings: Vec<f64> = reference.windows(2).map(|w| w[1].date - w[0].date).collect();
            spacings.sort_by(f64::total_cmp);
            let slack = spacings.get(spacings.len() / 2).copied().unwrap_or(0.0).max(self.window / plot.w * 6.0);
            if target < reference[0].date - slack || target > reference[reference.len() - 1].date + slack {
                return None;
            }
            let (best, distance) = reference
                .iter()
                .enumerate()
                .map(|(i, p)| (i, (p.date - target).abs()))
                .min_by(|a, b| a.1.total_cmp(&b.1))?;
            if distance > threshold {
                return None;
            }
            let date = reference[best].date;
            let values = series
                .iter()
                .map(|s| {
                    if best < s.points.len() && s.points[best].date == date {
                        s.points[best].value
                    } else {
                        s.points.iter().min_by(|a, b| (a.date - date).abs().total_cmp(&(b.date - date).abs())).map_or(0.0, |p| p.value)
                    }
                })
                .collect();
            Some(Reading { x: fx(date), date, values })
        });
        if reading.is_some() && held.is_none() {
            ui.state.charts.insert(
                key,
                Hold { end: self.end, series: self.series.clone(), top, legend: self.legend.clone(), window: self.window },
            );
        }

        // The row above the plot: the key at rest, the reading under the pointer while pointing.
        let ly = y + legend_h / 2.0;
        let ty = y + (legend_h - caption_h) / 2.0;
        if bare {
            // No row above a bare plot.
        } else if let Some(r) = &reading {
            let mut cx = x;
            cx += ui.p.text(&time_label(r.date, self.window), Typo::CAPTION, shade::TEXT2, cx, ty) + 14.0;
            for (i, s) in series.iter().enumerate() {
                cx += series_key(ui, s.color, s.filled || self.mirrored, cx, ly) + 6.0;
                cx += ui.p.text(&s.name, Typo::CAPTION, shade::TEXT2, cx, ty) + 6.0;
                cx += ui.p.text(&(self.format)(r.values[i]), Typo::CAPTION_STRONG, shade::TEXT, cx, ty) + 14.0;
            }
        } else if !self.mirrored && (series.len() > 1 || legend_values.is_some()) {
            let mut cx = x;
            for (i, s) in series.iter().enumerate() {
                cx += series_key(ui, s.color, s.filled, cx, ly) + 6.0;
                cx += ui.p.text(&s.name, Typo::CAPTION, shade::TEXT2, cx, ty) + 6.0;
                let v = legend_values.as_ref().and_then(|l| l.get(i).cloned()).or_else(|| s.points.last().map(|p| (self.format)(p.value)));
                if let Some(v) = v {
                    cx += ui.p.text(&v, Typo::CAPTION_STRONG, shade::TEXT, cx, ty);
                }
                cx += 14.0;
            }
        }

        // Bare: the floor, and the top with its figure sitting on it at the right.
        if bare {
            let base_y = (if self.mirrored { plot.mid_y() } else { plot.max_y() }).round() + 0.5;
            ui.p.hline(plot.x, base_y - 0.5, plot.w, shade::LINE);
            let top_y = plot.y.round() + 0.5;
            let path = Path::new();
            path.move_to(Point::new(plot.x, top_y));
            path.line_to(Point::new(plot.max_x(), top_y));
            ui.p.stroke_dashed(&path, shade::LINE, 1.0, &[2.0, 4.0]);
            // Two halves: the bottom edge is as far below as the top is above.
            if self.mirrored {
                let bottom_y = plot.max_y().round() - 0.5;
                let path = Path::new();
                path.move_to(Point::new(plot.x, bottom_y));
                path.line_to(Point::new(plot.max_x(), bottom_y));
                ui.p.stroke_dashed(&path, shade::LINE, 1.0, &[2.0, 4.0]);
            }
            let label = axis_label(&(self.format)(top), top == 0.0);
            let lw = ui.p.text_width(&label, Typo::CAPTION);
            ui.p.text(&label, Typo::CAPTION, shade::TEXT3, plot.max_x() - lw, top_y - caption_h - 3.0);
            // Lines drawn over one another: which is which, on the left of the same row, the
            // last drawn (the one in front) first.
            if !self.mirrored && series.len() > 1 {
                let ly = top_y - caption_h - 3.0;
                let mut kx = plot.x;
                for (i, s) in series.iter().enumerate().rev() {
                    let color = s.points.last().map_or(s.color, |p| self.ink(i, s, p.value));
                    kx += series_key(ui, color, true, kx, ly + caption_h / 2.0) + 6.0;
                    kx += ui.p.text(&s.name, Typo::CAPTION, shade::TEXT2, kx, ly) + 16.0;
                }
            }
        }
        // Three rules, each labelled: the floor, the middle and the top.
        for step in (0..=2).filter(|_| !bare) {
            let f = step as f64 / 2.0;
            let line_y = (plot.max_y() - f * plot.h).round() + 0.5;
            let is_base = if self.mirrored { step == 1 } else { step == 0 };
            let path = Path::new();
            path.move_to(Point::new(plot.x, line_y));
            path.line_to(Point::new(plot.max_x(), line_y));
            if is_base {
                ui.p.stroke(&path, shade::LINE_STRONG, 1.0);
            } else {
                ui.p.stroke_dashed(&path, shade::LINE, 1.0, &[2.0, 3.0]);
            }
            let value = if self.mirrored {
                if step == 1 { 0.0 } else { top }
            } else {
                self.baseline + (top - self.baseline) * f
            };
            let label = axis_label(&(self.format)(value), value == 0.0);
            let lw = ui.p.text_width(&label, Typo::CAPTION);
            ui.p.text(&label, Typo::CAPTION, shade::TEXT3, x + w - lw, line_y - caption_h / 2.0);
        }

        // Time labels on divisions that land on round times.
        let divisions = divisions(self.window);
        for step in (0..=divisions).filter(|_| !bare) {
            let f = step as f64 / divisions as f64;
            let label = if step == divisions {
                if held.is_some() { velm_core::time::format(end, "%H:%M:%S") } else { "now".into() }
            } else {
                format!("−{}", span(self.window * (1.0 - f), self.window))
            };
            let lw = ui.p.text_width(&label, Typo::CAPTION);
            let lx = plot.x + f * plot.w;
            let lx = if step == 0 {
                lx
            } else if step == divisions {
                lx - lw
            } else {
                lx - lw / 2.0
            };
            ui.p.text(&label, Typo::CAPTION, shade::TEXT3, lx, plot.max_y() + 5.0);
        }

        if series.iter().all(|s| s.points.is_empty()) {
            ui.p.text_in(self.empty_text, Typo::BODY, shade::TEXT3, plot, Align::Center, Truncate::Tail);
        } else if !self.quiet_text.is_empty() && series.iter().flat_map(|s| &s.points).all(|p| p.value - self.baseline <= (top - self.baseline) * 0.01) {
            // Said with the bound it was judged by: every sample under 1% of the axis.
            let text = format!("{}: every sample under {}", self.quiet_text, (self.format)(self.baseline + (top - self.baseline) * 0.01));
            ui.p.text_in(&text, Typo::BODY, shade::TEXT3, plot, Align::Center, Truncate::Tail);
        }

        ui.p.save();
        ui.p.clip(plot.inset(0.0, -2.0));
        let segments = |points: &[TimedValue]| -> Vec<Vec<TimedValue>> {
            let mut out: Vec<Vec<TimedValue>> = Vec::new();
            let mut cur: Vec<TimedValue> = Vec::new();
            for p in points {
                if cur.last().is_some_and(|l| p.date - l.date > threshold) {
                    out.push(std::mem::take(&mut cur));
                }
                cur.push(*p);
            }
            if !cur.is_empty() {
                out.push(cur);
            }
            out
        };
        let mut markers: Vec<(Point, Color)> = Vec::new();
        for (index, s) in series.iter().enumerate() {
            let floor_y = if self.mirrored { plot.mid_y() } else { plot.max_y() };
            for seg in segments(&s.points) {
                let pts: Vec<Point> = seg.iter().map(|p| Point::new(fx(p.date), fy(p.value, index))).collect();
                let fade = if self.mirrored {
                    Some(if index == 0 { (plot.y, plot.mid_y()) } else { (plot.max_y(), plot.mid_y()) })
                } else {
                    None
                };
                let filled = s.filled || self.mirrored;
                if self.zones.is_empty() {
                    draw_line(ui, &pts, floor_y, s.color, filled, self.stepped, plot, fade, self.layered && index > 0);
                    continue;
                }
                // The wash underneath in one piece, in the colour of where the line is now: cut
                // into zones, a line wavering about a threshold would stripe it.
                if filled && let Some(last) = seg.last() {
                    draw_area(ui, &pts, floor_y, zone_color(&self.zones, last.value), self.stepped, plot, fade, self.layered && index > 0);
                }
                // The line itself, drawn once per zone and kept to that zone's stretches.
                let xs: Vec<f64> = pts.iter().map(|p| p.x).collect();
                let zs: Vec<usize> = seg.iter().map(|p| zone_of(&self.zones, p.value)).collect();
                let last_x = xs.last().copied().unwrap_or(plot.max_x());
                for (from, to, z) in zone_runs(&xs, &zs, plot.x - 4.0, last_x + 4.0) {
                    ui.p.save();
                    ui.p.clip(Rect::new(from, plot.y - 4.0, (to - from).max(0.0), plot.h + 8.0));
                    draw_line(ui, &pts, floor_y, self.zones[z].1, false, self.stepped, plot, fade, false);
                    ui.p.restore();
                }
            }
            // The newest reading is marked, tying the end of the line to the figure above it.
            if held.is_none() && let Some(last) = s.points.last() && self.end - last.date < threshold {
                markers.push((Point::new(fx(last.date), fy(last.value, index)), self.ink(index, s, last.value)));
            }
        }
        ui.p.restore();
        for (c, color) in markers {
            ui.p.circle(c, 4.0, halo);
            ui.p.circle(c, 2.5, color);
        }

        if self.mirrored && series.len() == 2 && bare {
            // Which half is which: each series' key and name in its own half. The figures are
            // the page's to show.
            let th = line_height(Typo::CAPTION);
            for (i, top_edge) in [(0usize, true), (1usize, false)] {
                let ty = if top_edge { plot.y + 8.0 } else { plot.max_y() - 8.0 - th };
                let kw = series_key(ui, series[i].color, true, plot.x, ty + th / 2.0);
                ui.p.text(&series[i].name, Typo::CAPTION, shade::TEXT2, plot.x + kw + 6.0, ty);
            }
        }
        if self.mirrored && series.len() == 2 && !bare {
            // Which half is which, said on the plot itself.
            for (i, top_edge) in [(0usize, true), (1usize, false)] {
                let figure = legend_values
                    .as_ref()
                    .and_then(|l| l.get(i).cloned())
                    .or_else(|| series[i].points.last().map(|p| (self.format)(p.value)));
                let caption = match figure {
                    Some(f) => format!("{} {}", series[i].name, f),
                    None => series[i].name.clone(),
                };
                let (tw, th) = ui.p.measure(&caption, Typo::CAPTION);
                let ty = if top_edge { plot.y + 3.0 } else { plot.max_y() - 3.0 - th };
                ui.p.fill_round(Rect::new(plot.x + 1.0, ty - 1.0, tw + 6.0, th + 2.0), 3.0, shade::CARD);
                ui.p.text(&caption, Typo::CAPTION, shade::TEXT2, plot.x + 4.0, ty);
            }
        }

        if let Some(r) = &reading {
            ui.p.vline(r.x, plot.y, plot.h, shade::LINE_STRONG);
            for (i, s) in series.iter().enumerate() {
                let v = r.values[i];
                let c = Point::new(r.x, fy(v, i));
                ui.p.circle(c, 4.5, halo);
                ui.p.circle(c, 3.0, self.ink(i, s, v));
            }
        }
        // The plot answers the pointer, so the page knows to redraw as it moves.
        ui.hit(key, area, None);
        (total, reading.map(|r| (r.date, r.values)))
    }
}

/// A line through the points, filled down to `floor_y` with a fading gradient when `filled`.
fn draw_line(ui: &Ui, points: &[Point], floor_y: f64, color: Color, filled: bool, stepped: bool, plot: Rect, fade: Option<(f64, f64)>, solid: bool) {
    let Some(first) = points.first() else { return };
    if points.len() == 1 {
        ui.p.circle(*first, 4.0, shade::CARD);
        ui.p.circle(*first, 2.5, color);
        return;
    }
    if filled {
        draw_area(ui, points, floor_y, color, stepped, plot, fade, solid);
    }
    let line = if stepped { Path::rounded(&Path::step_corners(points), 2.5) } else { Path::smooth(points) };
    ui.p.stroke(&line, color, 1.6);
}

/// The wash under a line, fading toward the floor.
fn draw_area(ui: &Ui, points: &[Point], floor_y: f64, color: Color, stepped: bool, plot: Rect, fade: Option<(f64, f64)>, solid: bool) {
    if points.len() < 2 {
        return;
    }
    // A stepped line has more corners than readings.
    let corners = if stepped { Path::step_corners(points) } else { Vec::new() };
    let area = if stepped { Path::rounded(&corners, 2.5) } else { Path::smooth(points) };
    let points: &[Point] = if stepped { &corners } else { points };
    area.line_to(Point::new(points[points.len() - 1].x, floor_y));
    area.line_to(Point::new(points[0].x, floor_y));
    area.close();
    let (from, to) = fade.unwrap_or((plot.y, plot.max_y()));
    // A line drawn over another fills more solidly, so the two areas read as two.
    let (top, bottom) = if solid { (0.62, 0.3) } else if stepped { (0.3, 0.03) } else { (0.24, 0.03) };
    ui.p.fill_gradient(&area, color.alpha(top), color.alpha(bottom), from, to);
}

/// Scale bounds for a sparkline: the range this window of readings would be drawn over alone.
pub fn spark_target(values: &[f64], min_span: f64) -> Option<(f64, f64)> {
    if values.len() <= 1 {
        return None;
    }
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (high - low).max(min_span);
    let middle = (high + low) / 2.0;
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

/// A tiny trend line with no axes, scaled to its own range with headroom.
/// The last `slots` readings fill the width, the newest at the right edge.
pub fn sparkline(ui: &mut Ui, key: &str, values: &[f64], color: Color, min_span: f64, slots: usize, r: Rect) {
    let shown = &values[values.len().saturating_sub(slots)..];
    let bounds = settled_bounds(ui, id(key), shown, min_span);
    if ui.dry() {
        return;
    }
    let Some((bottom, top)) = bounds.filter(|_| shown.len() > 1) else {
        ui.p.hline(r.x, r.max_y() - 1.0, r.w, shade::TRACK);
        return;
    };
    let slots = slots.max(shown.len());
    let step = r.w / (slots - 1).max(1) as f64;
    let origin = r.max_x() - (shown.len() - 1) as f64 * step;
    let pts: Vec<Point> = shown
        .iter()
        .enumerate()
        .map(|(i, v)| Point::new(origin + i as f64 * step, r.max_y() - 1.0 - (v - bottom) / (top - bottom) * (r.h - 2.0)))
        .collect();
    let area = Path::smooth(&pts);
    area.line_to(Point::new(r.max_x(), r.max_y()));
    area.line_to(Point::new(origin, r.max_y()));
    area.close();
    ui.p.fill_gradient(&area, color.alpha(0.18), color.alpha(0.0), r.y, r.max_y());
    ui.p.stroke(&Path::smooth(&pts), color, 1.3);
}

/// The load colours from the bottom up: each from its share of `full` until the next.
pub fn load_zones(full: f64) -> Vec<(f64, Color)> {
    use super::theme::status;
    vec![(f64::NEG_INFINITY, status::GOOD), (0.6 * full, status::WARNING), (0.75 * full, status::SERIOUS), (0.9 * full, status::CRITICAL)]
}

/// Calm is green, and it turns amber, orange and red as the share climbs.
pub fn load_color(fraction: f64) -> Color {
    zone_color(&load_zones(1.0), fraction)
}

/// A stepped line over the last readings, with a marker at the latest carrying its figure and a
/// dashed guide running on from it.
pub fn step_chart(ui: &mut Ui, key: &str, values: &[f64], label: &str, full: f64, min_span: f64, slots: usize, r: Rect) {
    let values: Vec<f64> = values[values.len().saturating_sub(slots)..].to_vec();
    let bounds = settled_bounds(ui, id(key), &values, min_span);
    if ui.dry() {
        return;
    }
    let label_h = 20.0;
    let plot_top = r.y + label_h + 4.0;
    let plot_h = (r.max_y() - plot_top - 1.0).max(1.0);
    let marker_x = r.x + (r.w * 0.86).round();
    let step = (marker_x - r.x) / (slots.max(2) - 1) as f64;
    let fy = |v: f64| match bounds {
        Some((b, t)) => (plot_top + plot_h - (v - b) / (t - b).max(f64::EPSILON) * plot_h).round() + 0.5,
        None => plot_top + plot_h,
    };
    ui.p.hline(r.x, r.max_y() - 1.0, r.w, shade::LINE);
    let last_y = values.last().map_or(plot_top + plot_h, |v| fy(*v));
    if values.len() > 1 {
        let origin = marker_x - (values.len() - 1) as f64 * step;
        for i in 1..values.len() {
            let (x0, x1) = (origin + (i - 1) as f64 * step, origin + i as f64 * step);
            let (held, next) = (fy(values[i - 1]), fy(values[i]));
            let ink = load_color(values[i - 1] / full);
            ui.p.fill_gradient(&Path::rect(Rect::new(x0, held, x1 - x0, r.max_y() - held)), ink.alpha(0.28), ink.alpha(0.02), plot_top, r.max_y());
            ui.p.line(Point::new(x0, held), Point::new(x1, held), ink, 1.5);
            ui.p.line(Point::new(x1, held), Point::new(x1, next), load_color(values[i - 1].max(values[i]) / full), 1.5);
        }
    }
    let guide = Path::new();
    guide.move_to(Point::new(marker_x, last_y));
    guide.line_to(Point::new(r.max_x(), last_y));
    ui.p.stroke_dashed(&guide, shade::TEXT3.alpha(0.7), 1.0, &[2.0, 3.0]);
    ui.p.vline(marker_x, r.y + label_h, r.h - label_h, shade::TEXT2.alpha(0.8));
    let lw = ui.p.text_width(label, Typo::CAPTION_STRONG);
    let lx = (marker_x - lw / 2.0).clamp(r.x, r.max_x() - lw);
    ui.p.text_in(label, Typo::CAPTION_STRONG, shade::TEXT, Rect::new(lx, r.y, lw + 2.0, label_h), Align::Left, Truncate::Tail);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones() -> Vec<(f64, Color)> {
        vec![(f64::NEG_INFINITY, Color::hex(0x00ff00)), (0.6, Color::hex(0xffff00)), (0.75, Color::hex(0xff8800)), (0.9, Color::hex(0xff0000))]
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

    #[test]
    fn one_zone_is_one_run() {
        assert_eq!(zone_runs(&[0.0, 10.0, 20.0], &[0, 0, 0], -4.0, 24.0), vec![(-4.0, 24.0, 0)]);
    }

    #[test]
    fn a_spike_is_its_own_run_with_both_edges() {
        // Calm, then two high readings, then calm again: the rise at 20 and the fall at 40 both
        // belong to the high stretch.
        let runs = zone_runs(&[0.0, 10.0, 20.0, 30.0, 40.0, 50.0], &[0, 0, 3, 3, 0, 0], -4.0, 54.0);
        assert_eq!(runs, vec![(-4.0, 18.0, 0), (18.0, 42.0, 3), (42.0, 54.0, 0)]);
    }

    #[test]
    fn stepping_down_through_zones_keeps_each_edge_with_the_higher() {
        let runs = zone_runs(&[0.0, 10.0, 20.0], &[3, 1, 0], 0.0, 30.0);
        assert_eq!(runs, vec![(0.0, 12.0, 3), (12.0, 22.0, 1), (22.0, 30.0, 0)]);
    }
}
