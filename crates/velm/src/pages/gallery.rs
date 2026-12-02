//! Development aid: every hardware page's headline and chart in each state it can show, drawn
//! from made-up readings, so the colours can be checked without loading the Mac. A debug build
//! launched with `--snapshot <folder> --gallery` saves it in place of the pages.

use super::hardware::{heat_color, heat_zones, sensors_dot};
use super::lead::{lead_over, Stat};
use super::power::{charge_color, charge_zones};
use crate::app::App;
use crate::store::{ChartRange, Store};
use crate::ui::chart::{load_color, load_zones, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::paint::line_height;
use crate::ui::theme::{ds, pressure_color, role, subject, Color, Typo};
use std::sync::atomic::{AtomicBool, Ordering};
use velm_core::format as fmt;
use velm_core::history::TimedValue;
use velm_core::link::PageId as Page;
use velm_core::models::{MemoryPressure, ThermalLevel};

static ON: AtomicBool = AtomicBool::new(false);

pub fn enable() {
    ON.store(true, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    cfg!(debug_assertions) && ON.load(Ordering::Relaxed)
}

/// A steady wobble from 0 to 1 along t, different for each seed.
fn wobble(t: f64, seed: f64) -> f64 {
    0.5 + 0.25 * (t * 37.0 + seed).sin() + 0.15 * (t * 91.0 + seed * 2.0).sin() + 0.1 * (t * 13.0 + seed * 3.0).sin()
}

/// Readings across `window` up to `end`, `n` of them, valued by `f` of how far along each is.
fn readings(window: f64, end: f64, n: usize, f: impl Fn(f64) -> f64) -> Vec<TimedValue> {
    (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            TimedValue { date: end - window + t * window, value: f(t) }
        })
        .collect()
}

/// One state: its name, the chart, the figures beside the headline, and the headline itself.
struct Case {
    label: &'static str,
    page: Page,
    ranges: Vec<ChartRange>,
    range: ChartRange,
    chart: TimeChart<'static>,
    stats: Vec<Stat>,
    value: String,
    dot: Color,
    caption: String,
}

fn live(label: &'static str, page: Page, chart: TimeChart<'static>, stats: Vec<Stat>, value: String, dot: Color, caption: &str) -> Case {
    Case { label, page, ranges: ChartRange::LIVE.to_vec(), range: ChartRange::Five, chart, stats, value, dot, caption: caption.into() }
}

fn stat(label: &'static str, value: String) -> Stat {
    Stat { label, value, tip: None }
}

fn celsius(v: f64) -> String {
    fmt::temperature(v, false)
}

fn key(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn cases(st: &Store) -> Vec<Case> {
    let end = st.snapshot.date;
    let five = ChartRange::Five.seconds();
    let pct = |f: f64| format!("{:.2}%", f * 100.0);
    let mut out = Vec::new();

    // CPU and GPU: the line takes each stretch's load colour, the dot the latest's.
    let loads: [(&'static str, &'static str, f64, f64); 4] = [
        ("CPU · mostly idle", "Mostly idle", 0.02, 0.06),
        ("CPU · comfortable", "Comfortable", 0.15, 0.4),
        ("CPU · busy (amber from 60%)", "Busy", 0.35, 0.7),
        ("CPU · flat out (red from 90%)", "Flat out", 0.7, 0.99),
    ];
    for (i, (label, words, low, high)) in loads.into_iter().enumerate() {
        let pts = readings(five, end, 150, |t| (low + (high - low) * (t * 0.7 + 0.3 * wobble(t, i as f64))).clamp(0.0, 1.0));
        let now = pts.last().map_or(0.0, |p| p.value);
        let mut c = TimeChart::new(key(format!("gallery.cpu.{i}")), vec![Series::new("CPU", load_color(subject::CPU.main, now), pts)], five, end);
        c.zones = load_zones(subject::CPU.main, 1.0);
        c.stepped = true;
        out.push(live(label, Page::Cpu, c, vec![stat("Peak", pct(high)), stat("Load", "4.12".into())], pct(now), load_color(subject::CPU.main, now), words));
    }
    let pts = readings(five, end, 150, |t| (0.1 + 0.9 * wobble(t, 9.0).powi(3) * 1.6).clamp(0.0, 1.0));
    let now = pts.last().map_or(0.0, |p| p.value);
    let mut c = TimeChart::new("gallery.gpu", vec![Series::new("GPU", load_color(subject::GPU.main, now), pts)], five, end);
    c.zones = load_zones(subject::GPU.main, 1.0);
    c.stepped = true;
    out.push(live("GPU · spikes through every zone", Page::Gpu, c, vec![stat("Peak", "100%".into())], pct(now), load_color(subject::GPU.main, now), "Busy · Apple M4 Pro"));

    // Memory: one colour for the whole line, the pressure's.
    for (i, (label, p, level)) in [("Memory · pressure normal", MemoryPressure::Normal, 0.5), ("Memory · pressure warning", MemoryPressure::Warning, 0.8), ("Memory · pressure critical", MemoryPressure::Critical, 0.95)].into_iter().enumerate() {
        // As the Memory page draws it: the line and the dot in the pressure's colour.
        let (color, dot) = (pressure_color(p), pressure_color(p));
        let pts = readings(five, end, 150, |t| (level - 0.04 + 0.04 * wobble(t, i as f64)).min(1.0));
        let now = pts.last().map_or(0.0, |p| p.value);
        let mut c = TimeChart::new(key(format!("gallery.memory.{i}")), vec![Series::new("Memory", color, pts)], five, end);
        c.scale = Scale::Fixed(1.0);
        c.stepped = true;
        out.push(live(label, Page::Memory, c, vec![stat("Peak", pct(level)), stat("Swap", "1.41 GB".into())], pct(now), dot, &format!("pressure {}", p.label().to_lowercase())));
    }

    // Disk and network: everything moving in the first series colour, the reading or downloading
    // over it in the second.
    for (page, name, a, b, quiet) in [(Page::Disk, "Disk", "Write", "Read", false), (Page::Disk, "Disk", "Write", "Read", true), (Page::Network, "Network", "Upload", "Download", false), (Page::Network, "Network", "Upload", "Download", true)] {
        let scale = if quiet { 2_000.0 } else { 40e6 };
        let front = readings(five, end, 150, |t| scale * wobble(t, 3.0).powi(4) * 1.5);
        let back = readings(five, end, 150, |t| scale * wobble(t, 5.0).powi(5));
        let total: Vec<TimedValue> = front.iter().zip(&back).map(|(f, b)| TimedValue { date: f.date, value: f.value + b.value }).collect();
        let now = total.last().map_or(0.0, |p| p.value);
        let front_now = front.last().map_or(0.0, |p| p.value);
        let hue = if page == Page::Disk { subject::DISK } else { subject::NETWORK };
        let mut c = TimeChart::new(key(format!("gallery.{name}.{quiet}")), vec![Series::new(a, hue.main, total), Series::new(b, hue.over, front)], five, end);
        c.layered = true;
        c.scale = Scale::Auto { floor: if page == Page::Disk { 256.0 * 1024.0 } else { 16.0 * 1024.0 }, cap: f64::INFINITY };
        c.binary = true;
        c.format = &fmt::rate;
        c.stepped = true;
        c.quiet_text = if page == Page::Disk { "Disk idle" } else { "No traffic" };
        let label = match (page, quiet) {
            (Page::Disk, true) => "Disk · idle (gray dot)",
            (Page::Disk, false) => "Disk · reading and writing",
            (_, true) => "Network · quiet (gray dot)",
            _ => "Network · downloading and uploading",
        };
        out.push(live(label, page, c, vec![], fmt::rate(now), if quiet { role::QUIET } else { hue.main }, &format!("{b} {} · {} {}", fmt::rate(front_now), a.to_lowercase(), fmt::rate(now - front_now))));
    }
    let mut c = TimeChart::new("gallery.offline", vec![Series::new("Upload", subject::NETWORK.main, Vec::new())], five, end);
    c.empty_text = "Not connected";
    c.stepped = true;
    out.push(live("Network · offline", Page::Network, c, vec![], "Offline".into(), role::WARNING, "Not connected to a network"));

    // Battery: the line takes each stretch's charge colour, over the long ranges.
    let day = ChartRange::Day.seconds();
    let battery: [(&'static str, &'static str, fn(f64) -> f64); 3] = [
        ("Battery · run down through every level, then charging", "Charging, 1h 40m to full · 44.2 W", |t| if t < 0.7 { 0.95 - t / 0.7 * 0.9 } else { 0.05 + (t - 0.7) / 0.3 * 0.55 }),
        ("Battery · low (amber under 20%)", "3h 10m remaining · 6.1 W", |t| 0.7 - t * 0.55),
        ("Battery · nearly empty (red under 10%)", "25m remaining · 9.8 W", |t| 0.4 - t * 0.34),
    ];
    for (i, (label, caption, f)) in battery.into_iter().enumerate() {
        let pts = readings(day, end, 360, |t| (f(t) * 100.0).round() / 100.0);
        let now = pts.last().map_or(0.0, |p| p.value) * 100.0;
        let mut c = TimeChart::new(key(format!("gallery.battery.{i}")), vec![Series::new("Charge", crate::ui::chart::zone_color(&charge_zones(), now / 100.0), pts)], day, end);
        c.scale = Scale::Fixed(1.0);
        c.zones = charge_zones();
        c.stepped = true;
        out.push(Case {
            label,
            page: Page::Battery,
            ranges: vec![ChartRange::Hour, ChartRange::SixHours, ChartRange::Day, ChartRange::Week],
            range: ChartRange::Day,
            chart: c,
            stats: vec![stat("Health", "98%".into()), stat("Cycles", "56".into())],
            value: format!("{}%", now.round() as i64),
            dot: charge_color(now),
            caption: caption.into(),
        });
    }
    let pts = readings(five, end, 150, |t| 8.0 + 30.0 * wobble(t, 4.0).powi(3));
    let now = pts.last().map_or(0.0, |p| p.value);
    let mut c = TimeChart::new("gallery.power", vec![Series::new("Whole Mac", subject::POWER.main, pts)], five, end);
    c.scale = Scale::Auto { floor: 10.0, cap: f64::INFINITY };
    c.format = &fmt::power;
    c.stepped = true;
    out.push(live("Power · a Mac without a battery", Page::Battery, c, vec![stat("Peak", "38 W".into())], fmt::power(now), subject::POWER.main, "Drawn by the whole Mac"));

    // Sensors: each stretch in its own heat's colour, the dot the hotter of the heat and the thermal state.
    for (i, (label, low, high, thermal)) in [("Sensors · cool, nominal", 42.0, 58.0, ThermalLevel::Nominal), ("Sensors · warm (amber from 70°C)", 60.0, 80.0, ThermalLevel::Fair), ("Sensors · hot, thermal state serious (red dot)", 75.0, 92.0, ThermalLevel::Serious), ("Sensors · very hot (red from 95°C)", 85.0, 104.0, ThermalLevel::Critical)].into_iter().enumerate() {
        let pts = readings(five, end, 150, |t| low + (high - low) * (t * 0.6 + 0.4 * wobble(t, 7.0 + i as f64)));
        let now = pts.last().map_or(0.0, |p| p.value);
        let mut c = TimeChart::new(key(format!("gallery.sensors.{i}")), vec![Series::new("Hottest", heat_color(now), pts)], five, end);
        c.scale = Scale::Fixed(if high > 100.0 { 120.0 } else { 100.0 });
        c.baseline = 20.0;
        c.zones = heat_zones();
        c.format = &celsius;
        c.stepped = true;
        let dot = sensors_dot(now, thermal);
        out.push(live(label, Page::Sensors, c, vec![stat("Peak", fmt::temperature(high, false))], fmt::temperature(now, false), dot, &format!("Hottest of 42 sensors · thermal state {}", thermal.label().to_lowercase())));
    }

    let mut c = TimeChart::new("gallery.empty", vec![Series::new("CPU", subject::CPU.main, Vec::new())], five, end);
    c.stepped = true;
    out.push(live("Any page · no readings yet", Page::Cpu, c, vec![], "—".into(), role::QUIET, "Measuring"));
    out
}

/// The cases two to a row, each under its name.
pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let gap = 56.0;
    let cw = (w - gap) / 2.0;
    let label_h = line_height(Typo::HEADING_16) + 12.0;
    let mut cy = y;
    let mut all = cases(st).into_iter();
    while let Some(first) = all.next() {
        let pair = [Some(first), all.next()];
        let mut row_h: f64 = 0.0;
        for (i, case) in pair.into_iter().flatten().enumerate() {
            let cx = x + i as f64 * (cw + gap);
            ui.p.text(case.label, Typo::HEADING_16, ds::GRAY_1000, cx, cy);
            let (value, dot, caption) = (case.value, case.dot, case.caption);
            let read = move |_: Option<(f64, &[f64])>| (value.clone(), dot, caption.clone());
            let (h, _) = lead_over(ui, st, case.page, &case.ranges, case.range, case.chart, &case.stats, read, cx, cy + label_h, cw);
            row_h = row_h.max(label_h + h);
        }
        cy += row_h + 56.0;
    }
    cy - y
}
