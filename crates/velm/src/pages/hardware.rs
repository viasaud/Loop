//! The hardware pages: CPU, memory, GPU, disk, network and sensors.

use super::common::{app_list, core_list, core_list_width, figure_cell, glow_dot, percent_text, range_tabs, side_stat, side_stat_height, table_head, Figure, COLUMN_GAP, COLUMN_W};
use super::past;
use super::text::{self, flow_parts, flow_total};
use crate::app::App;
use crate::store::Store;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{load_color, load_zones, temperature_bounds, time_label, time_weighted, zone_color, zone_of, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{ascender, line_height, Align, Truncate};
use crate::ui::theme::{memory_hue, pressure_severity, series, severity_color, shade, status, Color, Typo};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::models::{NetworkSnapshot, SensorGroup, SensorSnapshot, ThermalLevel};

fn peak_text(app: &App, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> String {
    app.store.peak(key, range).map_or("—".into(), |p| f(p.value))
}

/// When the peak was reached.
fn peak_tip(app: &App, key: MetricKey, range: ChartRange) -> String {
    let st = &app.store;
    match st.peak(key, range) {
        Some(p) => format!("Highest sample {}, at {}", st.span_label(range), fmt::when(p.date, st.snapshot.date)),
        None => format!("Highest sample {}", st.span_label(range)),
    }
}

/// A reading's average over the range, by how long each value held.
fn average_text(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> String {
    time_weighted(&st.series(key, range, usize::MAX)).map_or("—".into(), |t| f(t.0))
}

/// A supporting figure beside the headline: its name, the figure, and what it means on hover.
pub(super) struct Stat {
    pub label: &'static str,
    pub value: String,
    pub tip: Option<String>,
}

/// The top of a hardware page, the Overview's way: the page's name and the range tabs, then a
/// lit dot and one big figure over a caption, a few supporting figures on the right, and the
/// figure's stepped line over the range. `read` turns the reading under the pointer (its time
/// and each series' value), or the latest when nothing is pointed at, into the figure, the dot's colour and
/// the caption. Its ranges run from the last minute to as far back as the history is kept.
/// Returns the height, and the moment under the pointer when the line is pointed at.
#[allow(clippy::too_many_arguments)]
fn lead(ui: &mut Ui, st: &Store, page: Page, mut chart: TimeChart, stats: &[Stat], read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String), x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    chart.stepped = true;
    lead_over(ui, st, page, &st.page_ranges(page), st.chart_range(page), chart, stats, read, x, y, w)
}

/// `lead`, over ranges of the page's own choosing, with the chart drawn as it comes.
#[allow(clippy::too_many_arguments)]
pub(super) fn lead_over(ui: &mut Ui, st: &Store, page: Page, ranges: &[ChartRange], range: ChartRange, mut chart: TimeChart, stats: &[Stat], read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String), x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let mut cy = y;
    let tabs_h = 24.0;
    let th = line_height(Typo::TITLE);
    ui.p.text(st.title(page), Typo::TITLE, shade::TEXT, x, cy + (tabs_h - th) / 2.0);
    if ranges.len() > 1 {
        range_tabs(ui, page, ranges, x + w, cy, range);
    }
    cy += tabs_h + 16.0;

    // The headline's height is fixed, so the chart under it is drawn first and the headline can
    // then show the reading under the pointer.
    let dh = line_height(Typo::DISPLAY);
    let caption_h = line_height(Typo::ROW);
    // The display face's descent leaves room enough under the figure; the caption tucks into it.
    let tuck = 10.0;
    let head_y = cy;
    let head_h = dh - tuck + caption_h;
    cy += head_h + 26.0;

    chart.bare = true;
    chart.height = 200.0;
    let (window, end) = (chart.window, chart.end);
    let (chart_h, reading) = chart.render(ui, x, cy, w);
    cy += chart_h;
    // A line over hours or days has its moments named under it.
    if window > 3600.0 {
        cy += past::axis(ui, window, end, x, cy, w);
    }

    let (value, dot, caption) = read(reading.as_ref().map(|(date, values)| (*date, values.as_slice())));
    // The dot sits level with the middle of the figures, the way the Overview's verdict does.
    let indent = 22.0;
    let digits_mid = head_y + ascender(Typo::DISPLAY) - Typo::DISPLAY.size * 0.36;
    glow_dot(ui, Point::new(x + 5.0, digits_mid), dot);
    ui.p.text(&value, Typo::DISPLAY, shade::TEXT, x + indent - 3.0, head_y);
    ui.p.text(&caption, Typo::ROW, shade::TEXT2, x + indent, head_y + dh - tuck);

    // The supporting figures, on the right, level with the bottom of the headline; the last
    // listed at the far right.
    let sy = head_y + head_h - side_stat_height();
    let mut sx = x + w;
    for s in stats.iter().rev() {
        sx -= side_stat(ui, s.label, &s.value, s.tip.as_deref(), sx, sy) + 44.0;
    }
    (cy - y, reading.map(|r| r.0))
}

/// Below a hardware page's line: a table of its own on the left beside the apps using the most
/// of it on the right, side by side when each half has `min_col`, else one under the other. Side
/// by side, the app list runs as long as the table so both columns end level. `left` draws the
/// table at (x, y) across a width and returns its height (none, for no table). Over a range of
/// hours or days the apps are those that used the most over it, or in the minute at `moment`.
#[allow(clippy::too_many_arguments)]
pub(super) fn beside_top_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, column: &str, min_col: f64, range: ChartRange, moment: Option<f64>, x: f64, y: f64, w: f64, left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let gap = 56.0;
    let side_by_side = w >= min_col * 2.0 + gap;
    let cw = if side_by_side { (w - gap) / 2.0 } else { w };
    let left_h = left(ui, x, y, cw);
    let (rx, ry) = if side_by_side { (x + cw + gap, y) } else if left_h > 0.0 { (x, y + left_h + 40.0) } else { (x, y) };
    let (pitch, row_h, head_h) = (38.0, 36.0, 31.0);
    let count = if side_by_side { (((left_h - head_h + pitch - row_h) / pitch).round() as usize).max(5) } else { 5 };
    let right_h = if !range.is_live() && past::has_usage(metric) {
        past::range_apps(app, ui, key, metric, range, moment, count, rx, ry, cw)
    } else {
        let h = table_head(ui, "Top apps", Some(column), rx, ry, cw);
        h + app_list(app, ui, key, metric, count, rx, ry + h, cw)
    };
    let bottom = if side_by_side { y + f64::max(left_h, right_h) } else { ry + right_h };
    bottom - y
}

/// The CPU page: the load now and over the range, then the cores beside the apps behind it.
pub fn cpu(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Cpu);
    let cpu = &st.snapshot.cpu;
    let share = |f: f64| percent_text(f * 100.0);
    let now = cpu.total();
    let points = st.series_steps(MetricKey::Cpu, range, 360);
    let mut chart = TimeChart::new("cpu.chart", vec![Series::new("CPU", load_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = load_zones(1.0);
    let mut stats = vec![
        Stat { label: "Peak", value: peak_text(app, MetricKey::Cpu, range, share), tip: Some(peak_tip(app, MetricKey::Cpu, range)) },
        Stat { label: "Average", value: average_text(st, MetricKey::Cpu, range, share), tip: Some(format!("Time-weighted average, {}", st.span_label(range))) },
        Stat {
            label: "Load avg",
            value: format!("{:.2}", cpu.load1),
            tip: Some(format!("getloadavg(): {:.2} (1m), {:.2} (5m), {:.2} (15m), over {} logical CPUs", cpu.load1, cpu.load5, cpu.load15, cpu.cores.len())),
        },
    ];
    if let Some(p) = cpu.power {
        stats.push(Stat { label: "Power", value: fmt::power(p), tip: Some("CPU Energy over the last sample · IOReport Energy Model".into()) });
    }
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), load_color(v[0]), time_label(date, range.seconds())),
        None => (share(now), load_color(now), format!("user {} · system {} · idle {}", share(cpu.user), share(cpu.system), share(cpu.idle))),
    };
    let mut cy = y;
    let (lead_h, moment) = lead(ui, st, Page::Cpu, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += 44.0;
    // Side by side only when each half still has room for the cores in two columns.
    let min_col = if cpu.cores.is_empty() { f64::INFINITY } else { core_list_width(2) };
    cy += beside_top_apps(app, ui, "cpu.top", AppMetric::Cpu, "CPU", min_col, range, moment, x, cy, w, |ui, x, y, w| {
        if cpu.cores.is_empty() { 0.0 } else { core_list(ui, &cpu.cores, &cpu.clocks, x, y, w) }
    });
    cy - y
}

/// The memory page: how much is in use now and over the range, then where it has gone beside
/// the apps holding the most.
pub fn memory(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Memory);
    let m = &st.snapshot.memory;
    let total = m.total.max(1) as f64;
    let share = |f: f64| percent_text(f * 100.0);
    let pressure = severity_color(pressure_severity(m.pressure));
    let points = st.series_steps(MetricKey::Memory, range, 360);
    let mut chart = TimeChart::new("memory.chart", vec![Series::new("Memory", pressure, points)], range.seconds(), st.snapshot.date);
    // Against the whole of memory: use barely moves, and a scale fitted to it would make a
    // still line look like a wall.
    chart.scale = Scale::Fixed(1.0);
    let swap = Stat {
        label: "Swap",
        value: fmt::bytes(m.swap_used),
        tip: Some(format!("vm.swapusage: {} used of {} allocated", fmt::bytes(m.swap_used), fmt::bytes(m.swap_total))),
    };
    let stats = [
        Stat { label: "Peak", value: peak_text(app, MetricKey::Memory, range, share), tip: Some(peak_tip(app, MetricKey::Memory, range)) },
        Stat { label: "Average", value: average_text(st, MetricKey::Memory, range, share), tip: Some(format!("Time-weighted average, {}", st.span_label(range))) },
        swap,
    ];
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), pressure, format!("{} · {}", time_label(date, range.seconds()), fmt::bytes((v[0] * total) as u64))),
        None => (
            share(m.used_fraction()),
            pressure,
            format!("{} used of {} · pressure {} · {}% available (kern.memorystatus_level)", fmt::bytes(m.used()), fmt::capacity(m.total), m.pressure.label().to_lowercase(), m.available_percent),
        ),
    };
    let mut cy = y;
    let (lead_h, moment) = lead(ui, st, Page::Memory, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += 44.0;
    cy += beside_top_apps(app, ui, "memory.top", AppMetric::Memory, "Memory", 380.0, range, moment, x, cy, w, |ui, x, y, w| memory_breakdown(ui, m, x, y, w));
    cy - y
}

/// The GPU page: how busy the graphics processor is now and over the range, then its memory
/// beside the apps keeping it busy.
pub fn gpu(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Gpu);
    let g = &st.snapshot.gpu;
    let share = |f: f64| percent_text(f * 100.0);
    let now = g.utilization;
    let points = st.series_steps(MetricKey::Gpu, range, 360);
    let mut chart = TimeChart::new("gpu.chart", vec![Series::new("GPU", load_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = load_zones(1.0);
    let all = st.series(MetricKey::Gpu, range, usize::MAX);
    let mut stats = vec![
        Stat { label: "Peak", value: peak_text(app, MetricKey::Gpu, range, share), tip: Some(peak_tip(app, MetricKey::Gpu, range)) },
        Stat { label: "Average", value: time_weighted(&all).map_or("—".into(), |t| share(t.0)), tip: Some(format!("Time-weighted average, {}", st.span_label(range))) },
    ];
    if let Some(mhz) = g.clock_mhz {
        let top = g.max_mhz.map(|m| format!(", of {} at most", fmt::clock(m))).unwrap_or_default();
        stats.push(Stat { label: "Clock", value: fmt::clock(mhz), tip: Some(format!("Average while the GPU was on{top} · IOReport GPU Performance States")) });
    }
    if let Some(p) = g.power {
        stats.push(Stat { label: "Power", value: fmt::power(p), tip: Some("GPU Energy over the last sample · IOReport Energy Model".into()) });
    }
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), load_color(v[0]), time_label(date, range.seconds())),
        None => (share(now), load_color(now), "Device Utilization % (IOAccelerator)".to_string()),
    };
    let mut cy = y;
    let (lead_h, moment) = lead(ui, st, Page::Gpu, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += 44.0;
    let mac_total = st.snapshot.memory.total;
    cy += beside_top_apps(app, ui, "gpu.top", AppMetric::Gpu, "GPU", 380.0, range, moment, x, cy, w, |ui, x, y, w| gpu_memory(ui, g, mac_total, x, y, w));
    cy - y
}

/// The graphics processor's memory, as the memory page lists its kinds: what it is using and
/// what macOS has set aside for it, each with its share of the Mac's memory.
fn gpu_memory(ui: &mut Ui, g: &velm_core::models::GpuSnapshot, mac_total: u64, x: f64, y: f64, w: f64) -> f64 {
    let total = mac_total.max(1) as f64;
    let kinds: [(&str, u64, Color, &str); 2] = [
        ("In use", g.memory_in_use, series::ONE, "IOAccelerator \"In use system memory\": unified memory the GPU is using now"),
        ("Allocated", g.memory_allocated, memory_hue::CACHED, "IOAccelerator \"Alloc system memory\": unified memory allocated to the GPU, shared with the CPU"),
    ];
    let mut cy = y;
    cy += table_head(ui, "GPU memory", Some("Of RAM"), x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    let col_x = x + w - COLUMN_W;
    for (name, bytes, color, tip) in &kinds {
        let fraction = (*bytes as f64 / total).min(1.0);
        let f = Figure { text: percent_text(fraction * 100.0), fraction, active: *bytes > 0, color: *color };
        kind_row(ui, &format!("gpu.kind.{name}"), name, &fmt::bytes(*bytes), tip, Some(*color), &f, col_x, x, cy, w, rh);
        cy += pitch;
    }
    cy - pitch + rh - y
}

/// One row of a breakdown, on the app list's grid: a dot (hollow when `dot` is None) flush with
/// the column's edge, the name, the amount, then the share as a tick meter and a figure.
#[allow(clippy::too_many_arguments)]
pub(super) fn kind_row(ui: &mut Ui, key: &str, name: &str, amount: &str, tip: &str, dot: Option<Color>, f: &Figure, col_x: f64, x: f64, y: f64, w: f64, rh: f64) {
    let mid = y + rh / 2.0;
    ui.hit(crate::ui::ctx::id(key), Rect::new(x, y, w, rh), None);
    ui.tip(tip);
    let at = Point::new(x + 4.0, mid);
    match dot {
        Some(c) => ui.p.circle(at, 4.0, c),
        None => {
            ui.p.circle(at, 4.0, shade::TEXT3);
            ui.p.circle(at, 3.0, shade::BASE);
        }
    }
    let amount_w = 110.0;
    let amount_x = col_x - COLUMN_GAP - amount_w;
    ui.p.text_in(name, Typo::ROW, shade::TEXT, Rect::new(x + 20.0, y, (amount_x - 12.0 - x - 20.0).max(0.0), rh), Align::Left, Truncate::Middle);
    ui.p.text_in(amount, Typo::BODY, shade::TEXT3, Rect::new(amount_x, y, amount_w, rh), Align::Right, Truncate::Tail);
    figure_cell(ui, f, col_x, mid, Typo::BODY);
}

/// Where the memory has gone: one bar of the kinds in proportion, then each kind as the Apps
/// page lists an app, its tick meter and share in the bar's colour.
fn memory_breakdown(ui: &mut Ui, m: &velm_core::models::MemorySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let total = m.total.max(1) as f64;
    let kinds: [(&str, u64, Color, &str); 5] = [
        ("App memory", m.app, memory_hue::APP, "Anonymous pages: internal − purgeable (host_statistics64)"),
        ("Wired", m.wired, memory_hue::WIRED, "wire_count: kernel memory that cannot be paged out or compressed"),
        ("Compressed", m.compressed, memory_hue::COMPRESSED, "compressor_page_count: pages the compressor occupies"),
        ("Cached files", m.cached, memory_hue::CACHED, "File-backed pages: external + purgeable; reclaimable on demand"),
        ("Free", m.free, memory_hue::FREE, "Total − (app + wired + compressed + cached)"),
    ];
    let mut cy = y;
    cy += table_head(ui, "Breakdown", Some("Of RAM"), x, cy, w);

    // The kinds, on the same row grid as the apps beside them: a dot flush with the column's
    // edge, the name, then the amount and the share as a tick meter.
    let (rh, pitch) = (36.0, 38.0);
    let col_x = x + w - COLUMN_W;
    for (name, bytes, color, tip) in &kinds {
        let fraction = *bytes as f64 / total;
        let f = Figure { text: percent_text(fraction * 100.0), fraction, active: *bytes > 0, color: *color };
        let dot = if *name == "Free" { None } else { Some(*color) };
        kind_row(ui, &format!("memory.kind.{name}"), name, &fmt::bytes(*bytes), tip, dot, &f, col_x, x, cy, w, rh);
        cy += pitch;
    }

    // Under them, in a sixth row, the whole of memory as one long tick meter across the column:
    // each tick in the colour of the kind it falls in, free memory left unlit. It sits on that
    // row's middle, level with the sixth app beside it.
    let parts: Vec<(f64, Color)> = kinds[..4].iter().map(|k| (k.1 as f64 / total, k.2)).collect();
    tick_strip(ui, &parts, x, cy + rh / 2.0, w);
    cy += rh;
    cy - y
}

/// A whole as one long tick meter across a column, centred on `mid`: each tick in the colour
/// of the part it falls in, in order, and what the parts leave over unlit.
pub(super) fn tick_strip(ui: &Ui, parts: &[(f64, Color)], x: f64, mid: f64, w: f64) {
    if ui.dry() {
        return;
    }
    let tick_h = 14.0;
    // Flush with the column at both ends, the ticks about four points apart, each on a whole
    // device pixel so none of them blurs.
    let n = ((w + 2.0) / 4.0).round().max(2.0) as usize;
    let step = (w - 2.0) / (n - 1) as f64;
    let ends: Vec<f64> = parts
        .iter()
        .scan(0.0, |acc, p| {
            *acc += p.0;
            Some(*acc)
        })
        .collect();
    for i in 0..n {
        let at = (i as f64 + 0.5) / n as f64;
        let color = ends.iter().position(|e| at < *e).map_or(shade::TRACK, |k| parts[k].1);
        ui.p.fill_round(Rect::new(x + (i as f64 * step * 2.0).round() / 2.0, mid - tick_h / 2.0, 2.0, tick_h), 1.0, color);
    }
}

/// The value of a series at a moment: the reading nearest it.
fn value_at(points: &[TimedValue], date: f64) -> f64 {
    points.iter().min_by(|a, b| (a.date - date).abs().total_cmp(&(b.date - date).abs())).map_or(0.0, |p| p.value)
}

/// Two series added reading by reading, each of the first's readings matched with the second's
/// nearest.
fn sum_series(a: &[TimedValue], b: &[TimedValue]) -> Vec<TimedValue> {
    a.iter()
        .enumerate()
        .map(|(i, p)| {
            let other = b.get(i).filter(|q| q.date == p.date).map_or_else(|| value_at(b, p.date), |q| q.value);
            TimedValue { date: p.date, value: p.value + other }
        })
        .collect()
}

/// The disk page: how much is moving to and from the disks now and over the range, then the
/// volumes beside the apps doing the reading and writing.
pub fn disk(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Disk);
    let d = &st.snapshot.disk;
    let reads = st.series_steps(MetricKey::DiskRead, range, 360);
    let writes = st.series_steps(MetricKey::DiskWrite, range, 360);
    let peak = sum_series(&st.series(MetricKey::DiskRead, range, usize::MAX), &st.series(MetricKey::DiskWrite, range, usize::MAX)).iter().map(|p| p.value).reduce(f64::max);
    // Everything moving, with the reading drawn over it in peach: the green band left showing
    // above is the writing.
    let total = sum_series(&reads, &writes);
    let mut chart = TimeChart::new("disk.chart", vec![Series::new("Write", status::GOOD, total), Series::new("Read", series::OVER, reads)], range.seconds(), st.snapshot.date);
    chart.layered = true;
    chart.scale = Scale::Auto { floor: 256.0 * 1024.0, cap: f64::INFINITY };
    chart.binary = true;
    chart.format = &fmt::rate;
    chart.quiet_text = "No disk I/O";
    let since = fmt::when(st.started, st.snapshot.date);
    let stats = [
        Stat { label: "Peak", value: peak.map_or("—".into(), fmt::rate), tip: Some(format!("Highest read + write sample, {}", st.span_label(range))) },
        Stat { label: "Read", value: fmt::bytes(d.total_read), tip: Some(format!("Bytes read, all IOBlockStorageDriver disks, since {since}")) },
        Stat { label: "Written", value: fmt::bytes(d.total_written), tip: Some(format!("Bytes written, all IOBlockStorageDriver disks, since {since}")) },
    ];
    let busy = |r: f64, w: f64| if text::flow_idle(r, w) { shade::TEXT3 } else { status::GOOD };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => {
            let r = v.get(1).copied().unwrap_or(0.0);
            let w = (v[0] - r).max(0.0);
            (flow_total(r, w), busy(r, w), format!("{} · read {}, write {}", time_label(date, range.seconds()), fmt::rate(r), fmt::rate(w)))
        }
        None => {
            let (r, w) = flow_parts(d.read_rate, d.write_rate);
            (flow_total(d.read_rate, d.write_rate), busy(d.read_rate, d.write_rate), format!("Read {r} · write {w}"))
        }
    };
    let mut cy = y;
    let (lead_h, moment) = lead(ui, st, Page::Disk, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += 44.0;
    cy += beside_top_apps(app, ui, "disk.top", AppMetric::Disk, "Disk", 380.0, range, moment, x, cy, w, |ui, x, y, w| storage(ui, d, x, y, w));
    cy - y
}

/// Below the disk page's line: where the startup disk's space has gone, as the memory page
/// breaks down memory, then any other volumes mounted. The drive itself is on the Specs page.
fn storage(ui: &mut Ui, d: &velm_core::models::DiskSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    let Some(boot) = d.boot() else {
        cy += table_head(ui, "Storage", None, x, cy, w);
        ui.p.text_in("No browsable volumes mounted", Typo::BODY, shade::TEXT2, Rect::new(x, cy, w, 36.0), Align::Left, Truncate::Tail);
        return cy + 36.0 - y;
    };
    cy += storage_breakdown(ui, boot, d.startup.as_ref(), x, cy, w);

    let others: Vec<_> = d.volumes.iter().filter(|v| !std::ptr::eq(*v, boot)).collect();
    if !others.is_empty() {
        cy += 40.0;
        cy += other_volumes(ui, &others, x, cy, w);
    }
    cy - y
}

/// The startup disk's space by kind, each a row with its share of the disk, then the whole as
/// one long tick meter. Without the APFS layout (an older macOS, another file system) the used
/// space is one kind.
fn storage_breakdown(ui: &mut Ui, v: &velm_core::models::VolumeInfo, layout: Option<&velm_core::models::StartupLayout>, x: f64, y: f64, w: f64) -> f64 {
    let total = v.total.max(1) as f64;
    let purgeable = v.purgeable();
    // Free outright; purgeable space is shown on its own.
    let free = v.available - purgeable;
    let mut kinds: Vec<(&str, u64, Color, String)> = match layout {
        Some(l) => {
            let support = l.support(v.total, free);
            vec![
                ("Apps & data", l.data.saturating_sub(purgeable), memory_hue::APP, format!("The Data volume, {} (ATTR_VOL_SPACEUSED), less what macOS can purge", fmt::storage(l.data))),
                (
                    "macOS",
                    l.system + support,
                    memory_hue::WIRED,
                    format!("The sealed system volume, {}, and Preboot, Recovery, Update and snapshots, {}", fmt::storage(l.system), fmt::storage(support)),
                ),
                ("Swap", l.swap, memory_hue::COMPRESSED, "The VM volume: swap files and the sleep image".to_string()),
            ]
        }
        None => vec![("Used", v.total.saturating_sub(v.available), memory_hue::APP, "Total − available for important use".to_string())],
    };
    if purgeable > 0 {
        kinds.push(("Purgeable", purgeable, memory_hue::CACHED, "Caches, iCloud copies and old updates macOS removes as space is needed; Finder counts it as available".to_string()));
    }
    kinds.push(("Free", free, memory_hue::FREE, format!("kCFURLVolumeAvailableCapacityKey · {} available for important use, with purgeable", fmt::storage(v.available))));

    let mut cy = y;
    cy += table_head(ui, &v.name, Some("Of disk"), x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    let col_x = x + w - COLUMN_W;
    for (name, bytes, color, tip) in &kinds {
        let fraction = (*bytes as f64 / total).min(1.0);
        let f = Figure { text: percent_text(fraction * 100.0), fraction, active: *bytes > 0, color: *color };
        let dot = if *name == "Free" { None } else { Some(*color) };
        kind_row(ui, &format!("disk.kind.{name}"), name, &fmt::storage(*bytes), tip, dot, &f, col_x, x, cy, w, rh);
        cy += pitch;
    }
    // The whole disk in a row of its own: each tick in its kind's colour, free space unlit.
    let parts: Vec<(f64, Color)> = kinds.iter().filter(|k| k.0 != "Free").map(|k| (k.1 as f64 / total, k.2)).collect();
    tick_strip(ui, &parts, x, cy + rh / 2.0, w);
    cy += rh;
    cy - y
}

/// Volumes besides the startup disk, as the memory page lists its kinds: each a dot and name,
/// its free space, and how full it is as a tick meter that turns amber, orange and red as it fills.
fn other_volumes(ui: &mut Ui, volumes: &[&velm_core::models::VolumeInfo], x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += table_head(ui, "Other volumes", Some("Used"), x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    let col_x = x + w - COLUMN_W;
    for v in volumes {
        let used = v.used_fraction();
        let color = load_color(used);
        let f = Figure { text: percent_text(used * 100.0), fraction: used, active: true, color };
        let mut traits = vec![if v.internal { "Internal" } else { "External" }];
        if v.ejectable {
            traits.push("ejectable");
        }
        if v.read_only {
            traits.push("read-only");
        }
        let tip = format!("{} used of {} · {} free · {} · {}", fmt::storage(v.used()), fmt::storage(v.total), fmt::storage(v.available), v.file_system, traits.join(", "));
        let free = format!("{} free", fmt::storage(v.available));
        kind_row(ui, &format!("disk.volume.{}", v.name), &v.name, &free, &tip, Some(color), &f, col_x, x, cy, w, rh);
        cy += pitch;
    }
    cy - pitch + rh - y
}

fn connection_facts(n: &NetworkSnapshot) -> Vec<(String, String)> {
    let interface = match (&n.primary_kind, &n.primary_interface) {
        (Some(k), Some(i)) => format!("{k} ({i})"),
        (None, Some(i)) => i.clone(),
        _ => "—".into(),
    };
    let mut facts = vec![("Interface".to_string(), interface)];
    if let Some(ip) = n.primary().and_then(|p| p.ipv4.clone()) {
        facts.push(("IP address".into(), ip));
    }
    if let Some(r) = &n.router {
        facts.push(("Router".into(), r.clone()));
    }
    // Addresses a person would recognise first.
    let mut dns = n.dns.clone();
    dns.sort_by_key(|d| d.contains(':'));
    if !dns.is_empty() {
        facts.push(("DNS".into(), dns.iter().take(2).cloned().collect::<Vec<_>>().join(", ")));
    }
    if n.vpn_active {
        facts.push(("VPN".into(), "Active".into()));
    }
    facts
}

/// The network page: how much is moving in and out now and over the range, then the
/// connection beside the apps doing the talking.
pub fn network(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Network);
    let n = &st.snapshot.network;
    let offline = n.primary_interface.is_none();
    let downs = st.series_steps(MetricKey::NetDown, range, 360);
    let ups = st.series_steps(MetricKey::NetUp, range, 360);
    let peak = sum_series(&st.series(MetricKey::NetDown, range, usize::MAX), &st.series(MetricKey::NetUp, range, usize::MAX)).iter().map(|p| p.value).reduce(f64::max);
    // Everything moving, with the downloading drawn over it in peach: the green band left
    // showing above is the uploading.
    let total = sum_series(&downs, &ups);
    let mut chart = TimeChart::new("network.chart", vec![Series::new("Upload", status::GOOD, total), Series::new("Download", series::OVER, downs)], range.seconds(), st.snapshot.date);
    chart.layered = true;
    chart.scale = Scale::Auto { floor: 16.0 * 1024.0, cap: f64::INFINITY };
    chart.binary = true;
    chart.format = &fmt::net_rate;
    chart.empty_text = if offline { "No primary network interface" } else { "No samples yet" };
    chart.quiet_text = "No traffic";
    let since = fmt::when(st.started, st.snapshot.date);
    let stats = [
        Stat { label: "Peak", value: peak.map_or("—".into(), fmt::net_rate), tip: Some(format!("Highest down + up sample, {}", st.span_label(range))) },
        Stat { label: "Received", value: fmt::bytes(n.session_in), tip: Some(format!("Bytes received on all interfaces since {since}")) },
        Stat { label: "Sent", value: fmt::bytes(n.session_out), tip: Some(format!("Bytes sent on all interfaces since {since}")) },
    ];
    let busy = |d: f64, u: f64| if text::flow_idle(d, u) { shade::TEXT3 } else { status::GOOD };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => {
            let d = v.get(1).copied().unwrap_or(0.0);
            let u = (v[0] - d).max(0.0);
            (text::net_flow_total(d, u), busy(d, u), format!("{} · down {}, up {}", time_label(date, range.seconds()), fmt::net_rate(d), fmt::net_rate(u)))
        }
        None if offline => ("Offline".into(), status::WARNING, "No PrimaryInterface in State:/Network/Global/IPv4".into()),
        None => {
            let (d, u) = text::net_flow_parts(n.down_rate, n.up_rate);
            let via = n.primary_kind.as_deref().map(|k| format!(" · {k}")).unwrap_or_default();
            (text::net_flow_total(n.down_rate, n.up_rate), busy(n.down_rate, n.up_rate), format!("Down {d} · up {u}{via}"))
        }
    };
    let mut cy = y;
    let (lead_h, moment) = lead(ui, st, Page::Network, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += 44.0;
    let facts = if offline { vec![("Primary interface".to_string(), "None".to_string())] } else { connection_facts(n) };
    cy += beside_top_apps(app, ui, "network.top", AppMetric::Network, "Traffic", 380.0, range, moment, x, cy, w, |ui, x, y, w| fact_rows(ui, "Connection", &facts, x, y, w));
    cy - y
}

/// Facts as a table on the app list's grid: each name quiet on the left, its value on the right.
pub(super) fn fact_rows(ui: &mut Ui, title: &str, facts: &[(String, String)], x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += table_head(ui, title, None, x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    for (name, value) in facts {
        let nw = ui.p.text_width(name, Typo::ROW).min(w * 0.4);
        ui.p.text_in(name, Typo::ROW, shade::TEXT2, Rect::new(x, cy, nw, rh), Align::Left, Truncate::Tail);
        let vx = x + nw + 16.0;
        ui.p.text_in(value, Typo::ROW, shade::TEXT, Rect::new(vx, cy, x + w - vx, rh), Align::Right, Truncate::Middle);
        cy += pitch;
    }
    cy - pitch + rh - y
}


/// Temperature colours from the bottom up, in °C: mint while the chip is comfortable, warming
/// to coral as it nears the point where macOS starts holding it back.
pub(super) fn heat_zones() -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, status::GOOD), (70.0, status::WARNING), (85.0, status::SERIOUS), (95.0, status::CRITICAL)]
}

/// A temperature's colour.
pub(super) fn heat_color(celsius: f64) -> Color {
    zone_color(&heat_zones(), celsius)
}

/// The sensors page's dot: the hotter of what the sensors read and what macOS says of it, so a
/// Mac being held back never shows calm, and the dot always matches a colour of the line.
pub(super) fn sensors_dot(celsius: f64, thermal: ThermalLevel) -> Color {
    let zones = heat_zones();
    let by_heat = if celsius.is_nan() { 0 } else { zone_of(&zones, celsius) };
    let by_state = match thermal {
        ThermalLevel::Nominal => 0,
        ThermalLevel::Fair => 1,
        ThermalLevel::Serious => 2,
        ThermalLevel::Critical => 3,
    };
    zones[by_heat.max(by_state).min(zones.len() - 1)].1
}

/// How far along a temperature is, from room temperature to as hot as a Mac's chip runs.
fn heat_fraction(celsius: f64) -> f64 {
    ((celsius - 20.0) / (105.0 - 20.0)).clamp(0.0, 1.0)
}

/// The sensors, gathered into what a person would recognise, each group's readings in order.
fn sensor_groups(s: &SensorSnapshot) -> Vec<(&'static str, Vec<f64>)> {
    SensorGroup::ALL
        .into_iter()
        .map(|g| (g.label(), s.temperatures.iter().filter(|t| t.group == g).map(|t| t.celsius).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The sensors page, laid out as the other hardware pages are: the hottest reading as one big
/// figure over its line, then the temperatures beside the fans.
pub fn sensors(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Sensors);
    let s = &st.snapshot.sensors;
    let f = st.settings.fahrenheit;
    let t = |c: f64| fmt::temperature(c, f);
    let thermal = s.thermal;
    let state = format!("thermal state {}", thermal.label().to_lowercase());
    let hottest = s.hottest().map(|r| r.celsius);
    let now = hottest.unwrap_or(f64::NAN);

    let points = st.series_steps(MetricKey::Temperature, range, 360);
    let all = st.series(MetricKey::Temperature, range, usize::MAX);
    let axis = temperature_bounds(f, all.iter().map(|p| p.value).chain(hottest).reduce(f64::max));
    let mut chart = TimeChart::new("sensors.chart", vec![Series::new("Hottest", heat_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = heat_zones();
    chart.scale = Scale::Fixed(axis.1);
    chart.baseline = axis.0;
    chart.format = &t;
    chart.empty_text = "No temperature sensors read";

    let stats = [
        Stat { label: "Peak", value: peak_text(app, MetricKey::Temperature, range, t), tip: Some(peak_tip(app, MetricKey::Temperature, range)) },
        Stat { label: "Average", value: time_weighted(&all).map_or("—".into(), |a| t(a.0)), tip: Some(format!("Time-weighted average of the hottest sensor, {}", st.span_label(range))) },
    ];
    let dot = sensors_dot(now, thermal);
    let count = s.chip_count();
    let of = if s.temperatures.iter().any(|t| t.group.is_chip()) { "chip sensors" } else { "sensors" };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (t(v[0]), heat_color(v[0]), time_label(date, range.seconds())),
        None if hottest.is_none() => (thermal.label().into(), dot, "No temperature sensors read · thermal state from ProcessInfo".into()),
        None => (t(now), dot, format!("{} · hottest of {} {of} · {state}", s.hottest().map_or("", |h| h.name.as_str()), fmt::count(count as i64))),
    };
    let mut cy = y;
    let (lead_h, _) = lead(ui, st, Page::Sensors, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += 44.0;

    let gap = 56.0;
    let side_by_side = w >= 380.0 * 2.0 + gap;
    let cw = if side_by_side { (w - gap) / 2.0 } else { w };
    // On the left the temperatures, then the lid and the light; on the right the fans, then
    // the USB-C ports.
    let mut left_h = temperature_table(ui, s, f, x, cy, cw);
    let facts = surroundings(s);
    if !facts.is_empty() {
        left_h += 40.0;
        left_h += fact_rows(ui, "Lid and light", &facts, x, cy + left_h, cw);
    }
    let (rx, ry) = if side_by_side { (x + cw + gap, cy) } else { (x, cy + left_h + 40.0) };
    let mut right_h = fan_table(ui, s, rx, ry, cw);
    if !s.ports.is_empty() {
        right_h += 40.0;
        right_h += port_table(ui, s, rx, ry + right_h, cw);
    }
    let bottom = if side_by_side { cy + left_h.max(right_h) } else { ry + right_h };
    bottom - y
}

/// Each USB-C port: what its power-delivery controller calls the partner, the bus voltage, and
/// the power on it, whichever way it flows.
fn port_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += table_head(ui, "USB-C ports", Some("Power"), x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    let col_x = x + w - COLUMN_W;
    for port in &s.ports {
        let live = port.is_live();
        let watts = port.watts();
        let name = match (&port.partner, live) {
            (Some(p), true) => format!("Port {} · {p}", port.id),
            _ => format!("Port {}", port.id),
        };
        let (amount, figure, tip) = if live {
            (
                format!("{:.2} V", port.volts),
                fmt::power(watts),
                format!("Port {} (SMC D{}): {}{:.2} V × {:.3} A = {}", port.id, port.id, port.partner.as_ref().map(|p| format!("{p} · ")).unwrap_or_default(), port.volts, port.amps, fmt::power(watts)),
            )
        } else {
            ("No power".to_string(), "—".to_string(), format!("Port {} (SMC D{}): no voltage on the bus", port.id, port.id))
        };
        // Against 100 W, the most a USB-C cable carries without the extended power range.
        let fig = Figure { text: figure, fraction: if live { (watts / 100.0).clamp(0.01, 1.0) } else { 0.0 }, active: live, color: series::ONE };
        kind_row(ui, &format!("sensors.port.{}", port.id), &name, &amount, &tip, live.then_some(series::ONE), &fig, col_x, x, cy, w, rh);
        cy += pitch;
    }
    cy - pitch + rh - y
}

/// The lid's angle and the light around the Mac, as facts.
fn surroundings(s: &SensorSnapshot) -> Vec<(String, String)> {
    let mut facts = Vec::new();
    if let Some(a) = s.lid_angle {
        facts.push(("Lid angle".to_string(), format!("{}°", a.round() as i64)));
    }
    if let Some(lux) = s.ambient_lux {
        let light = match s.light_kelvin {
            Some(k) => format!("{} lux · {} K", fmt::count(fmt::whole(lux)), fmt::count(fmt::whole(k / 10.0) * 10)),
            None => format!("{} lux", fmt::count(fmt::whole(lux))),
        };
        facts.push(("Ambient light".to_string(), light));
    }
    facts
}

/// Each group of sensors as the memory page lists its kinds: how many sensors it has, then its
/// hottest reading as a tick meter and a figure, in the colour of its heat.
fn temperature_table(ui: &mut Ui, s: &SensorSnapshot, f: bool, x: f64, y: f64, w: f64) -> f64 {
    let t = |c: f64| fmt::temperature(c, f);
    let mut cy = y;
    cy += table_head(ui, "Temperatures", Some("Hottest"), x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    let groups = sensor_groups(s);
    if groups.is_empty() {
        ui.p.text_in("No temperature sensors read", Typo::BODY, shade::TEXT2, Rect::new(x, cy, w, rh), Align::Left, Truncate::Tail);
        return cy + rh - y;
    }
    let col_x = x + w - COLUMN_W;
    for (name, readings) in &groups {
        let high = readings.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let low = readings.iter().copied().fold(f64::INFINITY, f64::min);
        let avg = readings.iter().sum::<f64>() / readings.len() as f64;
        let color = heat_color(high);
        let fig = Figure { text: t(high), fraction: heat_fraction(high), active: true, color };
        let (amount, tip) = if readings.len() == 1 {
            ("1 sensor".to_string(), format!("{name}: {}", t(high)))
        } else {
            (format!("{} sensors", readings.len()), format!("{name}, {} sensors · min {}, mean {}, max {}", readings.len(), t(low), t(avg), t(high)))
        };
        kind_row(ui, &format!("sensors.group.{name}"), name, &amount, &tip, Some(color), &fig, col_x, x, cy, w, rh);
        cy += pitch;
    }
    cy - pitch + rh - y
}

/// The fans, each at its speed and what share of its top speed that is.
fn fan_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += table_head(ui, "Fans", Some("Of max rpm"), x, cy, w);
    let (rh, pitch) = (36.0, 38.0);
    if s.fans.is_empty() {
        ui.p.text_in("No fans reported by the SMC", Typo::BODY, shade::TEXT2, Rect::new(x, cy, w, rh), Align::Left, Truncate::Tail);
        return cy + rh - y;
    }
    let col_x = x + w - COLUMN_W;
    for fan in &s.fans {
        let on = fan.rpm >= 1.0;
        let fraction = if on && fan.max_rpm > 0.0 { (fan.rpm / fan.max_rpm).clamp(0.01, 1.0) } else { 0.0 };
        let color = load_color(fraction);
        let text = if fan.max_rpm > 0.0 { format!("{}%", ((fan.rpm / fan.max_rpm).clamp(0.0, 1.0) * 100.0).round() as i64) } else { "—".into() };
        let fig = Figure { text, fraction, active: on, color };
        let rpm = |v: f64| format!("{} rpm", fmt::count(fmt::whole(v)));
        let amount = if on { rpm(fan.rpm) } else { "Off".to_string() };
        let mut tip = if on { format!("Fan {}: {}", fan.id, rpm(fan.rpm)) } else { format!("Fan {}: stopped", fan.id) };
        if let Some(target) = fan.target_rpm {
            tip += &format!(" · target {}", rpm(target));
        }
        if fan.max_rpm > 0.0 {
            tip += &format!(" · runs from {} to {}", fmt::count(fmt::whole(fan.min_rpm)), rpm(fan.max_rpm));
        } else {
            tip += " · max not reported";
        }
        if fan.manual {
            tip += " · under manual control";
        }
        // The SMC's own fan number (F0Ac, F1Ac), from 0.
        let name = format!("Fan {}", fan.id);
        kind_row(ui, &format!("sensors.fan.{}", fan.id), &name, &amount, &tip, on.then_some(color), &fig, col_x, x, cy, w, rh);
        cy += pitch;
    }
    cy - pitch + rh - y
}
