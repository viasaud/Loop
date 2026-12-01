//! The window's sidebar: every page, with its live figure, and the Mac's state in one line.

use super::text::flow_network;
use crate::app::App;
use crate::store::page_symbol;
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{severity_color, shade, Typo};
use crate::ui::widgets::{dot, icon_pill, nav_head, nav_row, rule, NAV_ROW};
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
    let fahrenheit = store.settings.fahrenheit;
    // Alerts live on the Overview now: what is still going on is counted beside it.
    let ongoing = store.events.iter().filter(|e| e.is_open()).count();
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
    let page_row = |ui: &mut Ui, y: f64, page: Page, title: &str, value: &str, symbol: Option<&str>| {
        let r = Rect::new(x, y, w, NAV_ROW);
        nav_row(ui, &format!("sidebar.{}", page.raw()), r, symbol.unwrap_or(page_symbol(page)), title, value, current == page, action(move |app: &mut App| app.store.go(page)));
    };
    for (i, (head, page, value, symbol)) in rows.into_iter().enumerate() {
        if let Some(h) = head {
            if i > 0 {
                y += 16.0;
            }
            y += nav_head(ui, h, x, y);
        }
        page_row(ui, y, page, titles[i], &value, symbol);
        y += NAV_ROW + 1.0;
    }

    // The footer: the Mac's state in one line, always in view, with Settings just above it.
    let fy = bounds.max_y() - 44.0;
    let sy = (fy - 8.0 - NAV_ROW).max(y + 8.0);
    if !ui.dry() {
        ui.p.fill_rect(Rect::new(0.0, sy - 8.0, bounds.w - 1.0, bounds.max_y() - sy + 8.0), shade::SIDEBAR);
    }
    page_row(ui, sy, Page::Settings, store.title(Page::Settings), "", None);
    rule(ui, 0.0, fy, bounds.w - 1.0);
    let paused = app.store.paused;
    let dot_ink = if paused { shade::TEXT3 } else { severity_color(app.store.health.severity) };
    dot(ui, Point::new(17.0 + 8.0, fy + 22.0), Some(dot_ink));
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
    icon_pill(ui, "sidebar.pause", br, if paused { "play.fill" } else { "pause.fill" }, 9.0, Some(action(|app: &mut App| app.toggle_pause())));
    ui.tip(if paused { "Resume readings" } else { "Pause readings" });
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
