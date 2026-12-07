//! The first page: the Mac at a glance, a summary of the pages after it. Top to bottom:
//!
//! - the Mac's name, and what tells it apart under it;
//! - what needs attention now, a row for each alert going on, each opening what it is about;
//! - a sheet of the readings each hardware page leads with, each opening its page;
//! - the load over the range as a chart of ticks, with the alerts of that time marked along it;
//! - the busiest apps by CPU, GPU and memory, ranked by the one whose name was clicked.

pub mod fake;

use crate::app::App;
use crate::kit::{
    card, column_title, empty_text, even_columns, event_lane, figure, foot_ends, header, line, note, page_title, pick_top, range_tabs, sheet, share_text, split_unit,
    tick_chart, tick_count, buckets, capitalized, column_heads, flow_network, flow_total, past, Card, Column, EventMark, Head, Lead, Line, SheetCell, Stat, TickColumn, CARD_ROW,
    GUTTER, SUMMARY_H,
};
use crate::pages::page::{Group, Page};
use crate::store::{AppMetric, ChartRange, InsightEvent};
use crate::ui::chart::{heat_color, load_color, time_label};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, pressure_color, severity_text, text, Color, HEALTHY_HUE};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use std::borrow::Cow;
use velm_core::insights::{Insight, Severity};
use velm_core::models::Snapshot;
use velm_core::specs::MacTitle;
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    // The alerts of a day are what the chart is for; under an hour there are hardly any.
    first_range: ChartRange::Day,
    live_ranges: |_| &[ChartRange::Hour],
    ..Page::new(PageId::Overview, "Overview", "square.grid.2x2", Group::Monitor, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    app.store.mac_title.get_or_insert_with(velm_core::specs::mac_title);
    let seen = Seen::new(app);
    // As wide as the Apps page, so the apps keep all three figures.
    let mut cy = y + title(&seen, ui, x, y, w) + GUTTER;
    let active = active_alerts(&seen.insights);
    if !active.is_empty() {
        cy += attention(&seen, ui, &active, x, cy, w) + GUTTER;
    }
    cy += readings(&seen, ui, x, cy, w) + GUTTER;
    cy += load_card(&seen, ui, x, cy, w) + GUTTER;
    cy += apps_card(&seen, ui, x, cy, w);
    cy - y
}

/// What the page is drawn from: the store's readings and alerts, or in a debug snapshot a
/// made-up case (`fake`).
struct Seen<'a> {
    app: &'a App,
    snapshot: Cow<'a, Snapshot>,
    insights: Cow<'a, [Insight]>,
    events: Cow<'a, [InsightEvent]>,
    mac: Option<&'a MacTitle>,
    /// Nothing read yet.
    bare: bool,
}

impl<'a> Seen<'a> {
    fn new(app: &'a App) -> Seen<'a> {
        let st = &app.store;
        let mac = st.mac_title.as_ref().and_then(|t| t.as_ref());
        match fake::case(st.snapshot.date) {
            Some(c) if c.bare => Seen { app, snapshot: Cow::Owned(Snapshot { date: st.snapshot.date, ..Snapshot::default() }), insights: Cow::Owned(c.insights), events: Cow::Owned(c.events), mac: None, bare: true },
            Some(c) => Seen { app, snapshot: Cow::Borrowed(&st.snapshot), insights: Cow::Owned(c.insights), events: Cow::Owned(c.events), mac, bare: false },
            None => Seen { app, snapshot: Cow::Borrowed(&st.snapshot), insights: Cow::Borrowed(&st.insights), events: Cow::Borrowed(&st.events), mac, bare: !st.has_data },
        }
    }

    /// The most serious alert going on whose id starts with one of `prefixes`.
    fn alert_on(&self, prefixes: &[&str]) -> Option<Severity> {
        self.insights.iter().filter(|i| i.severity >= Severity::Warning && prefixes.iter().any(|p| i.id.starts_with(p))).map(|i| i.severity).max()
    }
}

/// The Mac's name, and under it its size, chip, memory and macOS; the page's name until those
/// are read.
fn title(seen: &Seen, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    match seen.mac {
        Some(mac) => header(ui, &mac.name, &mac.details, x, y, w, 0.0) + 4.0,
        None => page_title(ui, PAGE.title, x, y, w).max(crate::kit::TITLE_H + SUMMARY_H),
    }
}

// MARK: Attention

/// The alerts going on that need attention, the most serious first.
fn active_alerts(insights: &[Insight]) -> Vec<&Insight> {
    let mut active: Vec<&Insight> = insights.iter().filter(|i| i.severity >= Severity::Warning).collect();
    active.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.since.total_cmp(&b.since)));
    active
}

/// A row for each alert going on: its symbol, its title in its state's colour, how long it has
/// been going on, and why under it. A row opens what the alert is about.
fn attention(seen: &Seen, ui: &mut Ui, active: &[&Insight], x: f64, y: f64, w: f64) -> f64 {
    let now = seen.snapshot.date;
    card(ui, &Card::headless(), x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        for (n, i) in active.iter().enumerate() {
            let (iid, iapp) = (i.id.clone(), i.app_id.clone());
            let mut l = Line::new(format!("overview.alert.{}", i.id), Lead::Symbol(&i.symbol), &i.title);
            l.name_style = text::BODY.ink(severity_text(i.severity));
            l.note = (!i.detail.is_empty()).then(|| i.detail.clone());
            l.cells = vec![Column::Text(fmt::duration((now - i.since).max(0.0)), palette::GRAY_9, 60.0)];
            l.h = ATTENTION_ROW;
            l.tip = Some(format!("Active since {}", fmt::when(i.since, now)));
            l.rule = n > 0;
            l.click = Some(action(move |app: &mut App| app.store.open_alert(&iid, iapp.as_deref())));
            cy += line(ui, l, x, cy, w);
        }
        cy - y
    })
}

/// An alert's row: its title over a line saying why.
const ATTENTION_ROW: f64 = 56.0;

// MARK: Readings

/// The narrowest a reading's cell gets before the sheet takes another row.
const READING_MIN: f64 = 120.0;

/// The readings each hardware page leads with, a cell each, with a gauge of how high it runs in
/// its state's colour. A cell opens its page.
fn readings(seen: &Seen, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let cells = reading_cells(seen);
    card(ui, &Card::headless(), x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, even_columns(cells.len(), w, READING_MIN), x, y, w))
}

fn reading_cells(seen: &Seen) -> Vec<SheetCell> {
    let st = &seen.app.store;
    let s = &*seen.snapshot;
    let none = || vec![("\u{2014}".to_string(), String::new())];
    if seen.bare {
        // Nothing read yet: every reading's place, empty, so the sheet doesn't shift when they come.
        let pages = [("CPU", PageId::Cpu), ("Memory", PageId::Memory), ("GPU", PageId::Gpu), ("Network", PageId::Network), ("Disk", PageId::Disk), ("Storage", PageId::Disk), ("Battery", PageId::Battery), ("Temperature", PageId::Sensors)];
        return pages.into_iter().map(|(label, page)| {
            let mut c = SheetCell::new(label, none());
            c.click = Some(action(move |app: &mut App| app.store.go(page)));
            c
        }).collect();
    }
    // A reading's cell: white while all is well, its alert's colour while one is going on.
    let cell = |label: &str, page: PageId, figure: Vec<(String, String)>, gauge: Option<(f64, Color)>, alert: Option<Severity>| {
        let mut c = SheetCell::new(label, figure);
        c.ink = alert.map_or(palette::GRAY_10, severity_text);
        c.ladder = gauge.map(|(share, ink)| (steps(share), alert.map_or(ink, severity_text)));
        c.click = Some(action(move |app: &mut App| app.store.go(page)));
        c
    };
    let healthy = HEALTHY_HUE.main;
    let cpu = s.cpu.total().clamp(0.0, 1.0);
    let used = s.memory.used_fraction();
    let mut memory = cell("Memory", PageId::Memory, vec![split_unit(&share_text(used))], Some((used, pressure_color(s.memory.pressure))), seen.alert_on(&["memory.pressure", "growth."]));
    memory.tip = Some(format!("{} of {} used", fmt::bytes(s.memory.used()), fmt::bytes(s.memory.total)));
    let mut cells = vec![cell("CPU", PageId::Cpu, vec![split_unit(&share_text(cpu))], Some((cpu, load_color(healthy, cpu))), seen.alert_on(&["cpu."])), memory];
    // Always in its place, so the sheet stays an even grid.
    let gpu = s.gpu.utilization.clamp(0.0, 1.0);
    cells.push(if s.gpu.available { cell("GPU", PageId::Gpu, vec![split_unit(&share_text(gpu))], Some((gpu, load_color(healthy, gpu))), None) } else { cell("GPU", PageId::Gpu, none(), None, None) });
    let net = &s.network;
    let network = cell("Network", PageId::Network, vec![split_unit(&flow_network(net).0)], Some((rate_share(net.down_rate + net.up_rate), healthy)), None);
    cells.push(network);
    let disk = &s.disk;
    let activity = cell("Disk", PageId::Disk, vec![split_unit(&flow_total(disk.read_rate, disk.write_rate))], Some((rate_share(disk.read_rate + disk.write_rate), healthy)), None);
    cells.push(activity);
    let storage = match disk.boot() {
        Some(b) => {
            let (amount, unit) = split_unit(&fmt::storage(b.available));
            let full = if b.total > 0 { 1.0 - b.available as f64 / b.total as f64 } else { 0.0 };
            let mut c = cell("Storage", PageId::Disk, vec![(amount, format!("{unit} free"))], Some((full, healthy)), seen.alert_on(&["disk.low"]));
            c.tip = Some(format!("The startup disk holds {}", fmt::storage(b.total)));
            c
        }
        None => cell("Storage", PageId::Disk, none(), None, None),
    };
    cells.push(storage);
    cells.push(power_cell(seen, &cell));
    let hottest = s.sensors.hottest();
    let mut heat = match hottest {
        Some(h) => cell("Temperature", PageId::Sensors, vec![split_unit(&fmt::temperature(h.celsius, st.settings.fahrenheit))], Some((h.celsius / 100.0, heat_color(h.celsius))), seen.alert_on(&["thermal"])),
        None => cell("Temperature", PageId::Sensors, none(), None, seen.alert_on(&["thermal"])),
    };
    heat.tip = hottest.map(|h| format!("The hottest of the Mac's sensors: {}", h.name));
    cells.push(heat);
    cells
}

/// The battery's charge, or on a Mac without one, what it draws.
fn power_cell(seen: &Seen, cell: &dyn Fn(&str, PageId, Vec<(String, String)>, Option<(f64, Color)>, Option<Severity>) -> SheetCell) -> SheetCell {
    let b = &seen.snapshot.battery;
    if b.present {
        let share = b.percent as f64 / 100.0;
        let mut c = cell("Battery", PageId::Battery, vec![(b.percent.to_string(), "%".into())], Some((share, HEALTHY_HUE.main)), seen.alert_on(&["battery"]));
        c.tip = Some(battery_state(b.on_ac, b.is_charging, b.fully_charged, b.minutes_remaining));
        return c;
    }
    match b.system_power {
        Some(w) => cell("Power", PageId::Battery, vec![split_unit(&fmt::power(w))], Some((w / POWER_FULL, HEALTHY_HUE.main)), None),
        None => cell("Power", PageId::Battery, vec![("\u{2014}".into(), String::new())], None, None),
    }
}

/// What a desktop Mac's gauge stands for when full, in watts.
const POWER_FULL: f64 = 100.0;

/// What the battery is doing, in a few words.
fn battery_state(on_ac: bool, charging: bool, full: bool, minutes: Option<i64>) -> String {
    let left = minutes.map(|m| fmt::duration(m as f64 * 60.0));
    match (on_ac, charging, full, left) {
        (true, _, true, _) => "Fully charged".into(),
        (true, true, _, Some(l)) => format!("Charging, {l} until full"),
        (true, true, _, None) => "Charging".into(),
        (true, false, _, _) => "Not charging".into(),
        (false, _, _, Some(l)) => format!("{l} left"),
        (false, _, _, None) => "On battery".into(),
    }
}

/// A gauge's lit steps, of ten, for a share: at least one for anything above nothing.
fn steps(share: f64) -> usize {
    if share <= 0.0 { 0 } else { ((share.min(1.0) * 10.0).round() as usize).max(1) }
}

/// How high a rate of bytes runs on a gauge: a step for each tenfold from 1 KB/s, so a
/// trickle and a download both read; full at 100 MB/s.
fn rate_share(bytes_per_second: f64) -> f64 {
    if bytes_per_second < 1024.0 { 0.0 } else { ((bytes_per_second / 1024.0).log10() / 5.0).clamp(0.0, 1.0) }
}

// MARK: Load

/// The chart's height, the row for its top's figure included.
const CHART_H: f64 = 96.0;

/// The highest the chart's top goes to fit `peak` (0 to 1): a quarter, a half, or all of the CPU,
/// and a tenth when it is nearly idle.
fn chart_top(peak: f64) -> f64 {
    [0.1, 0.25, 0.5].into_iter().find(|t| peak <= *t).unwrap_or(1.0)
}

/// The load over the range as ticks, each in its load's colour, the alerts of that time marked
/// along it, and in the foot how many there were and the peak. Pointed at, the foot gives the
/// moment instead.
fn load_card(seen: &Seen, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let st = &seen.app.store;
    let range = st.chart_range(PageId::Overview);
    let ranges = st.page_ranges(PageId::Overview);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let start = end - window;
    let [peak, _] = Stat::peak_average(st, MetricKey::Cpu, range, share_text);
    let events = alerts_between(&seen.events, start);
    let marks: Vec<EventMark> = events.iter().map(|e| mark(e, end)).collect();
    let n = tick_count(w - crate::kit::CARD_PAD * 2.0);
    let values = if seen.bare { vec![None; n] } else { buckets(&st.series_steps(MetricKey::Cpu, range, n * 4), start, end, n) };
    let top = chart_top(values.iter().flatten().copied().fold(0.0, f64::max));
    let columns: Vec<TickColumn> = values.iter().map(|v| v.map(|v| vec![(v / top, load_color(HEALTHY_HUE.main, v))])).collect();
    let pointed = std::cell::Cell::new(None);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, PageId::Overview, &ranges, right, mid - 16.0, range);
    };
    let count = events.len().to_string();
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let alerts = if events.is_empty() { ("overview.alerts", "No alerts", "", None) } else { ("overview.alerts", "Alerts", count.as_str(), None) };
        let moment = pointed.get().map(|i: usize| {
            let at = start + (i as f64 + 1.0) * window / n as f64;
            (time_label(at.min(end), window), values[i].map_or_else(String::new, share_text))
        });
        match &moment {
            Some((when, value)) => foot_ends(ui, [("overview.moment", when, value, None), ("overview.peak", "Peak", &peak.value, peak.tip.as_deref())], x, y, w),
            None => foot_ends(ui, [alerts, ("overview.peak", "Peak", &peak.value, peak.tip.as_deref())], x, y, w),
        }
    };
    let mut head = Card::new("waveform.path.ecg", "Load").badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let chart_y = y + 12.0;
        let at = tick_chart(ui, "overview.chart", &columns, &format!("{:.0}%", top * 100.0), Rect::new(x, chart_y, w, CHART_H));
        if !ui.dry() {
            pointed.set(at);
        }
        let lanes = event_lane(ui, "overview.mark", &marks, (start, end), Rect::new(x, chart_y, w, CHART_H));
        let axis_y = chart_y + CHART_H + lanes;
        axis_y + past::axis(ui, window, end, x, axis_y, w) - y
    })
}

/// The alerts that were going on at some point since `start`, in the order they began.
fn alerts_between(events: &[InsightEvent], start: f64) -> Vec<&InsightEvent> {
    events.iter().filter(|e| e.ended().is_none_or(|end| end >= start)).collect()
}

/// An alert as a mark on the chart: in its state's colour, saying what it was and when, and
/// opening what it is about.
fn mark(e: &InsightEvent, now: f64) -> EventMark {
    let (iid, iapp) = (e.insight.id.clone(), e.insight.app_id.clone());
    EventMark {
        key: e.id.clone(),
        from: e.date,
        to: e.ended(),
        ink: if e.insight.severity >= Severity::Warning { severity_text(e.insight.severity) } else { palette::GRAY_9 },
        tip: format!("{}\n{}", capitalized(&e.insight.title), alert_when(e, now)),
        click: Some(action(move |app: &mut App| app.store.open_alert(&iid, iapp.as_deref()))),
    }
}

/// When an alert began, and how long it lasted or that it still goes on.
fn alert_when(e: &InsightEvent, now: f64) -> String {
    let began = fmt::when(e.date, now);
    match e.ended() {
        Some(end) => format!("{began} for {}", fmt::duration(end - e.date)),
        None => format!("Active since {began}"),
    }
}

// MARK: Apps

/// How many apps the card lists.
const APP_ROWS: usize = 5;

fn overview_metric() -> AppMetric {
    AppMetric::from_saved(crate::settings::get_string("overviewAppMetric").as_deref())
}

/// The apps doing the most, their figures side by side, ranked by the column whose name was
/// clicked. A row opens the app on the Apps page.
fn apps_card(seen: &Seen, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = seen.app;
    let metric = overview_metric();
    let s = &*seen.snapshot;
    let (ix, iw) = (x + crate::kit::CARD_PAD, w - crate::kit::CARD_PAD * 2.0);
    let cols = crate::kit::fitting_columns(Some(metric), iw);
    let control = |ui: &mut Ui, _right: f64, mid: f64| {
        let heads = cols
            .iter()
            .zip(crate::kit::column_rights(ix, iw, cols.len()))
            .map(|(c, right)| {
                let c = *c;
                let click = action(move |_app: &mut App| crate::settings::set_string("overviewAppMetric", c.saved()));
                Head { name: column_title(c), right, sorted: c == metric, click, tip: None }
            })
            .collect();
        column_heads(ui, "overview.sort", heads, mid);
    };
    let head = Card::new("square.grid.2x2", "Apps").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let area = Rect::new(x, y, w, APP_ROWS as f64 * CARD_ROW);
        let apps = if seen.bare { Vec::new() } else { pick_top(app, ui, "overview.apps", metric, APP_ROWS, area, true) };
        if apps.is_empty() {
            let words = if seen.bare { "Waiting for the first reading".to_string() } else { empty_text(app, metric) };
            return note(ui, &words, x, y, w);
        }
        let mut cy = y;
        for (n, a) in apps.iter().enumerate() {
            let mut l = Line::new(format!("overview.app.{}", a.id), Lead::App(a.bundle_path.as_deref()), &a.name);
            l.cells = cols.iter().map(|c| Column::Figure(figure(a, *c, s))).collect();
            l.rule = n > 0;
            let aid = a.id.clone();
            l.click = Some(action(move |app: &mut App| app.store.reveal_app(&aid)));
            cy += line(ui, l, x, cy, w);
        }
        cy - y
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Status;

    fn event(id: &str, date: f64, status: Status) -> InsightEvent {
        let insight = Insight { id: id.into(), severity: Severity::Warning, title: format!("{id} title"), detail: String::new(), symbol: String::new(), since: date, app_id: None };
        InsightEvent { id: format!("{id}@{date}"), date, insight, status }
    }

    #[test]
    fn the_chart_marks_alerts_that_were_going_on_in_its_range() {
        let events = [
            event("a", 0.0, Status::Cleared(50.0)),
            event("b", 10.0, Status::Cleared(150.0)),
            event("c", 20.0, Status::Open),
            event("d", 120.0, Status::Quit(130.0)),
        ];
        let kept: Vec<&str> = alerts_between(&events, 100.0).iter().map(|e| e.insight.id.as_str()).collect();
        assert_eq!(kept, ["b", "c", "d"], "ended before the range is dropped; ended within it or still open is kept");
    }

    #[test]
    fn an_alerts_mark_says_how_long_it_lasted_or_that_it_goes_on() {
        let now = velm_core::sys::now();
        assert!(alert_when(&event("a", now - 600.0, Status::Cleared(now - 300.0)), now).ends_with(&format!(" for {}", fmt::duration(300.0))));
        assert!(alert_when(&event("a", now - 600.0, Status::Open), now).starts_with("Active since "));
    }

    #[test]
    fn a_gauge_lights_a_step_for_anything_above_nothing() {
        assert_eq!(steps(0.0), 0);
        assert_eq!(steps(0.001), 1);
        assert_eq!(steps(0.46), 5);
        assert_eq!(steps(1.4), 10);
    }

    #[test]
    fn a_rates_gauge_climbs_a_step_pair_for_each_tenfold() {
        assert_eq!(rate_share(500.0), 0.0);
        assert!((rate_share(1000.0 * 1024.0) - 0.6).abs() < 1e-9, "1,000 KB/s is three tenfolds of five");
        assert_eq!(rate_share(1e12), 1.0);
    }

    #[test]
    fn the_battery_says_what_it_is_doing() {
        assert_eq!(battery_state(true, false, true, None), "Fully charged");
        assert_eq!(battery_state(true, true, false, None), "Charging");
        assert_eq!(battery_state(true, false, false, None), "Not charging");
        assert_eq!(battery_state(false, false, false, None), "On battery");
        assert_eq!(battery_state(false, false, false, Some(90)), format!("{} left", fmt::duration(5400.0)));
    }

    #[test]
    fn the_charts_top_is_the_first_step_over_its_highest_column() {
        assert_eq!(chart_top(0.05), 0.1);
        assert_eq!(chart_top(0.3), 0.5);
        assert_eq!(chart_top(0.9), 1.0);
    }
}
