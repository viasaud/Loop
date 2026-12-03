//! The first page, and the simplest: one sentence on how the Mac is, four live readings, and
//! the apps doing the most.

use super::common::{self, app_row, figure, sum, COLUMNS};
use super::text::{flow_network, flow_total};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{load_zones, settled_bounds, zone_of, zone_runs};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{baseline, line_height, Align, Path, Truncate};
use crate::ui::theme::{ds, material, metrics, pressure_color, role, severity_color, severity_text, subject, Color, Typo};
use crate::ui::widgets::{self, card, card_surface, heading, quiet_row, row_button};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::insights::Severity;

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
    if !app.store.events.is_empty() {
        cy += metrics::GAP;
        cy += alerts(app, ui, x, cy, w);
    }
    cy - y
}

/// What needed attention, as far back as the history is kept: what is still going on first.
fn alerts(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let count = app.store.events.len().to_string();
    card(ui, x, y, w, 0.0, |ui, x, y, w| {
        let top = heading(ui, "Alerts", Some(&count), x, y) + 12.0;
        top + super::past::alert_rows(app, ui, 5, x, y + top, w)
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
        Some(mac) => widgets::verdict_in(ui, Typo { weight: 500, ..Typo::HEADING_24 }, &mac.name, &mac.details, role::QUIET, ds::GRAY_900, None, x, y, w),
        None => widgets::verdict(ui, &health.headline, &health.detail, severity_color(health.severity), ds::GRAY_900, link, x, y, w),
    };
    if warnings.len() > 1 {
        let text = if warnings.len() == 2 { "1 more active alert".to_string() } else { format!("{} more active alerts", warnings.len() - 1) };
        // Listed under the busiest apps, in the alerts.
        ui.p.text(&text, Typo::COPY_14, ds::GRAY_900, x + 22.0, y + h + 8.0);
        h += 8.0 + line_height(Typo::COPY_14);
    }
    h
}

struct Reading {
    page: Page,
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
    // Each in its subject's hue: a load turns amber and red as it nears full, memory as its
    // pressure does, the way the Memory page draws it; a rate has no limit.
    let reading = |page, label, value, trend, min_span, alert, zones| Reading { page, label, value, aside: None, trend, min_span, alert, zones };
    let recent = |k| store.recent(k, n);
    let only = |hue: crate::ui::theme::Hue| vec![(f64::NEG_INFINITY, hue.main)];
    let pressure = pressure_color(s.memory.pressure);
    let mut items = vec![
        reading(Page::Cpu, "CPU", common::percent_text(s.cpu.total() * 100.0), recent(MetricKey::Cpu), 0.2, store.alert_on(&["cpu."]), load_zones(subject::CPU.main, 1.0)),
        Reading {
            aside: Some(fmt::bytes(s.memory.used())),
            ..reading(Page::Memory, "Memory", common::percent_text(s.memory.used_fraction() * 100.0), recent(MetricKey::Memory), 0.1, store.alert_on(&["memory.pressure", "growth."]), vec![(f64::NEG_INFINITY, pressure)])
        },
    ];
    if s.gpu.available {
        items.push(reading(Page::Gpu, "GPU", common::percent_text(s.gpu.utilization * 100.0), recent(MetricKey::Gpu), 0.2, None, load_zones(subject::GPU.main, 1.0)));
    } else if s.disk.boot().is_some() {
        let trend = sum(recent(MetricKey::DiskRead), recent(MetricKey::DiskWrite));
        items.push(reading(Page::Disk, "Disk", flow_total(s.disk.read_rate, s.disk.write_rate), trend, 1024.0 * 1024.0, store.alert_on(&["disk.low"]), only(subject::DISK)));
    }
    let trend = sum(recent(MetricKey::NetDown), recent(MetricKey::NetUp));
    items.push(reading(Page::Network, "Network", flow_network(&s.network).0, trend, 8.0 * 1024.0, None, only(subject::NETWORK)));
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
        ui.p.text(item.label, TILE_LABEL, ds::GRAY_900, c.x + pad, ty);
        ty += line_height(TILE_LABEL) + 4.0;
        let ink = item.alert.map_or(ds::GRAY_1000, severity_text);
        let vw = ui.p.text(&item.value, TILE_VALUE, ink, c.x + pad, ty);
        if let Some(a) = item.aside.as_ref().filter(|a| vw + 8.0 + ui.p.text_width(a, TILE_LABEL) <= c.w - pad * 2.0) {
            // Read on from the figure ("43.48% 10.44 GB"): on its baseline.
            let ax = c.x + pad + vw + 8.0;
            ui.p.text_at_baseline(a, TILE_LABEL, ds::GRAY_900, Rect::new(ax, ty, c.max_x() - pad - ax, line_height(TILE_VALUE)), ty + baseline(TILE_VALUE), Align::Left, Truncate::Tail);
        }
        ty += line_height(TILE_VALUE) + 12.0;
        live_line(ui, &format!("overview.line.{}", item.label), &item.trend, &item.zones, item.min_span, Rect::new(c.x, ty, c.w, line_h));
        ui.p.restore();
    }
    ui.p.restore();
    h
}

/// A reading tile's name (`label-14`, secondary) and its figure (`heading-24`): the same pair as
/// a page's supporting figures (`common::side_stat`).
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
    card(ui, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y + heading(ui, "Busiest apps", None, x, y) + 12.0;
        cy += common::metric_heads(ui, "overview.col", x + 30.0, None, Some(metric), |c| {
            action(move |_app: &mut App| crate::settings::set_string("overviewAppMetric", c.saved()))
        }, x, cy, w);
        let apps = common::pick_top(app, ui, "overview.busiest", metric, 5, Rect::new(x - 8.0, cy, w + 16.0, 5.0 * metrics::LIST_PITCH), true);
        if apps.is_empty() {
            return cy - y + quiet_row(ui, &common::empty_text(app, metric), x, cy, w);
        }
        cy - y + common::rows(ui, apps, cy, |ui, a, ry| {
            let figures: Vec<_> = COLUMNS.iter().map(|c| figure(a, *c, s)).collect();
            app_row(app, ui, "overview.app", &a.id, a.bundle_path.as_deref(), &a.name, &figures, None, x, ry, w);
        })
    })
}
