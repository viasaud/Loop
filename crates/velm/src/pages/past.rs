//! What the hardware pages show over a long range, from the saved minutes: the moments along
//! the line named under it, and the apps that used the most over the range or in the minute
//! under the pointer. Also the alerts as the Overview lists them.

use super::common::{app_row, cpu_capacity, flip, percent_text, table, Figure, Lead};
use super::text::{capitalized, plural};
use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{time_label, AXIS};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Path, Truncate};
use crate::store::{InsightEvent, Status};
use crate::ui::theme::metrics::{LIST_PITCH, LIST_ROW};
use crate::ui::theme::{ds, severity_text, Typo};
use crate::ui::widgets::{chevron, list_row, show_more};
use velm_core::apphistory::AppUsage;
use velm_core::format as fmt;
use velm_core::insights::Severity;
use velm_core::time;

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
    let now_w = ui.p.text_width("now", AXIS);
    let mut last_edge = x - 8.0;
    {
        // Where the clock's names fall follows the time, not the layout.
        let _mute = crate::ui::guides::mute();
        for (at, label) in ticks(window, start) {
            let lx = x + (at - start) / window * w;
            let half = ui.p.text_width(&label, AXIS) / 2.0;
            if lx - half <= last_edge + 12.0 || lx + half >= x + w - now_w - 12.0 {
                continue;
            }
            ui.p.text(&label, AXIS, ds::GRAY_900, lx - half, ty);
            last_edge = lx + half;
        }
    }
    ui.p.text("now", AXIS, ds::GRAY_900, x + w - now_w, ty);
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

/// An app as `app_row` draws it, its figure as a tick meter against the busiest app's.
fn usage_row(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, app_id: &str, name: &str, text: String, fraction: f64, x: f64, y: f64, w: f64) {
    let f = Figure { text, fraction, active: fraction > 0.0, color: super::common::hue(metric).main };
    app_row(app, ui, key, app_id, app_id.ends_with(".app").then_some(app_id), name, &[f], None, x, y, w);
}

/// The apps that used the most of a figure over a long range, as a table; while the pointer is
/// on the line, the apps busiest in the minute under it. Returns the height.
pub fn range_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, moment: Option<f64>, count: usize, x: f64, y: f64, w: f64) -> f64 {
    if let Some(m) = moment {
        return minute_apps(app, ui, key, metric, range, m, count, x, y, w);
    }
    let Some((title, value, text)) = usage_of(metric) else { return 0.0 };
    let all = app.store.app_usage(range);
    let mut ranked: Vec<&AppUsage> = all.iter().flatten().filter(|a| value(a) > 0.0).collect();
    ranked.sort_by(|a, b| value(b).total_cmp(&value(a)).then(a.name.cmp(&b.name)));
    ranked.truncate(count);
    let top = ranked.first().map_or(1.0, |a| value(a).max(f64::MIN_POSITIVE));
    let empty = if all.is_some() { format!("No app usage recorded in the last {}", range.raw()) } else { format!("Adding up the last {}", range.raw()) };
    table(ui, "Top apps", Some(title), &empty, ranked, x, y, w, |ui, a, cy| usage_row(app, ui, key, metric, &a.id, &a.name, text(a), value(a) / top, x, cy, w))
}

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
    let top = apps.first().map_or(1.0, |a| a.1.max(f64::MIN_POSITIVE));
    let head = format!("Top apps at {}", time_label(moment, range.seconds()));
    let empty = format!("No app usage recorded at {}", time::format(moment, "%H:%M"));
    table(ui, &head, Some(title), &empty, apps, x, y, w, |ui, (a, v, t), cy| usage_row(app, ui, key, metric, &a.id, &a.name, t, v / top, x, cy, w))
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
        "thermal" => "heat",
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
        self.events.iter().any(|e| e.is_open())
    }
    fn latest(&self) -> f64 {
        self.events.iter().map(|e| e.date).fold(f64::NEG_INFINITY, f64::max)
    }
}

/// The alerts gathered by what they are about (see `alert_owner`): what is still going on
/// first, then the most recent, both within each group and between groups.
fn alert_groups(events: &[InsightEvent]) -> Vec<AlertGroup<'_>> {
    let mut groups: Vec<AlertGroup> = Vec::new();
    for e in events {
        let (key, name, icon) = alert_owner(e);
        match groups.iter_mut().find(|g| g.key == key) {
            Some(g) => g.events.push(e),
            None => groups.push(AlertGroup { key, name, icon, events: vec![e] }),
        }
    }
    for g in &mut groups {
        g.events.sort_by(|a, b| b.is_open().cmp(&a.is_open()).then(b.date.total_cmp(&a.date)));
    }
    groups.sort_by(|a, b| b.active().cmp(&a.active()).then(b.latest().total_cmp(&a.latest())).then(a.name.cmp(&b.name)));
    groups
}

/// A group's alerts counted by kind, most frequent first: "3 alerts: 2 CPU, 1 memory growth",
/// or "2 CPU alerts" when they are all of one kind.
fn kinds_summary(g: &AlertGroup) -> String {
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    for e in &g.events {
        let k = alert_kind(&e.insight.id);
        match kinds.iter_mut().find(|c| c.0 == k) {
            Some(c) => c.1 += 1,
            None => kinds.push((k, 1)),
        }
    }
    kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
    if let [(k, n)] = kinds.as_slice() {
        return plural(*n, &format!("{k} alert"));
    }
    let counted: Vec<String> = kinds.iter().map(|(k, n)| format!("{n} {k}")).collect();
    format!("{}: {}", plural(g.events.len(), "alert"), counted.join(", "))
}

/// Where an alert row's parts go: the names from `name_x`, the times in the last `when_w`.
struct AlertColumns {
    name_x: f64,
    text_right: f64,
    when_x: f64,
    when_w: f64,
}

/// The alerts in the kept history, one row per app (and one for the Mac as a whole), each
/// collapsed until clicked: what is still going on first, then the most recent. Returns the
/// height, none when there are none.
pub fn alert_rows(app: &App, ui: &mut Ui, limit: usize, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    if st.events.is_empty() {
        return 0.0;
    }
    let groups = alert_groups(&st.events);
    let all_shown = app.page_state.flags.contains("alerts.all");
    let shown = if all_shown { groups.len() } else { groups.len().min(limit) };
    // On the app lists' grid: the icon flush with the content edge, the name 30 in; the times
    // end where the figures of the Overview's app list above end.
    let when_w = 230.0;
    let cols = AlertColumns { name_x: x + 30.0, text_right: x + w - when_w - 12.0, when_x: x + w - when_w, when_w };
    let mut cy = y;
    for (gi, g) in groups[..shown].iter().enumerate() {
        if gi > 0 {
            cy += LIST_PITCH - LIST_ROW;
        }
        let flag = format!("alerts.open.{}", g.key);
        let open = app.page_state.flags.contains(&flag);
        group_row(ui, g, open, flag, st.snapshot.date, &cols, x, cy, w);
        let mid = cy + LIST_ROW / 2.0;
        cy += LIST_ROW;
        if !open {
            continue;
        }
        // The group's alerts, under its name, tied to it by lines.
        let mut branches: Vec<f64> = Vec::new();
        for e in &g.events {
            cy += LIST_PITCH - LIST_ROW;
            event_row(ui, e, &g.name, st.snapshot.date, &cols, x + w, cy);
            branches.push(cy + LIST_ROW / 2.0);
            cy += LIST_ROW;
        }
        tree_lines(ui, x + 10.0, mid + 14.0, &branches, cols.name_x - 8.0);
    }
    if groups.len() > limit {
        cy += 8.0;
        cy += show_more(ui, "alerts.more", groups.len(), all_shown, x, cy, action(|app: &mut App| flip(&mut app.page_state.flags, "alerts.all".into())));
    }
    cy - y
}

/// A group's row: its icon and name, how many alerts of which kinds, a chevron that opens it,
/// and since when it has been going on, or when it last was.
fn group_row(ui: &mut Ui, g: &AlertGroup, open: bool, flag: String, now: f64, cols: &AlertColumns, x: f64, cy: f64, w: f64) {
    list_row(ui, &format!("alertgroup.{}", g.key), x, cy, w, Some(action(move |app: &mut App| flip(&mut app.page_state.flags, flag.clone()))));
    let mid = cy + LIST_ROW / 2.0;
    let hover = ui.hovered(Rect::new(x - 8.0, cy, w + 16.0, LIST_ROW));
    Lead::App(g.icon.as_deref().filter(|i| i.ends_with(".app"))).draw(ui, x, mid);
    let name_w = ((cols.text_right - cols.name_x) * 0.5).max(60.0);
    let nw = ui.p.text_in(&g.name, Typo::LABEL_14, ds::GRAY_1000, Rect::new(cols.name_x, cy, name_w, LIST_ROW), Align::Left, Truncate::Middle);
    // The summary, then the disclosure chevron, as the Apps page heads its sections.
    let sx = cols.name_x + nw + 10.0;
    let summary_at = Rect::new(sx, cy, (cols.text_right - sx - 18.0).max(0.0), LIST_ROW);
    let sw = ui.p.text_in(&kinds_summary(g), Typo::LABEL_14, ds::GRAY_900, summary_at, Align::Left, Truncate::Tail);
    chevron(ui, open, sx + sw + 10.0, mid, if hover { ds::GRAY_1000 } else { ds::GRAY_900 });
    let open_since = g.events.iter().filter(|e| e.is_open()).map(|e| e.date).reduce(f64::min);
    let when = open_since.map_or_else(|| format!("Last alert at {}", fmt::when(g.latest(), now)), |d| format!("Active since {}", fmt::when(d, now)));
    let worst = g.events.iter().filter(|e| e.is_open()).map(|e| e.insight.severity).max();
    let when_at = Rect::new(cols.when_x, cy, cols.when_w, LIST_ROW);
    ui.p.text_in(&when, Typo::LABEL_14, worst.map_or(ds::GRAY_900, active_ink), when_at, Align::Right, Truncate::Tail);
}

/// One alert under its group: its title without the group's name it would repeat, and when it
/// began and how long it lasted. Clicking it goes where the alert leads.
fn event_row(ui: &mut Ui, e: &InsightEvent, group: &str, now: f64, cols: &AlertColumns, right: f64, cy: f64) {
    let (iid, iapp) = (e.insight.id.clone(), e.insight.app_id.clone());
    list_row(ui, &format!("alert.{}", e.id), cols.name_x, cy, right - cols.name_x, Some(action(move |app: &mut App| app.store.open_alert(&iid, iapp.as_deref()))));
    let began = fmt::when(e.date, now);
    // The row gives when it began and how long it lasted: the tip, what it found and when it
    // ended.
    let ended = match e.status {
        Status::Quit(end) => format!("\nEnded at {} when Velm quit", fmt::when(end, now)),
        Status::Cleared(end) => format!("\nEnded at {}", fmt::when(end, now)),
        Status::Open => String::new(),
    };
    ui.tip(&format!("{}{ended}", e.insight.detail));
    // Without the app's name in front, the rest starts the line, so it starts with a capital.
    let title = capitalized(e.insight.title.strip_prefix(&format!("{group}: ")).unwrap_or(&e.insight.title));
    ui.p.text_in(&title, Typo::LABEL_14, ds::GRAY_1000, Rect::new(cols.name_x, cy, (cols.text_right - cols.name_x).max(0.0), LIST_ROW), Align::Left, Truncate::Tail);
    let when = e.ended().map_or_else(|| format!("Active since {began}"), |end| format!("{began} for {}", fmt::duration(end - e.date)));
    let ink = if e.is_open() { active_ink(e.insight.severity) } else { ds::GRAY_900 };
    let when_at = Rect::new(cols.when_x, cy, cols.when_w, LIST_ROW);
    ui.p.text_in(&when, Typo::LABEL_14, ink, when_at, Align::Right, Truncate::Tail);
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
    let ink = ds::GRAY_500;
    ui.p.stroke(&Path::rounded(&[Point::new(tx, top), Point::new(tx, snap(last)), Point::new(branch_end, snap(last))], 6.0), ink, 1.0);
    for &b in &branches[..branches.len() - 1] {
        let branch = Path::new();
        branch.move_to(Point::new(tx, snap(b)));
        branch.line_to(Point::new(branch_end, snap(b)));
        ui.p.stroke(&branch, ink, 1.0);
    }
}

/// The colour an alert that is still going on is timed in: its severity's text colour.
fn active_ink(s: Severity) -> crate::ui::theme::Color {
    if s >= Severity::Warning { severity_text(s) } else { ds::GRAY_900 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::insights::Insight;

    fn event(id: &str, title: &str, date: f64, status: Status) -> InsightEvent {
        let insight = Insight { id: id.into(), severity: Severity::Warning, title: title.into(), detail: String::new(), symbol: String::new(), since: date, app_id: None };
        InsightEvent { id: format!("{id}@{date}"), date, insight, status }
    }

    #[test]
    fn alerts_group_by_app_with_what_is_going_on_first() {
        let events = [
            event("cpu.a", "Alpha: CPU above 10% for 2m", 100.0, Status::Cleared(150.0)),
            event("thermal", "Thermal state: serious", 300.0, Status::Cleared(320.0)),
            event("growth.a", "Alpha: memory up 1 GB or more in 15m", 200.0, Status::Open),
            event("cpu.a", "Alpha: CPU above 10% for 2m", 250.0, Status::Cleared(260.0)),
        ];
        let groups = alert_groups(&events);
        assert_eq!(groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Alpha", "System"], "a group with an open alert leads");
        let alpha: Vec<f64> = groups[0].events.iter().map(|e| e.date).collect();
        assert_eq!(alpha, [200.0, 250.0, 100.0], "open first, then newest");
        assert_eq!(kinds_summary(&groups[0]), "3 alerts: 2 CPU, 1 memory growth");
        assert_eq!(kinds_summary(&groups[1]), "1 heat alert");
    }

    #[test]
    fn without_open_alerts_the_most_recent_group_leads() {
        let events = [event("disk.low", "Startup disk below 10% free", 100.0, Status::Cleared(110.0)), event("cpu.b", "Beta: CPU above 10% for 2m", 500.0, Status::Quit(510.0))];
        assert_eq!(alert_groups(&events)[0].name, "Beta");
    }

    #[test]
    fn a_title_without_its_app_starts_with_a_capital() {
        assert_eq!(capitalized("memory up 1 GB"), "Memory up 1 GB");
        assert_eq!(capitalized(""), "");
    }
}
