//! The first page, and the simplest: one sentence on how the Mac is, four live readings, and
//! the apps doing the most.

use crate::kit::{self, app_row, figure, flip, sum, Lead, COLUMNS, capitalized, flow_network, flow_total, plural, surface_card, card_surface, heading, list_row, quiet_row};
use crate::app::App;
use crate::store::{AppMetric, InsightEvent, Status};
use crate::ui::chart::{load_zones, settled_bounds, zone_of, zone_runs};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{baseline, line_height, Align, Path, Truncate};
use crate::ui::theme::metrics::{LIST_PITCH, LIST_ROW};
use crate::ui::theme::{palette, material, metrics, pressure_color, role, severity_color, severity_text, HEALTHY_HUE, Color, Typo};
use crate::ui::widgets::{chevron, row_button, show_more};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::insights::Severity;
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page::new(PageId::Overview, "Overview", "square.grid.2x2", Group::Monitor, render);

const SLOTS: usize = 48;

fn overview_metric() -> AppMetric {
    AppMetric::from_saved(crate::settings::get_string("overviewAppMetric").as_deref())
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    app.store.mac_title.get_or_insert_with(velm_core::specs::mac_title);
    let mut cy = y;
    cy += verdict(app, ui, x, cy, w);
    cy += metrics::SECTION_GAP;
    cy += readings(app, ui, x, cy, w);
    cy += metrics::GAP;
    cy += busiest(app, ui, x, cy, w);
    let recent = recent_alerts(&app.store.events, app.store.snapshot.date);
    if !recent.is_empty() {
        cy += metrics::GAP;
        cy += alerts(app, ui, &recent, x, cy, w);
    }
    cy - y
}

/// How far back the Overview's alerts go.
const ALERT_WINDOW: f64 = 24.0 * 3600.0;

/// The alerts going on, or that were at some point in the last day.
fn recent_alerts(events: &[InsightEvent], now: f64) -> Vec<&InsightEvent> {
    events.iter().filter(|e| e.ended().is_none_or(|end| end >= now - ALERT_WINDOW)).collect()
}

/// What needed attention in the last day: what is still going on first.
fn alerts(app: &App, ui: &mut Ui, events: &[&InsightEvent], x: f64, y: f64, w: f64) -> f64 {
    let count = events.len().to_string();
    surface_card(ui, x, y, w, 0.0, |ui, x, y, w| {
        let top = heading(ui, "Alerts", Some(&count), x, y) + 12.0;
        top + alert_rows(app, ui, events, 5, x, y + top, w)
    })
}

/// How the Mac is, in one sentence, and why. When something needs attention the sentence is
/// that thing, in its state's colour, and clicking it opens what it is about; while nothing
/// does, it names the Mac.
fn verdict(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let health = &app.store.health;
    let warnings: Vec<_> = app.store.insights.iter().filter(|i| i.severity >= Severity::Warning).collect();
    let link = warnings.first().map(|i| {
        let (wid, wapp) = (i.id.clone(), i.app_id.clone());
        ("overview.verdict", action(move |app: &mut App| app.store.open_alert(&wid, wapp.as_deref())))
    });
    let mac = app.store.mac_title.as_ref().and_then(|t| t.as_ref()).filter(|_| warnings.is_empty());
    let mut h = match mac {
        // The Mac's name is a title, not a state: a size down, in the text's own ink, with what
        // tells it apart under it.
        Some(mac) => crate::kit::verdict_in(ui, Typo { weight: 500, ..Typo::HEADING_24 }, &mac.name, &mac.details, role::QUIET, palette::GRAY_9, None, x, y, w),
        None => crate::kit::verdict(ui, &health.headline, &health.detail, severity_color(health.severity), palette::GRAY_9, link, x, y, w),
    };
    if warnings.len() > 1 {
        let text = if warnings.len() == 2 { "1 more active alert".to_string() } else { format!("{} more active alerts", warnings.len() - 1) };
        // Listed under the busiest apps, in the alerts.
        ui.p.text(&text, Typo::COPY_14, palette::GRAY_9, x + 22.0, y + h + 8.0);
        h += 8.0 + line_height(Typo::COPY_14);
    }
    h
}

struct Reading {
    page: PageId,
    label: &'static str,
    value: String,
    aside: Option<String>,
    trend: Vec<f64>,
    min_span: f64,
    alert: Option<Severity>,
    /// The line's colours by value, as its page's chart has them.
    zones: Vec<(f64, Color)>,
}

/// Four readings on one strip, each over a line of its last minute.
fn readings(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let store = &app.store;
    let s = &store.snapshot;
    let n = SLOTS + 2;
    // Each in its state's colour: a load turns yellow and red as it nears full, memory as its
    // pressure does, the way the Memory page draws it; a rate has no limit.
    let reading = |page, label, value, trend, min_span, alert, zones| Reading { page, label, value, aside: None, trend, min_span, alert, zones };
    let recent = |k| store.recent(k, n);
    let only = |hue: crate::ui::theme::Hue| vec![(f64::NEG_INFINITY, hue.main)];
    let pressure = pressure_color(s.memory.pressure);
    let mut items = vec![
        reading(PageId::Cpu, "CPU", kit::percent_text(s.cpu.total() * 100.0), recent(MetricKey::Cpu), 0.2, store.alert_on(&["cpu."]), load_zones(HEALTHY_HUE.main, 1.0)),
        Reading {
            aside: Some(fmt::bytes(s.memory.used())),
            ..reading(PageId::Memory, "Memory", kit::percent_text(s.memory.used_fraction() * 100.0), recent(MetricKey::Memory), 0.1, store.alert_on(&["memory.pressure", "growth."]), vec![(f64::NEG_INFINITY, pressure)])
        },
    ];
    if s.gpu.available {
        items.push(reading(PageId::Gpu, "GPU", kit::percent_text(s.gpu.utilization * 100.0), recent(MetricKey::Gpu), 0.2, None, load_zones(HEALTHY_HUE.main, 1.0)));
    } else if s.disk.boot().is_some() {
        let trend = sum(recent(MetricKey::DiskRead), recent(MetricKey::DiskWrite));
        items.push(reading(PageId::Disk, "Disk", flow_total(s.disk.read_rate, s.disk.write_rate), trend, 1024.0 * 1024.0, store.alert_on(&["disk.low"]), only(HEALTHY_HUE)));
    }
    let trend = sum(recent(MetricKey::NetDown), recent(MetricKey::NetUp));
    items.push(reading(PageId::Network, "Network", flow_network(&s.network).0, trend, 8.0 * 1024.0, None, only(HEALTHY_HUE)));
    let pad = metrics::CARD_PADDING;
    let line_h = 44.0;
    let h = pad + line_height(TILE_LABEL) + 4.0 + line_height(TILE_VALUE) + 12.0 + line_h;
    if ui.dry() {
        return h;
    }
    let card = Rect::new(x, y, w, h);
    card_surface(ui, card);
    ui.p.save();
    ui.p.clip_path(&Path::round(card, material::BASE_RADIUS));
    let cols = card.columns(items.len(), 0.0);
    for (i, item) in items.iter().enumerate() {
        let c = cols[i];
        if i > 0 {
            ui.p.vline(c.x, c.y, c.h, material::DIVIDER);
        }
        let page = item.page;
        row_button(ui, &format!("overview.reading.{}", item.label), c.inset(0.5, 0.5), 0.0, Some(action(move |app: &mut App| app.store.go(page))));
        // Each reading keeps to its own column: its line reaches back past the column's left
        // edge, and a long figure must not run into the next one.
        ui.p.save();
        ui.p.clip(Rect::new(c.x + 0.5, c.y, c.w - 0.5, c.h));
        // The card's own padding above the name, as `card` pads the busiest apps below it.
        let mut ty = c.y + pad;
        ui.p.text(item.label, TILE_LABEL, palette::GRAY_9, c.x + pad, ty);
        ty += line_height(TILE_LABEL) + 4.0;
        let ink = item.alert.map_or(palette::GRAY_10, severity_text);
        let vw = ui.p.text(&item.value, TILE_VALUE, ink, c.x + pad, ty);
        if let Some(a) = item.aside.as_ref().filter(|a| vw + 8.0 + ui.p.text_width(a, TILE_LABEL) <= c.w - pad * 2.0) {
            // Read on from the figure ("43.48% 10.44 GB"): on its baseline.
            let ax = c.x + pad + vw + 8.0;
            ui.p.text_at_baseline(a, TILE_LABEL, palette::GRAY_9, Rect::new(ax, ty, c.max_x() - pad - ax, line_height(TILE_VALUE)), ty + baseline(TILE_VALUE), Align::Left, Truncate::Tail);
        }
        ty += line_height(TILE_VALUE) + 12.0;
        live_line(ui, &format!("overview.line.{}", item.label), &item.trend, &item.zones, item.min_span, Rect::new(c.x, ty, c.w, line_h));
        ui.p.restore();
    }
    ui.p.restore();
    h
}

/// A reading tile's name (`label-14`, secondary) and its figure (`heading-24`): the same pair as
/// a page's supporting figures (`kit::side_stat`).
const TILE_LABEL: Typo = Typo::LABEL_14;
const TILE_VALUE: Typo = Typo::HEADING_24;

/// The last minute and a half as one unbroken stepped line (each reading holds until the next)
/// over a soft fill, each stretch in the colour of its zone, the latest reading at the right
/// edge.
fn live_line(ui: &mut Ui, key: &str, values: &[f64], zones: &[(f64, Color)], min_span: f64, r: Rect) {
    let values = &values[values.len().saturating_sub(SLOTS + 1)..];
    let Some((bottom, top)) = settled_bounds(ui, id(key), values, min_span) else { return };
    if ui.dry() || values.len() < 2 || top <= bottom {
        return;
    }
    let right = r.max_x();
    // Readings are one slot apart, the latest at the right edge; the oldest may sit just past
    // the left edge, where the column's clip cuts it, so the line runs in from the edge.
    let step = (right - r.x) / (SLOTS - 1) as f64;
    let floor = r.max_y() - 3.0;
    let height = r.h - 10.0;
    let n = values.len();
    let x_of = |i: usize| right - (n - 1 - i) as f64 * step;
    let y_of = |v: f64| (floor - ((v - bottom) / (top - bottom)).clamp(0.0, 1.0) * height).round() + 0.5;
    let mut corners = vec![Point::new(x_of(0), y_of(values[0]))];
    for i in 1..n {
        let (held, next) = (y_of(values[i - 1]), y_of(values[i]));
        if held != next {
            corners.push(Point::new(x_of(i), held));
            corners.push(Point::new(x_of(i), next));
        }
    }
    corners.push(Point::new(right, y_of(values[n - 1])));
    // Each stretch takes the colour of its own reading, so only the part that ran high turns red.
    let xs: Vec<f64> = (0..n).map(x_of).collect();
    let zs: Vec<usize> = values.iter().map(|v| zone_of(zones, *v)).collect();
    for (from, to, z) in zone_runs(&xs, &zs, r.x - 4.0, right + 4.0) {
        let ink = zones[z].1;
        ui.p.save();
        ui.p.clip(Rect::new(from, r.y - 4.0, (to - from).max(0.0), r.h + 8.0));
        let area = Path::rounded(&corners, 2.5);
        area.line_to(Point::new(right, r.max_y()));
        area.line_to(Point::new(corners[0].x, r.max_y()));
        area.close();
        ui.p.fill_gradient(&area, ink.alpha(crate::ui::chart::WASH), ink.alpha(0.0), r.y, r.max_y());
        ui.p.stroke(&Path::rounded(&corners, 2.5), ink, 1.6);
        ui.p.restore();
    }
}

/// The apps doing the most: each with its CPU, GPU and memory side by side, ranked by the one
/// whose name was clicked.
fn busiest(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let metric = overview_metric();
    let s = &app.store.snapshot;
    surface_card(ui, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y + heading(ui, "Busiest apps", None, x, y) + 12.0;
        cy += kit::metric_heads(ui, "overview.col", x + 30.0, None, Some(metric), |c| {
            action(move |_app: &mut App| crate::settings::set_string("overviewAppMetric", c.saved()))
        }, x, cy, w);
        let apps = kit::pick_top(app, ui, "overview.busiest", metric, 5, Rect::new(x - 8.0, cy, w + 16.0, 5.0 * metrics::LIST_PITCH), true);
        if apps.is_empty() {
            return cy - y + quiet_row(ui, &kit::empty_text(app, metric), x, cy, w);
        }
        cy - y + kit::rows(ui, apps, cy, |ui, a, ry| {
            let figures: Vec<_> = COLUMNS.iter().map(|c| figure(a, *c, s)).collect();
            app_row(app, ui, "overview.app", &a.id, a.bundle_path.as_deref(), &a.name, &figures, None, x, ry, w);
        })
    })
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
fn alert_groups<'a>(events: impl IntoIterator<Item = &'a InsightEvent>) -> Vec<AlertGroup<'a>> {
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

/// The given alerts, one row per app (and one for the Mac as a whole), each
/// collapsed until clicked: what is still going on first, then the most recent. Returns the
/// height, none when there are none.
fn alert_rows(app: &App, ui: &mut Ui, events: &[&InsightEvent], limit: usize, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    if events.is_empty() {
        return 0.0;
    }
    let groups = alert_groups(events.iter().copied());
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
    let nw = ui.p.text_in(&g.name, Typo::LABEL_14, palette::GRAY_10, Rect::new(cols.name_x, cy, name_w, LIST_ROW), Align::Left, Truncate::Middle);
    // The summary, then the disclosure chevron, as the Apps page heads its sections.
    let sx = cols.name_x + nw + 10.0;
    let summary_at = Rect::new(sx, cy, (cols.text_right - sx - 18.0).max(0.0), LIST_ROW);
    let sw = ui.p.text_in(&kinds_summary(g), Typo::LABEL_14, palette::GRAY_9, summary_at, Align::Left, Truncate::Tail);
    chevron(ui, open, sx + sw + 10.0, mid, if hover { palette::GRAY_10 } else { palette::GRAY_9 });
    let open_since = g.events.iter().filter(|e| e.is_open()).map(|e| e.date).reduce(f64::min);
    let when = open_since.map_or_else(|| format!("Last alert at {}", fmt::when(g.latest(), now)), |d| format!("Active since {}", fmt::when(d, now)));
    let worst = g.events.iter().filter(|e| e.is_open()).map(|e| e.insight.severity).max();
    let when_at = Rect::new(cols.when_x, cy, cols.when_w, LIST_ROW);
    ui.p.text_in(&when, Typo::LABEL_14, worst.map_or(palette::GRAY_9, active_ink), when_at, Align::Right, Truncate::Tail);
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
    ui.p.text_in(&title, Typo::LABEL_14, palette::GRAY_10, Rect::new(cols.name_x, cy, (cols.text_right - cols.name_x).max(0.0), LIST_ROW), Align::Left, Truncate::Tail);
    let when = e.ended().map_or_else(|| format!("Active since {began}"), |end| format!("{began} for {}", fmt::duration(end - e.date)));
    let ink = if e.is_open() { active_ink(e.insight.severity) } else { palette::GRAY_9 };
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
    let ink = palette::GRAY_6;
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
    if s >= Severity::Warning { severity_text(s) } else { palette::GRAY_9 }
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
    fn only_alerts_from_the_last_day_are_shown() {
        let now = 10.0 * ALERT_WINDOW;
        let events = [
            event("cpu.a", "Alpha: CPU", now - 2.0 * ALERT_WINDOW, Status::Cleared(now - 1.5 * ALERT_WINDOW)),
            event("cpu.b", "Beta: CPU", now - 2.0 * ALERT_WINDOW, Status::Cleared(now - 0.5 * ALERT_WINDOW)),
            event("cpu.c", "Gamma: CPU", now - 3.0 * ALERT_WINDOW, Status::Open),
        ];
        let kept: Vec<&str> = recent_alerts(&events, now).iter().map(|e| e.insight.id.as_str()).collect();
        assert_eq!(kept, ["cpu.b", "cpu.c"], "ended over a day ago is dropped; ended within it or still open is kept");
    }

    #[test]
    fn a_title_without_its_app_starts_with_a_capital() {
        assert_eq!(capitalized("memory up 1 GB"), "Memory up 1 GB");
        assert_eq!(capitalized(""), "");
    }
}
