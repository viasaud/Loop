//! Every page of the window. Each page lives in its own folder, lays out components from
//! `crate::kit`, and declares itself in one `Page` (see `page`); `ALL` lists them.

pub mod apps;
pub mod background;
pub mod cases;
pub mod cpu;
pub mod developer;
pub mod disk;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod overview;
pub mod page;
pub mod power;
pub mod sensors;
pub mod settings;
pub mod specs;
pub mod tweaks;

use crate::app::App;
use crate::ui::canvas::Surface;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, metrics};
use page::Page;
use loop_core::link::PageId;

/// Every page, in the sidebar's order. A new page is its folder, its line here, and its entry
/// in `PageId`.
pub const ALL: [&Page; 14] = [
    &overview::PAGE,
    &apps::PAGE,
    &cpu::PAGE,
    &memory::PAGE,
    &gpu::PAGE,
    &disk::PAGE,
    &network::PAGE,
    &power::PAGE,
    &sensors::PAGE,
    &specs::PAGE,
    &developer::PAGE,
    &background::PAGE,
    &tweaks::PAGE,
    &settings::PAGE,
];

/// The page `id` names.
pub fn page(id: PageId) -> &'static Page {
    ALL.iter().copied().find(|p| p.id == id).unwrap_or(ALL[0])
}

/// What pages keep between passes that is not part of the store.
#[derive(Default)]
pub struct PageState {
    pub apps: apps::AppsState,
    pub settings: settings::SettingsState,
    /// Small on/off view choices, by name: a group of sensors listed in full, and the like.
    pub flags: std::collections::HashSet<String>,
    pub power: power::PowerState,
    /// The sensor groups opened to list their sensors.
    pub sensors_open: std::collections::HashSet<loop_core::models::SensorGroup>,
    pub specs: specs::SpecsState,
    pub tweaks: tweaks::TweaksState,
}

/// The page's content, its title block on top, within the page margin.
pub fn render_page(app: &mut App, ui: &mut Ui, bounds: Rect) -> f64 {
    if ui.dry() {
        ui.state.fields.clear();
    } else {
        let _mute = crate::ui::guides::mute();
        ui.p.fill_rect(bounds, palette::GRAY_1);
    }
    if !app.store.has_data {
        crate::ui::widgets::write(ui, crate::ui::theme::text::MUTED, "Waiting for the first reading", Rect::new(bounds.mid_x() - 90.0, bounds.mid_y() - 16.0, 220.0, crate::kit::CARD_ROW), crate::ui::paint::Align::Left);
        return bounds.h;
    }
    let m = metrics::PAGE_MARGIN;
    let w = bounds.w - m * 2.0;
    let x = m;
    let y = 26.0;
    let h = (page(app.store.page).render)(app, ui, x, y, w);
    y + h + m
}

/// Called when the window moves to another page.
pub fn page_changed(app: &mut App) {
    (page(app.store.page).opened)(app);
}

/// A search field at a rectangle of the page: Geist's input drawn there, its text a native field
/// placed inside it.
pub fn request_field(ui: &mut Ui, name: &'static str, r: Rect) {
    let text = crate::ui::widgets::input(ui, name, r, ui.state.focused_field == Some(name));
    if ui.dry() {
        ui.state.fields.insert(name, text);
    }
}

/// The fields the pages can have: (name, placeholder, which field it is to the delegate).
fn field_kinds() -> impl Iterator<Item = &'static page::Field> {
    ALL.iter().flat_map(|p| p.fields)
}

/// Positions the native views a page uses, creating them the first time.
pub fn place_native(app: &mut App) {
    let wanted = std::mem::take(&mut app.views.fields);
    for &(name, placeholder, kind) in field_kinds() {
        let rect = wanted.get(name).copied();
        let field = app.fields.entry(name).or_insert_with(|| crate::app::make_search_field(placeholder, kind)).clone();
        crate::app::style_search_field(&field, placeholder);
        crate::app::place_in_page(app, &field, rect);
        if name == "apps.search" && rect.is_some() && app.store.apps.requests.focus_search {
            app.store.apps.requests.focus_search = false;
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
        field_kinds().map(|k| k.0).find(|n| app.fields.get(n).is_some_and(|f| std::ptr::eq(&**f as *const _ as *const objc2::runtime::AnyObject, &*delegate)))
    });
    app.views.focused_field = focused;
}

pub fn key(app: &mut App, surface: Surface, code: u16) -> bool {
    match surface {
        Surface::Sidebar | Surface::Overlay => crate::app::sidebar::key(app, code),
        Surface::Page => (page(app.store.page).key)(app, code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_listed_once_in_the_sidebar_order() {
        let ids: Vec<PageId> = ALL.iter().map(|p| p.id).collect();
        assert_eq!(ids, PageId::ALL.to_vec());
    }
}
