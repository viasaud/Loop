//! The left pane, which is the window itself: its gray is the window's ground, and the page's
//! panel sits inside it, inset (`settings::WINDOW_FRAME`). On it, every page in its group with
//! its live figure, and a card at the foot that says how the Mac is. One highlight marks the page
//! on show, and glides to a page clicked, stretching on its way: its leading edge leaves first and
//! the trailing edge follows.

use crate::kit::{flow_network};
use crate::app::App;
use crate::store::{page_symbol, page_title};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion;
use crate::ui::paint::Align;
use crate::ui::theme::{depth, icon, palette, role, severity_color, size, text};
use crate::ui::widgets::{icon_only_button, raised, state_mark, write, write_width};
use std::cell::Cell;
use velm_core::format as fmt;
use velm_core::insights::Severity;
use velm_core::link::PageId as Page;

/// The rows' inset from the pane's edges, and the card's.
const INSET: f64 = 8.0;
/// Clear of the window's close, minimise and zoom buttons.
const TOP: f64 = 44.0;
/// A page's row, and the step to the next.
const ROW: f64 = size::UNIT * 7.0;
/// From a row's leading edge: where its icon is centred and its name starts; and the room at
/// its trailing edge, where its figure ends.
const ICON_MID: f64 = 16.0;
const NAME_X: f64 = 32.0;
const PAD: f64 = 10.0;
/// A group's caps label: its line, the room under it, and the room over it after a group.
const HEAD_H: f64 = 16.0;
const HEAD_UNDER: f64 = 4.0;
const GROUP_GAP: f64 = 14.0;
/// The highlight's corner.
const RADIUS: f64 = 8.0;
/// The card at the foot: its height, padding, corner and its two lines.
const CARD_H: f64 = 56.0;
const CARD_PAD: f64 = 12.0;
const CARD_RADIUS: f64 = 12.0;
/// How long the highlight's leading and trailing edges take to reach a page clicked.
const LEAD: f64 = 0.18;
const TRAIL: f64 = 0.3;

/// A page's row: the group it starts, if any, and its live figure.
struct Item {
    head: Option<&'static str>,
    page: Page,
    value: String,
}

fn item(page: Page, value: String) -> Item {
    Item { head: None, page, value }
}

fn headed(head: &'static str, page: Page, value: String) -> Item {
    Item { head: Some(head), ..item(page, value) }
}

/// Every page this Mac has, in groups, each with its figure now.
fn items(app: &App) -> Vec<Item> {
    let store = &app.store;
    let s = &store.snapshot;
    let mut items = vec![
        headed("MONITOR", Page::Overview, String::new()),
        item(Page::Apps, String::new()),
        headed("HARDWARE", Page::Cpu, fmt::percent(s.cpu.total())),
        item(Page::Memory, fmt::percent(s.memory.used_fraction())),
    ];
    if s.gpu.available {
        items.push(item(Page::Gpu, fmt::percent(s.gpu.utilization)));
    }
    items.push(item(Page::Disk, s.disk.boot().map(|b| format!("{} free", fmt::storage(b.available))).unwrap_or_default()));
    items.push(item(Page::Network, flow_network(&s.network).0));
    if s.battery.present {
        items.push(item(Page::Battery, format!("{}%", s.battery.percent)));
    } else if let Some(p) = s.battery.system_power {
        items.push(item(Page::Battery, fmt::power(p)));
    }
    let hottest = s.sensors.hottest().map(|h| fmt::temperature(h.celsius, store.settings.fahrenheit));
    items.extend([
        item(Page::Sensors, hottest.unwrap_or_default()),
        item(Page::Specs, String::new()),
        headed("TOOLS", Page::Developer, String::new()),
        item(Page::Background, store.background_items.get().map_or(String::new(), |i| i.len().to_string())),
        item(Page::Mole, crate::pages::mole::freeable_text(&store.mole)),
        item(Page::Tweaks, String::new()),
    ]);
    items
}

thread_local! {
    /// Where the highlight was last sent, to tell which way it is going.
    static SENT: Cell<Option<f64>> = const { Cell::new(None) };
}

pub fn render(app: &mut App, ui: &mut Ui, bounds: Rect) -> f64 {
    if !ui.dry() {
        // The window's ground: the page's panel is drawn inside it, its own border dividing them.
        ui.p.fill_rect(bounds, palette::GRAY_2);
    }
    let (x, w) = (INSET, bounds.w - INSET * 2.0);
    let current = app.store.page;

    // Laid out first, so the highlight can be drawn under the rows.
    let mut heads = Vec::new();
    let mut rows = Vec::new();
    let mut y = TOP;
    for (i, it) in items(app).into_iter().enumerate() {
        if let Some(h) = it.head {
            if i > 0 {
                y += GROUP_GAP;
            }
            heads.push((h, y));
            y += HEAD_H + HEAD_UNDER;
        }
        rows.push((Rect::new(x, y, w, ROW), it.page, it.value));
        y += ROW;
    }
    // Settings just over the card, and kept clear of the pages when the window is short.
    let card = Rect::new(INSET, bounds.max_y() - INSET - CARD_H, w, CARD_H);
    let sy = (card.y - INSET - ROW).max(y + INSET);
    rows.push((Rect::new(x, sy, w, ROW), Page::Settings, String::new()));

    if let Some((r, ..)) = rows.iter().find(|(_, p, _)| *p == current) {
        highlight(ui, *r);
    }
    for (h, hy) in heads {
        head(ui, h, x, hy, w);
    }
    for (r, page, value) in &rows {
        row(ui, *r, *page, value, *page == current);
    }
    footer(app, ui, card);
    bounds.h
}

/// The one highlight, under the page on show: on its way there after a click, its leading edge
/// ahead of its trailing one.
fn highlight(ui: &mut Ui, r: Rect) {
    let down = SENT.with(|s| s.replace(Some(r.y))).is_some_and(|was| r.y > was);
    let key = id("sidebar.highlight");
    let (top_for, bottom_for) = if down { (TRAIL, LEAD) } else { (LEAD, TRAIL) };
    let top = ui.glide(motion::key(key, "top"), r.y, top_for);
    let bottom = ui.glide(motion::key(key, "bottom"), r.max_y(), bottom_for);
    raised(ui, Rect::new(r.x, top, r.w, bottom - top), RADIUS, palette::GRAY_5);
}

/// A group's name in small caps, and a hairline running on from it to the rows' end.
fn head(ui: &Ui, name: &str, x: f64, y: f64, w: f64) {
    let lx = x + ICON_MID - icon::SIZE / 2.0;
    let r = Rect::new(lx, y, w, HEAD_H);
    let tw = write(ui, text::META.ink(palette::GRAY_7), name, r, Align::Left);
    if !ui.dry() {
        let rx = lx + tw + size::GAP_QUARTER;
        ui.p.hline(rx, r.mid_y().round() + 0.5, x + w - PAD - rx, palette::GRAY_4);
    }
}

/// A page's row: its icon, its name and its figure. The page on show has its icon in the
/// accent and its name in full white; the others light under the pointer.
fn row(ui: &mut Ui, r: Rect, page: Page, value: &str, on_show: bool) {
    let go = action(move |app: &mut App| app.store.go(page));
    let (hover, pressed) = ui.hit(id(&format!("sidebar.{}", page.raw())), r, Some(go));
    if !on_show && !ui.dry() {
        if pressed {
            ui.p.fill_round(r, RADIUS, palette::GRAY_5);
        } else if hover {
            ui.p.fill_round(r, RADIUS, palette::GRAY_4);
        }
    }
    let name_ink = if on_show || hover { palette::GRAY_10 } else { palette::GRAY_9 };
    let icon_ink = if on_show { role::ACCENT } else { name_ink };
    ui.p.symbol(page_symbol(page), icon::SIZE, icon_ink, Point::new(r.x + ICON_MID, r.mid_y()));
    let room = r.w - NAME_X - PAD;
    let nw = write(ui, text::BODY.ink(name_ink), page_title(page), Rect::new(r.x + NAME_X, r.y, room, r.h), Align::Left);
    // The figure is its own piece of the row, cut before the name ever is.
    let fig = text::META.ink(if on_show { palette::GRAY_9 } else { palette::GRAY_8 });
    let vw = write_width(ui, fig, value).min(room - nw - size::GAP_QUARTER);
    if !value.is_empty() && vw > 0.0 {
        write(ui, fig, value, Rect::new(r.max_x() - PAD - vw, r.y, vw, r.h), Align::Right);
    }
}

/// The card at the foot, always in view: the Mac's state (which leads to what needs attention)
/// over its health score, and the button that pauses readings.
fn footer(app: &App, ui: &mut Ui, card: Rect) {
    let store = &app.store;
    let paused = store.paused;
    if !ui.dry() {
        ui.p.shadow_round(card, CARD_RADIUS, &depth::LIGHT_SHADOW);
        ui.p.fill_round(card, CARD_RADIUS, palette::GRAY_3);
        ui.p.stroke_round(card.inset(-0.5, -0.5), CARD_RADIUS + 0.5, palette::GRAY_4, 1.0);
    }
    // The state's icon on the rows' icon column, the words on their names' edge, and the button
    // ending where their figures end.
    let mid = card.mid_y();
    let at = Point::new(INSET + ICON_MID, mid);
    if paused {
        ui.p.symbol("stop.circle", icon::SIZE, palette::GRAY_8, at);
    } else {
        state_mark(ui, at, severity_color(store.health.severity), icon::SIZE);
    }
    let br = Rect::new(card.max_x() - CARD_PAD - size::TINY, mid - size::TINY / 2.0, size::TINY, size::TINY);
    let tx = INSET + NAME_X;
    let words = Rect::new(tx, card.y + CARD_PAD - 2.0, br.x - size::GAP_QUARTER - tx, CARD_H - CARD_PAD * 2.0 + 4.0);
    let worst = store.insights.iter().filter(|i| i.severity >= Severity::Warning).max_by_key(|i| i.severity).map(|i| (i.id.clone(), i.app_id.clone()));
    let open = action(move |app: &mut App| match &worst {
        Some((id, a)) => app.store.open_alert(id, a.as_deref()),
        None => app.store.go(Page::Overview),
    });
    ui.hit(id("sidebar.health"), words, Some(open));
    if !paused {
        ui.tip(&store.health.detail);
    }
    // The headline names the alert, or says there is none; the score has a line of its own.
    let headline = if paused { "Readings paused" } else { store.health.headline.split(" · ").next().unwrap_or_default() };
    let line = |i: f64| Rect::new(words.x, mid - 18.0 + i * 18.0, words.w, 18.0);
    write(ui, text::BODY.ink(palette::GRAY_10), headline, line(0.0), Align::Left);
    let score = if paused { "Press play to resume".to_string() } else { format!("Health score {}", store.health.score) };
    write(ui, text::META, &score, line(1.0), Align::Left);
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
    // What a key changes shows at once, the highlight too.
    app.sidebar_tweens.hold_still();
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
