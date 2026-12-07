//! The GPU page, in the shared kit's cards. Top to bottom:
//!
//! - the load: how busy the GPU is, its power and its hottest sensor as a sheet of figures (and
//!   the driver's restarts, only once there has been one), then a chart of ticks over the range,
//!   its average and peak in the foot. Pointed at, the chart's moment fills the busy figure;
//! - its clock: a ruler of ticks from nothing to its top speed, the ticks at each speed it ran at
//!   grown to how long it ran there, its average speed in the head, and in the foot how long a
//!   heat or a power limit held it down;
//! - the memory it uses and the memory macOS has set aside for it, each against the Mac's RAM;
//! - the apps keeping it busy now.
//!
//! How busy it is comes from the apps' own GPU time, so the page's figure is what the apps under
//! it add up to. The clock, power and limits are IOReport's, read only while this page is open:
//! until its second sample they show a dash, never a gap.

use crate::kit::{card, even_columns, load_card, page_title, past, share_text, share_top, sheet, split_reading, split_unit, tick_ruler, aside, buckets, foot_ends, Card, Load, LoadChart, Pointed, RulerMark, SheetCell, CARD_ROW, GUTTER, MAX_W, RULER_ENDS, TICK_CHART_LABEL};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{load_color, time_label};
use crate::ui::ctx::{id, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{text, HEALTHY_HUE};
use std::cell::Cell as Slot;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::models::{GpuSnapshot, GpuStates, SensorGroup, Snapshot};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

pub mod fake;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    available: |st| st.snapshot.gpu.available,
    figure: |st| velm_core::format::percent(st.snapshot.gpu.utilization),
    reads: Reads { chip: Some(velm_core::ioreport::ChipPart::Gpu), ..Reads::NONE },
    ..Page::new(PageId::Gpu, "GPU", "cube", Group::Hardware, render)
};

/// What the page shows of the GPU: its own reading, and its hottest sensor in degrees Celsius.
pub struct Reading {
    pub gpu: GpuSnapshot,
    pub hottest: Option<f64>,
}

impl Reading {
    fn now(s: &Snapshot) -> Reading {
        let hottest = s.sensors.temperatures.iter().filter(|t| t.group == SensorGroup::Gpu).map(|t| t.celsius).reduce(f64::max);
        Reading { gpu: s.gpu.clone(), hottest }
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let r = fake::gpu().unwrap_or_else(|| Reading::now(&st.snapshot));
    let w = w.min(MAX_W);
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    let (load_h, moment) = gpu_load_card(app, ui, &r, x, cy, w);
    cy += load_h + GUTTER;
    cy += clock_card(ui, r.gpu.states.as_ref(), x, cy, w) + GUTTER;
    cy += memory_card(ui, &r.gpu, st.snapshot.memory.total, x, cy, w) + GUTTER;
    cy += past::apps_card(app, ui, "gpu", AppMetric::Gpu, st.chart_range(PageId::Gpu), moment, x, cy, w);
    cy - y
}

// MARK: Load

/// The narrowest a figure's cell gets before a sheet takes another row.
const CELL_MIN: f64 = 128.0;

/// The load card: the figures, a chart of how busy the GPU was, its top the first step over the
/// highest column, and the foot. Returns its height and the moment pointed at on the chart.
fn gpu_load_card(app: &App, ui: &mut Ui, r: &Reading, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let range = st.chart_range(PageId::Gpu);
    let fahrenheit = st.settings.fahrenheit;
    let load = Load { key: "gpu", symbol: "cube", name: "Load", page: PageId::Gpu, metric: MetricKey::Gpu, cell_min: CELL_MIN };
    let chart = |n: usize, start: f64, end: f64| {
        let readings = st.series_steps(MetricKey::Gpu, range, n * 4);
        let busy = buckets(&readings, start, end, n);
        let top = share_top(busy.iter().flatten().copied().fold(0.0, f64::max));
        let columns = busy.iter().map(|b| b.map(|b| vec![(b / top, load_color(HEALTHY_HUE.main, b))])).collect();
        LoadChart { columns, top: format!("{:.0}%", top * 100.0), readings, values: vec![busy] }
    };
    let cells = |c: &LoadChart, at: Option<Pointed>| {
        let moment = at.and_then(|p| p.date.map(|d| Moment { when: time_label(d, range.seconds()), busy: c.values[0][p.column] }));
        load_cells(r, fahrenheit, moment.as_ref())
    };
    load_card(app, ui, &load, chart, cells, x, y, w)
}

/// A moment pointed at on the chart: when it was, and how busy the GPU was, where it was kept.
struct Moment {
    when: String,
    busy: Option<f64>,
}

/// The load's figures: how busy the GPU is (at a moment pointed at, its label saying when), its
/// power and its hottest sensor, and the driver's restarts once there has been one. The history
/// keeps only how busy it was, so at a moment the rest are dashes, and tips speak for now only.
fn load_cells(r: &Reading, fahrenheit: bool, at: Option<&Moment>) -> Vec<SheetCell> {
    let g = &r.gpu;
    let live = at.is_none();
    let busy = at.map_or(Some(g.utilization), |m| m.busy);
    let share = busy.unwrap_or(0.0).clamp(0.0, 1.0);
    let ink = load_color(HEALTHY_HUE.main, share);
    let mut busy_cell = SheetCell::new(at.map_or("Busy", |m| m.when.as_str()), vec![split_reading(&busy.map_or("—".into(), share_text))]);
    busy_cell.ink = ink;
    busy_cell.meter = Some(vec![(share * 100.0, ink)]);
    busy_cell.tip = (live || busy.is_some()).then(|| format!("{} idle", share_text(1.0 - share)));
    let figure = |label: &str, value: Option<String>, tip: String| {
        let mut c = SheetCell::new(label, vec![split_reading(&value.filter(|_| live).unwrap_or_else(|| "—".into()))]);
        c.tip = live.then_some(tip);
        c
    };
    let over = g.states.as_ref().map_or("since the previous reading".to_string(), |s| format!("over the last {}", seconds(s.seconds)));
    let mut cells = vec![
        busy_cell,
        figure("Power", g.power.map(fmt::power), format!("The GPU's average power draw {over}")),
        figure("Temperature", r.hottest.map(|c| fmt::temperature(c, fahrenheit)), "The GPU's hottest sensor".into()),
    ];
    if g.restarts > 0 {
        cells.push(figure("Restarts", Some(fmt::count(g.restarts as i64)), "Times macOS has had to restart the GPU since the Mac started".into()));
    }
    cells
}

// MARK: Clock

/// The clock card's ruler, from its top's figure to its ends' names.
const RULER_H: f64 = TICK_CHART_LABEL + 48.0 + RULER_ENDS;

/// The clock card: a ruler from nothing to the GPU's top speed with a tick grown at each speed it
/// ran at, by its share of the time it was on; the average speed at the head's right, or the speed
/// pointed at; and how long a limit held the clock down, in the foot.
fn clock_card(ui: &mut Ui, states: Option<&GpuStates>, x: f64, y: f64, w: f64) -> f64 {
    let (marks, top, max) = speed_marks(states);
    let pointed: Slot<Option<usize>> = Slot::new(None);
    let (heat, power) = (limit(states, "heat", |s| s.thermal_limit), limit(states, "a power limit", |s| s.power_limit));
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("gpu.heat", "Limited by heat", &heat.0, heat.1.as_deref()), ("gpu.power", "Limited by power", &power.0, power.1.as_deref())], x, y, w);
    };
    // The card measures its body before it draws the head, so the head knows the speed pointed at.
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        let (words, tip) = match (pointed.get(), states) {
            (Some(i), Some(s)) => (speed_words(s, i), None),
            _ => clock_words(states),
        };
        aside(ui, text::MUTED, &words, right, mid);
        if let Some(tip) = tip {
            let ww = crate::ui::widgets::write_width(ui, text::MUTED, &words);
            ui.hit(id("gpu.clock"), Rect::new(right - ww, mid - CARD_ROW / 2.0, ww, CARD_ROW), None);
            ui.tip(&tip);
        }
    };
    let head = Card::plain("Clock").control(&control).foot(&foot);
    let ends = (if max.is_some() { "0 MHz".to_string() } else { String::new() }, max.map(fmt::clock).unwrap_or_default());
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        pointed.set(tick_ruler(ui, "gpu.speeds", &marks, &top, (&ends.0, &ends.1), Rect::new(x, y + 16.0, w, RULER_H)));
        if states.is_some_and(|s| s.on > 0.0) {
            ui.tip("How long the GPU ran at each speed while it was on");
        }
        16.0 + RULER_H + 6.0
    })
}

/// A tick on the clock's ruler for each speed the GPU ran at, by its share of the time it was on;
/// what the ruler's top stands for; and its scale's end, the top speed (or the fastest it ran at,
/// where its top isn't known).
fn speed_marks(states: Option<&GpuStates>) -> (Vec<RulerMark>, String, Option<f64>) {
    let Some(s) = states else { return (Vec::new(), String::new(), None) };
    let max = s.max_mhz.or_else(|| s.speeds.iter().map(|v| v.0).reduce(f64::max)).filter(|m| *m > 0.0);
    let on: f64 = s.speeds.iter().map(|v| v.1).sum();
    let (Some(max), true) = (max, on > 0.0) else { return (Vec::new(), String::new(), max) };
    let top = share_top(s.speeds.iter().map(|v| v.1 / on).fold(0.0, f64::max));
    let marks = s.speeds.iter().map(|(mhz, share)| (mhz / max, share / on / top, HEALTHY_HUE.main)).collect();
    (marks, format!("{:.0}%", top * 100.0), Some(max))
}

/// What the clock card's head says of a speed pointed at: how long the GPU ran at it, while on.
fn speed_words(s: &GpuStates, i: usize) -> String {
    let on: f64 = s.speeds.iter().map(|v| v.1).sum();
    s.speeds.get(i).filter(|_| on > 0.0).map_or(String::new(), |(mhz, share)| format!("{} at {}", share_text(share / on), fmt::clock(*mhz)))
}

/// What the clock card's head says now: the average speed while the GPU was on, "Off" for a
/// sample it slept through, or nothing before the page's second reading; and its tip.
fn clock_words(states: Option<&GpuStates>) -> (String, Option<String>) {
    let Some(s) = states else { return (String::new(), None) };
    let top = s.max_mhz.map(|m| format!(". Its top speed is {}", fmt::clock(m))).unwrap_or_default();
    match s.mhz() {
        Some(mhz) => (fmt::clock(mhz), Some(format!("Average speed while the GPU was on, which was {} of the last {}{top}", share_text(s.on), seconds(s.seconds)))),
        None => ("Off".into(), Some(format!("The GPU was powered off for the last {}", seconds(s.seconds)))),
    }
}

/// How long `cause` held the GPU's clock down over the last sample, and its tip; a dash before
/// the page's second reading, or where macOS doesn't count it.
fn limit(states: Option<&GpuStates>, cause: &str, share: fn(&GpuStates) -> Option<f64>) -> (String, Option<String>) {
    match states.and_then(|s| share(s).map(|v| (s, v))) {
        Some((s, v)) => (share_text(v), Some(format!("How long {cause} held the GPU's clock down over the last {}", seconds(s.seconds)))),
        None => ("—".into(), None),
    }
}

/// A sample's length, to the hundredth of a second, as a tooltip's sentence says it.
fn seconds(s: f64) -> String {
    format!("{s:.2} seconds")
}

// MARK: Memory

/// The GPU's memory: what it is using and what macOS has set aside for it, each against the RAM
/// it shares with the CPU, whose size the head gives.
fn memory_card(ui: &mut Ui, g: &GpuSnapshot, mac_total: u64, x: f64, y: f64, w: f64) -> f64 {
    let cells = memory_cells(g, mac_total);
    let total = if mac_total > 0 { fmt::capacity(mac_total) } else { String::new() };
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, &total, right, mid);
    let head = Card::plain("Memory").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, even_columns(cells.len(), w, CELL_MIN), x, y, w))
}

fn memory_cells(g: &GpuSnapshot, mac_total: u64) -> Vec<SheetCell> {
    let total = mac_total.max(1) as f64;
    let kinds = [
        ("In use", g.memory_in_use, PARTS[0], "Memory the GPU is using right now"),
        ("Allocated", g.memory_allocated, PARTS[1], "Memory macOS has set aside for the GPU, from the RAM it shares with the CPU"),
    ];
    kinds
        .into_iter()
        .map(|(name, bytes, color, what)| {
            let share = bytes as f64 / total;
            let mut c = SheetCell::new(name, vec![split_unit(&fmt::bytes(bytes))]);
            c.meter = Some(vec![(share * 100.0, color)]);
            c.tip = (mac_total > 0).then(|| format!("{} of RAM. {what}", share_text(share)));
            c
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states() -> GpuStates {
        GpuStates { seconds: 1.25, on: 0.2, speeds: vec![(338.0, 0.15), (1620.0, 0.05)], max_mhz: Some(1620.0), thermal_limit: Some(0.0), power_limit: Some(0.0125) }
    }

    fn figures(cells: &[SheetCell]) -> Vec<String> {
        cells.iter().map(|c| c.figure.iter().map(|(n, u)| format!("{n}{u}")).collect()).collect()
    }

    fn labels(cells: &[SheetCell]) -> Vec<&str> {
        cells.iter().map(|c| c.label.as_str()).collect()
    }

    fn reading() -> Reading {
        let mut gpu = GpuSnapshot { utilization: 0.25, power: Some(0.123), states: Some(states()), ..Default::default() };
        gpu.memory_in_use = 1 << 30;
        Reading { gpu, hottest: Some(49.2) }
    }

    #[test]
    fn the_clock_is_the_average_while_on_off_or_not_yet_read() {
        // (338 × 0.12 + 1620 × 0.08) / 0.2 = 850.8 MHz.
        let s = GpuStates { speeds: vec![(338.0, 0.12), (1620.0, 0.08)], ..states() };
        let (on, tip) = clock_words(Some(&s));
        assert_eq!(on, "851 MHz");
        assert!(tip.unwrap().contains("20.00% of the last 1.25 seconds. Its top speed is 1.62 GHz"));
        let off = GpuStates { on: 0.0, speeds: Vec::new(), ..s };
        assert_eq!(clock_words(Some(&off)).0, "Off");
        assert_eq!(clock_words(None), (String::new(), None));
    }

    #[test]
    fn each_speed_is_a_tick_by_its_share_of_the_time_on() {
        let (marks, top, max) = speed_marks(Some(&states()));
        assert_eq!(max, Some(1620.0));
        // 0.15 of 0.2 on is 75%: the ruler's top is the whole of the time on.
        assert_eq!(top, "100%");
        assert_eq!(marks.iter().map(|m| ((m.0 * 1e6).round(), (m.1 * 1e6).round())).collect::<Vec<_>>(), [((338.0 / 1620.0 * 1e6_f64).round(), 750_000.0), (1e6, 250_000.0)]);
        assert_eq!(speed_words(&states(), 0), "75.00% at 338 MHz");
        // Most of the time at the slowest, a little at the top: the ruler's top steps down to fit.
        let s = GpuStates { speeds: vec![(338.0, 0.02), (900.0, 0.09), (1620.0, 0.09)], ..states() };
        assert_eq!(speed_marks(Some(&s)).1, "50%");
        // With no top speed known, the fastest it ran at ends the scale.
        let s = GpuStates { max_mhz: None, ..states() };
        assert_eq!(speed_marks(Some(&s)).2, Some(1620.0));
    }

    #[test]
    fn a_gpu_off_or_unread_has_no_ticks() {
        let off = GpuStates { on: 0.0, speeds: Vec::new(), ..states() };
        let (marks, top, max) = speed_marks(Some(&off));
        assert!(marks.is_empty() && top.is_empty());
        // Off, the top speed still names the scale's end.
        assert_eq!(max, Some(1620.0));
        assert_eq!(speed_marks(None), (Vec::new(), String::new(), None));
    }

    #[test]
    fn a_limit_is_its_share_of_the_sample_or_a_dash() {
        let s = states();
        let (heat, power) = (limit(Some(&s), "heat", |s| s.thermal_limit), limit(Some(&s), "a power limit", |s| s.power_limit));
        assert_eq!(heat.0, "0.00%");
        assert_eq!(power, ("1.25%".into(), Some("How long a power limit held the GPU's clock down over the last 1.25 seconds".into())));
        assert_eq!(limit(None, "heat", |s| s.thermal_limit), ("—".into(), None));
        let unknown = GpuStates { thermal_limit: None, ..s };
        assert_eq!(limit(Some(&unknown), "heat", |s| s.thermal_limit).0, "—");
    }

    #[test]
    fn the_load_figures_say_busy_power_and_heat_now() {
        let cells = load_cells(&reading(), false, None);
        assert_eq!(labels(&cells), ["Busy", "Power", "Temperature"]);
        assert_eq!(figures(&cells), ["25.00%", "0.12W", "49°C"]);
        assert_eq!(cells[0].tip.as_deref(), Some("75.00% idle"));
        assert!(cells[1].tip.as_deref().unwrap().ends_with("over the last 1.25 seconds"));
        assert_eq!(figures(&load_cells(&reading(), true, None))[2], "121°F");
    }

    #[test]
    fn restarts_show_only_once_there_has_been_one() {
        let mut r = reading();
        r.gpu.restarts = 2;
        let cells = load_cells(&r, false, None);
        assert_eq!(labels(&cells)[3], "Restarts");
        assert_eq!(figures(&cells)[3], "2");
    }

    #[test]
    fn before_the_pages_second_reading_power_and_heat_are_dashes() {
        let r = Reading { gpu: GpuSnapshot::default(), hottest: None };
        let cells = load_cells(&r, false, None);
        assert_eq!(figures(&cells), ["0.00%", "—", "—"]);
        assert!(cells[1].tip.as_deref().unwrap().ends_with("since the previous reading"));
    }

    #[test]
    fn a_moment_shows_how_busy_it_was_and_no_more() {
        let at = Moment { when: "14:02".into(), busy: Some(0.5) };
        let cells = load_cells(&reading(), false, Some(&at));
        assert_eq!(labels(&cells)[0], "14:02");
        assert_eq!(figures(&cells), ["50.00%", "—", "—"]);
        assert!(cells[1].tip.is_none() && cells[2].tip.is_none());
        // A moment the history kept nothing of is a dash too.
        let gap = Moment { when: "14:03".into(), busy: None };
        assert_eq!(figures(&load_cells(&reading(), false, Some(&gap)))[0], "—");
    }

    #[test]
    fn the_gpus_memory_is_measured_against_the_macs() {
        let r = reading();
        let cells = memory_cells(&r.gpu, 16 << 30);
        assert_eq!(labels(&cells), ["In use", "Allocated"]);
        assert_eq!(figures(&cells), ["1.00GB", "0B"]);
        assert_eq!(cells[0].meter.as_ref().unwrap()[0].0, 6.25);
        assert!(cells[0].tip.as_deref().unwrap().starts_with("6.25% of RAM. "));
        // Before the Mac's memory is read, no share to give.
        assert!(memory_cells(&r.gpu, 0).iter().all(|c| c.tip.is_none()));
    }
}
