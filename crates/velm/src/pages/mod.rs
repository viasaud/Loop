//! Every page of the window, the sidebar, and the menu bar panel.

pub mod apps;
pub mod background;
pub mod common;
pub mod gallery;
pub mod hardware;
pub mod past;
pub mod mole;
pub mod overview;
pub mod popover;
pub mod power;
pub mod settings;
pub mod sidebar;
pub mod specs;
pub mod text;
pub mod tools;

use crate::app::App;
use crate::ui::canvas::Surface;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::theme::{metrics, shade};
use velm_core::link::PageId as Page;

/// What pages keep between passes that is not part of the store.
#[derive(Default)]
pub struct PageState {
    pub apps: apps::AppsState,
    pub settings: settings::SettingsState,
    /// Small on/off view choices, by name: a group of sensors listed in full, and the like.
    pub flags: std::collections::HashSet<String>,
    /// What is keeping the Mac awake, read every few seconds while it is on show.
    pub blockers: Option<Vec<velm_core::sleep::SleepBlocker>>,
    pub blockers_read: f64,
    pub blockers_reading: bool,
    /// Each screen's facts for the Specs page, by name, read as the page opens.
    pub displays: Vec<(String, Vec<(String, String)>)>,
}

/// The page's content, its title block on top, within the page margin.
pub fn render_page(app: &mut App, ui: &mut Ui, bounds: Rect) -> f64 {
    if ui.dry() {
        FIELDS.with(|f| f.borrow_mut().clear());
    } else {
        ui.p.fill_rect(bounds, shade::BASE);
    }
    if !app.store.has_data {
        crate::ui::widgets::quiet_row(ui, "Waiting for the first sample", bounds.mid_x() - 90.0, bounds.mid_y() - 16.0, 220.0);
        return bounds.h;
    }
    let m = metrics::PAGE_MARGIN;
    // Every page keeps the same leading edge, however wide the window.
    let w = (bounds.w - m * 2.0).min(1180.0 - m * 2.0);
    let x = m;
    let y = 26.0;
    if gallery::is_on() {
        return y + gallery::render(app, ui, x, y, w) + m;
    }
    let h = match app.store.page {
        Page::Overview => overview::render(app, ui, x, y, w),
        Page::Apps => apps::render(app, ui, x, y, w),
        Page::Cpu => hardware::cpu(app, ui, x, y, w),
        Page::Memory => hardware::memory(app, ui, x, y, w),
        Page::Gpu => hardware::gpu(app, ui, x, y, w),
        Page::Disk => hardware::disk(app, ui, x, y, w),
        Page::Network => hardware::network(app, ui, x, y, w),
        Page::Battery => power::render(app, ui, x, y, w),
        Page::Sensors => hardware::sensors(app, ui, x, y, w),
        Page::Specs => specs::render(app, ui, x, y, w),
        Page::Developer => tools::developer(app, ui, x, y, w),
        Page::Background => background::render(app, ui, x, y, w),
        Page::Mole => mole::render(app, ui, x, y, w),
        Page::Settings => settings::render(app, ui, x, y, w),
    };
    y + h + m
}

/// Called when the window moves to another page.
pub fn page_changed(app: &mut App) {
    match app.store.page {
        Page::Battery => app.store.refresh_sleep_log(false),
        Page::Background => app.store.refresh_background_items(false),
        Page::Mole => mole::refresh(app),
        Page::Specs => specs::refresh(app),
        _ => {}
    }
}

thread_local! {
    /// The native text fields the page asked for this pass, by name, where it wants them.
    static FIELDS: std::cell::RefCell<std::collections::HashMap<&'static str, Rect>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Asks for a native search field at a rectangle of the page.
pub fn request_field(ui: &Ui, name: &'static str, r: Rect) {
    if ui.dry() {
        FIELDS.with(|f| f.borrow_mut().insert(name, r));
    }
}

/// The fields a page can have: (name, placeholder, tag the delegate tells them apart by).
const FIELD_KINDS: [(&str, &str, isize); 2] = [("apps.search", "Search", 1), ("mole.filter", "Filter apps", 2)];

/// Positions the native views a page uses, creating them the first time.
pub fn place_native(app: &mut App) {
    let wanted = FIELDS.with(|f| std::mem::take(&mut *f.borrow_mut()));
    for (name, placeholder, tag) in FIELD_KINDS {
        let rect = wanted.get(name).copied();
        let field = app.fields.entry(name).or_insert_with(|| crate::app::make_search_field(placeholder, tag)).clone();
        crate::app::place_in_page(app, &field, rect);
        if name == "apps.search" && rect.is_some() && app.store.search_focus_pending {
            app.store.search_focus_pending = false;
            if let Some(w) = &app.window {
                w.makeFirstResponder(Some(&field));
            }
        }
    }
}

pub fn key(app: &mut App, surface: Surface, code: u16) -> bool {
    match surface {
        Surface::Sidebar => sidebar::key(app, code),
        Surface::Page => match app.store.page {
            Page::Apps => apps::key(app, code),
            _ => sidebar::key(app, code),
        },
        Surface::Panel => {
            if code == 53 {
                app.close_panel();
                true
            } else {
                false
            }
        }
    }
}
