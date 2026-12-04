//! Every page of the window, and the sidebar.

pub mod apps;
pub mod background;
pub mod common;
pub mod cpu;
pub mod disk;
pub mod energy;
pub mod gallery;
pub mod gpu;
pub mod hardware;
pub mod lead;
pub mod memory;
pub mod past;
pub mod mole;
pub mod network;
pub mod overview;
pub mod power;
pub mod sensors;
pub mod settings;
pub mod sidebar;
pub mod specs;
pub mod text;
pub mod tools;

use crate::app::{App, SearchField};
use crate::ui::canvas::Surface;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::theme::{ds, metrics};
use velm_core::link::PageId as Page;

/// What pages keep between passes that is not part of the store.
#[derive(Default)]
pub struct PageState {
    pub apps: apps::AppsState,
    pub settings: settings::SettingsState,
    /// Small on/off view choices, by name: a group of sensors listed in full, and the like.
    pub flags: std::collections::HashSet<String>,
    /// What is keeping the Mac awake, read every few seconds while it is on show.
    pub blockers: crate::fetch::Fetch<Vec<velm_core::sleep::SleepBlocker>>,
    /// Each screen's facts for the Specs page, by name, read as the page opens.
    pub displays: Vec<(String, Vec<(String, String)>)>,
}

/// The page's content, its title block on top, within the page margin.
pub fn render_page(app: &mut App, ui: &mut Ui, bounds: Rect) -> f64 {
    if ui.dry() {
        FIELDS.with(|f| f.borrow_mut().clear());
    } else {
        let _mute = crate::ui::guides::mute();
        ui.p.fill_rect(bounds, ds::BACKGROUND_100);
    }
    if !app.store.has_data {
        crate::ui::widgets::quiet_row(ui, "Waiting for the first reading", bounds.mid_x() - 90.0, bounds.mid_y() - 16.0, 220.0);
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
        Page::Cpu => cpu::render(app, ui, x, y, w),
        Page::Memory => memory::render(app, ui, x, y, w),
        Page::Gpu => gpu::render(app, ui, x, y, w),
        Page::Disk => disk::render(app, ui, x, y, w),
        Page::Network => network::render(app, ui, x, y, w),
        Page::Battery => power::render(app, ui, x, y, w),
        Page::Energy => energy::render(app, ui, x, y, w),
        Page::Sensors => sensors::sensors(app, ui, x, y, w),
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

/// A search field at a rectangle of the page: Geist's input drawn there, its text a native field
/// placed inside it.
pub fn request_field(ui: &mut Ui, name: &'static str, r: Rect) {
    let text = crate::ui::widgets::input(ui, name, r, FOCUSED.with(|f| f.get()) == Some(name));
    if ui.dry() {
        FIELDS.with(|f| f.borrow_mut().insert(name, text));
    }
}

thread_local! {
    /// The field holding the keyboard, as last placed, so its input draws its focus ring.
    static FOCUSED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The fields a page can have: (name, placeholder, which field it is to the delegate).
const FIELD_KINDS: [(&str, &str, SearchField); 2] =
    [("apps.search", "Search", SearchField::AppsSearch), ("mole.filter", "Filter apps", SearchField::MoleFilter)];

/// Positions the native views a page uses, creating them the first time.
pub fn place_native(app: &mut App) {
    let wanted = FIELDS.with(|f| std::mem::take(&mut *f.borrow_mut()));
    for (name, placeholder, kind) in FIELD_KINDS {
        let rect = wanted.get(name).copied();
        let field = app.fields.entry(name).or_insert_with(|| crate::app::make_search_field(placeholder, kind)).clone();
        crate::app::style_search_field(&field, placeholder);
        crate::app::place_in_page(app, &field, rect);
        if name == "apps.search" && rect.is_some() && app.store.apps_requests.focus_search {
            app.store.apps_requests.focus_search = false;
            if let Some(w) = &app.window {
                w.window.makeFirstResponder(Some(&field));
            }
        }
    }
    // A field is being typed in when the window's field editor is working for it.
    let focused = app.window.as_ref().and_then(|w| w.window.firstResponder()).and_then(|r| {
        // Only the field editor, a text view, works for a field; anything else has no delegate.
        let text_view = objc2_foundation::NSObjectProtocol::isKindOfClass(&*r, <objc2_app_kit::NSTextView as objc2::ClassType>::class());
        if !text_view {
            return None;
        }
        let delegate: Option<objc2::rc::Retained<objc2::runtime::AnyObject>> = unsafe { objc2::msg_send![&*r, delegate] };
        let delegate = delegate?;
        FIELD_KINDS.iter().map(|k| k.0).find(|n| app.fields.get(n).is_some_and(|f| std::ptr::eq(&**f as *const _ as *const objc2::runtime::AnyObject, &*delegate)))
    });
    FOCUSED.with(|f| f.set(focused));
}

pub fn key(app: &mut App, surface: Surface, code: u16) -> bool {
    match surface {
        Surface::Sidebar | Surface::Overlay => sidebar::key(app, code),
        Surface::Page => match app.store.page {
            Page::Apps => apps::key(app, code),
            _ => sidebar::key(app, code),
        },
    }
}
