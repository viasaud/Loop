//! Charts: time series with a hover readout, and the stepped lines of an app's open row, with the
//! zones that colour a reading by how high it runs.

use super::ctx::{id, Ui};
use super::geom::{Point, Rect};
use super::paint::{line_height, Align, Path, Truncate};
use super::theme::{palette, material, role, Color, Typo};
use velm_core::history::TimedValue;
use velm_core::models::ThermalLevel;
use velm_core::{format as fmt, sys};

#[derive(Clone)]
pub struct Series {
    pub name: String,
    pub color: Color,
    pub points: Vec<TimedValue>,
}

impl Series {
    pub fn new(name: &str, color: Color, points: Vec<TimedValue>) -> Series {
        Series { name: name.into(), color, points }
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
    /// Byte-style quantities pick axis steps on powers of 1024.
    pub binary: bool,
    pub format: &'a dyn Fn(f64) -> String,
    pub empty_text: &'a str,
    /// Said over the plot when every reading in view sits on the floor, so a resting line is
    /// not taken for a missing one. Empty says nothing.
    pub quiet_text: &'a str,
    pub height: f64,
    /// Colours by value, from the bottom up: (the value a colour starts at, the colour). When
    /// set, each stretch of the line takes the colour of its own reading, so only the part of
    /// the line that ran high turns red.
    pub zones: Vec<(f64, Color)>,
    /// Lines drawn over one another: every series after the first is filled solidly, so its
    /// area reads apart from the one behind it.
    pub layered: bool,
    /// The strength of a flat wash under the line, in place of the fading one.
    pub flat_wash: Option<f64>,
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
            binary: false,
            format: &fmt::percent,
            empty_text: "No readings yet",
            quiet_text: "",
            height: 170.0,
            zones: Vec::new(),
            layered: false,
            flat_wash: None,
        }
    }
}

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

/// A line split into stretches of one zone each, as (left, right, zone) across the page. The
/// reading at `xs[i]` holds until `xs[i + 1]` (the last until `right`). Where the zone changes,
/// the edge between belongs to the higher zone, so a spike is drawn whole in its own colour. A
/// dip too narrow to hold both its edges is taken by the stretches around it, which then meet
/// rather than overlap.
pub fn zone_runs(xs: &[f64], zones: &[usize], left: f64, right: f64) -> Vec<(f64, f64, usize)> {
    let mut runs: Vec<(f64, f64, usize)> = Vec::new();
    for (i, &z) in zones.iter().enumerate() {
        let Some(last) = runs.last() else {
            runs.push((left, right, z));
            continue;
        };
        if last.2 == z {
            continue;
        }
        let edge = if z > last.2 { xs[i] - 2.0 } else { xs[i] + 2.0 };
        while runs.len() > 1 && runs.last().is_some_and(|r| r.0 >= edge) {
            runs.pop();
        }
        match runs.last_mut() {
            Some(last) if last.2 == z => last.1 = right,
            Some(last) => {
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

/// The key beside a series' name: a dot in its colour. Returns its width.
fn series_key(ui: &Ui, color: Color, x: f64, cy: f64) -> f64 {
    ui.p.circle(Point::new(x + 3.0, cy), 3.0, color);
    6.0
}

/// The middle spacing between readings, or None for fewer than two.
fn median_spacing(points: &[TimedValue]) -> Option<f64> {
    let mut spacings: Vec<f64> = points.windows(2).map(|w| w[1].date - w[0].date).collect();
    spacings.sort_by(f64::total_cmp);
    spacings.get(spacings.len() / 2).copied()
}

/// A horizontal dashed rule across the plot.
fn dashed_rule(ui: &Ui, plot: Rect, y: f64) {
    let path = Path::new();
    path.move_to(Point::new(plot.x, y));
    path.line_to(Point::new(plot.max_x(), y));
    ui.p.stroke_dashed(&path, material::DIVIDER, 1.0, &[2.0, 4.0]);
}

/// What a pass draws: the chart's own series, or what it held when the pointer came over it.
struct View {
    series: Vec<Series>,
    top: f64,
    end: f64,
    held: bool,
}

/// The plot's rectangle and how readings map onto it.
struct Frame {
    plot: Rect,
    start: f64,
    window: f64,
    baseline: f64,
    top: f64,
}

impl Frame {
    fn x(&self, date: f64) -> f64 {
        self.plot.x + (date - self.start) / self.window * self.plot.w
    }
    fn y(&self, value: f64) -> f64 {
        let f = ((value - self.baseline) / (self.top - self.baseline).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        self.plot.max_y() - f * self.plot.h
    }
}

/// The reading under the pointer: where it is, when it was taken, and each series' value.
struct Reading {
    x: f64,
    date: f64,
    values: Vec<f64>,
}

impl TimeChart<'_> {
    /// A series' colour at a value: its zone's, when the chart has zones.
    fn ink(&self, s: &Series, value: f64) -> Color {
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

    /// The longest pause between two readings that the line bridges. Saved minutes, which fill
    /// in before the live readings, are a minute apart: no range breaks its line between them.
    fn gap_threshold(&self, series: &[Series]) -> f64 {
        let median = series.first().and_then(|s| median_spacing(&s.points)).unwrap_or(2.0);
        (median * 3.5).max(self.window / 40.0).max(if self.window >= 300.0 { 150.0 } else { 65.0 })
    }

    /// Draws the chart, its top figure sitting on the plot's top edge, and returns the height
    /// used with the reading under the pointer: its time and each series' value.
    pub fn render(&self, ui: &mut Ui, x: f64, y: f64, w: f64) -> (f64, Option<(f64, Vec<f64>)>) {
        if ui.dry() {
            return (self.height, None);
        }
        let area = Rect::new(x, y, w, self.height);
        let _whole = crate::ui::guides::note_whole(area, "chart");
        let top_pad = line_height(AXIS) + 6.0;
        let plot = Rect::new(x, y + top_pad, w.max(1.0), (self.height - top_pad).max(1.0));
        let key = id(self.key);
        let hovering = ui.hovered(area);
        let view = self.view(ui, key, hovering);
        let frame = Frame { plot, start: view.end - self.window, window: self.window, baseline: self.baseline, top: view.top };
        let threshold = self.gap_threshold(&view.series);
        let reading = ui.mouse.filter(|_| hovering).and_then(|m| self.reading_at(m.x, &view.series, &frame, threshold));
        if reading.is_some() && !view.held {
            ui.state.charts.insert(key, Hold { end: self.end, series: self.series.clone(), top: view.top, window: self.window });
        }
        self.draw_frame(ui, &view, plot);
        self.draw_notice(ui, &view, plot);
        self.draw_lines(ui, &view, &frame, threshold);
        if let Some(r) = &reading {
            ui.p.vline(r.x, plot.y, plot.h, palette::GRAY_5);
            for (s, &v) in view.series.iter().zip(&r.values) {
                marker(ui, Point::new(r.x, frame.y(v)), 4.5, 3.0, self.ink(s, v));
            }
        }
        // The plot answers the pointer, so the page knows to redraw as it moves.
        ui.hit(key, area, None);
        (self.height, reading.map(|r| (r.date, r.values)))
    }

    /// While the pointer is over it, the chart holds still: it draws what it held when the
    /// pointer came.
    fn view(&self, ui: &mut Ui, key: u64, hovering: bool) -> View {
        if !hovering {
            ui.state.charts.remove(&key);
        }
        match ui.state.charts.get(&key).filter(|h| h.window == self.window) {
            Some(h) => View { series: h.series.clone(), top: h.top, end: h.end, held: true },
            None => View { series: self.series.clone(), top: self.top_value(&self.series), end: self.end, held: false },
        }
    }

    /// The reading nearest the pointer at `mouse_x`, if one is close enough. Off either end of
    /// the line, or in a gap it doesn't bridge, there is nothing to read.
    fn reading_at(&self, mouse_x: f64, series: &[Series], frame: &Frame, threshold: f64) -> Option<Reading> {
        let reference = &series.first()?.points;
        let (first, last) = (reference.first()?, reference.last()?);
        if mouse_x > frame.plot.max_x() + 6.0 {
            return None;
        }
        let target = frame.start + (mouse_x - frame.plot.x) / frame.plot.w * self.window;
        let slack = median_spacing(reference).unwrap_or(0.0).max(self.window / frame.plot.w * 6.0);
        if target < first.date - slack || target > last.date + slack {
            return None;
        }
        let distance = |p: &TimedValue, to: f64| (p.date - to).abs();
        let best = (0..reference.len()).min_by(|&a, &b| distance(&reference[a], target).total_cmp(&distance(&reference[b], target)))?;
        if distance(&reference[best], target) > threshold {
            return None;
        }
        let date = reference[best].date;
        // Each series' value at that moment: at the same index when the series line up, else
        // its nearest reading.
        let values = series
            .iter()
            .map(|s| match s.points.get(best) {
                Some(p) if p.date == date => p.value,
                _ => s.points.iter().min_by(|a, b| distance(a, date).total_cmp(&distance(b, date))).map_or(0.0, |p| p.value),
            })
            .collect();
        Some(Reading { x: frame.x(date), date, values })
    }

    /// The floor, and the top with its figure sitting on it at the right. Lines drawn over one
    /// another are named on the left of the same row, the last drawn (the one in front) first.
    fn draw_frame(&self, ui: &Ui, view: &View, plot: Rect) {
        let caption_h = line_height(AXIS);
        ui.p.hline(plot.x, plot.max_y().round(), plot.w, material::DIVIDER);
        let top_y = plot.y.round() + 0.5;
        dashed_rule(ui, plot, top_y);
        let label = axis_label(&(self.format)(view.top), view.top == 0.0);
        // The figure, the keys and their names are the pieces of one row over the top line,
        // all centred on its middle.
        let row = Rect::new(plot.x, top_y - caption_h - 3.0, plot.w, caption_h);
        ui.p.text_in(&label, AXIS, palette::GRAY_9, row, Align::Right, Truncate::Tail);
        if view.series.len() > 1 {
            let mut kx = plot.x;
            for s in view.series.iter().rev() {
                let color = s.points.last().map_or(s.color, |p| self.ink(s, p.value));
                kx += series_key(ui, color, kx, row.mid_y()) + 6.0;
                kx += ui.p.text_in(&s.name, AXIS, palette::GRAY_10, Rect::new(kx, row.y, ui.p.text_width(&s.name, AXIS), row.h), Align::Left, Truncate::Tail) + 16.0;
            }
        }
    }

    /// Said over the plot when there is nothing to draw, or when every reading sits on the
    /// floor, so a resting line is not taken for a missing one.
    fn draw_notice(&self, ui: &Ui, view: &View, plot: Rect) {
        let points = || view.series.iter().flat_map(|s| &s.points);
        // Judged, and said, against 1% of the axis.
        let span = view.top - self.baseline;
        let text = if points().next().is_none() {
            self.empty_text.to_string()
        } else if !self.quiet_text.is_empty() && points().all(|p| p.value - self.baseline <= span * 0.01) {
            format!("{}: all readings under {}", self.quiet_text, (self.format)(self.baseline + span * 0.01))
        } else {
            return;
        };
        ui.p.text_in(&text, Typo::COPY_14, palette::GRAY_9, plot, Align::Center, Truncate::Tail);
    }

    /// Each series, broken where readings pause for longer than `threshold`, and the newest
    /// reading marked, tying the end of the line to the figure above it.
    fn draw_lines(&self, ui: &Ui, view: &View, frame: &Frame, threshold: f64) {
        let plot = frame.plot;
        let mut markers: Vec<(Point, Color)> = Vec::new();
        ui.p.save();
        ui.p.clip(plot.inset(0.0, -2.0));
        for (index, s) in view.series.iter().enumerate() {
            let solid = self.layered && index > 0;
            // A line drawn over another is filled in the first line's hue, so the ground stays
            // the page's colour however light or dark the line over it is.
            let wash = if solid { view.series[0].color } else { s.color };
            for run in s.points.chunk_by(|a, b| b.date - a.date <= threshold) {
                let pts: Vec<Point> = run.iter().map(|p| Point::new(frame.x(p.date), frame.y(p.value))).collect();
                if self.zones.is_empty() {
                    draw_line(ui, &pts, plot, s.color, wash, solid, self.flat_wash);
                    continue;
                }
                // The line and the wash under it, drawn once per zone and kept to that zone's
                // stretches, so the ground under each stretch is the colour of its line.
                let xs: Vec<f64> = pts.iter().map(|p| p.x).collect();
                let zs: Vec<usize> = run.iter().map(|p| zone_of(&self.zones, p.value)).collect();
                let last_x = xs.last().copied().unwrap_or(plot.max_x());
                for (from, to, z) in zone_runs(&xs, &zs, plot.x - 4.0, last_x + 4.0) {
                    // Edges on whole points, so neighbouring stretches meet without a seam.
                    let (from, to) = (from.round(), to.round());
                    ui.p.save();
                    ui.p.clip(Rect::new(from, plot.y - 4.0, (to - from).max(0.0), plot.h + 8.0));
                    draw_line(ui, &pts, plot, self.zones[z].1, self.zones[z].1, solid, self.flat_wash);
                    ui.p.restore();
                }
            }
            if !view.held && let Some(last) = s.points.last() && self.end - last.date < threshold {
                markers.push((Point::new(frame.x(last.date), frame.y(last.value)), self.ink(s, last.value)));
            }
        }
        ui.p.restore();
        for (at, color) in markers {
            marker(ui, at, 4.0, 2.5, color);
        }
    }
}

/// A dot ringed in the page's shade, so it stands clear of the line it sits on.
fn marker(ui: &Ui, at: Point, ring: f64, dot: f64, color: Color) {
    ui.p.circle(at, ring, palette::GRAY_2);
    ui.p.circle(at, dot, color);
}

/// A stepped line through the points, filled down to the plot's floor with a fading gradient in
/// `wash`. `solid`: a line drawn over another, filled more solidly so the two read apart.
fn draw_line(ui: &Ui, points: &[Point], plot: Rect, color: Color, wash: Color, solid: bool, flat: Option<f64>) {
    let Some(first) = points.first() else { return };
    if points.len() == 1 {
        marker(ui, *first, 4.0, 2.5, color);
        return;
    }
    // A stepped line has more corners than readings.
    let corners = Path::step_corners(points);
    let line = Path::rounded(&corners, 2.5);
    let area = Path::rounded(&corners, 2.5);
    area.line_to(Point::new(corners[corners.len() - 1].x, plot.max_y()));
    area.line_to(Point::new(corners[0].x, plot.max_y()));
    area.close();
    // A tint of the line's level, so the wash reads as ground rather than a block; a line drawn
    // over another is filled more firmly to stand apart.
    let (top, bottom) = match flat {
        Some(a) => (a, a),
        None if solid => (0.3, 0.06),
        None => (WASH, 0.0),
    };
    ui.p.fill_gradient(&area, wash.alpha(top), wash.alpha(bottom), plot.y, plot.max_y());
    ui.p.stroke(&line, color, 1.6);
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
    zones[by_heat.max(by_state).min(zones.len() - 1)].1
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
    let values: Vec<f64> = values[values.len().saturating_sub(slots)..].to_vec();
    let bounds = settled_bounds(ui, id(key), &values, min_span);
    if ui.dry() {
        return;
    }
    let _whole = crate::ui::guides::note_whole(r, "step chart");
    let label_h = 20.0;
    let plot_top = r.y + label_h + 4.0;
    let plot_h = (r.max_y() - plot_top - 1.0).max(1.0);
    let marker_x = r.x + (r.w * 0.86).round();
    let step = (marker_x - r.x) / (slots.max(2) - 1) as f64;
    let fy = |v: f64| match bounds {
        Some((b, t)) => (plot_top + plot_h - (v - b) / (t - b).max(f64::EPSILON) * plot_h).round() + 0.5,
        None => plot_top + plot_h,
    };
    ui.p.hline(r.x, r.max_y() - 1.0, r.w, material::DIVIDER);
    let last_y = values.last().map_or(plot_top + plot_h, |v| fy(*v));
    if values.len() > 1 {
        let origin = marker_x - (values.len() - 1) as f64 * step;
        for i in 1..values.len() {
            let (x0, x1) = (origin + (i - 1) as f64 * step, origin + i as f64 * step);
            let (held, next) = (fy(values[i - 1]), fy(values[i]));
            let ink = load_color(hue, values[i - 1] / full);
            ui.p.fill_gradient(&Path::rect(Rect::new(x0, held, x1 - x0, r.max_y() - held)), ink.alpha(WASH), ink.alpha(0.0), plot_top, r.max_y());
            ui.p.line(Point::new(x0, held), Point::new(x1, held), ink, 1.5);
            ui.p.line(Point::new(x1, held), Point::new(x1, next), load_color(hue, values[i - 1].max(values[i]) / full), 1.5);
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

    #[test]
    fn a_dip_too_narrow_for_its_edges_joins_the_stretch_around_it() {
        // Readings 3 points apart: the one low reading at 6 would need 2 points either side, so
        // the high stretch runs through it rather than two high stretches overlapping there.
        let runs = zone_runs(&[0.0, 3.0, 6.0, 9.0, 12.0], &[3, 3, 0, 3, 3], -4.0, 16.0);
        assert_eq!(runs, vec![(-4.0, 16.0, 3)]);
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
