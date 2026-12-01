//! The panel that drops from the menu bar item: the whole Mac at a glance.

use super::common::{percent_text, sum, top_apps};
use super::text::{battery_status, flow_network, flow_total, sensor_fans};
use crate::app::{App, PANEL_BOTTOM, PANEL_SIDE, PANEL_TOP};
use crate::store::AppMetric;
use crate::ui::chart::sparkline;
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Path, Truncate};
use crate::ui::theme::{metrics, severity_color, severity_symbol, shade, status, Color, Typo, Weight};
use crate::ui::widgets::{fit_text, icon_pill, pill, row_button, segments};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::insights::Severity;

struct Tile {
    page: Page,
    label: &'static str,
    value: String,
    caption: String,
    trend: Vec<f64>,
    alert: Option<Severity>,
    min_span: f64,
}

/// Six tiles, always, in the Overview's order; when this Mac has more than six readings the ones
/// the Overview shows last give way.
fn tiles(app: &App) -> Vec<Tile> {
    let st = &app.store;
    let s = &st.snapshot;
    let n = 40;
    let mut all: Vec<(i32, Tile)> = vec![
        (0, Tile { page: Page::Cpu, label: "CPU", value: percent_text(s.cpu.total() * 100.0), caption: format!("user {} · sys {}", percent_text(s.cpu.user * 100.0), percent_text(s.cpu.system * 100.0)), trend: st.recent(MetricKey::Cpu, n), alert: st.alert_on(&["cpu."]), min_span: 0.2 }),
        (1, Tile { page: Page::Memory, label: "Memory", value: fmt::bytes(s.memory.used()), caption: format!("{} of {}", percent_text(s.memory.used_fraction() * 100.0), fmt::capacity(s.memory.total)), trend: st.recent(MetricKey::Memory, n), alert: st.alert_on(&["memory.pressure", "growth."]), min_span: 0.1 }),
    ];
    if s.gpu.available {
        all.push((2, Tile { page: Page::Gpu, label: "GPU", value: percent_text(s.gpu.utilization * 100.0), caption: format!("{} memory in use", fmt::bytes(s.gpu.memory_in_use)), trend: st.recent(MetricKey::Gpu, n), alert: None, min_span: 0.2 }));
    }
    let (nt, nn) = flow_network(&s.network);
    all.push((3, Tile { page: Page::Network, label: "Network", value: nt, caption: nn, trend: sum(st.recent(MetricKey::NetDown, n), st.recent(MetricKey::NetUp, n)), alert: None, min_span: 64.0 * 1024.0 }));
    if let Some(boot) = s.disk.boot() {
        all.push((6, Tile { page: Page::Disk, label: "Disk", value: flow_total(s.disk.read_rate, s.disk.write_rate), caption: format!("{} free", fmt::storage(boot.available)), trend: sum(st.recent(MetricKey::DiskRead, n), st.recent(MetricKey::DiskWrite, n)), alert: st.alert_on(&["disk.low"]), min_span: 4.0 * 1024.0 * 1024.0 }));
    }
    if s.battery.present {
        all.push((4, Tile { page: Page::Battery, label: "Battery", value: format!("{}%", s.battery.percent), caption: battery_status(&s.battery), trend: st.recent(MetricKey::Battery, n), alert: st.alert_on(&["battery.low"]), min_span: 0.05 }));
    }
    if let Some(h) = s.sensors.hottest() {
        all.push((5, Tile { page: Page::Sensors, label: "Temperature", value: fmt::temperature(h.celsius, st.settings.fahrenheit), caption: sensor_fans(&s.sensors), trend: st.recent(MetricKey::Temperature, n), alert: st.alert_on(&["thermal"]), min_span: 10.0 }));
    }
    if let Some(p) = s.battery.system_power {
        all.push((7, Tile { page: Page::Battery, label: "Power", value: fmt::power(p), caption: "System power".into(), trend: st.recent(MetricKey::Power, n), alert: None, min_span: 10.0 }));
    }
    all.push((8, Tile { page: Page::Memory, label: "Swap", value: fmt::bytes(s.memory.swap_used), caption: format!("of {} swap allocated", fmt::bytes(s.memory.swap_total)), trend: st.recent(MetricKey::Swap, n), alert: st.alert_on(&["swap"]), min_span: 64.0 * 1024.0 * 1024.0 }));
    all.push((9, Tile { page: Page::Apps, label: "Processes", value: fmt::count(s.processes.processes.len() as i64), caption: format!("in {} apps", fmt::count(s.processes.apps.len() as i64)), trend: st.recent_process_counts(n), alert: None, min_span: 20.0 }));
    let mut ranks: Vec<i32> = all.iter().map(|t| t.0).collect();
    ranks.sort();
    let kept: Vec<i32> = ranks.into_iter().take(6).collect();
    all.into_iter().filter(|t| kept.contains(&t.0)).map(|t| t.1).collect()
}

pub fn render(app: &mut App, ui: &mut Ui) -> f64 {
    let w = 340.0;
    let x0 = PANEL_SIDE;
    let y0 = PANEL_TOP;
    let draw = |app: &App, ui: &mut Ui| -> f64 {
        let st = &app.store;
        let pad = 14.0;
        let x = x0 + pad;
        let iw = w - pad * 2.0;
        let mut y = y0 + pad;
        let paused = st.paused;
        let alerts: Vec<_> = if paused { vec![] } else { st.insights.iter().filter(|i| i.severity >= Severity::Warning).collect() };
        // The status line: a dot, the verdict in words, pause, and the menu.
        let dot = if paused { shade::TEXT3 } else { severity_color(st.health.severity) };
        ui.p.circle(Point::new(x + 13.0, y + 16.0), 3.0, dot);
        let headline = if paused {
            "Readings paused".to_string()
        } else if alerts.is_empty() {
            st.health.headline.clone()
        } else if alerts.len() == 1 {
            "1 active alert".into()
        } else {
            format!("{} active alerts", alerts.len())
        };
        let hh = line_height(Typo::HEADING);
        if paused {
            ui.p.text_in(&headline, Typo::HEADING, shade::TEXT, Rect::new(x + 24.0, y + 1.0, iw - 90.0, hh), Align::Left, Truncate::Tail);
            let stopped = format!("Last sample {}", velm_core::time::format(st.snapshot.date, "%H:%M:%S"));
            ui.p.text(&stopped, Typo::CAPTION, shade::TEXT2, x + 24.0, y + 1.0 + hh + 1.0);
        } else {
            ui.p.text_in(&headline, Typo::HEADING, shade::TEXT, Rect::new(x + 24.0, y, iw - 90.0, 32.0), Align::Left, Truncate::Tail);
        }
        let more = Rect::new(x + iw - 24.0, y + 4.0, 24.0, 24.0);
        icon_pill(ui, "panel.more", more, "ellipsis", 12.0, Some(action(|app: &mut App| {
            let paused = app.store.paused;
            crate::app::popup_menu(vec![
                ("Settings".into(), Some(action(|app: &mut App| app.show_page(Page::Settings)))),
                ((if paused { "Resume Readings" } else { "Pause Readings" }).into(), Some(action(|app: &mut App| app.toggle_pause()))),
                (String::new(), None),
                ("Quit Velm".into(), Some(action(|app: &mut App| app.quit()))),
            ]);
        })));
        let pr = Rect::new(more.x - 6.0 - 24.0, y + 4.0, 24.0, 24.0);
        icon_pill(ui, "panel.pause", pr, if paused { "play.fill" } else { "pause.fill" }, 9.0, Some(action(|app: &mut App| app.toggle_pause())));
        ui.tip(if paused { "Resume readings" } else { "Pause readings" });
        y += 32.0 + 12.0;

        if let Some(i) = alerts.first() {
            let th = line_height(Typo::BODY_STRONG);
            let detail_h = ui.measure(|ui| ui.p.paragraph(&i.detail, Typo::CAPTION, shade::TEXT2, 0.0, 0.0, iw - 20.0 - 22.0 - 16.0, 2));
            let h = 9.0 + th + 2.0 + detail_h + 9.0;
            let r = Rect::new(x, y, iw, h);
            if !ui.dry() {
                crate::ui::widgets::card_surface(ui, r, metrics::INNER_RADIUS);
            }
            let (iid, iapp) = (i.id.clone(), i.app_id.clone());
            row_button(ui, "panel.alert", r, metrics::INNER_RADIUS, shade::SELECTED, Some(action(move |app: &mut App| {
                app.store.open_alert(&iid, iapp.as_deref());
                app.show_window();
            })));
            ui.p.symbol(severity_symbol(i.severity), 13.0, Weight::Regular, severity_color(i.severity), Point::new(x + 10.0 + 7.0, y + h / 2.0));
            ui.p.text_in(&i.title, Typo::BODY_STRONG, shade::TEXT, Rect::new(x + 10.0 + 22.0, y + 9.0, iw - 60.0, th), Align::Left, Truncate::Tail);
            ui.p.paragraph(&i.detail, Typo::CAPTION, shade::TEXT2, x + 32.0, y + 9.0 + th + 2.0, iw - 20.0 - 22.0 - 16.0, 2);
            ui.p.symbol("chevron.right", 8.0, Weight::Semibold, shade::TEXT3, Point::new(x + iw - 14.0, y + h / 2.0));
            y += h + 12.0;
        }

        // Six tiles in two columns.
        let tiles = tiles(app);
        let tw = (iw - 8.0) / 2.0;
        let th = 10.0 + line_height(Typo::CAPTION) + 4.0 + line_height(Typo::VALUE) + 2.0 + line_height(Typo::CAPTION) + 6.0 + 18.0 + 10.0;
        let fade = if paused { 0.55 } else { 1.0 };
        for (i, t) in tiles.iter().enumerate() {
            let r = Rect::new(x + (i % 2) as f64 * (tw + 8.0), y + (i / 2) as f64 * (th + 8.0), tw, th);
            let page = t.page;
            let (hover, _) = ui.hit(id(&format!("panel.tile.{}", t.label)), r, Some(action(move |app: &mut App| {
                app.store.go(page);
                app.show_window();
            })));
            ui.p.fill_round(r, metrics::INNER_RADIUS, if hover { shade::HOVER } else { shade::CARD });
            ui.p.stroke_round(r, metrics::INNER_RADIUS, shade::LINE, 1.0);
            let mut ty = r.y + 10.0;
            ui.p.text(t.label, Typo::CAPTION, shade::TEXT2.alpha(fade), r.x + 10.0, ty);
            if hover {
                ui.p.symbol("chevron.right", 8.0, Weight::Semibold, shade::TEXT3, Point::new(r.max_x() - 14.0, ty + 7.0));
            }
            ty += line_height(Typo::CAPTION) + 4.0;
            let value_color = t.alert.map_or(shade::TEXT, severity_color).alpha(fade);
            fit_text(ui, &t.value, Typo::VALUE, value_color, Rect::new(r.x + 10.0, ty, r.w - 20.0, line_height(Typo::VALUE)));
            ty += line_height(Typo::VALUE) + 2.0;
            ui.p.text_in(&t.caption, Typo::CAPTION, shade::TEXT3.alpha(fade), Rect::new(r.x + 10.0, ty, r.w - 20.0, line_height(Typo::CAPTION)), Align::Left, Truncate::Tail);
            ty += line_height(Typo::CAPTION) + 6.0;
            let tone: Color = t.alert.map_or(status::GOOD, severity_color);
            sparkline(ui, &format!("panel.spark.{}", t.label), &t.trend, tone.alpha(fade), t.min_span, 40, Rect::new(r.x + 10.0, ty, r.w - 20.0, 18.0));
        }
        y += tiles.len().div_ceil(2) as f64 * (th + 8.0) - 8.0 + 12.0;

        // On the shortest screens the list gives way so the panel still fits.
        let rows = st.panel_rows;
        if rows > 0 {
            let list_h = rows as f64 * metrics::ROW_HEIGHT + (rows - 1) as f64;
            let h = 10.0 + metrics::CONTROL_HEIGHT + 8.0 + list_h + 10.0;
            let r = Rect::new(x, y, iw, h);
            if !ui.dry() {
                crate::ui::widgets::card_surface(ui, r, metrics::INNER_RADIUS);
            }
            ui.p.text_in("Top apps", Typo::HEADING, shade::TEXT, Rect::new(x + 10.0, y + 10.0, 120.0, metrics::CONTROL_HEIGHT), Align::Left, Truncate::Tail);
            let labels: Vec<String> = ["CPU", "Memory", "Power"].iter().map(|s| s.to_string()).collect();
            let metrics_list = [AppMetric::Cpu, AppMetric::Memory, AppMetric::Power];
            let sel = metrics_list.iter().position(|m| *m == st.panel_metric).unwrap_or(0);
            let sw = crate::ui::widgets::segments_width(ui, &labels);
            segments(ui, "panel.metric", x + iw - 10.0 - sw, y + 10.0, &labels, sel, true, |i| {
                let m = metrics_list[i];
                action(move |app: &mut App| app.store.panel_metric = m)
            });
            top_apps(app, ui, "panel.top", st.panel_metric, rows, true, 44.0, x + 10.0, y + 10.0 + metrics::CONTROL_HEIGHT + 8.0, iw - 20.0);
            y += h + 12.0;
        }

        let br = Rect::new(x, y, iw, metrics::CONTROL_HEIGHT);
        pill(ui, "panel.open", br, "Open Velm", false, true, Some(action(|app: &mut App| app.show_window())));
        y += metrics::CONTROL_HEIGHT + pad;
        y - y0
    };
    let content = ui.measure(|ui| draw(app, ui));
    let card = Rect::new(x0, y0, w, content);
    if !ui.dry() {
        // The shadow belongs to the panel's contents.
        for i in 0..8 {
            let spread = 2.0 + i as f64 * 2.0;
            ui.p.fill_round(card.offset(0.0, 6.0).inset(-spread, -spread), metrics::CARD_RADIUS + spread, Color::BLACK.alpha(0.05));
        }
        ui.p.fill_round(card, metrics::CARD_RADIUS, shade::BASE);
        ui.p.save();
        ui.p.clip_path(&Path::round(card, metrics::CARD_RADIUS));
        draw(app, ui);
        ui.p.restore();
        ui.p.stroke_round(card, metrics::CARD_RADIUS, shade::LINE_STRONG, 1.0);
    }
    y0 + content + PANEL_BOTTOM
}
