//! The hardware pages: CPU, memory, GPU, disk, network and sensors.

use super::common::{app_list, core_list, core_list_width, fact_rows, figure_cell, percent_text, range_tabs, rows, rows_level_with, side_stat, side_stat_height, table_head, Figure, COLUMN_GAP, COLUMN_W, TABLE_HEAD_H};
use super::past;
use super::text::{self, flow_parts, flow_total};
use crate::app::App;
use crate::store::Store;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{load_color, load_zones, temperature_bounds, time_label, time_weighted, zone_color, zone_of, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{ascender, line_height, Align, Truncate};
use crate::ui::theme::metrics::{self, LIST_PITCH, LIST_ROW};
use crate::ui::theme::{memory_hue, pressure_severity, series, severity_color, shade, status, Color, Typo};
use crate::ui::widgets::{beside, glow_dot, page_header, quiet_row, stack, two_columns};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::models::{NetworkSnapshot, SensorGroup, SensorSnapshot, ThermalLevel};

/// A supporting figure beside the headline: its name, the figure, and what it means on hover.
pub(super) struct Stat {
    pub label: &'static str,
    pub value: String,
    pub tip: Option<String>,
}

impl Stat {
    pub fn new(label: &'static str, value: String, tip: impl Into<String>) -> Stat {
        Stat { label, value, tip: Some(tip.into()) }
    }

    /// A reading's highest over the range, and when it was reached.
    pub fn peak(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let peak = st.peak(key, range);
        let when = peak.as_ref().map(|p| format!(", at {}", fmt::when(p.date, st.snapshot.date))).unwrap_or_default();
        Stat::new("Peak", peak.map_or("—".into(), |p| f(p.value)), format!("Highest sample {}{when}", st.span_label(range)))
    }

    /// A reading's average over the range, by how long each value held.
    pub fn average(st: &Store, key: MetricKey, range: ChartRange, f: impl Fn(f64) -> String) -> Stat {
        let value = time_weighted(&st.series(key, range, usize::MAX)).map_or("—".into(), |t| f(t.0));
        Stat::new("Average", value, format!("Time-weighted average, {}", st.span_label(range)))
    }
}

/// The top of a hardware page, the Overview's way: the page's name and the range tabs, then a
/// lit dot and one big figure over a caption, a few supporting figures on the right, and the
/// figure's stepped line over the range. `read` turns the reading under the pointer (its time
/// and each series' value), or the latest when nothing is pointed at, into the figure, the dot's colour and
/// the caption. Its ranges run from the last minute to as far back as the history is kept.
/// Returns the height, with the gap under it, and the moment under the pointer when the line is
/// pointed at.
fn lead(ui: &mut Ui, st: &Store, page: Page, mut chart: TimeChart, stats: &[Stat], read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String), x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    chart.stepped = true;
    let (h, moment) = lead_over(ui, st, page, &st.page_ranges(page), st.chart_range(page), chart, stats, read, x, y, w);
    (h + metrics::LEAD_GAP, moment)
}

/// `lead`, over ranges of the page's own choosing, with the chart drawn as it comes.
pub(super) fn lead_over(ui: &mut Ui, st: &Store, page: Page, ranges: &[ChartRange], range: ChartRange, mut chart: TimeChart, stats: &[Stat], read: impl Fn(Option<(f64, &[f64])>) -> (String, Color, String), x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let mut cy = y + page_header(ui, st.title(page), x, y, w, |ui, right, ty| {
        if ranges.len() > 1 {
            range_tabs(ui, page, ranges, right, ty, range);
        }
    });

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
pub(super) fn beside_top_apps(app: &App, ui: &mut Ui, metric: AppMetric, column: &str, min_col: f64, range: ChartRange, moment: Option<f64>, x: f64, y: f64, w: f64, left: impl FnOnce(&mut Ui, f64, f64, f64) -> f64) -> f64 {
    let key = &format!("top.{metric:?}");
    let (cw, side_by_side) = two_columns(w, min_col);
    let left_h = left(ui, x, y, cw);
    let (rx, ry) = if side_by_side { (x + cw + metrics::COLUMN_SPACE, y) } else if left_h > 0.0 { (x, y + left_h + metrics::SECTION_GAP) } else { (x, y) };
    let count = if side_by_side { rows_level_with(left_h - TABLE_HEAD_H).max(5) } else { 5 };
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
        Stat::peak(st, MetricKey::Cpu, range, share),
        Stat::average(st, MetricKey::Cpu, range, share),
        Stat::new("Load avg", format!("{:.2}", cpu.load1), format!("getloadavg(): {:.2} (1m), {:.2} (5m), {:.2} (15m), over {} logical CPUs", cpu.load1, cpu.load5, cpu.load15, cpu.cores.len())),
    ];
    if let Some(p) = cpu.power {
        stats.push(Stat::new("Power", fmt::power(p), "CPU Energy over the last sample · IOReport Energy Model"));
    }
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), load_color(v[0]), time_label(date, range.seconds())),
        None => (share(now), load_color(now), format!("user {} · system {} · idle {}", share(cpu.user), share(cpu.system), share(cpu.idle))),
    };
    let (lead_h, moment) = lead(ui, st, Page::Cpu, chart, &stats, read, x, y, w);
    // Side by side only when each half still has room for the cores in two columns.
    let min_col = if cpu.cores.is_empty() { f64::INFINITY } else { core_list_width(2) };
    lead_h + beside_top_apps(app, ui, AppMetric::Cpu, "CPU", min_col, range, moment, x, y + lead_h, w, |ui, x, y, w| {
        if cpu.cores.is_empty() { 0.0 } else { core_list(ui, &cpu.cores, &cpu.clocks, x, y, w) }
    })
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
    let swap = Stat::new("Swap", fmt::bytes(m.swap_used), format!("vm.swapusage: {} used of {} allocated", fmt::bytes(m.swap_used), fmt::bytes(m.swap_total)));
    let stats = [
        Stat::peak(st, MetricKey::Memory, range, share),
        Stat::average(st, MetricKey::Memory, range, share),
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
    let (lead_h, moment) = lead(ui, st, Page::Memory, chart, &stats, read, x, y, w);
    lead_h + beside_top_apps(app, ui, AppMetric::Memory, "Memory", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| memory_breakdown(ui, m, x, y, w))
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
    let mut stats = vec![
        Stat::peak(st, MetricKey::Gpu, range, share),
        Stat::average(st, MetricKey::Gpu, range, share),
    ];
    if let Some(mhz) = g.clock_mhz {
        let top = g.max_mhz.map(|m| format!(", of {} at most", fmt::clock(m))).unwrap_or_default();
        stats.push(Stat::new("Clock", fmt::clock(mhz), format!("Average while the GPU was on{top} · IOReport GPU Performance States")));
    }
    if let Some(p) = g.power {
        stats.push(Stat::new("Power", fmt::power(p), "GPU Energy over the last sample · IOReport Energy Model"));
    }
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), load_color(v[0]), time_label(date, range.seconds())),
        None => (share(now), load_color(now), "Device Utilization % (IOAccelerator)".to_string()),
    };
    let (lead_h, moment) = lead(ui, st, Page::Gpu, chart, &stats, read, x, y, w);
    let mac_total = st.snapshot.memory.total;
    lead_h + beside_top_apps(app, ui, AppMetric::Gpu, "GPU", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| gpu_memory(ui, g, mac_total, x, y, w))
}

/// The graphics processor's memory, as the memory page lists its kinds: what it is using and
/// what macOS has set aside for it, each with its share of the Mac's memory.
fn gpu_memory(ui: &mut Ui, g: &velm_core::models::GpuSnapshot, mac_total: u64, x: f64, y: f64, w: f64) -> f64 {
    let total = mac_total.max(1) as f64;
    let kinds: [(&str, u64, Color, &str); 2] = [
        ("In use", g.memory_in_use, series::ONE, "IOAccelerator \"In use system memory\": unified memory the GPU is using now"),
        ("Allocated", g.memory_allocated, memory_hue::CACHED, "IOAccelerator \"Alloc system memory\": unified memory allocated to the GPU, shared with the CPU"),
    ];
    let kinds: Vec<Kind> = kinds.iter().map(|(name, bytes, color, tip)| Kind::share(name, fmt::bytes(*bytes), *tip, *color, *bytes as f64, total)).collect();
    kind_table(ui, "gpu.kind", "GPU memory", Some("Of RAM"), "", &kinds, None, x, y, w)
}

/// One row of a breakdown: what it is, how much, what that means on hover, its dot (hollow
/// when None), and its share as a figure column shows it.
pub(super) struct Kind {
    pub name: String,
    pub amount: String,
    pub tip: String,
    pub dot: Option<Color>,
    pub figure: Figure,
}

impl Kind {
    pub fn new(name: impl Into<String>, amount: impl Into<String>, tip: impl Into<String>, dot: Option<Color>, figure: Figure) -> Kind {
        Kind { name: name.into(), amount: amount.into(), tip: tip.into(), dot, figure }
    }

    /// A kind that is a share of a whole: its figure the share, lit in the kind's colour.
    pub fn share(name: &str, amount: String, tip: impl Into<String>, color: Color, part: f64, whole: f64) -> Kind {
        let fraction = (part / whole).min(1.0);
        Kind::new(name, amount, tip, Some(color), Figure { text: percent_text(fraction * 100.0), fraction, active: part > 0.0, color })
    }
}

/// A breakdown as a table: its head, then each kind as a row (see `kind_row`), or `empty`
/// quietly when there are none. Given `whole`, the parts follow as one long tick meter in a row
/// of their own (see `tick_strip`). Returns the height.
pub(super) fn kind_table(ui: &mut Ui, key: &str, title: &str, right: Option<&str>, empty: &str, kinds: &[Kind], whole: Option<&[(f64, Color)]>, x: f64, y: f64, w: f64) -> f64 {
    let head = table_head(ui, title, right, x, y, w);
    head + if kinds.is_empty() && !empty.is_empty() { quiet_row(ui, empty, x, y + head, w) } else { kind_rows(ui, key, kinds, whole, x, y + head, w) }
}

/// `kind_table` without its head.
pub(super) fn kind_rows(ui: &mut Ui, key: &str, kinds: &[Kind], whole: Option<&[(f64, Color)]>, x: f64, y: f64, w: f64) -> f64 {
    let col_x = x + w - COLUMN_W;
    let mut h = rows(ui, kinds, y, |ui, k, ry| kind_row(ui, &format!("{key}.{}", k.name), k, col_x, x, ry, w));
    if let Some(parts) = whole {
        // Level with the next row of the app list beside it.
        let top = y + h + if kinds.is_empty() { 0.0 } else { LIST_PITCH - LIST_ROW };
        tick_strip(ui, parts, x, top + LIST_ROW / 2.0, w);
        h = top + LIST_ROW - y;
    }
    h
}

/// One row of a breakdown, on the app list's grid: a dot (hollow when it has none) flush with
/// the column's edge, the name, the amount, then the share as a tick meter and a figure.
pub(super) fn kind_row(ui: &mut Ui, key: &str, k: &Kind, col_x: f64, x: f64, y: f64, w: f64) {
    let rh = LIST_ROW;
    let mid = y + rh / 2.0;
    ui.hit(crate::ui::ctx::id(key), Rect::new(x, y, w, rh), None);
    ui.tip(&k.tip);
    let at = Point::new(x + 4.0, mid);
    match k.dot {
        Some(c) => ui.p.circle(at, 4.0, c),
        None => {
            ui.p.circle(at, 4.0, shade::TEXT3);
            ui.p.circle(at, 3.0, shade::BASE);
        }
    }
    let amount_w = 110.0;
    let amount_x = col_x - COLUMN_GAP - amount_w;
    ui.p.text_in(&k.name, Typo::ROW, shade::TEXT, Rect::new(x + 20.0, y, (amount_x - 12.0 - x - 20.0).max(0.0), rh), Align::Left, Truncate::Middle);
    ui.p.text_in(&k.amount, Typo::BODY, shade::TEXT3, Rect::new(amount_x, y, amount_w, rh), Align::Right, Truncate::Tail);
    figure_cell(ui, &k.figure, col_x, mid, Typo::BODY);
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
    // Under the kinds, in a sixth row, the whole of memory as one long tick meter across the
    // column: each tick in the colour of the kind it falls in, free memory left unlit.
    let parts: Vec<(f64, Color)> = kinds[..4].iter().map(|k| (k.1 as f64 / total, k.2)).collect();
    let kinds: Vec<Kind> = kinds.iter().map(|(name, bytes, color, tip)| Kind { dot: (*name != "Free").then_some(*color), ..Kind::share(name, fmt::bytes(*bytes), *tip, *color, *bytes as f64, total) }).collect();
    kind_table(ui, "memory.kind", "Breakdown", Some("Of RAM"), "", &kinds, Some(&parts), x, y, w)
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
        Stat::new("Peak", peak.map_or("—".into(), fmt::rate), format!("Highest read + write sample, {}", st.span_label(range))),
        Stat::new("Read", fmt::bytes(d.total_read), format!("Bytes read, all IOBlockStorageDriver disks, since {since}")),
        Stat::new("Written", fmt::bytes(d.total_written), format!("Bytes written, all IOBlockStorageDriver disks, since {since}")),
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
    let (lead_h, moment) = lead(ui, st, Page::Disk, chart, &stats, read, x, y, w);
    lead_h + beside_top_apps(app, ui, AppMetric::Disk, "Disk", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| storage(ui, d, x, y, w))
}

/// Below the disk page's line: where the startup disk's space has gone, as the memory page
/// breaks down memory, then any other volumes mounted. The drive itself is on the Specs page.
fn storage(ui: &mut Ui, d: &velm_core::models::DiskSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    let Some(boot) = d.boot() else {
        return kind_table(ui, "disk.kind", "Storage", None, "No browsable volumes mounted", &[], None, x, y, w);
    };
    cy += storage_breakdown(ui, boot, d.startup.as_ref(), x, cy, w);

    let others: Vec<_> = d.volumes.iter().filter(|v| !std::ptr::eq(*v, boot)).collect();
    if !others.is_empty() {
        cy += metrics::SECTION_GAP;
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

    // The whole disk in a row of its own: each tick in its kind's colour, free space unlit.
    let parts: Vec<(f64, Color)> = kinds.iter().filter(|k| k.0 != "Free").map(|k| (k.1 as f64 / total, k.2)).collect();
    let kinds: Vec<Kind> = kinds.into_iter().map(|(name, bytes, color, tip)| Kind { dot: (name != "Free").then_some(color), ..Kind::share(name, fmt::storage(bytes), tip, color, bytes as f64, total) }).collect();
    kind_table(ui, "disk.kind", &v.name, Some("Of disk"), "", &kinds, Some(&parts), x, y, w)
}

/// Volumes besides the startup disk, as the memory page lists its kinds: each a dot and name,
/// its free space, and how full it is as a tick meter that turns amber, orange and red as it fills.
fn other_volumes(ui: &mut Ui, volumes: &[&velm_core::models::VolumeInfo], x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = volumes.iter().map(|v| {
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
        Kind::new(&v.name, format!("{} free", fmt::storage(v.available)), tip, Some(color), f)
    }).collect();
    kind_table(ui, "disk.volume", "Other volumes", Some("Used"), "", &kinds, None, x, y, w)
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
        Stat::new("Peak", peak.map_or("—".into(), fmt::net_rate), format!("Highest down + up sample, {}", st.span_label(range))),
        Stat::new("Received", fmt::bytes(n.session_in), format!("Bytes received on all interfaces since {since}")),
        Stat::new("Sent", fmt::bytes(n.session_out), format!("Bytes sent on all interfaces since {since}")),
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
    let (lead_h, moment) = lead(ui, st, Page::Network, chart, &stats, read, x, y, w);
    let facts = if offline { vec![("Primary interface".to_string(), "None".to_string())] } else { connection_facts(n) };
    lead_h + beside_top_apps(app, ui, AppMetric::Network, "Traffic", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| fact_rows(ui, "Connection", &facts, x, y, w))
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
        Stat::peak(st, MetricKey::Temperature, range, t),
        Stat { tip: Some(format!("Time-weighted average of the hottest sensor, {}", st.span_label(range))), ..Stat::average(st, MetricKey::Temperature, range, t) },
    ];
    let dot = sensors_dot(now, thermal);
    let count = s.chip_count();
    let of = if s.temperatures.iter().any(|t| t.group.is_chip()) { "chip sensors" } else { "sensors" };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (t(v[0]), heat_color(v[0]), time_label(date, range.seconds())),
        None if hottest.is_none() => (thermal.label().into(), dot, "No temperature sensors read · thermal state from ProcessInfo".into()),
        None => (t(now), dot, format!("{} · hottest of {} {of} · {state}", s.hottest().map_or("", |h| h.name.as_str()), fmt::count(count as i64))),
    };
    let (lead_h, _) = lead(ui, st, Page::Sensors, chart, &stats, read, x, y, w);
    // On the left the temperatures, then the lid and the light; on the right the fans, then
    // the USB-C ports.
    let facts = surroundings(s);
    let temperatures = |ui: &mut Ui, x, y, w| temperature_table(ui, s, f, x, y, w);
    let surroundings = |ui: &mut Ui, x, y, w| if facts.is_empty() { 0.0 } else { fact_rows(ui, "Lid and light", &facts, x, y, w) };
    let fans = |ui: &mut Ui, x, y, w| fan_table(ui, s, x, y, w);
    let ports = |ui: &mut Ui, x, y, w| if s.ports.is_empty() { 0.0 } else { port_table(ui, s, x, y, w) };
    lead_h + beside(ui, x, y + lead_h, w, metrics::MIN_COLUMN, |ui, x, y, w| stack(ui, x, y, w, &[&temperatures, &surroundings]), |ui, x, y, w| stack(ui, x, y, w, &[&fans, &ports]))
}

/// Each USB-C port: what its power-delivery controller calls the partner, the bus voltage, and
/// the power on it, whichever way it flows.
fn port_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = s.ports.iter().map(|port| {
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
        Kind::new(name, amount, tip, live.then_some(series::ONE), fig)
    }).collect();
    kind_table(ui, "sensors.port", "USB-C ports", Some("Power"), "", &kinds, None, x, y, w)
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
    let kinds: Vec<Kind> = sensor_groups(s).iter().map(|(name, readings)| {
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
        Kind::new(*name, amount, tip, Some(color), fig)
    }).collect();
    kind_table(ui, "sensors.group", "Temperatures", Some("Hottest"), "No temperature sensors read", &kinds, None, x, y, w)
}

/// The fans, each at its speed and what share of its top speed that is.
fn fan_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = s.fans.iter().map(|fan| {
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
        Kind::new(format!("Fan {}", fan.id), amount, tip, on.then_some(color), fig)
    }).collect();
    kind_table(ui, "sensors.fan", "Fans", Some("Of max rpm"), "No fans reported by the SMC", &kinds, None, x, y, w)
}
