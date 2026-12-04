//! The window's sidebar: every page, with its live figure, and the Mac's state in one line.

use super::text::flow_network;
use crate::app::App;
use crate::store::page_symbol;
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{ds, icon, severity_color, size, Typo};
use crate::ui::widgets::{icon_only_button, state_mark, nav_head, nav_row, rule, NAV_ICON_MID, NAV_PAD, NAV_ROW, NAV_TEXT_X};
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::insights::Severity;

/// A page's row: the heading over it when it starts a group, its live figure, and a symbol to
/// use in place of its own.
struct Item {
    head: Option<&'static str>,
    page: Page,
    value: String,
    symbol: Option<&'static str>,
}

fn item(page: Page, value: String) -> Item {
    Item { head: None, page, value, symbol: None }
}

fn headed(head: &'static str, page: Page, value: String) -> Item {
    Item { head: Some(head), ..item(page, value) }
}

/// Every page this Mac has, in groups, each with its figure now.
fn items(app: &App) -> Vec<Item> {
    let store = &app.store;
    let s = &store.snapshot;
    // Alerts live on the Overview now: what is still going on is counted beside it.
    let ongoing = store.events.iter().filter(|e| e.is_open()).count();
    let alerts = if ongoing > 0 { super::text::plural(ongoing, "alert") } else { String::new() };
    let mut items = vec![
        headed("Monitor", Page::Overview, alerts),
        item(Page::Apps, String::new()),
        item(Page::Energy, String::new()),
        headed("Hardware", Page::Cpu, fmt::percent(s.cpu.total())),
        item(Page::Memory, fmt::percent(s.memory.used_fraction())),
    ];
    if s.gpu.available {
        items.push(item(Page::Gpu, fmt::percent(s.gpu.utilization)));
    }
    items.push(item(Page::Disk, s.disk.boot().map(|b| format!("{} free", fmt::storage(b.available))).unwrap_or_default()));
    items.push(item(Page::Network, flow_network(&s.network).0));
    if s.battery.present {
        items.push(Item { symbol: Some("minus.plus.batteryblock"), ..item(Page::Battery, format!("{}%", s.battery.percent)) });
    } else if let Some(p) = s.battery.system_power {
        items.push(Item { symbol: Some("powermeter"), ..item(Page::Battery, fmt::power(p)) });
    }
    let hottest = s.sensors.hottest().map(|h| fmt::temperature(h.celsius, store.settings.fahrenheit));
    items.extend([
        item(Page::Sensors, hottest.unwrap_or_default()),
        item(Page::Specs, String::new()),
        headed("Tools", Page::Developer, String::new()),
        item(Page::Background, String::new()),
        item(Page::Mole, String::new()),
    ]);
    items
}

/// The rows' inset from the sidebar's edges.
const ROW_X: f64 = 8.0;

pub fn render(app: &mut App, ui: &mut Ui, bounds: Rect) -> f64 {
    if !ui.dry() {
        // Geist's secondary background, which runs on around the page's panel as the window's
        // frame (`app::PAGE_INSET`): the panel's own border divides them.
        ui.p.fill_rect(bounds, ds::BACKGROUND_200);
    }
    let store = &app.store;
    let x = ROW_X;
    let w = bounds.w - ROW_X * 2.0;
    let current = store.page;
    let page_row = |ui: &mut Ui, y: f64, page: Page, value: &str, symbol: Option<&str>| {
        let r = Rect::new(x, y, w, NAV_ROW);
        nav_row(ui, &format!("sidebar.{}", page.raw()), r, symbol.unwrap_or(page_symbol(page)), store.title(page), value, current == page, action(move |app: &mut App| app.store.go(page)));
    };
    // Clear of the window's close, minimise and zoom buttons.
    let mut y = 44.0;
    for (i, it) in items(app).into_iter().enumerate() {
        if let Some(h) = it.head {
            if i > 0 {
                y += size::GAP_HALF;
            }
            y += nav_head(ui, h, x, y);
        }
        page_row(ui, y, it.page, &it.value, it.symbol);
        y += NAV_ROW;
    }

    // Settings just above the footer, and kept in view over the pages when the window is short.
    let fy = bounds.max_y() - 44.0;
    let sy = (fy - 8.0 - NAV_ROW).max(y + 8.0);
    if !ui.dry() {
        ui.p.fill_rect(Rect::new(0.0, sy - 8.0, bounds.w, bounds.max_y() - sy + 8.0), ds::BACKGROUND_200);
    }
    page_row(ui, sy, Page::Settings, "", None);
    footer(app, ui, bounds, fy);
    bounds.h
}

/// The footer: the Mac's state in one line, always in view, which leads to what needs
/// attention, and the button that pauses readings.
fn footer(app: &App, ui: &mut Ui, bounds: Rect, fy: f64) {
    let store = &app.store;
    let paused = store.paused;
    rule(ui, 0.0, fy, bounds.w);
    // On the rows' grid: the state's icon centred under their icons, the words on their names'
    // edge, the button ending where their figures end. The icon says the state in its colour and
    // its shape: a check while all is well, a warning sign while an alert is open, a stop while
    // readings are paused.
    let (icon_mid, name_x, right) = (ROW_X + NAV_ICON_MID, ROW_X + NAV_TEXT_X, bounds.w - ROW_X - NAV_PAD);
    let at = Point::new(icon_mid, fy + 22.0);
    if paused {
        ui.p.symbol("stop.circle", icon::SIZE, ds::GRAY_700, at);
    } else {
        state_mark(ui, at, severity_color(store.health.severity), icon::SIZE);
    }
    let br = Rect::new(right - size::TINY, fy + 22.0 - size::TINY / 2.0, size::TINY, size::TINY);
    let hr = Rect::new(name_x, fy + 8.0, br.x - 8.0 - name_x, 28.0);
    let worst = store.insights.iter().filter(|i| i.severity >= Severity::Warning).max_by_key(|i| i.severity).map(|i| (i.id.clone(), i.app_id.clone()));
    let open = action(move |app: &mut App| match &worst {
        Some((id, a)) => app.store.open_alert(id, a.as_deref()),
        None => app.store.go(Page::Overview),
    });
    ui.hit(crate::ui::ctx::id("sidebar.health"), hr, Some(open));
    if !paused {
        ui.tip(&store.health.detail);
    }
    let headline = if paused { "Readings paused" } else { store.health.headline.as_str() };
    ui.p.text_in(headline, Typo::LABEL_14.strong(), ds::GRAY_1000, hr, Align::Left, Truncate::Tail);
    icon_only_button(ui, "sidebar.pause", br, if paused { "play.fill" } else { "pause.fill" }, Some(action(|app: &mut App| app.toggle_pause())));
    ui.tip(if paused { "Resume monitoring" } else { "Pause monitoring" });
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
