//! The first page, and the simplest: one sentence on how the Mac is, four live readings, and
//! the apps doing the most.

use super::common::{self, app_icon, sum, column_title, figure, figure_cell, COLUMNS, COLUMN_GAP, COLUMN_W};
use super::text::{flow_network, flow_total};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{load_zones, settled_bounds, zone_of, zone_runs};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Path, Truncate};
use crate::ui::theme::{metrics, severity_color, shade, status, Typo, Weight};
use crate::ui::widgets::{card, card_surface, fit_text, row_button, rule};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::insights::Severity;

const SLOTS: usize = 48;

fn overview_metric() -> AppMetric {
    match crate::settings::get_string("overviewAppMetric").as_deref() {
        Some("gpu") => AppMetric::Gpu,
        Some("memory") => AppMetric::Memory,
        _ => AppMetric::Cpu,
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += verdict(app, ui, x, cy, w);
    cy += 26.0;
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
    let count = app.store.events.len();
    card(ui, x, y, w, 0.0, |ui, x, y, w| {
        let tw = ui.p.text("Alerts", Typo::HEADING, shade::TEXT, x, y);
        let hh = line_height(Typo::HEADING);
        let ch = line_height(Typo::CAPTION);
        ui.p.text(&count.to_string(), Typo::CAPTION, shade::TEXT3, x + tw + 7.0, y + hh - ch);
        let top = hh + 12.0;
        top + super::past::alert_rows(app, ui, 5, x, y + top, w)
    })
}

/// How the Mac is, in one sentence, and why. When something needs attention the sentence is
/// that thing, and clicking it opens what it is about.
fn verdict(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let health = &app.store.health;
    let warnings: Vec<_> = app.store.insights.iter().filter(|i| i.severity >= Severity::Warning).collect();
    let worst = warnings.first().map(|i| (i.id.clone(), i.app_id.clone()));
    let hh = line_height(Typo::HERO);
    let dh = line_height(Typo::ROW);
    // The detail says why, and often names the app to blame at its end: it gets a second line
    // rather than losing that end, and the chevron follows its last word.
    let chevron_room = if worst.is_some() { 22.0 } else { 0.0 };
    let lines = wrap(ui, &health.detail, Typo::ROW, w - 22.0 - chevron_room, 2);
    let lines_h = lines.len().max(1) as f64 * dh;
    let block = Rect::new(x, y, w, hh + 6.0 + lines_h);
    let hover = if let Some((wid, wapp)) = worst.clone() {
        ui.hit(id("overview.verdict"), block, Some(action(move |app: &mut App| app.store.open_alert(&wid, wapp.as_deref())))).0
    } else {
        false
    };
    common::glow_dot(ui, Point::new(x + 5.0, y + hh / 2.0), severity_color(health.severity));
    // A headline naming an app can be long: it shrinks a little before it is cut.
    fit_text(ui, &health.headline, Typo::HERO, shade::TEXT, Rect::new(x + 22.0, y, w - 22.0, hh));
    let ink = if worst.is_some() && hover { shade::TEXT } else { shade::TEXT2 };
    let mut ly = y + hh + 6.0;
    let mut dw = 0.0;
    for line in &lines {
        dw = ui.p.text_in(line, Typo::ROW, ink, Rect::new(x + 22.0, ly, w - 22.0 - chevron_room, dh), Align::Left, Truncate::Tail);
        ly += dh;
    }
    if worst.is_some() {
        ui.p.symbol("chevron.right", 9.0, Weight::Semibold, ink, Point::new(x + 22.0 + dw + 10.0 + if hover { 2.0 } else { 0.0 }, ly - dh / 2.0));
    }
    let mut h = hh + 6.0 + lines_h;
    if warnings.len() > 1 {
        let text = if warnings.len() == 2 { "1 more active alert".to_string() } else { format!("{} more active alerts", warnings.len() - 1) };
        let bh = line_height(Typo::BODY);
        // Listed under the busiest apps, in the alerts.
        ui.p.text(&text, Typo::BODY, shade::TEXT3, x + 22.0, y + h + 8.0);
        h += 8.0 + bh;
    }
    h
}

/// Breaks text into at most `max_lines` lines of `w` at word boundaries; whatever is left over
/// joins the last line, which is cut with an ellipsis when drawn.
fn wrap(ui: &Ui, text: &str, typo: Typo, w: f64, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut words = text.split_whitespace().peekable();
    while words.peek().is_some() {
        if lines.len() + 1 == max_lines {
            lines.push(words.collect::<Vec<_>>().join(" "));
            break;
        }
        let mut line = String::new();
        while let Some(word) = words.peek() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && ui.p.text_width(&candidate, typo) > w {
                break;
            }
            line = candidate;
            words.next();
        }
        lines.push(line);
    }
    lines
}

struct Reading {
    page: Page,
    label: &'static str,
    value: String,
    aside: Option<String>,
    trend: Vec<f64>,
    min_span: f64,
    alert: Option<Severity>,
    full: Option<f64>,
}

/// Four readings on one strip, each over a line of its last minute.
fn readings(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let store = &app.store;
    let s = &store.snapshot;
    let n = SLOTS + 2;
    let mut items = vec![
        Reading {
            page: Page::Cpu,
            label: "CPU",
            value: common::percent_text(s.cpu.total() * 100.0),
            aside: None,
            trend: store.recent(MetricKey::Cpu, n),
            min_span: 0.2,
            alert: store.alert_on(&["cpu."]),
            full: Some(1.0),
        },
        Reading {
            page: Page::Memory,
            label: "Memory",
            value: common::percent_text(s.memory.used_fraction() * 100.0),
            aside: Some(fmt::bytes(s.memory.used())),
            trend: store.recent(MetricKey::Memory, n),
            min_span: 0.1,
            alert: store.alert_on(&["memory.pressure", "growth."]),
            full: Some(1.0),
        },
    ];
    if s.gpu.available {
        items.push(Reading {
            page: Page::Gpu,
            label: "GPU",
            value: common::percent_text(s.gpu.utilization * 100.0),
            aside: None,
            trend: store.recent(MetricKey::Gpu, n),
            min_span: 0.2,
            alert: None,
            full: Some(1.0),
        });
    } else if s.disk.boot().is_some() {
        items.push(Reading {
            page: Page::Disk,
            label: "Disk",
            value: flow_total(s.disk.read_rate, s.disk.write_rate),
            aside: None,
            trend: sum(store.recent(MetricKey::DiskRead, n), store.recent(MetricKey::DiskWrite, n)),
            min_span: 1024.0 * 1024.0,
            alert: store.alert_on(&["disk.low"]),
            full: None,
        });
    }
    items.push(Reading {
        page: Page::Network,
        label: "Network",
        value: flow_network(&s.network).0,
        aside: None,
        trend: sum(store.recent(MetricKey::NetDown, n), store.recent(MetricKey::NetUp, n)),
        min_span: 8.0 * 1024.0,
        alert: None,
        full: None,
    });
    let pad = metrics::CARD_PADDING;
    let line_h = 44.0;
    let h = 16.0 + line_height(Typo::CAPTION) + 6.0 + line_height(Typo::TILE) + 14.0 + line_h;
    if ui.dry() {
        return h;
    }
    let card = Rect::new(x, y, w, h);
    card_surface(ui, card, metrics::CARD_RADIUS);
    ui.p.save();
    ui.p.clip_path(&Path::round(card, metrics::CARD_RADIUS));
    let cols = card.columns(items.len(), 0.0);
    for (i, item) in items.iter().enumerate() {
        let c = cols[i];
        if i > 0 {
            ui.p.vline(c.x, c.y, c.h, shade::LINE);
        }
        let page = item.page;
        row_button(ui, &format!("overview.reading.{}", item.label), c.inset(0.5, 0.5), 0.0, shade::RAISED, Some(action(move |app: &mut App| app.store.go(page))));
        // Each reading keeps to its own column: its line reaches back past the column's left
        // edge, and a long figure must not run into the next one.
        ui.p.save();
        ui.p.clip(Rect::new(c.x + 0.5, c.y, c.w - 0.5, c.h));
        let mut ty = c.y + 16.0;
        ui.p.text(item.label, Typo::CAPTION, shade::TEXT2, c.x + pad, ty);
        ty += line_height(Typo::CAPTION) + 6.0;
        let ink = item.alert.map_or(shade::TEXT, severity_color);
        let vw = ui.p.text(&item.value, Typo::TILE, ink, c.x + pad, ty);
        if let Some(a) = item.aside.as_ref().filter(|a| vw + 7.0 + ui.p.text_width(a, Typo::CAPTION) <= c.w - pad * 2.0) {
            let th = line_height(Typo::TILE);
            let ah = line_height(Typo::CAPTION);
            ui.p.text(a, Typo::CAPTION, shade::TEXT3, c.x + pad + vw + 7.0, ty + th - ah - 2.0);
        }
        ty += line_height(Typo::TILE) + 14.0;
        live_line(ui, &format!("overview.line.{}", item.label), &item.trend, item.full, item.min_span, Rect::new(c.x, ty, c.w, line_h));
        ui.p.restore();
    }
    ui.p.restore();
    h
}

/// The last minute and a half as one unbroken stepped line (each reading holds until the next)
/// over a soft fill, each stretch in the colour of its own load, the latest reading at the
/// right edge.
fn live_line(ui: &mut Ui, key: &str, values: &[f64], full: Option<f64>, min_span: f64, r: Rect) {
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
    // Each stretch takes the colour of its own reading, so only the part that ran high turns
    // red. Readings with no limit to measure them against (rates) stay green.
    let zones = match full {
        Some(f) => load_zones(f),
        None => vec![(f64::NEG_INFINITY, status::GOOD)],
    };
    let xs: Vec<f64> = (0..n).map(x_of).collect();
    let zs: Vec<usize> = values.iter().map(|v| zone_of(&zones, *v)).collect();
    for (from, to, z) in zone_runs(&xs, &zs, r.x - 4.0, right + 4.0) {
        let ink = zones[z].1;
        ui.p.save();
        ui.p.clip(Rect::new(from, r.y - 4.0, (to - from).max(0.0), r.h + 8.0));
        let area = Path::rounded(&corners, 2.5);
        area.line_to(Point::new(right, r.max_y()));
        area.line_to(Point::new(corners[0].x, r.max_y()));
        area.close();
        ui.p.fill_gradient(&area, ink.alpha(0.3), ink.alpha(0.03), r.y, r.max_y());
        ui.p.stroke(&Path::rounded(&corners, 2.5), ink, 1.6);
        ui.p.restore();
    }
}

/// The apps doing the most: each with its CPU, GPU and memory side by side.
fn busiest(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let metric = overview_metric();
    let store = &app.store;
    let s = &store.snapshot;
    let pad = metrics::CARD_PADDING;
    let rows_y = y + pad + line_height(Typo::HEADING) + 12.0 + 20.0 + 6.0 + 1.0 + 4.0;
    let apps = common::pick_top(app, ui, "overview.busiest", metric, 5, Rect::new(x, rows_y, w, 5.0 * 38.0), true);
    let rows_h = if apps.is_empty() { 36.0 } else { apps.len() as f64 * 38.0 - 2.0 };
    let h = rows_y - y + rows_h + pad - 6.0;
    if ui.dry() {
        return h;
    }
    card_surface(ui, Rect::new(x, y, w, h), metrics::CARD_RADIUS);
    let ix = x + pad;
    let iw = w - pad * 2.0;
    let mut cy = y + pad;
    ui.p.text("Busiest apps", Typo::HEADING, shade::TEXT, ix, cy);
    cy += line_height(Typo::HEADING) + 12.0;
    // Every column's name over its column; the figures' names rank the apps when clicked.
    let name_inset = 30.0;
    let cols_x = ix + iw - (COLUMN_W * 3.0 + COLUMN_GAP * 2.0) - 8.0;
    let ch = line_height(Typo::CAPTION_STRONG);
    ui.p.text("Name", Typo::CAPTION_STRONG, shade::TEXT3, ix + name_inset, cy + (20.0 - ch) / 2.0);
    for (i, c) in COLUMNS.iter().enumerate() {
        let cx = cols_x + i as f64 * (COLUMN_W + COLUMN_GAP);
        let sorted = *c == metric;
        let title = column_title(*c);
        let tw = ui.p.text_width(title, Typo::CAPTION_STRONG);
        let r = Rect::new(cx, cy, tw + 14.0, 20.0);
        let raw = match c {
            AppMetric::Gpu => "gpu",
            AppMetric::Memory => "memory",
            _ => "cpu",
        };
        let (hv, _) = ui.hit(id(&format!("overview.col.{raw}")), r, Some(action(move |_app: &mut App| crate::settings::set_string("overviewAppMetric", raw))));
        let ink = if sorted || hv { shade::TEXT } else { shade::TEXT3 };
        ui.p.text(title, Typo::CAPTION_STRONG, ink, cx, cy + (20.0 - ch) / 2.0);
        if sorted {
            ui.p.symbol("chevron.down", 7.0, Weight::Bold, ink, Point::new(cx + tw + 8.0, cy + 10.0));
        }
    }
    cy += 20.0 + 6.0;
    rule(ui, ix, cy, iw);
    cy += 1.0 + 4.0;
    if apps.is_empty() {
        let text = common::empty_text(app, metric);
        ui.p.text_in(&text, Typo::BODY, shade::TEXT2, Rect::new(ix, cy, iw, 36.0), Align::Left, Truncate::Tail);
    }
    for a in apps {
        let r = Rect::new(ix - 8.0, cy, iw + 16.0, 36.0);
        let aid = a.id.clone();
        row_button(ui, &format!("overview.app.{}", a.id), r, metrics::CONTROL_RADIUS, shade::SELECTED, Some(action(move |app: &mut App| app.store.reveal_app(&aid))));
        common::tip_if_cut(ui, &a.name, Typo::ROW, cols_x - ix - 30.0 - COLUMN_GAP);
        let mid = cy + 18.0;
        app_icon(ui, a.bundle_path.as_deref(), ix, mid, 20.0);
        ui.p.text_in(&a.name, Typo::ROW, shade::TEXT, Rect::new(ix + 30.0, cy, cols_x - ix - 30.0 - COLUMN_GAP, 36.0), Align::Left, Truncate::Middle);
        for (i, c) in COLUMNS.iter().enumerate() {
            figure_cell(ui, &figure(a, *c, s), cols_x + i as f64 * (COLUMN_W + COLUMN_GAP), mid, Typo::BODY);
        }
        cy += 38.0;
    }
    h
}
