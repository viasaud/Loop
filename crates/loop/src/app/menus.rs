//! macOS's own menus: the main menu bar and the menu bar item's menu. Menus inside the window are
//! Geist's, drawn by Loop (`overlay`).
//!
//! Items in the main menu call the delegate's selectors. The menu bar item's menu is built on the
//! fly: its items carry an `Action` instead, kept here under the item's tag until the next menu
//! replaces them, as only one is ever open.

use super::delegate::with_delegate;
use super::{post, run_free, App};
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
use loop_core::link::PageId as Page;

thread_local! {
    static MENU_ACTIONS: RefCell<HashMap<isize, Action>> = RefCell::new(HashMap::new());
    static NEXT_TAG: Cell<isize> = const { Cell::new(1000) };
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
        use loop_core::mole::Task;
        let mtm = self.mtm;
        // Only one menu is ever open, so the actions remembered for the last one are let go, once:
        // its "more" submenu is built after the toggles, whose actions must stay.
        MENU_ACTIONS.with(|m| m.borrow_mut().clear());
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
        // Loop's own items: under one "more" item when toggles lead the menu, else the menu itself.
        let rest = if has_toggles { new_menu(mtm) } else { menu.clone() };
        let add = |title: &str, action: Option<Action>| rest.addItem(&menu_item(title, action));
        add("Open Loop", Some(Rc::new(|app: &mut App| app.show_window())));
        rest.addItem(&NSMenuItem::separatorItem(mtm));
        for t in [Task::Clean, Task::Optimize] {
            let (title, enabled) = crate::pages::mole::menu_title(self, t);
            add(&title, enabled.then(|| Rc::new(move |app: &mut App| crate::pages::mole::run_from_menu(app, t)) as Action));
        }
        rest.addItem(&NSMenuItem::separatorItem(mtm));
        add(pause_title(self.store.paused), Some(Rc::new(|app: &mut App| app.toggle_pause())));
        add("Settings", Some(Rc::new(|app: &mut App| app.show_page(Page::Settings))));
        rest.addItem(&NSMenuItem::separatorItem(mtm));
        add(&format!("Loop {}", loop_core::VERSION), None);
        add("Quit Loop", Some(Rc::new(|app: &mut App| app.quit())));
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

    /// The main menu bar: Loop, File, Edit, View, Window and Help.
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

        let app_menu = sub("Loop");
        targeted(&app_menu, "About Loop", sel!(showAbout:), "");
        separator(&app_menu);
        targeted(&app_menu, "Settings", sel!(showSettings:), ",");
        separator(&app_menu);
        let services = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Services"));
        add(&app_menu, "Services", None, "").setSubmenu(Some(&services));
        ns_app.setServicesMenu(Some(&services));
        separator(&app_menu);
        add(&app_menu, "Hide Loop", Some(sel!(hide:)), "h");
        add(&app_menu, "Hide Others", Some(sel!(hideOtherApplications:)), "h").setKeyEquivalentModifierMask(command_option);
        add(&app_menu, "Show All", Some(sel!(unhideAllApplications:)), "");
        separator(&app_menu);
        // ⌘Q closes the window and takes Loop out of the Dock, leaving the menu bar item running,
        // as the item is what Loop is; quitting for good takes ⌥⌘Q or the item's menu.
        targeted(&app_menu, "Close Loop", sel!(closeMainWindow:), "q");
        add(&app_menu, "Quit Loop", Some(sel!(terminate:)), "q").setKeyEquivalentModifierMask(command_option);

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
        // ⌘1 to ⌘9 for the monitor and hardware pages, ⌥⌘1 to ⌥⌘4 for the tools.
        use crate::pages::page::Group;
        let listed = |groups: &[Group]| crate::pages::ALL.iter().filter(|p| p.in_menu && groups.contains(&p.group)).map(|p| p.id).collect::<Vec<_>>();
        let monitors = listed(&[Group::Monitor, Group::Hardware]);
        let tools = listed(&[Group::Tools]);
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
                if let Some(img) = crate::ui::icons::template(page_symbol(*p), crate::ui::theme::icon::SIZE) {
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
        targeted(&window_menu, "Loop", sel!(showMainWindow:), "0");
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
