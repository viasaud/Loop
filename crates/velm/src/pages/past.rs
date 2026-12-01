//! What the hardware pages show over a long range, from the saved minutes: the moments along
//! the line named under it, and the apps that used the most over the range or in the minute
//! under the pointer. Also the alerts as the Overview lists them.

use super::common::{app_icon, cpu_capacity, figure_cell, percent_text, table_head, Figure, COLUMN_W};
use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::time_label;
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{ascender, line_height, Align, Path, Truncate};
use crate::store::InsightEvent;
use crate::ui::theme::{metrics, severity_color, shade, status, Typo, Weight};
use crate::ui::widgets::row_button;
use velm_core::apphistory::AppUsage;
use velm_core::format as fmt;
use velm_core::insights::Severity;
use velm_core::time;

const ROW_H: f64 = 36.0;
/// How far in from a card's content edge the Overview's app list ends its figures.
const FIGURE_INSET: f64 = 8.0;
const PITCH: f64 = 38.0;

// MARK: Time axis

/// Quiet names under a long line for the moments a calendar or a clock would name, and "now"
/// at its end. Returns the height.
pub fn axis(ui: &mut Ui, window: f64, end: f64, x: f64, y: f64, w: f64) -> f64 {
    let h = 26.0;
    if ui.dry() {
        return h;
    }
    let start = end - window;
    let ty = y + 10.0;
    let now_w = ui.p.text_width("now", Typo::CAPTION);
    let mut last_edge = x - 8.0;
    for (at, label) in ticks(window, start) {
        let lx = x + (at - start) / window * w;
        let half = ui.p.text_width(&label, Typo::CAPTION) / 2.0;
        if lx - half <= last_edge + 12.0 || lx + half >= x + w - now_w - 12.0 {
            continue;
        }
        ui.p.text(&label, Typo::CAPTION, shade::TEXT3, lx - half, ty);
        last_edge = lx + half;
    }
    ui.p.text("now", Typo::CAPTION, shade::TEXT3, x + w - now_w, ty);
    h
}

fn ticks(window: f64, start: f64) -> Vec<(f64, String)> {
    let end = start + window;
    let days = window / 86400.0;
    let mut out = Vec::new();
    if days <= 1.0 {
        let every = if window <= 6.0 * 3600.0 { 1 } else { 4 };
        let mut t = time::start_of_hour(start) + 3600.0;
        while t < end {
            if time::hour(t) % every == 0 {
                out.push((t, time::format(t, "%H:%M")));
            }
            t = time::start_of_hour(t + 3700.0);
        }
        return out;
    }
    let mut t = time::add_days(time::start_of_day(start), 1);
    while t < end {
        if days <= 7.0 {
            // Each day named under its middle.
            out.push((t + 43200.0, time::format(t, "%a")));
        } else if days <= 31.0 {
            if time::weekday(t) == 2 {
                out.push((t, time::format(t, "%-d %b")));
            }
        } else if time::format(t, "%d") == "01" {
            out.push((t, time::format(t, "%b")));
        }
        t = time::add_days(t, 1);
    }
    out
}

// MARK: Apps over a range

/// What the saved minutes can rank apps by, for a page's figure; None when they keep nothing
/// of it (graphics, traffic) and the page lists the apps live instead.
fn usage_of(metric: AppMetric) -> Option<(&'static str, fn(&AppUsage) -> f64, fn(&AppUsage) -> String)> {
    match metric {
        AppMetric::Cpu => Some(("CPU time", |a| a.cpu_seconds, |a| if a.cpu_seconds < 60.0 { format!("{}s", a.cpu_seconds.round() as i64) } else { fmt::duration(a.cpu_seconds) })),
        AppMetric::Memory => Some(("Memory", |a| a.average_memory(), |a| fmt::bytes_f(a.average_memory()))),
        AppMetric::Power => Some(("Energy", |a| if a.has_energy { a.energy } else { 0.0 }, |a| fmt::energy(a.energy))),
        AppMetric::Disk => Some(("Disk", |a| a.disk_bytes, |a| fmt::storage(a.disk_bytes.max(0.0) as u64))),
        AppMetric::Gpu | AppMetric::Network => None,
    }
}

/// Whether the saved minutes can rank apps by this figure.
pub fn has_usage(metric: AppMetric) -> bool {
    usage_of(metric).is_some()
}

/// One app's row on the app lists' grid: icon, name, and its figure as a tick meter against
/// the busiest app's. A row opens the app on the Apps page while it is running.
#[allow(clippy::too_many_arguments)]
fn app_row(app: &App, ui: &mut Ui, key: &str, app_id: &str, name: &str, text: String, fraction: f64, x: f64, y: f64, w: f64) {
    let running = app.store.app(app_id).is_some();
    let aid = app_id.to_string();
    row_button(ui, &format!("{key}.{app_id}"), Rect::new(x - 8.0, y, w + 16.0, ROW_H), metrics::CONTROL_RADIUS, shade::SELECTED, running.then(|| action(move |app: &mut App| app.store.reveal_app(&aid))));
    let col_x = x + w - COLUMN_W;
    super::common::tip_if_cut(ui, name, Typo::ROW, col_x - x - 30.0 - 22.0);
    let mid = y + ROW_H / 2.0;
    app_icon(ui, app_id.ends_with(".app").then_some(app_id), x, mid, 20.0);
    ui.p.text_in(name, Typo::ROW, shade::TEXT, Rect::new(x + 30.0, y, col_x - x - 30.0 - 22.0, ROW_H), Align::Left, Truncate::Middle);
    figure_cell(ui, &Figure { text, fraction, active: fraction > 0.0, color: status::GOOD }, col_x, mid, Typo::BODY);
}

fn quiet(ui: &Ui, text: &str, x: f64, y: f64, w: f64) -> f64 {
    ui.p.text_in(text, Typo::BODY, shade::TEXT2, Rect::new(x, y, w, ROW_H), Align::Left, Truncate::Tail);
    ROW_H
}

/// The apps that used the most of a figure over a long range, as a table; while the pointer is
/// on the line, the apps busiest in the minute under it. Returns the height.
#[allow(clippy::too_many_arguments)]
pub fn range_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, moment: Option<f64>, count: usize, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    if let Some(m) = moment {
        cy += minute_apps(app, ui, key, metric, range, m, count, x, cy, w);
        return cy - y;
    }
    let Some((title, value, text)) = usage_of(metric) else { return 0.0 };
    cy += table_head(ui, "Top apps", Some(title), x, cy, w);
    let Some(all) = app.store.app_usage(range) else { return cy + quiet(ui, &format!("Summing saved minutes, last {}", range.raw()), x, cy, w) - y };
    let mut ranked: Vec<&AppUsage> = all.iter().filter(|a| value(a) > 0.0).collect();
    ranked.sort_by(|a, b| value(b).total_cmp(&value(a)).then(a.name.cmp(&b.name)));
    ranked.truncate(count);
    if ranked.is_empty() {
        return cy + quiet(ui, &format!("No per-app samples saved in the last {}", range.raw()), x, cy, w) - y;
    }
    let top = value(ranked[0]).max(f64::MIN_POSITIVE);
    for a in &ranked {
        app_row(app, ui, key, &a.id, &a.name, text(a), value(a) / top, x, cy, w);
        cy += PITCH;
    }
    cy - PITCH + ROW_H - y
}

#[allow(clippy::too_many_arguments)]
fn minute_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, moment: f64, count: usize, x: f64, y: f64, w: f64) -> f64 {
    let capacity = cpu_capacity(&app.store.snapshot);
    let finite = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let title = match metric {
        AppMetric::Memory => "Memory",
        AppMetric::Power => "Power",
        AppMetric::Disk => "Disk",
        _ => "CPU",
    };
    // The processor as a share of the whole Mac, as the pages show it live.
    let mut apps: Vec<_> = app
        .store
        .apps_at(moment)
        .into_iter()
        .map(|a| {
            let (v, t) = match metric {
                AppMetric::Memory => (finite(a.memory), fmt::bytes_f(a.memory)),
                AppMetric::Power => (finite(a.power), fmt::power(a.power)),
                AppMetric::Disk => (finite(a.disk), fmt::rate(a.disk)),
                _ => {
                    let share = (finite(a.cpu) / capacity).min(1.0);
                    (if share < 0.00005 { 0.0 } else { share }, percent_text(share * 100.0))
                }
            };
            (a, v, t)
        })
        .filter(|(_, v, _)| *v > 0.0)
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    apps.truncate(count);
    let mut cy = y;
    cy += table_head(ui, &format!("Busiest at {}", time_label(moment, range.seconds())), Some(title), x, cy, w);
    if apps.is_empty() {
        return cy + quiet(ui, &format!("No per-app samples saved for {}", time::format(moment, "%H:%M")), x, cy, w) - y;
    }
    let top = apps[0].1.max(f64::MIN_POSITIVE);
    for (a, v, t) in &apps {
        app_row(app, ui, key, &a.id, &a.name, t.clone(), v / top, x, cy, w);
        cy += PITCH;
    }
    cy - PITCH + ROW_H - y
}

// MARK: Alerts

/// What an alert is about, as its id says: an app's CPU or memory growth belongs to that app;
/// total CPU, memory pressure, temperature, storage and battery belong to the Mac as a whole
/// (their `app_id` only names the busiest app at the time).
fn alert_owner(e: &InsightEvent) -> (String, String, Option<String>) {
    let id = e.insight.id.as_str();
    let per_app = (id.starts_with("cpu.") && id != "cpu.saturated") || id.starts_with("growth.");
    if per_app {
        let app_id = e.insight.app_id.clone().unwrap_or_else(|| id.split_once('.').map_or(id, |p| p.1).to_string());
        let name = e.insight.title.split_once(": ").map_or(e.insight.title.as_str(), |p| p.0).to_string();
        return (app_id.clone(), name, Some(app_id));
    }
    ("system".into(), "System".into(), None)
}

/// The kind of an alert, in a word or two, for a group's summary.
fn alert_kind(id: &str) -> &'static str {
    match id {
        "cpu.saturated" => "total CPU",
        "memory.pressure" => "memory pressure",
        "thermal" => "thermal",
        "disk.low" => "disk",
        _ if id.starts_with("growth.") => "memory growth",
        _ if id.starts_with("cpu.") => "CPU",
        _ if id.starts_with("battery") => "battery",
        _ => "other",
    }
}

struct AlertGroup<'a> {
    key: String,
    name: String,
    icon: Option<String>,
    events: Vec<&'a InsightEvent>,
}

impl AlertGroup<'_> {
    fn active(&self) -> bool {
        self.events.iter().any(|e| e.resolved.is_none())
    }
    fn latest(&self) -> f64 {
        self.events.iter().map(|e| e.date).fold(f64::NEG_INFINITY, f64::max)
    }
}

/// The alerts in the kept history, one row per app (and one for the Mac as a whole), each
/// collapsed until clicked: what is still going on first, then the most recent. Returns the
/// height, none when there are none.
pub fn alert_rows(app: &App, ui: &mut Ui, limit: usize, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let now = st.snapshot.date;
    if st.events.is_empty() {
        return 0.0;
    }
    let mut groups: Vec<AlertGroup> = Vec::new();
    for e in &st.events {
        let (key, name, icon) = alert_owner(e);
        match groups.iter_mut().find(|g| g.key == key) {
            Some(g) => g.events.push(e),
            None => groups.push(AlertGroup { key, name, icon, events: vec![e] }),
        }
    }
    for g in &mut groups {
        g.events.sort_by(|a, b| (b.resolved.is_none(), b.date).partial_cmp(&(a.resolved.is_none(), a.date)).unwrap_or(std::cmp::Ordering::Equal));
    }
    groups.sort_by(|a, b| (b.active(), b.latest()).partial_cmp(&(a.active(), a.latest())).unwrap_or(std::cmp::Ordering::Equal).then(a.name.cmp(&b.name)));

    let all_shown = app.page_state.flags.contains("alerts.all");
    let shown = if all_shown { groups.len() } else { groups.len().min(limit) };
    let when_w = 230.0;
    let mut cy = y;
    for (gi, g) in groups[..shown].iter().enumerate() {
        if gi > 0 {
            cy += PITCH - ROW_H;
        }
        let flag = format!("alerts.open.{}", g.key);
        let open = app.page_state.flags.contains(&flag);
        let toggle_flag = flag.clone();
        row_button(ui, &format!("alertgroup.{}", g.key), Rect::new(x - 8.0, cy, w + 16.0, ROW_H), metrics::CONTROL_RADIUS, shade::SELECTED, Some(action(move |app: &mut App| {
            if !app.page_state.flags.remove(&toggle_flag) {
                app.page_state.flags.insert(toggle_flag.clone());
            }
        })));
        let mid = cy + ROW_H / 2.0;
        let worst = g.events.iter().filter(|e| e.resolved.is_none()).map(|e| e.insight.severity).max();
        let hover = ui.hovered(Rect::new(x - 8.0, cy, w + 16.0, ROW_H));
        // On the app lists' grid: the icon flush with the card's content edge, the name 30 in.
        app_icon(ui, g.icon.as_deref().filter(|i| i.ends_with(".app")), x, mid, 20.0);
        // The kinds, most frequent first: "CPU ×2, memory growth ×1".
        let mut kinds: Vec<(&str, usize)> = Vec::new();
        for e in &g.events {
            let k = alert_kind(&e.insight.id);
            match kinds.iter_mut().find(|c| c.0 == k) {
                Some(c) => c.1 += 1,
                None => kinds.push((k, 1)),
            }
        }
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        let summary = format!(
            "{} alert{}: {}",
            g.events.len(),
            if g.events.len() == 1 { "" } else { "s" },
            kinds.iter().map(|(k, n)| format!("{k} ×{n}")).collect::<Vec<_>>().join(", ")
        );
        let name_x = x + 30.0;
        // The times end where the figures of the Overview's app list above end.
        let when_x = x + w - FIGURE_INSET - when_w;
        let text_right = when_x - 12.0;
        let nw = ui.p.text_in(&g.name, Typo::ROW, shade::TEXT, Rect::new(name_x, cy, ((text_right - name_x) * 0.5).max(60.0), ROW_H), Align::Left, Truncate::Middle);
        // The summary, then the disclosure chevron, as the Apps page heads its sections.
        let sx = name_x + nw + 10.0;
        let chevron_room = 18.0;
        let sw = ui.p.text_in(&summary, Typo::BODY, shade::TEXT3, on_name_baseline(ui, cy, Typo::BODY, sx, (text_right - sx - chevron_room).max(0.0)), Align::Left, Truncate::Tail);
        let ink = if hover { shade::TEXT } else { shade::TEXT2 };
        ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, 8.0, Weight::Semibold, ink, Point::new(sx + sw + 10.0, mid));
        let when = match g.events.iter().filter(|e| e.resolved.is_none()).map(|e| e.date).reduce(f64::min) {
            Some(d) => format!("Active since {}", fmt::when(d, now)),
            None => format!("Last {}", fmt::when(g.latest(), now)),
        };
        ui.p.text_in(&when, Typo::BODY, worst.map_or(shade::TEXT3, active_ink), on_name_baseline(ui, cy, Typo::BODY, when_x, when_w), Align::Right, Truncate::Tail);
        cy += ROW_H;
        if !open {
            continue;
        }
        // The group's alerts, under its name, each without the name it would repeat.
        let prefix = format!("{}: ", g.name);
        let trunk_top = mid + 10.0 + 4.0;
        let mut branches: Vec<f64> = Vec::new();
        for e in &g.events {
            cy += PITCH - ROW_H;
            let (iid, iapp) = (e.insight.id.clone(), e.insight.app_id.clone());
            row_button(ui, &format!("alert.{}", e.id), Rect::new(name_x - 8.0, cy, x + w + 8.0 - (name_x - 8.0), ROW_H), metrics::CONTROL_RADIUS, shade::SELECTED, Some(action(move |app: &mut App| app.store.open_alert(&iid, iapp.as_deref()))));
            let began = fmt::when(e.date, now);
            let lasted = match e.resolved {
                Some(end) if e.ended_by_quit == Some(true) => format!("{began} to {} (Velm quit), {}", fmt::when(end, now), fmt::duration(end - e.date)),
                Some(end) => format!("{began} to {}, {}", fmt::when(end, now), fmt::duration(end - e.date)),
                None => format!("Since {began}, {} so far", fmt::duration(now - e.date)),
            };
            ui.tip(&format!("{}\n{lasted}", e.insight.detail));
            // Without the app's name in front, the rest starts the line, so it starts with a capital.
            let rest = e.insight.title.strip_prefix(&prefix).unwrap_or(&e.insight.title);
            let mut chars = rest.chars();
            let title: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
            ui.p.text_in(&title, Typo::ROW, shade::TEXT, Rect::new(name_x, cy, (text_right - name_x).max(0.0), ROW_H), Align::Left, Truncate::Tail);
            let when = match e.resolved {
                None => format!("Active since {began}"),
                Some(end) => format!("{began}, {}", fmt::duration(end - e.date)),
            };
            let ink = if e.resolved.is_none() { active_ink(e.insight.severity) } else { shade::TEXT3 };
            ui.p.text_in(&when, Typo::BODY, ink, on_name_baseline(ui, cy, Typo::BODY, when_x, when_w), Align::Right, Truncate::Tail);
            branches.push(cy + ROW_H / 2.0);
            cy += ROW_H;
        }
        tree_lines(ui, x + 10.0, trunk_top, &branches, name_x - 8.0);
    }
    if groups.len() > limit {
        let label = if all_shown { "Show fewer".to_string() } else { format!("{} more", groups.len() - limit) };
        let h = line_height(Typo::BODY);
        let r = Rect::new(x, cy + 8.0, ui.p.text_width(&label, Typo::BODY), h);
        let (hover, _) = ui.hit(
            id("alerts.more"),
            r,
            Some(action(|app: &mut App| {
                if !app.page_state.flags.remove("alerts.all") {
                    app.page_state.flags.insert("alerts.all".into());
                }
            })),
        );
        ui.p.text(&label, Typo::BODY, if hover { shade::TEXT } else { shade::TEXT3 }, r.x, r.y);
        cy += 8.0 + h;
    }
    cy - y
}

/// The lines that tie a group's alerts to it: a trunk down from under the group's icon
/// (centred on `trunk_x`), a branch into each alert's row at its middle ending at `branch_end`,
/// and the trunk turning into the last branch on a rounded corner.
fn tree_lines(ui: &Ui, trunk_x: f64, top: f64, branches: &[f64], branch_end: f64) {
    let Some(&last) = branches.last() else { return };
    if ui.dry() {
        return;
    }
    // On the pixel grid, so a one-point line is crisp.
    let tx = trunk_x.round() + 0.5;
    let snap = |y: f64| y.round() + 0.5;
    let ink = shade::LINE_STRONG;
    ui.p.stroke(&Path::rounded(&[Point::new(tx, top), Point::new(tx, snap(last)), Point::new(branch_end, snap(last))], 6.0), ink, 1.0);
    for &b in &branches[..branches.len() - 1] {
        let branch = Path::new();
        branch.move_to(Point::new(tx, snap(b)));
        branch.line_to(Point::new(branch_end, snap(b)));
        ui.p.stroke(&branch, ink, 1.0);
    }
}

/// A rectangle for smaller text in a row, `x` to `x + w`, that puts it on the baseline of the
/// row's name (centred in the row in `Typo::ROW`, as `text_in` centres it).
fn on_name_baseline(ui: &Ui, row_y: f64, typo: Typo, x: f64, w: f64) -> Rect {
    let name_h = ui.p.measure("Ag", Typo::ROW).1;
    let small_h = ui.p.measure("Ag", typo).1;
    let name_top = row_y + ((ROW_H - name_h) / 2.0).round();
    Rect::new(x, name_top + ascender(Typo::ROW) - ascender(typo), w, small_h)
}

/// The colour an alert that is still going on is timed in: its severity's.
fn active_ink(s: Severity) -> crate::ui::theme::Color {
    if s >= Severity::Warning { severity_color(s) } else { shade::TEXT2 }
}
