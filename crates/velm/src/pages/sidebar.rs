//! The window's sidebar: every page, with its live figure, and the Mac's state in one line.

use super::text::flow_network;
use crate::app::App;
use crate::store::page_symbol;
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{metrics, severity_color, shade, Typo, Weight};
use crate::ui::widgets::{row_button, rule};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::insights::Severity;

pub fn render(app: &mut App, ui: &mut Ui, bounds: Rect) -> f64 {
    if !ui.dry() {
        ui.p.fill_rect(bounds, shade::SIDEBAR);
        ui.p.vline(bounds.max_x() - 1.0, bounds.y, bounds.h, shade::LINE);
    }
    let store = &app.store;
    let s = &store.snapshot;
    let x = 8.0;
    let w = bounds.w - 16.0 - 1.0;
    // Clear of the window's close, minimise and zoom buttons.
    let mut y = 44.0;
    let header = |ui: &mut Ui, title: &str, y: &mut f64, first: bool| {
        if !first {
            *y += 16.0;
        }
        ui.p.text(title, Typo::CAPTION_STRONG, shade::TEXT3, x + 9.0, *y);
        *y += line_height(Typo::CAPTION_STRONG) + 5.0;
    };
    let fahrenheit = store.settings.fahrenheit;
    // Alerts live on the Overview now: what is still going on is counted beside it.
    let ongoing = store.events.iter().filter(|e| e.resolved.is_none()).count();
    let alerts = if ongoing > 0 { super::text::plural(ongoing, "alert") } else { String::new() };
    let mut rows: Vec<(Option<&str>, Page, String, Option<&str>)> = vec![
        (Some("Monitor"), Page::Overview, alerts, None),
        (None, Page::Apps, String::new(), None),
        (Some("Hardware"), Page::Cpu, fmt::percent(s.cpu.total()), None),
        (None, Page::Memory, fmt::percent(s.memory.used_fraction()), None),
    ];
    if s.gpu.available {
        rows.push((None, Page::Gpu, fmt::percent(s.gpu.utilization), None));
    }
    rows.push((None, Page::Disk, s.disk.boot().map(|b| format!("{} free", fmt::storage(b.available))).unwrap_or_default(), None));
    rows.push((None, Page::Network, flow_network(&s.network).0, None));
    if s.battery.present {
        rows.push((None, Page::Battery, format!("{}%", s.battery.percent), Some("minus.plus.batteryblock")));
    } else if let Some(p) = s.battery.system_power {
        rows.push((None, Page::Battery, fmt::power(p), Some("powermeter")));
    }
    rows.push((None, Page::Sensors, s.sensors.hottest().map(|h| fmt::temperature(h.celsius, fahrenheit)).unwrap_or_default(), None));
    rows.push((None, Page::Specs, String::new(), None));
    rows.push((Some("Tools"), Page::Developer, String::new(), None));
    rows.push((None, Page::Background, String::new(), None));
    rows.push((None, Page::Mole, String::new(), None));

    let current = store.page;
    let titles: Vec<&'static str> = rows.iter().map(|r| store.title(r.1)).collect();
    let page_row = |ui: &mut Ui, r: Rect, page: Page, title: &str, value: &str, symbol: Option<&str>| {
        let selected = current == page;
        if selected {
            ui.p.fill_round(r, metrics::CONTROL_RADIUS, shade::SELECTED);
        }
        row_button(ui, &format!("sidebar.{}", page.raw()), r, metrics::CONTROL_RADIUS, shade::ROW_PRESSED, Some(action(move |app: &mut App| app.store.go(page))));
        ui.p.symbol(symbol.unwrap_or(page_symbol(page)), 12.0, Weight::Regular, if selected { shade::TEXT } else { shade::TEXT2 }, Point::new(r.x + 9.0 + 8.0, r.mid_y()));
        let vw = if value.is_empty() { 0.0 } else { ui.p.text_width(value, Typo::CAPTION) };
        ui.p.text_in(title, Typo::ROW, shade::TEXT, Rect::new(r.x + 9.0 + 24.0, r.y, r.w - 42.0 - vw - 6.0, r.h), Align::Left, Truncate::Tail);
        if !value.is_empty() {
            ui.p.text_in(value, Typo::CAPTION, shade::TEXT2, Rect::new(r.max_x() - 9.0 - vw, r.y, vw, r.h), Align::Right, Truncate::Tail);
        }
    };
    for (i, (head, page, value, symbol)) in rows.into_iter().enumerate() {
        if let Some(h) = head {
            header(ui, h, &mut y, i == 0);
        }
        page_row(ui, Rect::new(x, y, w, 28.0), page, titles[i], &value, symbol);
        y += 29.0;
    }

    // The footer: the Mac's state in one line, always in view, with Settings just above it.
    let fy = bounds.max_y() - 44.0;
    let sy = (fy - 8.0 - 28.0).max(y + 8.0);
    if !ui.dry() {
        ui.p.fill_rect(Rect::new(0.0, sy - 8.0, bounds.w - 1.0, bounds.max_y() - sy + 8.0), shade::SIDEBAR);
    }
    page_row(ui, Rect::new(x, sy, w, 28.0), Page::Settings, store.title(Page::Settings), "", None);
    rule(ui, 0.0, fy, bounds.w - 1.0);
    let paused = app.store.paused;
    let dot = if paused { shade::TEXT3 } else { severity_color(app.store.health.severity) };
    ui.p.circle(Point::new(17.0 + 8.0, fy + 22.0), 3.0, dot);
    let headline = if paused { "Readings paused".to_string() } else { app.store.health.headline.clone() };
    let hr = Rect::new(17.0 + 24.0, fy + 8.0, bounds.w - 17.0 * 2.0 - 24.0 - 30.0, 28.0);
    let worst = app.store.insights.iter().filter(|i| i.severity >= Severity::Warning).max_by_key(|i| i.severity).map(|i| (i.id.clone(), i.app_id.clone()));
    ui.hit(
        crate::ui::ctx::id("sidebar.health"),
        hr,
        Some(action(move |app: &mut App| match &worst {
            Some((id, a)) => app.store.open_alert(id, a.as_deref()),
            None => app.store.go(Page::Overview),
        })),
    );
    if !paused {
        let detail = app.store.health.detail.clone();
        ui.tip(&detail);
    }
    ui.p.text_in(&headline, Typo::BODY_STRONG, shade::TEXT, hr, Align::Left, Truncate::Tail);
    let br = Rect::new(bounds.w - 17.0 - 22.0, fy + 11.0, 22.0, 22.0);
    let (hover, pressed) = ui.hit(crate::ui::ctx::id("sidebar.pause"), br.inset(-4.0, -4.0), Some(action(|app: &mut App| app.toggle_pause())));
    ui.tip(if paused { "Resume readings" } else { "Pause readings" });
    let br = if pressed { br.inset(0.5, 0.5) } else { br };
    ui.p.fill_round(br, metrics::CHIP_RADIUS, shade::RAISED);
    ui.p.stroke_round(br, metrics::CHIP_RADIUS, shade::LINE, 1.0);
    ui.p.symbol(if paused { "play.fill" } else { "pause.fill" }, 9.0, Weight::Semibold, if hover { shade::TEXT } else { shade::TEXT2 }, Point::new(br.mid_x(), br.mid_y()));
    bounds.h
}

/// Up and down walk the pages from the keyboard, instantly.
pub fn key(app: &mut App, code: u16) -> bool {
    let offset: i32 = match code {
        125 => 1,
        126 => -1,
        _ => return false,
    };
    let pages = app.store.available_pages();
    match pages.iter().position(|p| *p == app.store.page) {
        Some(i) => {
            let next = (i as i32 + offset).clamp(0, pages.len() as i32 - 1) as usize;
            app.store.go(pages[next]);
        }
        None => {
            if let Some(f) = pages.first() {
                app.store.go(*f);
            }
        }
    }
    app.refresh();
    true
}
