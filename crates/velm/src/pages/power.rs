//! The Battery page (Power on a Mac without one), laid out as the hardware pages are: the
//! charge as one big figure over its line, then one table beside the apps behind it, then the
//! gauge's and charger's own figures, read only while the page is open.

use super::common::{app_row, fact_rows, fact_table, kind_rows, rows, table_head, table_head_with, table_row, table_stack, tables_below, Cell, Fact, Figure, Kind, Lead, Row, COLUMN_W};
use super::lead::{beside_list, beside_top_apps, lead_over, Stat};
use super::text::{battery_status, plural};
use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{time_label, time_weighted, zone_color, Scale, Series, TimeChart};
use crate::ui::ctx::{action, Ui};
use crate::ui::theme::{ds, kind, metrics, role, subject, Color};
use crate::ui::theme::metrics::LIST_PITCH;
use crate::ui::widgets::{quiet_row, Block};
use velm_core::apphistory::{OTHER_APPS, SLOTS};
use velm_core::discharge::{DischargeSession, DrainBreakdown};
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::link::PageId as Page;
use velm_core::models::{BatteryDetail, BatterySnapshot};
use velm_core::sleep::{self, BlockerKind, SleepBlocker, SleepSummary};

/// The colours of where the charge went, as the memory page colours its kinds: power's hue.
const APPS: Color = subject::POWER.parts[0];
const SYSTEM: Color = subject::POWER.parts[1];
const ASLEEP: Color = kind::RECLAIMABLE;
const UNTRACKED: Color = kind::FREE;

fn charge_ranges(app: &App) -> Vec<ChartRange> {
    app.store.page_ranges(Page::Battery)
}

fn charge_range(app: &App) -> ChartRange {
    let ranges = charge_ranges(app);
    let chosen = app.store.ranges.get(&Page::Battery).copied().unwrap_or(if app.store.recorded_span() > 3600.0 { ChartRange::Day } else { ChartRange::Hour });
    if ranges.contains(&chosen) { chosen } else { *ranges.last().unwrap_or(&ChartRange::Hour) }
}

/// The charge's zones from empty up: a condition, so an error under 10%, a warning under 20%,
/// healthy green above.
pub(super) fn charge_zones() -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, role::ERROR), (0.10, role::WARNING), (0.20, role::HEALTHY)]
}

/// The charge's colour: its line, its dot and the menu bar's gauge.
pub fn charge_color(percent: f64) -> Color {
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
    let flow = battery_flow(b);
    if (b.is_charging || !b.on_ac) && flow.abs() >= 0.1 {
        // The same figure as the power table's: positive into the battery, negative out of it.
        parts.push(format!("{} {}", if flow > 0.0 { "taking in" } else { "using" }, fmt::power(flow.abs())));
    }
    if !condition_is_good(b)
        && let Some(c) = &b.condition
    {
        // macOS's own words ("Service Recommended", "Replace Soon") read as a state on their own.
        parts.push(c.to_lowercase());
    }
    parts.join(" · ")
}

fn energy(points: &[TimedValue]) -> String {
    match time_weighted(points) {
        Some((_, joules)) if points.len() > 1 => fmt::energy(joules),
        _ => "—".into(),
    }
}

/// The Battery page: the charge over the range, then the time on battery (or, without a stretch
/// to show, the battery's facts) beside the apps that drew it. Without a battery, the Mac's draw.
pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    refresh_blockers(app);
    let app = &*app;
    let b = app.store.snapshot.battery.clone();
    if b.present { with_battery(app, ui, &b, x, y, w) } else { without_battery(app, ui, &b, x, y, w) }
}

fn with_battery(app: &App, ui: &mut Ui, b: &BatterySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let end = st.snapshot.date;
    let mut cy = y;
    let range = charge_range(app);
    let ranges = charge_ranges(app);
    let color = charge_color(b.percent as f64);
    let pts = st.series_steps(MetricKey::Battery, range, 360);
    let mut chart = TimeChart::new("battery.chart", vec![Series::new("Charge", color, pts)], range.seconds(), end);
    chart.scale = Scale::Fixed(1.0);
    chart.zones = charge_zones();
    // What the Mac drew over the range: the caption already says what it draws now.
    let [peak, average] = Stat::peak_average(st, MetricKey::Power, range, fmt::power);
    let stats = [
        Stat { label: "Peak draw", ..peak },
        Stat { label: "Average draw", ..average },
        Stat::new("Temperature", b.temperature.map_or("—".into(), |t| fmt::temperature(t, st.settings.fahrenheit)), temperature_tip(b, st.settings.fahrenheit)),
    ];
    let caption = charge_caption(b);
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (format!("{}%", (v[0] * 100.0).round() as i64), charge_color(v[0] * 100.0), time_label(date, range.seconds())),
        None => (format!("{}%", b.percent), color, caption.clone()),
    };
    let (lead_h, moment) = lead_over(ui, st, Page::Battery, &ranges, range, chart, &stats, read, x, cy, w);
    cy += lead_h;
    cy += metrics::LEAD_GAP;
    let session = st.discharge.clone().filter(|s| is_shown(s, end));
    let flow = power_facts(b);
    cy += match &session {
        Some(s) => discharge(app, ui, s, x, cy, w),
        None => {
            // Without a stretch on battery to show, the power flowing now leads the column.
            let table = |ui: &mut Ui, x: f64, y: f64, w: f64| fact_table(ui, "battery.flow", "Power now", &flow, x, y, w);
            beside_top_apps(app, ui, AppMetric::Power, "Power", range, moment, x, cy, w, |ui, x, y, w| left_stack(app, ui, Some(&table), x, y, w))
        }
    };
    let sections = detail_sections(b, session.is_some().then_some(flow), st.settings.fahrenheit);
    cy += tables_below(ui, x, cy, w, None, &sections);
    cy - y
}

/// Without a battery the page charts the whole Mac's draw.
fn without_battery(app: &App, ui: &mut Ui, b: &BatterySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let range = st.chart_range(Page::Battery);
    let all = st.series(MetricKey::Power, range, usize::MAX);
    let pts = st.series_steps(MetricKey::Power, range, 360);
    let mut chart = TimeChart::new("power.chart", vec![Series::new("System power", subject::POWER.main, pts)], range.seconds(), st.snapshot.date);
    chart.scale = Scale::Auto { floor: 10.0, cap: f64::INFINITY };
    chart.format = &fmt::power;
    if st.has_data && b.system_power.is_none() {
        chart.empty_text = "This Mac doesn't report how much power it uses";
    }
    let [peak, average] = Stat::peak_average(st, MetricKey::Power, range, fmt::power);
    let stats = [peak, average, Stat::new("Energy", energy(&all), format!("Total energy the Mac used {}", st.span_label(range)))];
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (fmt::power(v[0]), subject::POWER.main, time_label(date, range.seconds())),
        None => (b.system_power.map_or("—".into(), fmt::power), subject::POWER.main, "Power the whole Mac is using now".into()),
    };
    let (lead_h, moment) = lead_over(ui, st, Page::Battery, &st.page_ranges(Page::Battery), range, chart, &stats, read, x, y, w);
    let cy = y + lead_h + metrics::LEAD_GAP;
    cy + beside_top_apps(app, ui, AppMetric::Power, "Power", range, moment, x, cy, w, |ui, x, y, w| left_stack(app, ui, None, x, y, w)) - y
}

/// The left column: the page's own table, then what keeps the Mac awake (when anything does),
/// then the last day's sleep. Returns the height.
fn left_stack(app: &App, ui: &mut Ui, first: Option<Block>, x: f64, y: f64, w: f64) -> f64 {
    let none = |_: &mut Ui, _, _, _| 0.0;
    let blockers = |ui: &mut Ui, x, y, w| blockers(app, ui, x, y, w);
    let sleep = |ui: &mut Ui, x, y, w| sleep_table(app, ui, x, y, w);
    table_stack(ui, x, y, w, &[first.unwrap_or(&none), &blockers, &sleep])
}

// MARK: The gauge's figures

/// A table under the columns: its key, its title and its facts.
type Section = (&'static str, &'static str, Vec<Fact>);

/// The tables under the columns, in order: the power flowing now when the column beside the
/// apps is taken by a stretch on battery (`flow`), then the battery's charge and health once a
/// reading with the page's detail has come in. A table with nothing to say is left out.
fn detail_sections(b: &BatterySnapshot, flow: Option<Vec<Fact>>, fahrenheit: bool) -> Vec<Section> {
    let mut sections: Vec<Section> = flow.map(|f| ("battery.flow", "Power now", f)).into_iter().collect();
    if let Some(d) = b.detail.as_deref() {
        sections.push(("battery.facts", "Battery", battery_facts(b, d, fahrenheit)));
    }
    sections.retain(|(_, _, f)| !f.is_empty());
    sections
}

/// The temperature figure's note: the reading to a tenth, and where it comes from.
fn temperature_tip(b: &BatterySnapshot, fahrenheit: bool) -> String {
    match (b.detail.as_ref().and_then(|d| d.pack_temperature), b.temperature) {
        (Some(t), _) => format!("From the battery's own sensor: {}", fine_temperature(t, fahrenheit)),
        (None, Some(t)) => format!("From the Mac's sensor next to the battery: {}", fine_temperature(t, fahrenheit)),
        _ => "This Mac's battery doesn't report its temperature".into(),
    }
}

/// A temperature to a tenth of a degree, in the unit chosen in Settings.
fn fine_temperature(celsius: f64, fahrenheit: bool) -> String {
    if fahrenheit { format!("{:.1}°F", celsius * 9.0 / 5.0 + 32.0) } else { format!("{celsius:.1}°C") }
}

/// Watts to the hundredth, as the gauge reports them to the milliwatt.
fn watts(w: f64) -> String {
    format!("{:.2} W", w.max(0.0))
}

/// The same, signed: what flows into the battery is positive.
fn signed_watts(w: f64) -> String {
    format!("{}{}", if w < 0.0 { "−" } else if w > 0.0 { "+" } else { "" }, watts(w.abs()))
}

/// Watts into (+) or out of (−) the battery. On the adapter, the gauge's own share of what comes
/// in, so it adds up with what the Mac uses; else volts × amps at the pack.
fn battery_flow(b: &BatterySnapshot) -> f64 {
    let telemetry = b.detail.as_deref().filter(|d| b.on_ac && d.input_watts.is_some()).and_then(|d| d.battery_watts);
    telemetry.unwrap_or_else(|| b.battery_power())
}

/// The power flowing on the adapter: what comes in, the Mac's share and the battery's, and the
/// adapter. Nothing on battery, where the caption already says what the Mac draws.
fn power_facts(b: &BatterySnapshot) -> Vec<Fact> {
    let mut f = Vec::new();
    if !b.on_ac {
        return f;
    }
    let d = b.detail.as_deref();
    let input = d.and_then(|d| d.input_watts);
    if let Some(w) = input {
        f.push(Fact::new("From the adapter", watts(w), "All the power coming in, before it's split between the Mac and the battery"));
    }
    if let Some(mac) = d.and_then(|d| d.mac_watts).or(b.system_power) {
        f.push(Fact::new("Used by the Mac", watts(mac), "What the Mac itself is using, not counting charging"));
    }
    let tip = if input.is_some() { "The share of incoming power that goes into the battery. Negative when the battery is helping the adapter keep up" } else { "The battery's voltage times its current. Positive while charging" };
    f.push(Fact::new("Into the battery", signed_watts(battery_flow(b)), tip));
    let adapter = d.and_then(|d| d.adapter.as_ref());
    let name = match (adapter.and_then(|a| a.watts).or(b.adapter_watts), adapter.and_then(|a| a.description.as_deref())) {
        (Some(w), Some(n)) => format!("{w} W · {n}"),
        (Some(w), None) => format!("{w} W"),
        (None, _) => "Wattage not reported".into(),
    };
    f.push(Fact::new("Adapter", name, "The most power the adapter says it can supply, and its name"));
    if let Some(t) = d.and_then(|d| d.thermally_limited).filter(|&t| t > 0) {
        f.push(Fact::new("Slowed by heat", fmt::duration(t as f64), "How long charging has been slowed because the battery was warm"));
    }
    f
}

/// The charge in milliamp-hours, then how much the battery holds against when new, how much of
/// its rated life it has used, how evenly its cells wear, and the heat it has been through.
fn battery_facts(b: &BatterySnapshot, d: &BatteryDetail, fahrenheit: bool) -> Vec<Fact> {
    let mut f = Vec::new();
    if let (Some(left), Some(full)) = (d.remaining_mah, d.full_mah) {
        f.push(Fact::new("Charge left", format!("{} of {} mAh", fmt::count(left), fmt::count(full)), "As measured by the battery, out of what it can hold when full today"));
    }
    if let Some(h) = b.health_percent {
        f.push(Fact::new("Maximum capacity", format!("{h}%"), "The same figure System Settings shows"));
    }
    if let (Some(full), Some(design)) = (d.full_mah, d.design_mah) {
        f.push(Fact::new("Full charge", format!("{} of {} mAh", fmt::count(full), fmt::count(design)), "What the battery holds when full today, out of what it held when new. System Settings smooths its figure, so the two can differ by 1%"));
    }
    if let Some(c) = b.cycle_count {
        let value = b.design_cycles.filter(|&d| d > 0).map_or(fmt::count(c), |d| format!("{} of {}", fmt::count(c), fmt::count(d)));
        f.push(Fact::new("Cycle count", value, "Cycles used so far, out of how many the battery is rated for. One cycle is a full charge's worth of use"));
    }
    if d.cell_volts.len() > 1 {
        let (lo, hi) = d.cell_volts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        f.push(Fact::new(
            "Cell balance",
            format!("{:.0} mV apart", (hi - lo) * 1000.0),
            "The voltage gap between the fullest and emptiest groups of cells. A healthy battery keeps it within a few tens of millivolts; a growing gap means one group is wearing out faster",
        ));
    }
    if let (Some(lo), Some(hi)) = (d.coldest, d.hottest) {
        let t = |c: f64| fmt::temperature(c, fahrenheit);
        f.push(Fact::new("Temperature range", format!("{} to {}", t(lo), t(hi)), "The coldest and hottest the battery has been since it was made. Heat wears batteries out faster than anything else"));
    }
    f
}

// MARK: Since unplugged

fn is_shown(s: &DischargeSession, now: f64) -> bool {
    !s.ended() || (s.duration() >= 300.0 && now - s.last_seen < 86400.0)
}

/// A moment of a stretch on battery, as short as it can be said: the time today, "yesterday"
/// and the time, else the day and month.
fn moment(date: f64, now: f64) -> String {
    use velm_core::time;
    if time::same_day(date, now) {
        time::format(date, "%H:%M")
    } else if time::same_day(date, time::add_days(now, -1)) {
        time::format(date, "yesterday %H:%M")
    } else {
        time::format(date, "%-d %b %H:%M")
    }
}

/// The stretch's table name: when it began and, once over, when it ended, the end's day left out
/// when it is the start's.
fn stretch_title(session: &DischargeSession, now: f64) -> String {
    if !session.ended() {
        return format!("On battery since {}", moment(session.start, now));
    }
    let end = if velm_core::time::same_day(session.start, session.last_seen) { velm_core::time::format(session.last_seen, "%H:%M") } else { moment(session.last_seen, now) };
    format!("On battery {} to {end}", moment(session.start, now))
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
    let b = DrainBreakdown::new(session, &st.power_minutes(session.start, session.last_seen), usage.as_ref().map_or(&[][..], |u| &u.0), apps_since, st.sleep_events());
    let ready = b.measured >= 60.0 && usage.is_some();
    let pending = if session.duration() < 120.0 && !session.ended() {
        "Nothing to show until the Mac has been on battery for 2 minutes"
    } else if usage.is_none() {
        "Adding up each app's usage"
    } else {
        "No usage was recorded while on battery"
    };

    // The kinds: a dot, the name, the energy, and the share of a full battery.
    let app_points: f64 = b.apps.iter().map(|a| a.points).sum();
    let app_energy: f64 = b.apps.iter().map(|a| a.energy).sum();
    let kind = |name: &str, amount: String, points: f64, color: Color, tip: &str| Kind::new(name, amount, tip, charge_figure(points, color));
    let mut kinds = vec![
        kind("Apps", fmt::energy(app_energy), app_points, APPS, "Processor energy used by all the apps macOS lets Velm measure, while the Mac was awake"),
        kind("Rest of the Mac", fmt::energy(b.rest_energy), b.rest_points, SYSTEM, "Power not measured for any app: the display, GPU, memory, wireless radios, and processes run by the system or other users, such as WindowServer and kernel_task"),
    ];
    if b.untracked_points > 0.0 {
        kinds.push(kind("Before app tracking", fmt::energy(b.untracked_energy), b.untracked_points, UNTRACKED, "Used before Velm started tracking apps, so no app can be named"));
    }
    // Shown even when sleep cost nothing, so the time on battery adds up.
    if b.asleep >= 60.0 {
        kinds.push(kind("Asleep", fmt::duration(b.asleep), b.asleep_points as f64, ASLEEP, "Charge lost while the Mac was asleep, timed from the sleep and wake times macOS logs"));
    }
    let now = st.snapshot.date;
    let title = stretch_title(session, now);
    let summary = format!("{}% in {}", b.used, fmt::duration(session.duration()));
    // The whole battery as one tick meter: what each kind used, lit in its colour.
    let parts: Vec<(f64, Color)> = kinds.iter().map(|k| (k.figure.fraction, k.figure.color)).collect();
    let table = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let head = table_head_with(ui, &title, &summary, Some("Charge used"), x, y, w).0;
        head + if ready { kind_rows(ui, "battery.kind", &kinds, Some(&parts), x, y + head, w) } else { quiet_row(ui, pending, x, y + head, w) }
    };

    let left = |ui: &mut Ui, x, y, w| left_stack(app, ui, Some(&table), x, y, w);
    beside_list(ui, metrics::MIN_COLUMN, x, y, w, left, |ui, count, x, y, w| {
        let head = table_head(ui, "Top apps", Some("Charge used"), x, y, w);
        head + if ready { drain_apps(app, ui, &b, count, x, y + head, w) } else { quiet_row(ui, pending, x, y + head, w) }
    })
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
        return quiet_row(ui, "No energy recorded for any app", x, y, w);
    }
    let shown = if apps.len() > count || (other.is_some() && apps.len() >= count) { count.saturating_sub(1) } else { apps.len() };
    let mut cy = y;
    for a in apps.iter().take(shown) {
        let tip = fmt::energy(a.energy);
        app_row(app, ui, "drain", &a.id, a.id.ends_with(".app").then_some(a.id.as_str()), &a.name, &[charge_figure(a.points, APPS)], Some(&tip), x, cy, w);
        cy += LIST_PITCH;
    }
    if shown < apps.len() || other.is_some() {
        let rest = &apps[shown..];
        let points = rest.iter().map(|a| a.points).sum::<f64>() + other.map_or(0.0, |o| o.points);
        let energy = rest.iter().map(|a| a.energy).sum::<f64>() + other.map_or(0.0, |o| o.energy);
        let tip = match other {
            Some(o) if rest.is_empty() => format!("Apps too small to make each minute's top {SLOTS}: {}", fmt::energy(o.energy)),
            Some(o) => format!("{}: {}\nApps too small to make each minute's top {SLOTS}: {}", plural(rest.len(), "smaller app"), fmt::energy(energy - o.energy), fmt::energy(o.energy)),
            None => format!("{} in total", fmt::energy(energy)),
        };
        let label = if other.is_some() { "Other apps".to_string() } else { plural(rest.len(), "more app") };
        let cells = vec![Cell::Figure(charge_figure(points, APPS))];
        let row = Row { key: "drain.more".into(), lead: Lead::Symbol("square.grid.2x2"), name: &label, name_ink: ds::GRAY_900, cells, tip: Some(tip), ..Default::default() };
        table_row(ui, row, x, cy, w);
        cy += LIST_PITCH;
    }
    cy - LIST_PITCH + metrics::LIST_ROW - y
}

// MARK: Keeping the Mac awake

fn refresh_blockers(app: &mut App) {
    let Some(ticket) = app.page_state.blockers.begin_if_due(5.0) else { return };
    crate::app::job_then(sleep::current_blockers, move |app, current| {
        app.page_state.blockers.finish(ticket, current);
    });
}

/// The assertion's name exactly as the process gave it (AssertName).
fn blocker_reason(b: &SleepBlocker) -> String {
    if b.reason.is_empty() { "No reason given".into() } else { b.reason.clone() }
}

/// Whether a reason reads as words rather than an identifier such as a bundle id.
fn reads_as_words(reason: &str) -> bool {
    reason.contains(' ') && !reason.contains('<')
}

/// One app holding off sleep, however many assertions it holds.
struct Holder<'a> {
    first: &'a SleepBlocker,
    reasons: Vec<String>,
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
                out.push(Holder { first: b, reasons: Vec::new(), stops_sleep: false, since: None });
                out.len() - 1
            }
        };
        let h = &mut out[i];
        if !h.reasons.contains(&reason) {
            h.reasons.push(reason);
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
    let Some(list) = app.page_state.blockers.get().filter(|l| !l.is_empty()) else { return 0.0 };
    let holders = holders(list);
    let head = table_head_with(ui, "Preventing sleep", &holders.len().to_string(), Some("Duration"), x, y, w).0;
    let now = app.store.snapshot.date;
    head + rows(ui, holders, y + head, |ui, h, cy| {
        let b = h.first;
        let pid = b.pid;
        let live = app.store.snapshot.processes.process(pid).is_some();
        let what = if h.stops_sleep { "Keeps the Mac from sleeping when idle" } else { "Keeps the display from sleeping when idle" };
        let via = b.holder_name.as_ref().map(|n| format!("\nHeld through {n} (PID {})", b.holder_pid)).unwrap_or_default();
        let since = h.since.map(|s| format!("\nSince {}", fmt::when(s, now))).unwrap_or_default();
        let held = h.since.map_or_else(|| "—".into(), |s| fmt::duration(now - s));
        // The row gives the app, its first reason and how long: the tip, the rest.
        let others: String = h.reasons.iter().skip(1).map(|r| format!("\n{r}")).collect();
        let tip = format!("{what}\nPID {}{via}{since}{others}", b.pid);
        let click = live.then(|| action(move |app: &mut App| app.store.reveal_process(pid)));
        let (aside, cells) = (h.reasons.first().cloned().unwrap_or_default(), vec![Cell::Text(held, ds::GRAY_1000, COLUMN_W)]);
        let row = Row { key: format!("blocker.{}", b.id()), lead: Lead::App(b.bundle_path.as_deref()), name: &b.name, aside, cells, tip: Some(tip), click, ..Default::default() };
        table_row(ui, row, x, cy, w);
    })
}

// MARK: Sleep

/// The last day's sleep in three lines: how long, how often it woke itself, and mostly why.
/// Nothing until the power log has been read, or when the Mac hasn't slept.
fn sleep_table(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let Some(now) = st.sleep_log.read_at() else { return 0.0 };
    let since = now - 86400.0;
    // Every event is passed, so a sleep already going on at `since` counts from then.
    let s = SleepSummary::new(st.sleep_events(), since);
    if s.sleeps == 0 && s.wakes_by_person + s.wakes_on_its_own == 0 {
        return 0.0;
    }
    let mut facts: Vec<(String, String)> = vec![
        ("Time asleep".into(), format!("{} over {}", fmt::duration(s.asleep), plural(s.sleeps.max(0) as usize, "sleep"))),
        ("Times you woke it".into(), fmt::count(s.wakes_by_person)),
        ("Times it woke itself".into(), fmt::count(s.wakes_on_its_own)),
    ];
    if let Some((cause, n)) = s.causes.first() {
        facts.push(("Top wake reason".into(), format!("{cause}, {}", plural((*n).max(0) as usize, "time"))));
    }
    fact_rows(ui, "Sleep in the last 24 hours", &facts, x, y, w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::common::column_name_fits;
    use velm_core::models::Adapter;

    /// The battery as a MacBook Pro on macOS 27 reported it, charging from a 60 W adapter.
    fn charging() -> BatterySnapshot {
        let detail = BatteryDetail {
            remaining_mah: Some(1943),
            full_mah: Some(6071),
            design_mah: Some(6249),
            pack_temperature: Some(31.19),
            input_watts: Some(57.739),
            mac_watts: Some(24.681),
            battery_watts: Some(33.058),
            input_volts: Some(19.289),
            adapter: Some(Adapter { description: Some("pd charger".into()), watts: Some(60) }),
            thermally_limited: Some(0),
            cell_volts: vec![3.911, 3.903, 3.905],
            coldest: Some(11.0),
            hottest: Some(41.0),
        };
        BatterySnapshot {
            present: true,
            percent: 33,
            is_charging: true,
            on_ac: true,
            minutes_remaining: Some(208),
            cycle_count: Some(58),
            design_cycles: Some(1000),
            health_percent: Some(98),
            condition: Some("Good".into()),
            voltage: 11.721,
            amperage: 3.06,
            system_power: Some(24.681),
            adapter_watts: Some(60),
            detail: Some(Box::new(detail)),
            ..Default::default()
        }
    }

    /// The same, unplugged and drawing 9.31 W, with the telemetry the gauge gives on battery.
    fn on_battery() -> BatterySnapshot {
        let mut b = charging();
        (b.on_ac, b.is_charging, b.amperage, b.minutes_remaining, b.adapter_watts) = (false, false, -0.794, Some(312), None);
        let d = b.detail.as_mut().unwrap();
        (d.input_watts, d.battery_watts, d.adapter, d.mac_watts) = (None, Some(-9.307), None, Some(9.307));
        b
    }

    /// Each fact as (name, value).
    fn shown(facts: &[Fact]) -> Vec<(&str, &str)> {
        facts.iter().map(|f| (f.name.as_str(), f.value.as_str())).collect()
    }

    fn value<'a>(facts: &'a [Fact], name: &str) -> Option<&'a str> {
        facts.iter().find(|f| f.name == name).map(|f| f.value.as_str())
    }

    /// The first figure in a value, as a number: "24.68 W" is 24.68.
    fn figure(value: &str) -> f64 {
        value.trim_start_matches(['+', '−']).split(' ').next().unwrap().parse().unwrap()
    }

    #[test]
    fn the_power_rows_add_up_as_printed() {
        let f = power_facts(&charging());
        assert_eq!(
            shown(&f),
            vec![("From the adapter", "57.74 W"), ("Used by the Mac", "24.68 W"), ("Into the battery", "+33.06 W"), ("Adapter", "60 W · pd charger")]
        );
        // What a person adds up on screen comes to what came in, within the last digit's rounding.
        let v = |name: &str| figure(value(&f, name).unwrap());
        assert!((v("Used by the Mac") + v("Into the battery") - v("From the adapter")).abs() <= 0.01);
    }

    #[test]
    fn the_caption_and_the_table_give_the_battery_one_figure() {
        // Volts × amps at the pack (35.87 W) is read at another moment than the telemetry: on the
        // adapter both say the telemetry's share.
        let b = charging();
        assert_eq!(charge_caption(&b), "Charging · 3h 28m until full · taking in 33.1 W");
        assert_eq!(value(&power_facts(&b), "Into the battery"), Some("+33.06 W"));
        // Without telemetry, both fall back to the pack's volts × amps.
        let mut b = charging();
        b.detail.as_mut().unwrap().input_watts = None;
        assert_eq!(charge_caption(&b), "Charging · 3h 28m until full · taking in 35.9 W");
        assert_eq!(value(&power_facts(&b), "Into the battery"), Some("+35.87 W"));
        // On battery the telemetry's share is not used: what leaves the pack is what the Mac draws.
        assert_eq!(battery_flow(&on_battery()), on_battery().battery_power());
    }

    #[test]
    fn the_power_rows_cover_every_way_power_can_flow() {
        // On battery the caption already says what the Mac draws: no table.
        assert!(power_facts(&on_battery()).is_empty());

        // The battery helping an adapter too small for the load: negative into it.
        let mut b = charging();
        (b.is_charging, b.amperage) = (false, -0.5);
        let d = b.detail.as_mut().unwrap();
        (d.input_watts, d.mac_watts, d.battery_watts) = (Some(28.0), Some(33.86), Some(-5.86));
        assert_eq!(value(&power_facts(&b), "Into the battery"), Some("−5.86 W"));

        // Before the page's detail arrives: the Mac's draw, the battery's side and the wattage.
        let mut b = charging();
        b.detail = None;
        assert_eq!(shown(&power_facts(&b)), vec![("Used by the Mac", "24.68 W"), ("Into the battery", "+35.87 W"), ("Adapter", "60 W")]);
        (b.adapter_watts, b.system_power, b.amperage) = (None, None, 0.0);
        assert_eq!(shown(&power_facts(&b)), vec![("Into the battery", "0.00 W"), ("Adapter", "Wattage not reported")]);

        // Held back for heat: said, and only then.
        let mut b = charging();
        b.detail.as_mut().unwrap().thermally_limited = Some(754);
        assert_eq!(value(&power_facts(&b), "Slowed by heat"), Some("12m"));
        b.detail.as_mut().unwrap().thermally_limited = None;
        assert_eq!(value(&power_facts(&b), "Slowed by heat"), None);
    }

    #[test]
    fn the_battery_table_gives_the_charge_and_one_health_percentage() {
        let b = charging();
        let d = b.detail.as_deref().unwrap();
        assert_eq!(
            shown(&battery_facts(&b, d, false)),
            vec![
                ("Charge left", "1,943 of 6,071 mAh"),
                ("Maximum capacity", "98%"),
                ("Full charge", "6,071 of 6,249 mAh"),
                ("Cycle count", "58 of 1,000"),
                // 3.911 − 3.903 V.
                ("Cell balance", "8 mV apart"),
                ("Temperature range", "11°C to 41°C"),
            ]
        );
        assert_eq!(value(&battery_facts(&b, d, true), "Temperature range"), Some("52°F to 106°F"));
        // Exactly one figure is a percentage, so the battery's health has one answer.
        assert_eq!(battery_facts(&b, d, false).iter().filter(|f| f.value.contains('%')).count(), 1);
        // No watt-hours: the charge times the voltage while charging overstates what is stored.
        assert!(battery_facts(&b, d, false).iter().all(|f| !f.value.contains("Wh")));

        // Without rated cycles, the count alone; one group of cells has no balance to give; a
        // charge left without a full charge to set it against is left out.
        let mut b = charging();
        (b.design_cycles, b.health_percent) = (Some(0), None);
        let d = BatteryDetail { cell_volts: vec![4.2], full_mah: Some(5000), ..Default::default() };
        assert_eq!(shown(&battery_facts(&b, &d, false)), vec![("Cycle count", "58")]);
        let d = BatteryDetail { remaining_mah: Some(100), ..Default::default() };
        assert_eq!(value(&battery_facts(&b, &d, false), "Charge left"), None);
        // The balance is between the fullest and emptiest group wherever they sit.
        let d = BatteryDetail { cell_volts: vec![3.9, 4.0125, 3.95], ..Default::default() };
        assert_eq!(value(&battery_facts(&b, &d, false), "Cell balance"), Some("113 mV apart"));
        let bare = BatterySnapshot { present: true, ..Default::default() };
        assert!(battery_facts(&bare, &BatteryDetail::default(), false).is_empty());
    }

    #[test]
    fn a_stretchs_heading_says_its_days_briefly() {
        use velm_core::time::make;
        let now = make(2026, 12, 3, 0, 20, 0);
        let stretch = |start: f64, end: f64, ended: bool| stretch_title(&session(start, end, ended), now);
        assert_eq!(stretch(make(2026, 12, 3, 0, 5, 0), now, false), "On battery since 00:05");
        assert_eq!(stretch(make(2026, 12, 2, 6, 44, 0), now, false), "On battery since yesterday 06:44");
        assert_eq!(stretch(make(2026, 12, 2, 6, 44, 0), make(2026, 12, 2, 22, 15, 0), true), "On battery yesterday 06:44 to 22:15");
        assert_eq!(stretch(make(2026, 12, 2, 22, 0, 0), make(2026, 12, 3, 0, 10, 0), true), "On battery yesterday 22:00 to 00:10");
        assert_eq!(stretch(make(2026, 11, 28, 9, 5, 0), make(2026, 11, 29, 1, 0, 0), true), "On battery 28 Nov 09:05 to 29 Nov 01:00");
        assert_eq!(stretch(make(2026, 12, 3, 0, 1, 0), make(2026, 12, 3, 0, 15, 0), true), "On battery 00:01 to 00:15");
        // Never cut short: every heading here fits a half-width column beside "87% in 15h 31m".
        let longest = stretch(make(2026, 11, 28, 9, 5, 0), make(2026, 11, 29, 1, 0, 0), true);
        assert!(!longest.contains('…') && longest.chars().count() + 1 + "87% in 15h 31m".len() <= 54, "{longest}");
    }

    #[test]
    fn the_tables_under_the_columns_follow_what_is_known() {
        let titles = |sections: Vec<Section>| sections.into_iter().map(|s| s.1).collect::<Vec<_>>();
        let b = charging();
        // With a stretch on battery beside the apps, the power now comes first here.
        assert_eq!(titles(detail_sections(&b, Some(power_facts(&b)), false)), vec!["Power now", "Battery"]);
        assert_eq!(titles(detail_sections(&b, None, false)), vec!["Battery"]);
        // On battery there is no power table.
        let ob = on_battery();
        assert_eq!(titles(detail_sections(&ob, Some(power_facts(&ob)), false)), vec!["Battery"]);
        // Before a reading with the page's detail, only what the column beside would have held.
        let mut b = charging();
        b.detail = None;
        assert_eq!(titles(detail_sections(&b, Some(power_facts(&b)), false)), vec!["Power now"]);
        assert!(detail_sections(&b, None, false).is_empty());
        // The whole page under the columns stays short.
        let rows: usize = detail_sections(&charging(), Some(power_facts(&charging())), false).iter().map(|s| s.2.len()).sum();
        assert!(rows <= 10, "{rows} rows of figures");
    }

    #[test]
    fn the_status_line_says_what_the_battery_is_doing() {
        let mut b = charging();
        assert_eq!(battery_status(&b), "Charging · 3h 28m until full");
        b.minutes_remaining = None;
        assert_eq!(battery_status(&b), "Charging");
        b.is_charging = false;
        assert_eq!(battery_status(&b), "Plugged in · not charging");
        b.fully_charged = true;
        assert_eq!(battery_status(&b), "Plugged in · fully charged");
        let mut b = on_battery();
        assert_eq!(battery_status(&b), "On battery · 5h 12m left");
        b.minutes_remaining = None;
        assert_eq!(battery_status(&b), "On battery · estimating time left");
    }

    #[test]
    fn the_caption_adds_the_watts_and_a_condition_worth_a_word() {
        assert_eq!(charge_caption(&on_battery()), "On battery · 5h 12m left · using 9.31 W");
        // On the adapter without charging, a trickle is not news; under a tenth of a watt is none.
        let mut b = charging();
        b.is_charging = false;
        assert_eq!(charge_caption(&b), "Plugged in · not charging");
        let mut b = on_battery();
        b.amperage = -0.008;
        assert_eq!(charge_caption(&b), "On battery · 5h 12m left");
        // A good condition goes unsaid; any other is added.
        let mut b = on_battery();
        b.condition = Some("Normal".into());
        assert_eq!(charge_caption(&b), "On battery · 5h 12m left · using 9.31 W");
        b.condition = Some("Service Recommended".into());
        assert_eq!(charge_caption(&b), "On battery · 5h 12m left · using 9.31 W · service recommended");
        b.condition = None;
        assert!(condition_is_good(&b));
    }

    #[test]
    fn figures_are_written_to_the_precision_the_gauge_gives() {
        assert_eq!((watts(57.7394), watts(0.004), watts(-1.0)), ("57.74 W".into(), "0.00 W".into(), "0.00 W".into()));
        assert_eq!((signed_watts(1.5), signed_watts(-1.5), signed_watts(0.0)), ("+1.50 W".into(), "−1.50 W".into(), "0.00 W".into()));
        assert_eq!((fine_temperature(31.19, false), fine_temperature(100.0, true)), ("31.2°C".into(), "212.0°F".into()));
        let mut b = charging();
        b.temperature = Some(29.0);
        assert_eq!(temperature_tip(&b, false), "From the battery's own sensor: 31.2°C");
        assert_eq!(temperature_tip(&b, true), "From the battery's own sensor: 88.1°F");
        b.detail = None;
        assert_eq!(temperature_tip(&b, false), "From the Mac's sensor next to the battery: 29.0°C");
        b.temperature = None;
        assert_eq!(temperature_tip(&b, false), "This Mac's battery doesn't report its temperature");
    }

    #[test]
    fn a_column_name_gives_way_to_the_tables_name_and_figure() {
        let room = 400.0 - COLUMN_W - super::super::common::COLUMN_GAP;
        assert!(column_name_fits(100.0, room - 108.0, 400.0));
        assert!(!column_name_fits(100.0, room - 107.0, 400.0));
        assert!(!column_name_fits(0.0, 0.0, COLUMN_W));
    }

    fn session(start: f64, end: f64, ended: bool) -> DischargeSession {
        let mut s = DischargeSession::new(start, 90, velm_core::discharge::Origin::Seen);
        s.last_seen = end;
        if ended {
            s.stage = velm_core::discharge::Stage::Ended;
        }
        s
    }

    #[test]
    fn a_stretch_on_battery_shows_while_it_goes_on_and_for_a_day_after() {
        let now = 1_000_000.0;
        assert!(is_shown(&session(now - 10.0, now, false), now), "one just begun");
        assert!(is_shown(&session(now - 3600.0, now - 3300.0, true), now), "five minutes, ended just now");
        assert!(!is_shown(&session(now - 3600.0, now - 3301.0, true), now), "under five minutes");
        assert!(is_shown(&session(now - 90_000.0, now - 86_399.0, true), now), "ended a day ago, less a second");
        assert!(!is_shown(&session(now - 90_000.0, now - 86_400.0, true), now), "ended a day ago");
    }

    #[test]
    fn points_of_charge_are_always_to_one_decimal() {
        assert_eq!(points_text(0.0), "0.0%");
        assert_eq!(points_text(-0.3), "0.0%");
        assert_eq!(points_text(0.049), "<0.1%");
        assert_eq!(points_text(0.05), "0.1%");
        assert_eq!(points_text(12.345), "12.3%");
        assert_eq!(points_text(84.25), "84.2%");
        let f = charge_figure(150.0, APPS);
        assert_eq!((f.fraction, f.active), (1.0, true));
        let f = charge_figure(0.0, APPS);
        assert_eq!((f.fraction, f.active, f.text.as_str()), (0.0, false, "0.0%"));
        assert!((charge_figure(2.8, APPS).fraction - 0.028).abs() < 1e-12);
    }

    fn blocker(pid: i32, name: &str, reason: &str, kind: BlockerKind, kind_name: &str, since: Option<f64>, bundle: Option<&str>) -> SleepBlocker {
        SleepBlocker {
            pid,
            name: name.into(),
            holder_pid: pid,
            holder_name: None,
            reason: reason.into(),
            kind,
            assertion_type: kind_name.into(),
            since,
            assertion_id: pid as i64,
            is_system: false,
            bundle_path: bundle.map(str::to_owned),
        }
    }

    #[test]
    fn power_assertions_group_by_app_with_the_plainest_reason_first() {
        let list = [
            blocker(10, "T3 Code", "com.t3.caffeinate", BlockerKind::Display, "PreventUserIdleDisplaySleep", Some(500.0), Some("/Applications/T3 Code.app")),
            blocker(11, "T3 Code", "caffeinate command-line tool", BlockerKind::System, "PreventUserIdleSystemSleep", Some(300.0), Some("/Applications/T3 Code.app")),
            blocker(11, "T3 Code", "caffeinate command-line tool", BlockerKind::System, "PreventUserIdleSystemSleep", None, Some("/Applications/T3 Code.app")),
            blocker(20, "backupd", "", BlockerKind::Display, "PreventUserIdleDisplaySleep", None, None),
            blocker(21, "backupd", "<Time Machine>", BlockerKind::Display, "PreventUserIdleDisplaySleep", Some(100.0), None),
        ];
        let h = holders(&list);
        assert_eq!(h.len(), 2, "one row per app, by bundle or else by name");
        assert_eq!(h[0].reasons, vec!["caffeinate command-line tool", "com.t3.caffeinate"]);
        assert!(h[0].stops_sleep, "any system hold stops sleep");
        assert_eq!(h[0].since, Some(300.0), "held since the earliest");
        assert_eq!(h[1].reasons, vec!["No reason given", "<Time Machine>"]);
        assert!(!h[1].stops_sleep);
        assert_eq!(h[1].since, Some(100.0));
        assert!(reads_as_words("Supercharge - Keep Awake"));
        assert!(!reads_as_words("com.apple.backupd"));
        assert!(!reads_as_words("<Time Machine> backup"));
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
