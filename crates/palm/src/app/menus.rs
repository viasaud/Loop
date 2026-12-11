//! macOS's own menus: the main menu bar and the menu bar item's menu. Menus inside the window are
//! Geist's, drawn by Palm (`overlay`).
//!
//! Items in the main menu call the delegate's selectors. The menu bar item's menu is built on the
//! fly: its items carry an `Action` instead, kept here under the item's tag until the next menu
//! replaces them, as only one is ever open.

use super::delegate::with_delegate;
use super::{post, run_free, App};
use crate::pages::page::Group;
use crate::store::{page_symbol, page_title};
use crate::toggles::Toggle;
use crate::ui::ctx::Action;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{ns_string, MainThreadMarker, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use palm_core::link::PageId as Page;

thread_local! {
    static MENU_ACTIONS: RefCell<HashMap<isize, Action>> = RefCell::new(HashMap::new());
    static NEXT_TAG: Cell<isize> = const { Cell::new(1000) };
    /// The tags below this belong to the main menu, whose actions stay for good.
    static KEPT_BELOW: Cell<isize> = const { Cell::new(0) };
}

/// The pause item's title, which says what choosing it would do.
pub(super) fn pause_title(paused: bool) -> &'static str {
    if paused { "Resume Monitoring" } else { "Pause Monitoring" }
}

/// A View menu item's tag, which names its page.
fn page_tag(p: Page) -> isize {
    Page::ALL.iter().position(|x| *x == p).unwrap_or(0) as isize + 1
}

pub(super) fn page_from_tag(t: isize) -> Option<Page> {
    Page::ALL.get((t - 1).max(0) as usize).copied()
}

/// Remembers an action for a menu item, which calls back through the delegate.
pub fn menu_item(title: &str, action: Option<Action>) -> Retained<NSMenuItem> {
    let mtm = super::mtm();
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(sel!(menuAction:)), ns_string!(""))
    };
    if let Some(a) = action {
        let tag = NEXT_TAG.with(|t| t.replace(t.get() + 1));
        MENU_ACTIONS.with(|m| m.borrow_mut().insert(tag, a));
        item.setTag(tag);
        with_delegate(|d| unsafe { item.setTarget(Some(d)) });
    } else {
        item.setEnabled(false);
        unsafe { item.setAction(None) };
    }
    item
}

/// Runs the action remembered for a menu item's tag, then brings what is on show up to date.
pub(super) fn run_menu_action(tag: isize) {
    if let Some(a) = MENU_ACTIONS.with(|m| m.borrow().get(&tag).cloned()) {
        post(move |app| {
            a(app);
            app.refresh();
        });
    }
}

/// A new, empty menu for `menu_item`s.
fn new_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu
}

impl App {
    /// The menu bar item's menu, shown flush under it.
    pub(super) fn show_status_menu(&mut self) {
        let mtm = self.mtm;
        // Only one menu is ever open, so the actions remembered for the last one are let go, once:
        // its "more" submenu is built after the toggles, whose actions must stay.
        MENU_ACTIONS.with(|m| m.borrow_mut().retain(|tag, _| *tag < KEPT_BELOW.get()));
        let menu = new_menu(mtm);
        // The toggles first, the actions then the switches, which show a checkmark while on.
        let (switches, actions): (Vec<Toggle>, Vec<Toggle>) = self.store.settings.toggles.menu().into_iter().partition(|t| t.is_switch());
        let has_toggles = !(actions.is_empty() && switches.is_empty());
        for group in [actions, switches] {
            for t in &group {
                let item = menu_item(t.title(), Some(Rc::new({
                    let t = *t;
                    move |app: &mut App| t.run(&app.store.toggles_seen)
                })));
                if t.state(&self.store.toggles_seen) == Some(true) {
                    item.setState(NSControlStateValueOn);
                }
                menu.addItem(&item);
            }
            if !group.is_empty() {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
        }
        // Palm's own items: under one "more" item when toggles lead the menu, else the menu itself.
        let rest = if has_toggles { new_menu(mtm) } else { menu.clone() };
        let add = |title: &str, action: Option<Action>| rest.addItem(&menu_item(title, action));
        add("Open Palm", Some(Rc::new(|app: &mut App| app.show_window())));
        rest.addItem(&NSMenuItem::separatorItem(mtm));
        add(pause_title(self.store.paused), Some(Rc::new(|app: &mut App| app.toggle_pause())));
        add("Settings", Some(Rc::new(|app: &mut App| app.show_page(Page::Settings))));
        rest.addItem(&NSMenuItem::separatorItem(mtm));
        add(&format!("Palm {}", palm_core::VERSION), None);
        add("Quit Palm", Some(Rc::new(|app: &mut App| app.quit())));
        if has_toggles {
            // The More item is three dots alone, as menu bar apps title it: an item with only an
            // image and no title drew empty. The midline dots say "more", not cut-off text.
            let more = NSMenuItem::new(mtm);
            more.setTitle(&NSString::from_str("\u{22EF}"));
            more.setSubmenu(Some(&rest));
            menu.addItem(&more);
        }
        let Some(item) = self.status_item.clone() else { return };
        // Shown as the item's own menu, so it sits flush under the menu bar with the item lit.
        run_free(move || {
            item.setMenu(Some(&menu));
            if let Some(b) = item.button(super::mtm()) {
                unsafe { b.performClick(None) };
            }
            item.setMenu(None);
        });
    }

    /// The main menu bar: Palm, File, Edit, View, Window and Help.
    pub(super) fn build_menu(&self) {
        let mtm = self.mtm;
        let ns_app = NSApplication::sharedApplication(mtm);
        let main = NSMenu::new(mtm);
        let command_option = NSEventModifierFlags::Command | NSEventModifierFlags::Option;
        let add = |menu: &NSMenu, title: &str, action: Option<Sel>, key: &str| -> Retained<NSMenuItem> {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), action, &NSString::from_str(key))
            };
            menu.addItem(&item);
            item
        };
        let targeted = |menu: &NSMenu, title: &str, action: Sel, key: &str| -> Retained<NSMenuItem> {
            let item = add(menu, title, Some(action), key);
            with_delegate(|d| unsafe { item.setTarget(Some(d)) });
            item
        };
        // A menu in the menu bar, filled in after.
        let sub = |title: &str| -> Retained<NSMenu> {
            let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(title));
            item.setSubmenu(Some(&menu));
            main.addItem(&item);
            menu
        };
        let separator = |menu: &NSMenu| menu.addItem(&NSMenuItem::separatorItem(mtm));

        let app_menu = sub("Palm");
        acting(&app_menu, "About Palm", Rc::new(show_about), "");
        separator(&app_menu);
        acting(&app_menu, "Settings", Rc::new(|app: &mut App| app.show_page(Page::Settings)), ",");
        separator(&app_menu);
        let services = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Services"));
        add(&app_menu, "Services", None, "").setSubmenu(Some(&services));
        ns_app.setServicesMenu(Some(&services));
        separator(&app_menu);
        add(&app_menu, "Hide Palm", Some(sel!(hide:)), "h");
        add(&app_menu, "Hide Others", Some(sel!(hideOtherApplications:)), "h").setKeyEquivalentModifierMask(command_option);
        add(&app_menu, "Show All", Some(sel!(unhideAllApplications:)), "");
        separator(&app_menu);
        // ⌘Q closes the window and takes Palm out of the Dock, leaving the menu bar item running,
        // as the item is what Palm is; quitting for good takes ⌥⌘Q or the item's menu.
        acting(&app_menu, "Close Palm", Rc::new(|app: &mut App| app.close_window()), "q");
        add(&app_menu, "Quit Palm", Some(sel!(terminate:)), "q").setKeyEquivalentModifierMask(command_option);

        add(&sub("File"), "Close Window", Some(sel!(performClose:)), "w");

        let edit = sub("Edit");
        add(&edit, "Undo", Some(sel!(undo:)), "z");
        add(&edit, "Redo", Some(sel!(redo:)), "z").setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
        separator(&edit);
        for (title, action, key) in [("Cut", sel!(cut:), "x"), ("Copy", sel!(copy:), "c"), ("Paste", sel!(paste:), "v"), ("Select All", sel!(selectAll:), "a")] {
            add(&edit, title, Some(action), key);
        }
        separator(&edit);
        acting(&edit, "Find", Rc::new(find_app), "f");

        let view = sub("View");
        // ⌘1 to ⌘9 for the monitor and hardware pages, ⌥⌘1 to ⌥⌘4 for the tools.
        let monitors = menu_pages(&[Group::Monitor, Group::Hardware]);
        let tools = menu_pages(&[Group::Tools]);
        for (pages, option) in [(&monitors[..], false), (&tools[..], true)] {
            if option {
                separator(&view);
            }
            for (i, p) in pages.iter().enumerate() {
                let item = targeted(&view, page_title(*p), sel!(showPage:), &format!("{}", i + 1));
                if option {
                    item.setKeyEquivalentModifierMask(command_option);
                }
                mark_page(&item, *p);
            }
        }
        separator(&view);
        // Not ⌘P: everywhere else on a Mac that prints.
        targeted(&view, pause_title(false), sel!(togglePause:), "p").setKeyEquivalentModifierMask(command_option);

        let window_menu = sub("Window");
        add(&window_menu, "Minimize", Some(sel!(performMiniaturize:)), "m");
        add(&window_menu, "Zoom", Some(sel!(performZoom:)), "");
        separator(&window_menu);
        acting(&window_menu, "Palm", Rc::new(|app: &mut App| app.show_window()), "0");
        separator(&window_menu);
        add(&window_menu, "Bring All to Front", Some(sel!(arrangeInFront:)), "");
        ns_app.setWindowsMenu(Some(&window_menu));

        // A Help menu gives every Mac app its menu search field.
        let help = sub("Help");
        acting(&help, "Filtering Apps", Rc::new(show_help), "");
        ns_app.setHelpMenu(Some(&help));

        ns_app.setMainMenu(Some(&main));
        KEPT_BELOW.set(NEXT_TAG.get());
    }
}

/// A main menu item that runs an action, as the status menu's do.
fn acting(menu: &NSMenu, title: &str, action: Action, key: &str) {
    let item = menu_item(title, Some(action));
    item.setKeyEquivalent(&NSString::from_str(key));
    menu.addItem(&item);
}

fn show_about(app: &mut App) {
    let ns_app = NSApplication::sharedApplication(app.mtm);
    #[allow(deprecated, reason = "the replacement `activate` is only polite, and Palm must come forward")]
    ns_app.activateIgnoringOtherApps(true);
    ns_app.orderFrontStandardAboutPanel(None);
}

fn find_app(app: &mut App) {
    app.show_page(Page::Apps);
    app.store.apps.requests.focus_search = true;
    crate::pages::place_native(app);
}

fn show_help(app: &mut App) {
    app.store.apps.show_filter_help = true;
    app.show_page(Page::Apps);
}

/// The pages of `groups` that the View menu lists, in order.
fn menu_pages(groups: &[Group]) -> Vec<Page> {
    crate::pages::ALL.iter().filter(|p| p.in_menu && groups.contains(&p.group)).map(|p| p.id).collect()
}

/// Gives a View menu item its page's tag and icon.
fn mark_page(item: &NSMenuItem, page: Page) {
    item.setTag(page_tag(page));
    if let Some(img) = crate::ui::icons::template(page_symbol(page), crate::ui::theme::icon::SIZE) {
        item.setImage(Some(&img));
    }
}
