//! Menus: the main menu bar, the menu bar item's menu, and pop-up menus from the pages.
//!
//! Items in the main menu call the delegate's selectors. Items Velm builds on the fly carry an
//! `Action` instead, kept here under the item's tag until the next menu replaces them: only one
//! such menu is ever open.

use super::delegate::with_delegate;
use super::{post, run_free, App};
use crate::store::{page_symbol, page_title};
use crate::ui::ctx::Action;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{ns_string, MainThreadMarker, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use velm_core::link::PageId as Page;

thread_local! {
    static MENU_ACTIONS: RefCell<HashMap<isize, Action>> = RefCell::new(HashMap::new());
    static NEXT_TAG: Cell<isize> = const { Cell::new(1000) };
}

/// The pause item's title, which says what choosing it would do.
pub(super) fn pause_title(paused: bool) -> &'static str {
    if paused { "Resume Readings" } else { "Pause Readings" }
}

/// A View menu item's tag, which names its page.
fn page_tag(p: Page) -> isize {
    Page::ALL.iter().position(|x| *x == p).unwrap_or(0) as isize + 1
}

pub(super) fn page_from_tag(t: isize) -> Option<Page> {
    Page::ALL.get((t - 1).max(0) as usize).copied()
}

/// Remembers an action for a menu item, which calls back through the delegate.
pub fn menu_item(title: &str, enabled: bool, action: Option<Action>) -> Retained<NSMenuItem> {
    let mtm = MainThreadMarker::new().unwrap();
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(sel!(menuAction:)), ns_string!(""))
    };
    if let Some(a) = action.filter(|_| enabled) {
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

/// A new, empty menu for `menu_item`s. Only one menu is ever open, so the actions remembered for
/// the last one are let go.
fn new_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    MENU_ACTIONS.with(|m| m.borrow_mut().clear());
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu
}

/// Pops up a menu of (title, action) entries at the pointer. An empty title is a separator.
pub fn popup_menu(entries: Vec<(String, Option<Action>)>) {
    let mtm = MainThreadMarker::new().unwrap();
    let menu = new_menu(mtm);
    for (title, action) in entries {
        if title.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        } else {
            let enabled = action.is_some();
            menu.addItem(&menu_item(&title, enabled, action));
        }
    }
    let at = NSEvent::mouseLocation();
    // Shown with the app free, so the views still draw while the menu runs.
    run_free(move || {
        menu.popUpMenuPositioningItem_atLocation_inView(None, at, None);
    });
}

impl App {
    /// The menu bar item's menu, shown flush under it.
    pub(super) fn show_status_menu(&mut self) {
        use velm_core::mole::Task;
        let mtm = self.mtm;
        let menu = new_menu(mtm);
        let add = |title: &str, action: Option<Action>| menu.addItem(&menu_item(title, action.is_some(), action));
        add("Open Velm", Some(Rc::new(|app: &mut App| app.show_window())));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        for t in [Task::Clean, Task::Optimize] {
            let (title, enabled) = crate::pages::mole::menu_title(self, t);
            add(&title, enabled.then(|| Rc::new(move |app: &mut App| crate::pages::mole::run_from_menu(app, t)) as Action));
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(pause_title(self.store.paused), Some(Rc::new(|app: &mut App| app.toggle_pause())));
        add("Settings", Some(Rc::new(|app: &mut App| app.show_page(Page::Settings))));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&format!("Velm {}", velm_core::VERSION), None);
        add("Quit Velm", Some(Rc::new(|app: &mut App| app.quit())));
        let Some(item) = self.status_item.clone() else { return };
        // Shown as the item's own menu, so it sits flush under the menu bar with the item lit.
        run_free(move || {
            item.setMenu(Some(&menu));
            if let Some(b) = item.button(MainThreadMarker::new().unwrap()) {
                unsafe { b.performClick(None) };
            }
            item.setMenu(None);
        });
    }

    /// The main menu bar: Velm, File, Edit, View, Window and Help.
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

        let app_menu = sub("Velm");
        targeted(&app_menu, "About Velm", sel!(showAbout:), "");
        separator(&app_menu);
        targeted(&app_menu, "Settings", sel!(showSettings:), ",");
        separator(&app_menu);
        let services = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Services"));
        add(&app_menu, "Services", None, "").setSubmenu(Some(&services));
        ns_app.setServicesMenu(Some(&services));
        separator(&app_menu);
        add(&app_menu, "Hide Velm", Some(sel!(hide:)), "h");
        add(&app_menu, "Hide Others", Some(sel!(hideOtherApplications:)), "h").setKeyEquivalentModifierMask(command_option);
        add(&app_menu, "Show All", Some(sel!(unhideAllApplications:)), "");
        separator(&app_menu);
        add(&app_menu, "Quit Velm", Some(sel!(terminate:)), "q");

        add(&sub("File"), "Close Window", Some(sel!(performClose:)), "w");

        let edit = sub("Edit");
        add(&edit, "Undo", Some(sel!(undo:)), "z");
        add(&edit, "Redo", Some(sel!(redo:)), "z").setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
        separator(&edit);
        add(&edit, "Cut", Some(sel!(cut:)), "x");
        add(&edit, "Copy", Some(sel!(copy:)), "c");
        add(&edit, "Paste", Some(sel!(paste:)), "v");
        add(&edit, "Select All", Some(sel!(selectAll:)), "a");
        separator(&edit);
        targeted(&edit, "Find", sel!(findApp:), "f");

        let view = sub("View");
        // ⌘1 to ⌘9 for the monitor and hardware pages, ⌥⌘1 to ⌥⌘3 for the tools.
        let monitors = [Page::Overview, Page::Apps, Page::Cpu, Page::Memory, Page::Gpu, Page::Disk, Page::Network, Page::Battery, Page::Sensors];
        let tools = [Page::Developer, Page::Background, Page::Mole];
        for (pages, option) in [(&monitors[..], false), (&tools[..], true)] {
            if option {
                separator(&view);
            }
            for (i, p) in pages.iter().enumerate() {
                let item = targeted(&view, page_title(*p), sel!(showPage:), &format!("{}", i + 1));
                if option {
                    item.setKeyEquivalentModifierMask(command_option);
                }
                item.setTag(page_tag(*p));
                if let Some(img) = crate::ui::icons::template(page_symbol(*p), 13.0, crate::ui::theme::Weight::Regular) {
                    item.setImage(Some(&img));
                }
            }
        }
        separator(&view);
        // Not ⌘P: everywhere else on a Mac that prints.
        targeted(&view, pause_title(false), sel!(togglePause:), "p").setKeyEquivalentModifierMask(command_option);

        let window_menu = sub("Window");
        add(&window_menu, "Minimize", Some(sel!(performMiniaturize:)), "m");
        add(&window_menu, "Zoom", Some(sel!(performZoom:)), "");
        separator(&window_menu);
        targeted(&window_menu, "Velm", sel!(showMainWindow:), "0");
        separator(&window_menu);
        add(&window_menu, "Bring All to Front", Some(sel!(arrangeInFront:)), "");
        ns_app.setWindowsMenu(Some(&window_menu));

        // A Help menu gives every Mac app its menu search field.
        let help = sub("Help");
        targeted(&help, "Filtering Apps", sel!(showHelp:), "");
        ns_app.setHelpMenu(Some(&help));

        ns_app.setMainMenu(Some(&main));
    }
}
