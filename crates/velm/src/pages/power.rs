//! The Battery page (Power on a Mac without one), laid out as the hardware pages are: the
//! charge as one big figure over its line, then one table beside the apps behind it.

use super::common::{app_icon, app_row, figure_cell, rows, rows_level_with, table_head, table_head_with, Figure, COLUMN_GAP, COLUMN_W};
use super::common::fact_rows;
use super::hardware::{beside_top_apps, kind_rows, lead_over, Kind, Stat};
use super::text::battery_status;
use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{time_label, time_weighted, zone_color, Scale, Series, TimeChart};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{memory_hue, metrics, series, shade, status, Color, Typo, Weight};
use crate::ui::theme::metrics::{LIST_PITCH, LIST_ROW};
use crate::ui::widgets::{quiet_row, list_row, stack, two_columns, Block};
use velm_core::apphistory::{OTHER_APPS, SLOTS};
use velm_core::discharge::{DischargeSession, DrainBreakdown};
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::link::PageId as Page;
use velm_core::models::BatterySnapshot;
use velm_core::sleep::{self, BlockerKind, SleepBlocker, SleepSummary};
use velm_core::sys;


/// The colours of where the charge went, as the memory page colours its kinds.
const APPS: Color = memory_hue::APP;
const SYSTEM: Color = memory_hue::WIRED;
const ASLEEP: Color = memory_hue::CACHED;
const UNTRACKED: Color = memory_hue::FREE;

fn charge_ranges(app: &App) -> Vec<ChartRange> {
    app.store.page_ranges(Page::Battery)
}

fn charge_range(app: &App) -> ChartRange {
    let ranges = charge_ranges(app);
    let chosen = app.store.ranges.get(&Page::Battery).copied().unwrap_or(if app.store.recorded_span() > 3600.0 { ChartRange::Day } else { ChartRange::Hour });
    if ranges.contains(&chosen) { chosen } else { *ranges.last().unwrap_or(&ChartRange::Hour) }
}

/// The charge's colours by level, as a fraction of full: coral when nearly empty, peach when
/// low, mint otherwise. The line takes each stretch's colour from them, the dot the latest's.
pub(super) fn charge_zones() -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, status::CRITICAL), (0.10, status::WARNING), (0.20, status::GOOD)]
}

pub(super) fn charge_color(percent: f64) -> Color {
    zone_color(&charge_zones(), percent / 100.0)
}

fn condition_is_good(b: &BatterySnapshot) -> bool {
    b.condition.as_deref().is_none_or(|c| {
        let l = c.to_lowercase();
        l.contains("normal") || l.contains("good")
    })
}

/// The charge in a line: what it is doing, at how many watts, and any word on its condition.
fn charge_caption(b: &BatterySnapshot) -> String {
    let mut parts = vec![battery_status(b)];
    let flow = b.battery_power();
    if (b.is_charging || !b.on_ac) && flow.abs() >= 0.1 {
        // Voltage × current at the battery: positive into it, negative out of it.
        parts.push(format!("{} {}", if flow > 0.0 { "in" } else { "out" }, fmt::power(flow.abs())));
    }
    if !condition_is_good(b)
        && let Some(c) = &b.condition
    {
        parts.push(format!("condition {}", c.to_lowercase()));
    }
    parts.join(" · ")
}

fn energy(points: &[TimedValue]) -> String {
    match time_weighted(points) {
        Some((_, joules)) if points.len() > 1 => fmt::energy(joules),
        _ => "—".into(),
    }
}

/// A quiet line in place of a table's rows.
pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    refresh_blockers(app);
    let app = &*app;
    let st = &app.store;
    let b = st.snapshot.battery.clone();
    let end = st.snapshot.date;
    let mut cy = y;
    if b.present {
        let range = charge_range(app);
        let ranges = charge_ranges(app);
        let color = charge_color(b.percent as f64);
        let pts = st.series_steps(MetricKey::Battery, range, 360);
        let mut chart = TimeChart::new("battery.chart", vec![Series::new("Charge", color, pts)], range.seconds(), end);
        chart.scale = Scale::Fixed(1.0);
        chart.stepped = true;
        chart.zones = charge_zones();
        // What the Mac drew over the range: the caption already says what it draws now.
        let stats = [
            Stat { label: "Peak draw", ..Stat::peak(st, MetricKey::Power, range, fmt::power) },
            Stat { label: "Average draw", ..Stat::average(st, MetricKey::Power, range, fmt::power) },
            Stat::new("Temperature", b.temperature.map_or("—".into(), |t| fmt::temperature(t, st.settings.fahrenheit)), format!("Battery pack · {:.2} V, {:.3} A", b.voltage, b.amperage)),
        ];
        let caption = charge_caption(&b);
        let read = |reading: Option<(f64, &[f64])>| match reading {
            Some((date, v)) => (format!("{}%", (v[0] * 100.0).round() as i64), charge_color(v[0] * 100.0), time_label(date, range.seconds())),
            None => (format!("{}%", b.percent), color, caption.clone()),
        };
        let (lead_h, moment) = lead_over(ui, st, Page::Battery, &ranges, range, chart, &stats, read, x, cy, w);
        cy += lead_h;
        cy += metrics::LEAD_GAP;
        cy += match st.discharge.clone().filter(|s| is_shown(s, end)) {
            Some(s) => discharge(app, ui, &s, x, cy, w),
            None => {
                let facts = battery_facts(&b);
                let table = |ui: &mut Ui, x: f64, y: f64, w: f64| fact_rows(ui, "Battery", &facts, x, y, w);
                beside_top_apps(app, ui, AppMetric::Power, "Power", metrics::MIN_COLUMN, range, moment, x, cy, w, |ui, x, y, w| left_stack(app, ui, Some(&table), x, y, w))
            }
        };
    } else {
        // Without a battery the page charts the whole Mac's draw.
        let range = st.chart_range(Page::Battery);
        let all = st.series(MetricKey::Power, range, usize::MAX);
        let pts = st.series_steps(MetricKey::Power, range, 360);
        let mut chart = TimeChart::new("power.chart", vec![Series::new("System power", series::ONE, pts)], range.seconds(), end);
        chart.scale = Scale::Auto { floor: 10.0, cap: f64::INFINITY };
        chart.format = &fmt::power;
        chart.stepped = true;
        if st.has_data && b.system_power.is_none() {
            chart.empty_text = "No PowerTelemetryData from AppleSmartBattery on this Mac";
        }
        let stats = [
            Stat::peak(st, MetricKey::Power, range, fmt::power),
            Stat::average(st, MetricKey::Power, range, fmt::power),
            Stat::new("Energy", energy(&all), format!("Integral of system power, {}", st.span_label(range))),
        ];
        let read = |reading: Option<(f64, &[f64])>| match reading {
            Some((date, v)) => (fmt::power(v[0]), series::ONE, time_label(date, range.seconds())),
            None => (b.system_power.map_or("—".into(), fmt::power), series::ONE, "System power · PowerTelemetryData SystemLoad".into()),
        };
        let (lead_h, moment) = lead_over(ui, st, Page::Battery, &st.page_ranges(Page::Battery), range, chart, &stats, read, x, cy, w);
        cy += lead_h;
        cy += metrics::LEAD_GAP;
        cy += beside_top_apps(app, ui, AppMetric::Power, "Power", metrics::MIN_COLUMN, range, moment, x, cy, w, |ui, x, y, w| left_stack(app, ui, None, x, y, w));
    }
    cy - y
}

/// The left column: the page's own table, then what keeps the Mac awake (when anything does),
/// then the last day's sleep. Returns the height.
fn left_stack(app: &App, ui: &mut Ui, first: Option<Block>, x: f64, y: f64, w: f64) -> f64 {
    let none = |_: &mut Ui, _, _, _| 0.0;
    let blockers = |ui: &mut Ui, x, y, w| blockers(app, ui, x, y, w);
    let sleep = |ui: &mut Ui, x, y, w| sleep_table(app, ui, x, y, w);
    stack(ui, x, y, w, &[first.unwrap_or(&none), &blockers, &sleep])
}

/// What the battery is doing now, for when there is no time on battery to show. Its condition
/// and capacity are on the Specs page.
fn battery_facts(b: &BatterySnapshot) -> Vec<(String, String)> {
    vec![
        ("Power adapter".into(), if !b.on_ac { "Not connected".into() } else { b.adapter_watts.map_or("Connected, wattage not reported".into(), |w| format!("{w} W")) }),
        ("Battery".into(), format!("{:.2} V · {:+.3} A · {:+.2} W", b.voltage, b.amperage, b.battery_power())),
    ]
}

// MARK: Since unplugged

fn is_shown(s: &DischargeSession, now: f64) -> bool {
    !s.ended || (s.duration() >= 300.0 && now - s.last_seen < 86400.0)
}

/// Points of charge, always to one decimal, so the rows can be added up against the total.
fn points_text(v: f64) -> String {
    if v <= 0.0 {
        "0.0%".into()
    } else if v < 0.05 {
        "<0.1%".into()
    } else {
        format!("{v:.1}%")
    }
}

/// A share of the whole battery as a figure column shows it.
fn charge_figure(points: f64, color: Color) -> Figure {
    Figure { text: points_text(points), fraction: (points / 100.0).clamp(0.0, 1.0), active: points > 0.0, color }
}

/// The time on battery: where the charge went on the left, as the memory page breaks memory
/// down, beside the apps that used it, as many as run level with the left column.
fn discharge(app: &App, ui: &mut Ui, session: &DischargeSession, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let usage = st.discharge_usage(session);
    let apps_since = usage.as_ref().and_then(|u| u.1).filter(|s| *s > session.start);
    let b = DrainBreakdown::new(session, &st.power_minutes(session.start, session.last_seen), usage.as_ref().map_or(&[][..], |u| &u.0), apps_since, &st.sleep_events);
    let ready = b.measured >= 60.0 && usage.is_some();
    let pending = if session.duration() < 120.0 && !session.ended {
        "Under 2m on battery: no saved minute yet"
    } else if usage.is_none() {
        "Summing saved minutes"
    } else {
        "No saved minutes for this period"
    };

    // The kinds: a dot, the name, the energy, and the share of a full battery.
    let app_points: f64 = b.apps.iter().map(|a| a.points).sum();
    let app_energy: f64 = b.apps.iter().map(|a| a.energy).sum();
    let kind = |name: &str, amount: String, points: f64, color: Color, tip: &str| Kind::new(name, amount, tip, Some(color), charge_figure(points, color));
    let mut kinds = vec![
        kind("Apps", fmt::energy(app_energy), app_points, APPS, "Processor energy of every app macOS lets Velm measure (rusage ri_energy_nj), while awake"),
        kind("Unattributed", fmt::energy(b.rest_energy), b.rest_points, SYSTEM, "System power no app is measured for: display, GPU, memory, radios, and processes owned by root or other users, such as WindowServer and kernel_task"),
    ];
    if b.untracked_points > 0.0 {
        kinds.push(kind("Before app history", fmt::energy(b.untracked_energy), b.untracked_points, UNTRACKED, "Drawn before per-app history began, so no app can be named"));
    }
    // Shown even when sleep cost nothing, so the time on battery adds up.
    if b.asleep >= 60.0 {
        kinds.push(kind("Asleep", fmt::duration(b.asleep), b.asleep_points as f64, ASLEEP, "Charge lost between Sleep and Wake entries in the power log"));
    }
    let now = st.snapshot.date;
    let title = if session.ended {
        format!("On battery {} to {}", fmt::when_minute(session.start, now), fmt::when_minute(session.last_seen, now))
    } else {
        format!("On battery since {}", fmt::when_minute(session.start, now))
    };
    let summary = format!("{}% in {}", b.used, fmt::duration(session.duration()));
    // The whole battery as one tick meter: what each kind used, lit in its colour.
    let parts: Vec<(f64, Color)> = kinds.iter().map(|k| (k.figure.fraction, k.figure.color)).collect();
    let table = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let head = table_head_with(ui, &title, &summary, Some("Of charge"), x, y, w).0;
        head + if ready { kind_rows(ui, "battery.kind", &kinds, Some(&parts), x, y + head, w) } else { quiet_row(ui, pending, x, y + head, w) }
    };

    let (cw, side_by_side) = two_columns(w, metrics::MIN_COLUMN);
    let left_h = left_stack(app, ui, Some(&table), x, y, cw);
    let (rx, ry) = if side_by_side { (x + cw + metrics::COLUMN_SPACE, y) } else { (x, y + left_h + metrics::SECTION_GAP) };
    let mut right_h = table_head(ui, "Top apps", Some("Of charge"), rx, ry, cw);
    let count = if side_by_side { rows_level_with(left_h - right_h).max(5) } else { 6 };
    right_h += if ready { drain_apps(app, ui, &b, count, rx, ry + right_h, cw) } else { quiet_row(ui, pending, rx, ry + right_h, cw) };
    let bottom = if side_by_side { y + left_h.max(right_h) } else { ry + right_h };
    bottom - y
}

/// The apps that used the charge, most first, as `app_list` lists them; past `count`, the rest
/// as one row.
fn drain_apps(app: &App, ui: &mut Ui, b: &DrainBreakdown, count: usize, x: f64, y: f64, w: f64) -> f64 {
    // Copies of one app (a second build, say) as one row. The apps no minute saved go last.
    let other = b.apps.iter().find(|a| a.id == OTHER_APPS);
    let mut apps: Vec<velm_core::discharge::DrainItem> = Vec::new();
    for a in b.apps.iter().filter(|a| a.id != OTHER_APPS) {
        match apps.iter_mut().find(|m| m.name == a.name) {
            Some(m) => {
                m.points += a.points;
                m.energy += a.energy;
            }
            None => apps.push(a.clone()),
        }
    }
    apps.sort_by(|a, b| b.points.total_cmp(&a.points));
    if apps.is_empty() && other.is_none() {
        return quiet_row(ui, "No per-app energy recorded", x, y, w);
    }
    let shown = if apps.len() > count || (other.is_some() && apps.len() >= count) { count.saturating_sub(1) } else { apps.len() };
    let col_x = x + w - COLUMN_W;
    let name_w = col_x - x - 30.0 - COLUMN_GAP;
    let mut cy = y;
    for a in apps.iter().take(shown) {
        let tip = format!("{} · {}", a.name, fmt::energy(a.energy));
        app_row(app, ui, "drain", &a.id, a.id.ends_with(".app").then_some(a.id.as_str()), &a.name, &charge_figure(a.points, APPS), Some(&tip), x, cy, w);
        cy += LIST_PITCH;
    }
    if shown < apps.len() || other.is_some() {
        let rest = &apps[shown..];
        let mid = cy + LIST_ROW / 2.0;
        let points = rest.iter().map(|a| a.points).sum::<f64>() + other.map_or(0.0, |o| o.points);
        let energy = rest.iter().map(|a| a.energy).sum::<f64>() + other.map_or(0.0, |o| o.energy);
        list_row(ui, "drain.more", x, cy, w, None);
        ui.tip(&match other {
            Some(o) if rest.is_empty() => format!("Apps outside each minute's {SLOTS} saved · {}", fmt::energy(o.energy)),
            Some(o) => format!("{} smaller saved apps · {}\nApps outside each minute's {SLOTS} saved · {}", rest.len(), fmt::energy(energy - o.energy), fmt::energy(o.energy)),
            None => format!("{} smaller apps · {}", rest.len(), fmt::energy(energy)),
        });
        ui.p.symbol("square.grid.2x2", 12.0, Weight::Regular, shade::TEXT3, Point::new(x + 10.0, mid));
        let label = if other.is_some() { "Other apps".to_string() } else { format!("{} more apps", rest.len()) };
        ui.p.text_in(&label, Typo::ROW, shade::TEXT2, Rect::new(x + 30.0, cy, name_w, LIST_ROW), Align::Left, Truncate::Tail);
        figure_cell(ui, &charge_figure(points, APPS), col_x, mid, Typo::BODY);
        cy += LIST_PITCH;
    }
    cy - LIST_PITCH + LIST_ROW - y
}

// MARK: Keeping the Mac awake

fn refresh_blockers(app: &mut App) {
    let ps = &mut app.page_state;
    if ps.blockers_reading || sys::now() - ps.blockers_read < 5.0 {
        return;
    }
    ps.blockers_reading = true;
    crate::app::job(|| {
        let current = sleep::current_blockers();
        crate::app::post_send(move |app| {
            app.page_state.blockers = Some(current);
            app.page_state.blockers_read = sys::now();
            app.page_state.blockers_reading = false;
            app.refresh();
        });
    });
}

/// The assertion's name exactly as the process gave it (AssertName).
fn blocker_reason(b: &SleepBlocker) -> String {
    if b.reason.is_empty() { "(no AssertName)".into() } else { b.reason.clone() }
}

/// Whether a reason reads as words rather than an identifier such as a bundle id.
fn reads_as_words(reason: &str) -> bool {
    reason.contains(' ') && !reason.contains('<')
}

/// One app holding off sleep, however many assertions it holds.
struct Holder<'a> {
    first: &'a SleepBlocker,
    reasons: Vec<String>,
    types: Vec<String>,
    stops_sleep: bool,
    since: Option<f64>,
}

/// The blockers, one per app: the longest hold, and the plainest of its reasons first.
fn holders(list: &[SleepBlocker]) -> Vec<Holder<'_>> {
    let key = |x: &SleepBlocker| x.bundle_path.clone().unwrap_or_else(|| x.name.clone());
    let mut out: Vec<Holder> = Vec::new();
    for b in list {
        let reason = blocker_reason(b);
        let i = match out.iter().position(|h| key(h.first) == key(b)) {
            Some(i) => i,
            None => {
                out.push(Holder { first: b, reasons: Vec::new(), types: Vec::new(), stops_sleep: false, since: None });
                out.len() - 1
            }
        };
        let h = &mut out[i];
        if !h.reasons.contains(&reason) {
            h.reasons.push(reason);
        }
        if !h.types.contains(&b.assertion_type) {
            h.types.push(b.assertion_type.clone());
        }
        h.stops_sleep |= b.kind == BlockerKind::System;
        h.since = match (h.since, b.since) {
            (Some(a), Some(c)) => Some(a.min(c)),
            (a, c) => a.or(c),
        };
    }
    for h in &mut out {
        h.reasons.sort_by_key(|r| !reads_as_words(r));
    }
    out
}

/// What is holding off sleep now, one row per app: its icon and name, its reason quiet beside
/// it, and how long it has held on. A row opens the process in the Apps page. Nothing at all
/// when nothing is.
fn blockers(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let Some(list) = app.page_state.blockers.as_ref().filter(|l| !l.is_empty()) else { return 0.0 };
    let holders = holders(list);
    let head = table_head_with(ui, "Power assertions", &holders.len().to_string(), Some("Held for"), x, y, w).0;
    let now = app.store.snapshot.date;
    let col_x = x + w - COLUMN_W;
    head + rows(ui, holders, y + head, |ui, h, cy| {
        let b = h.first;
        let mid = cy + LIST_ROW / 2.0;
        let pid = b.pid;
        let live = app.store.snapshot.processes.process(pid).is_some();
        list_row(ui, &format!("blocker.{}", b.id()), x, cy, w, live.then(|| action(move |app: &mut App| app.store.reveal_process(pid))));
        let what = if h.stops_sleep { "Prevents idle system sleep" } else { "Prevents idle display sleep" };
        let via = b.holder_name.as_ref().map(|n| format!(" · held by {n} (PID {})", b.holder_pid)).unwrap_or_default();
        let since = h.since.map(|s| format!("\nSince {}", fmt::when(s, now))).unwrap_or_default();
        ui.tip(&format!("{what}: {}\nPID {}{via}{since}\n{}", h.types.join(", "), b.pid, h.reasons.join("\n")));
        app_icon(ui, b.bundle_path.as_deref(), x, mid, 20.0);
        let text_w = col_x - x - 30.0 - COLUMN_GAP;
        let name_w = ui.p.text_width(&b.name, Typo::ROW).min(text_w * 0.6);
        ui.p.text_in(&b.name, Typo::ROW, shade::TEXT, Rect::new(x + 30.0, cy, name_w, LIST_ROW), Align::Left, Truncate::Tail);
        let rx = x + 30.0 + name_w + 12.0;
        let reason = h.reasons.first().cloned().unwrap_or_default();
        ui.p.text_in(&reason, Typo::BODY, shade::TEXT3, Rect::new(rx, cy, (col_x - COLUMN_GAP - rx).max(0.0), LIST_ROW), Align::Left, Truncate::Tail);
        let since = h.since.map(|s| fmt::duration(now - s)).unwrap_or_else(|| "—".into());
        ui.p.text_in(&since, Typo::BODY, shade::TEXT, Rect::new(col_x, cy, COLUMN_W, LIST_ROW), Align::Right, Truncate::Tail);
    })
}

// MARK: Sleep

/// The last day's sleep in three lines: how long, how often it woke itself, and mostly why.
/// Nothing until the power log has been read, or when the Mac hasn't slept.
fn sleep_table(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let Some(now) = st.sleep_log_read else { return 0.0 };
    let since = now - 86400.0;
    // Every event is passed, so a sleep already going on at `since` counts from then.
    let s = SleepSummary::new(&st.sleep_events, since);
    if s.sleeps == 0 && s.wakes_by_person + s.wakes_on_its_own == 0 {
        return 0.0;
    }
    let mut facts: Vec<(String, String)> = vec![
        ("Time asleep".into(), format!("{} in {} sleeps", fmt::duration(s.asleep), s.sleeps)),
        ("Wakes by user".into(), fmt::count(s.wakes_by_person)),
        ("Wakes not by user".into(), fmt::count(s.wakes_on_its_own)),
    ];
    if let Some((cause, n)) = s.causes.first() {
        facts.push(("Top wake reason".into(), format!("{cause} ({n})")));
    }
    fact_rows(ui, &format!("Sleep since {} (power log)", fmt::when_minute(since, app.store.snapshot.date)), &facts, x, y, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_colours_follow_the_level() {
        assert_eq!(charge_color(4.0), status::CRITICAL);
        assert_eq!(charge_color(10.0), status::WARNING);
        assert_eq!(charge_color(19.0), status::WARNING);
        assert_eq!(charge_color(20.0), status::GOOD);
        assert_eq!(charge_color(100.0), status::GOOD);
    }
}
