//! The first page: the Mac at a glance, a summary of the pages after it. Top to bottom:
//!
//! - the Mac's name, and what tells it apart under it;
//! - on the title's right, the most serious alert going on, opening what it is about;
//! - a sheet of the readings each hardware page leads with, each opening its page;
//! - the load over the range as a chart of ticks, with the alerts of that time marked along it;
//! - the busiest apps by CPU, GPU and memory, ranked by the one whose name was clicked.

pub mod fake;

use crate::app::App;
use crate::kit::{card, column_title, empty_text, titled_header, Notice, event_lane, figure, foot_ends, row, note, pick_top, range_tabs, share_text, share_top, tick_chart, tick_count, buckets, capitalized, active_alerts, empty_readings, lead_readings, column_heads, past, Card, EventMark, Head, Lead, LeadReading, Row, Shown, Trail, SheetCell, Stat, TickColumn, CARD_ROW, GUTTER, CHART_H, sheet_card};
use crate::pages::page::{Group, Page};
use crate::store::{AppMetric, ChartRange, InsightEvent};
use crate::kit::{load_color, time_label};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, severity_color, HEALTHY_HUE};
use loop_core::format as fmt;
use loop_core::history::MetricKey;
use std::borrow::Cow;
use loop_core::insights::{Insight, Severity};
use loop_core::models::Snapshot;
use loop_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    // The alerts of a day are what the chart is for; under an hour there are hardly any.
    first_range: ChartRange::Day,
    live_ranges: |_| &[ChartRange::Hour],
    ..Page::new(PageId::Overview, "Overview", "square.grid.2x2", Group::Monitor, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    app.store.mac_name.get_or_insert_with(loop_core::specs::mac_name);
    let seen = Seen::new(app);
    let mut cy = y + title(&seen, ui, x, y, w) + GUTTER;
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
    mac: Option<&'a str>,
    /// Nothing read yet.
    bare: bool,
}

impl<'a> Seen<'a> {
    fn new(app: &'a App) -> Seen<'a> {
        let st = &app.store;
        let mac = st.mac_name.as_ref().and_then(|t| t.as_deref());
        match fake::case(st.snapshot.date) {
            Some(c) if c.bare => Seen { app, snapshot: Cow::Owned(Snapshot { date: st.snapshot.date, ..Snapshot::default() }), insights: Cow::Owned(c.insights), events: Cow::Owned(c.events), mac: None, bare: true },
            Some(c) => Seen { app, snapshot: Cow::Borrowed(&st.snapshot), insights: Cow::Owned(c.insights), events: Cow::Owned(c.events), mac, bare: false },
            None => Seen { app, snapshot: Cow::Borrowed(&st.snapshot), insights: Cow::Borrowed(&st.insights), events: Cow::Borrowed(&st.events), mac, bare: !st.has_data },
        }
    }
}

/// The Mac's name as the page's title; the page's name until it is read. On its right the most
/// serious alert going on, with how many more there are; it opens what the alert is about.
fn title(seen: &Seen, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let active = active_alerts(&seen.insights);
    let first = active.first().map(|i| {
        let (iid, iapp) = (i.id.clone(), i.app_id.clone());
        Notice {
            key: "overview.alert",
            symbol: Some(&i.symbol),
            words: &i.title,
            ink: severity_color(i.severity),
            more: active.len() - 1,
            click: Some(action(move |app: &mut App| app.store.open_alert(&iid, iapp.as_deref()))),
        }
    });
    titled_header(ui, seen.mac.unwrap_or(PAGE.title), x, y, w, first.as_ref())
}

// MARK: Readings

/// The narrowest a reading's cell gets before the sheet takes another row.
const READING_MIN: f64 = 120.0;

/// The readings each hardware page leads with, a cell each, with a gauge of how high it runs in
/// its state's colour. A cell opens its page.
fn readings(seen: &Seen, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let cells = reading_cells(seen);
    sheet_card(ui, &Card::headless(), &cells, READING_MIN, 0.0, x, y, w)
}

fn reading_cells(seen: &Seen) -> Vec<SheetCell> {
    let fahrenheit = seen.app.store.settings.fahrenheit;
    let readings = if seen.bare { empty_readings() } else { lead_readings(&seen.snapshot, &seen.insights, fahrenheit) };
    readings.into_iter().map(cell).collect()
}

/// A reading's cell: white while all is well, its alert's colour while one is going on, with a
/// gauge of how high it runs; none of either while it can't be read.
fn cell(r: LeadReading) -> SheetCell {
    let (figure, gauge) = match r.shown {
        Some(Shown { figure, share, ink }) => (figure, vec![(share.clamp(0.0, 1.0) * 100.0, r.alert.map_or(ink, severity_color))]),
        None => (fmt::bare("\u{2014}"), Vec::new()),
    };
    let mut c = SheetCell::new(r.label, vec![figure]);
    c.ink = r.alert.map_or(palette::GRAY_10, severity_color);
    c.meter = Some(gauge);
    c.tip = r.tip;
    let page = r.page;
    c.click = Some(action(move |app: &mut App| app.store.go(page)));
    c
}

// MARK: Load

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
    let top = share_top(values.iter().flatten().copied().fold(0.0, f64::max));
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
        ink: if e.insight.severity >= Severity::Warning { severity_color(e.insight.severity) } else { palette::GRAY_9 },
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
        // Always the height of a full list, so a quit app or a quiet moment moves nothing below.
        let full = APP_ROWS as f64 * CARD_ROW;
        let area = Rect::new(x, y, w, full);
        let apps = if seen.bare { Vec::new() } else { pick_top(app, ui, "overview.apps", metric, APP_ROWS, area) };
        if apps.is_empty() {
            let words = if seen.bare { "Measuring".to_string() } else { empty_text(app, metric) };
            return note(ui, &words, x, y, w).max(full);
        }
        let mut cy = y;
        for (n, a) in apps.iter().enumerate() {
            let mut l = Row::new(format!("overview.app.{}", a.id), Lead::App(a.bundle_path.as_deref()), &a.name);
            l.cells = cols.iter().map(|c| Trail::Figure(figure(a, *c, s))).collect();
            l.rule = (n > 0).into();
            let aid = a.id.clone();
            l.click = Some(action(move |app: &mut App| app.store.reveal_app(&aid)));
            cy += row(ui, l, x, cy, w);
        }
        (cy - y).max(full)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Status;

    fn event(id: &str, date: f64, status: Status) -> InsightEvent {
        let insight = Insight { id: id.into(), severity: Severity::Warning, title: format!("{id} title"), detail: String::new(), symbol: String::new(), since: date, app_id: None, grew: None };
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
        let now = loop_core::sys::now();
        assert!(alert_when(&event("a", now - 600.0, Status::Cleared(now - 300.0)), now).ends_with(&format!(" for {}", fmt::duration(300.0))));
        assert!(alert_when(&event("a", now - 600.0, Status::Open), now).starts_with("Active since "));
    }
}
