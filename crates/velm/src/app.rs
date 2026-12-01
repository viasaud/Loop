//! The application: its delegate, the window, the menu bar item and its panel, and the plumbing
//! that hands drawing, pointer and key events to the views.

use crate::pages;
use crate::settings::Settings;
use crate::store::{page_title, Store};
use crate::ui::canvas::{CanvasView, MouseKind, Surface};
use crate::ui::ctx::{Action, Hit, Ui, ViewState};
use crate::ui::geom::{Point, Rect};
use crate::ui::theme::shade;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAppearanceCustomization,
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions, NSBackingStoreType,
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSMenuItemValidation, NSPanel, NSScrollView,
    NSScrollerStyle, NSStatusBar, NSStatusItem, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowDelegate,
    NSWindowStyleMask, NSWindowTitleVisibility, NSWorkspace,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSArray, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use velm_core::link::{PageId as Page, VelmLink};
use velm_core::insights::{Health, Insight};
use velm_core::models::Snapshot;
use velm_core::query::ProcessQuery;

/// The margin the panel keeps around its card for the card's own drawn shadow.
pub const PANEL_SIDE: f64 = 22.0;
pub const PANEL_TOP: f64 = 6.0;
pub const PANEL_BOTTOM: f64 = 30.0;
pub const SIDEBAR_WIDTH: f64 = 208.0;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Box<dyn FnOnce(&mut App)>>> = RefCell::new(VecDeque::new());
    static MENU_ACTIONS: RefCell<HashMap<isize, Action>> = RefCell::new(HashMap::new());
    static NEXT_TAG: std::cell::Cell<isize> = const { std::cell::Cell::new(1000) };
}

/// Runs `f` with the app, unless it is already in use (a re-entrant call from AppKit), in which
/// case `f` is dropped and None returned.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        Some(f(app))
    })
}

/// Runs `f` with the app on a later turn of the main run loop. Main thread only.
pub fn post(f: impl FnOnce(&mut App) + 'static) {
    QUEUE.with(|q| q.borrow_mut().push_back(Box::new(f)));
    dispatch2::DispatchQueue::main().exec_async(drain);
}

/// Runs a one-off job on a thread of its own, then gives back what it freed.
pub fn job(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        f();
        velm_core::sys::trim_heap();
    });
}

/// Runs `f` with the app on the main thread, from any thread.
pub fn post_send(f: impl FnOnce(&mut App) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || post(f));
}

fn drain() {
    loop {
        let Some(job) = QUEUE.with(|q| q.borrow_mut().pop_front()) else { return };
        let ran = APP.with(|cell| match cell.try_borrow_mut() {
            Ok(mut guard) => match guard.as_mut() {
                Some(app) => {
                    job(app);
                    true
                }
                None => true,
            },
            Err(_) => {
                // Busy: try again shortly.
                QUEUE.with(|q| q.borrow_mut().push_front(job));
                false
            }
        });
        if !ran {
            dispatch_after(0.03, drain);
            return;
        }
    }
}

thread_local! {
    static FREE: RefCell<VecDeque<Box<dyn FnOnce()>>> = RefCell::new(VecDeque::new());
}

/// Runs `f` on a later turn with the app not in use: for anything that runs a nested event loop
/// (a menu, an alert), during which the views must still be able to draw.
pub fn run_free(f: impl FnOnce() + 'static) {
    FREE.with(|q| q.borrow_mut().push_back(Box::new(f)));
    dispatch2::DispatchQueue::main().exec_async(|| {
        while let Some(job) = FREE.with(|q| q.borrow_mut().pop_front()) {
            job();
        }
    });
}

/// A request to act, held until the person confirms it.
pub struct Pending {
    pub title: String,
    pub message: String,
    pub confirm: String,
    pub destructive: bool,
    /// Returns false when macOS refused.
    pub perform: Box<dyn FnOnce() -> bool>,
}

/// Asks, then acts; says so if macOS refuses.
pub fn ask(p: Pending) {
    run_free(move || {
        if confirm(&p.title, &p.message, &p.confirm, p.destructive) && !(p.perform)() {
            notice(
                "Couldn't do that",
                "macOS didn't allow that. Processes that belong to the system or another user can't be controlled without administrator rights.",
            );
        }
        post(App::refresh);
    });
}

pub fn notice(title: &str, message: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

/// Remembers an action for a menu item, which calls back through the delegate.
pub fn menu_item(title: &str, enabled: bool, action: Option<Action>) -> Retained<NSMenuItem> {
    let mtm = MainThreadMarker::new().unwrap();
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(sel!(menuAction:)), ns_string!(""))
    };
    if let Some(a) = action.filter(|_| enabled) {
        let tag = NEXT_TAG.with(|t| {
            let v = t.get();
            t.set(v + 1);
            v
        });
        MENU_ACTIONS.with(|m| m.borrow_mut().insert(tag, a));
        item.setTag(tag);
        with_delegate(|d| unsafe { item.setTarget(Some(d)) });
    } else {
        item.setEnabled(false);
        unsafe { item.setAction(None) };
    }
    item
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

thread_local! {
    static DELEGATE: RefCell<Option<Retained<Delegate>>> = const { RefCell::new(None) };
}

fn with_delegate(f: impl FnOnce(&AnyObject)) {
    DELEGATE.with(|d| {
        if let Some(d) = d.borrow().as_ref() {
            f(d);
        }
    });
}

pub fn bundle_identifier() -> Option<String> {
    objc2_foundation::NSBundle::mainBundle().bundleIdentifier().map(|s| s.to_string())
}

#[derive(Default)]
pub struct SurfaceState {
    pub hits: Vec<Hit>,
    pub mouse: Option<Point>,
    pub pressed: Option<u64>,
    pub top: Option<u64>,
}

pub struct App {
    pub mtm: MainThreadMarker,
    pub store: Store,
    pub views: ViewState,
    pub surfaces: HashMap<Surface, SurfaceState>,
    pub window: Option<Retained<NSWindow>>,
    sidebar: Option<Retained<CanvasView>>,
    page: Option<Retained<CanvasView>>,
    page_scroll: Option<Retained<NSScrollView>>,
    panel: Option<Retained<NSPanel>>,
    panel_view: Option<Retained<CanvasView>>,
    status_item: Option<Retained<NSStatusItem>>,
    pub fields: HashMap<&'static str, Retained<objc2_app_kit::NSSearchField>>,
    monitors: Vec<Retained<AnyObject>>,
    status_drawn: Option<(String, f64, bool)>,
    last_page: Option<Page>,
    pub page_state: pages::PageState,
}

impl App {
    /// Called when a reading comes in.
    pub fn ingest(&mut self, snapshot: Snapshot, health: Health, insights: Vec<Insight>, minute_finished: bool) {
        self.store.ingest(snapshot, health, insights, minute_finished);
        self.refresh();
    }

    /// Brings everything on show up to date with the store.
    pub fn refresh(&mut self) {
        self.refresh_status_item();
        if self.store.window_visible {
            if self.last_page != Some(self.store.page) {
                self.last_page = Some(self.store.page);
                pages::page_changed(self);
                if let Some(scroll) = &self.page_scroll {
                    let clip = scroll.contentView();
                    clip.scrollToPoint(NSPoint::new(0.0, 0.0));
                    scroll.reflectScrolledClipView(&clip);
                }
            }
            self.layout();
            self.redraw(Surface::Sidebar);
            self.redraw(Surface::Page);
        }
        if self.store.popover_visible {
            self.layout_panel();
            self.redraw(Surface::Panel);
        }
    }

    /// A later look at a surface's spare pixel buffers, from the canvas itself.
    pub fn settle_buffers(&self, surface: Surface) {
        if let Some(v) = self.canvas(surface) {
            v.settle_done();
        }
    }

    pub fn redraw(&self, surface: Surface) {
        if let Some(v) = self.canvas(surface) {
            v.setNeedsDisplay(true);
        }
    }

    fn canvas(&self, surface: Surface) -> Option<&CanvasView> {
        match surface {
            Surface::Sidebar => self.sidebar.as_deref(),
            Surface::Page => self.page.as_deref(),
            Surface::Panel => self.panel_view.as_deref(),
        }
    }

    /// Renders a surface: measuring when `dry`, drawing otherwise. Returns its height.
    fn render(&mut self, surface: Surface, bounds: Rect, dry: bool) -> f64 {
        let state = self.surfaces.entry(surface).or_default();
        let (mouse, pressed) = (state.mouse, state.pressed);
        let mut views = std::mem::take(&mut self.views);
        let (h, hits) = {
            let mut ui = Ui::new(dry, mouse, pressed, &mut views);
            let h = match surface {
                Surface::Sidebar => pages::sidebar::render(self, &mut ui, bounds),
                Surface::Page => pages::render_page(self, &mut ui, bounds),
                Surface::Panel => pages::popover::render(self, &mut ui),
            };
            (h, ui.hits)
        };
        self.views = views;
        if !dry {
            let rects: Vec<Rect> = hits.iter().filter(|h| h.tip.is_some()).map(|h| h.rect).collect();
            if let Some(v) = self.canvas(surface) {
                v.set_tip_rects(rects);
            }
            let state = self.surfaces.entry(surface).or_default();
            state.hits = hits;
        }
        h
    }

    /// Sizes the page to its content, and places its native fields.
    pub fn layout(&mut self) {
        let (Some(scroll), Some(page)) = (self.page_scroll.clone(), self.page.clone()) else { return };
        let size = scroll.contentSize();
        let bounds = Rect::new(0.0, 0.0, size.width, size.height);
        // As tall as what the page shows, not the window: below a short page the scroll view's
        // own background, the same shade, fills in, and the canvas has that many fewer pixels to
        // paint and keep. A snapshot keeps the window's full height.
        let content = self.render(Surface::Page, bounds, true).ceil();
        let h = if SNAPSHOTTING.with(|s| s.get()) { content.max(size.height) } else { content.max(1.0) };
        let frame = page.frame();
        if (frame.size.height - h).abs() > 0.5 || (frame.size.width - size.width).abs() > 0.5 {
            page.setFrameSize(NSSize::new(size.width, h));
        }
        pages::place_native(self);
        if self.page_state.apps.scroll_pending && let Some((y, h)) = self.page_state.apps.open_y {
            self.page_state.apps.scroll_pending = false;
            let visible = scroll.contentView().bounds();
            let top = visible.origin.y;
            let bottom = top + visible.size.height;
            let target = if y < top + 40.0 {
                Some((y - 60.0).max(0.0))
            } else if y + h > bottom - 20.0 {
                Some((y + h - visible.size.height + 40.0).max(0.0))
            } else {
                None
            };
            if let Some(t) = target {
                let clip = scroll.contentView();
                clip.scrollToPoint(NSPoint::new(0.0, t));
                scroll.reflectScrolledClipView(&clip);
            }
        }
    }

    // MARK: The menu bar item

    fn build_status_item(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(-1.0);
        if let Some(button) = item.button(self.mtm) {
            with_delegate(|d| unsafe { button.setTarget(Some(d)) });
            unsafe { button.setAction(Some(sel!(togglePopover:))) };
            button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
        }
        self.status_item = Some(item);
        self.refresh_status_item();
    }

    pub fn refresh_status_item(&mut self) {
        let Some(item) = self.status_item.clone() else { return };
        let Some(button) = item.button(self.mtm) else { return };
        use crate::settings::MenuBarReading;
        let label = crate::status::accessibility_label(&self.store);
        let readings = &self.store.settings.menu_bar_readings;
        let words_tell_all = !readings.contains(&MenuBarReading::Network);
        let dark = button.effectiveAppearance().name().to_string().contains("Dark");
        if words_tell_all
            && let Some((l, d, k)) = &self.status_drawn
            && *l == label && *k == dark && (self.store.snapshot.date - d).abs() < 10.0 && button.image().is_some()
        {
            return;
        }
        self.status_drawn = Some((label.clone(), self.store.snapshot.date, dark));
        let image = crate::status::image(&self.store, dark);
        button.setImage(Some(&image));
        button.setAccessibilityLabel(Some(&NSString::from_str(&label)));
    }

    pub fn settings_changed(&mut self) {
        self.store.settings.save();
        crate::hotkey::apply(self.store.settings.hotkey);
        self.store.update_options();
        self.status_drawn = None;
        self.refresh();
    }

    fn toggle_popover(&mut self) {
        let event = NSApplication::sharedApplication(self.mtm).currentEvent();
        if let Some(e) = event {
            let t = e.r#type();
            if t == NSEventType::RightMouseDown || (t == NSEventType::LeftMouseDown && e.modifierFlags().contains(NSEventModifierFlags::Control)) {
                self.close_panel();
                self.show_status_menu();
                return;
            }
        }
        if self.store.settings.click_opens_window {
            self.show_window();
        } else if self.store.popover_visible {
            self.close_panel();
        } else {
            self.open_panel();
        }
    }

    fn show_status_menu(&mut self) {
        let menu = new_menu(self.mtm);
        menu.addItem(&menu_item("Open Velm", true, Some(Rc::new(|app: &mut App| app.show_window()))));
        menu.addItem(&menu_item("Settings", true, Some(Rc::new(|app: &mut App| app.show_page(Page::Settings)))));
        let title = if self.store.paused { "Resume Readings" } else { "Pause Readings" };
        menu.addItem(&menu_item(title, true, Some(Rc::new(|app: &mut App| app.toggle_pause()))));
        menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        menu.addItem(&menu_item("Quit Velm", true, Some(Rc::new(|app: &mut App| app.quit()))));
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

    pub fn toggle_pause(&mut self) {
        let p = !self.store.paused;
        self.store.set_paused(p);
        self.status_drawn = None;
        self.refresh();
    }

    pub fn quit(&mut self) {
        let app = NSApplication::sharedApplication(self.mtm);
        post(move |_| app.terminate(None));
    }

    // MARK: The panel

    fn open_panel(&mut self) {
        if self.panel.is_none() {
            let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
                NSPanel::alloc(self.mtm),
                NSRect::ZERO,
                NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                NSBackingStoreType::Buffered,
                true,
            );
            panel.setFloatingPanel(true);
            panel.setLevel(101); // NSPopUpMenuWindowLevel
            panel.setOpaque(false);
            panel.setBackgroundColor(Some(&objc2_app_kit::NSColor::clearColor()));
            panel.setHasShadow(false);
            panel.setCollectionBehavior(
                NSWindowCollectionBehavior::Transient | NSWindowCollectionBehavior::IgnoresCycle | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            unsafe { panel.setReleasedWhenClosed(false) };
            let view = CanvasView::new(self.mtm, Surface::Panel);
            panel.setContentView(Some(&view));
            with_delegate(|d| {
                let center = objc2_foundation::NSNotificationCenter::defaultCenter();
                unsafe {
                    center.addObserver_selector_name_object(
                        d,
                        sel!(panelResignedKey:),
                        Some(objc2_app_kit::NSWindowDidResignKeyNotification),
                        Some(&panel),
                    )
                };
            });
            self.panel_view = Some(view);
            self.panel = Some(panel);
        }
        self.store.panel_rows = 5;
        self.store.set_popover_visible(true);
        self.layout_panel();
        if let Some(panel) = &self.panel {
            panel.setIgnoresMouseEvents(false);
            panel.makeKeyAndOrderFront(None);
        }
        self.redraw(Surface::Panel);
        if let Some(item) = self.status_item.clone() {
            post(move |app| {
                if app.store.popover_visible && let Some(b) = item.button(app.mtm) {
                    b.highlight(true);
                }
            });
        }
        // Like a menu, the panel goes away as soon as attention moves anywhere else.
        let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown,
            &block2::RcBlock::new(|_e: std::ptr::NonNull<NSEvent>| post(App::close_panel)),
        );
        if let Some(g) = global {
            self.monitors.push(g);
        }
        let local = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown,
                &block2::RcBlock::new(|e: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
                    let event = e.as_ref();
                    let loc = event.locationInWindow();
                    let window_ptr = event.window(MainThreadMarker::new().unwrap()).map(|w| Retained::as_ptr(&w) as usize);
                    post(move |app| {
                        let Some(panel) = &app.panel else { return };
                        if window_ptr != Some(Retained::as_ptr(panel) as *const NSPanel as usize) {
                            return;
                        }
                        let f = panel.frame();
                        let card = NSRect::new(
                            NSPoint::new(PANEL_SIDE, PANEL_BOTTOM),
                            NSSize::new(f.size.width - PANEL_SIDE * 2.0, f.size.height - PANEL_TOP - PANEL_BOTTOM),
                        );
                        let inside = loc.x >= card.origin.x
                            && loc.x <= card.origin.x + card.size.width
                            && loc.y >= card.origin.y
                            && loc.y <= card.origin.y + card.size.height;
                        if !inside {
                            app.close_panel();
                        }
                    });
                    e.as_ptr()
                }),
            )
        };
        if let Some(l) = local {
            self.monitors.push(l);
        }
    }

    pub fn close_panel(&mut self) {
        for m in self.monitors.drain(..) {
            unsafe { NSEvent::removeMonitor(&m) };
        }
        let Some(panel) = self.panel.clone() else { return };
        if !self.store.popover_visible {
            return;
        }
        self.store.set_popover_visible(false);
        panel.setIgnoresMouseEvents(true);
        if let Some(item) = &self.status_item && let Some(b) = item.button(self.mtm) {
            b.highlight(false);
        }
        if let Some(s) = self.surfaces.get_mut(&Surface::Panel) {
            s.mouse = None;
            s.pressed = None;
        }
        panel.orderOut(None);
        if let Some(v) = &self.panel_view {
            v.release_buffers();
        }
    }

    /// Sizes the panel to its content and hangs it under the menu bar item, top edge fixed.
    fn layout_panel(&mut self) {
        let (Some(panel), Some(item)) = (self.panel.clone(), self.status_item.clone()) else { return };
        if !self.store.popover_visible {
            return;
        }
        let Some(button) = item.button(self.mtm) else { return };
        let Some(button_window) = button.window() else { return };
        let width = 340.0 + PANEL_SIDE * 2.0;
        let height = self.render(Surface::Panel, Rect::new(0.0, 0.0, width, 10000.0), true);
        let anchor = button_window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
        let screen = button_window.screen().or_else(|| objc2_app_kit::NSScreen::mainScreen(self.mtm));
        let visible = screen.as_ref().map(|s| s.visibleFrame()).unwrap_or(NSRect::ZERO);
        let screen_min_y = screen.as_ref().map(|s| s.frame().origin.y).unwrap_or(visible.origin.y);
        let available = anchor.origin.y - screen_min_y - 8.0;
        // On a small display the panel lists fewer apps rather than running off the bottom.
        if height - PANEL_BOTTOM > available && self.store.panel_rows > 0 {
            self.store.panel_rows -= if self.store.panel_rows > 2 { 1 } else { self.store.panel_rows };
            return self.layout_panel();
        }
        let mid = anchor.origin.x + anchor.size.width / 2.0;
        let mut x = mid - width / 2.0;
        x = x.max(visible.origin.x + 8.0 - PANEL_SIDE).min(visible.origin.x + visible.size.width - width - 8.0 + PANEL_SIDE);
        let frame = NSRect::new(NSPoint::new(x, anchor.origin.y - height), NSSize::new(width, height));
        let current = panel.frame();
        if current.origin != frame.origin || current.size != frame.size {
            panel.setFrame_display(frame, true);
        }
    }

    // MARK: The window

    pub fn show_window(&mut self) {
        self.close_panel();
        let ns_app = NSApplication::sharedApplication(self.mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        if self.window.is_none() {
            self.build_window();
        }
        self.store.set_window_visible(true);
        self.last_page = None;
        if let Some(w) = &self.window {
            w.makeKeyAndOrderFront(None);
            if let Some(s) = &self.sidebar {
                w.makeFirstResponder(Some(s));
            }
        }
        #[allow(deprecated)]
        ns_app.activateIgnoringOtherApps(true);
        self.refresh();
    }

    /// Moves the keyboard from the Apps search into its list, opening the first row if none is.
    pub fn focus_apps_list(&mut self) {
        if self.store.page != Page::Apps {
            return;
        }
        if let Some(first) = self.page_state.apps.order.first().cloned() {
            if pages::apps::open_app(self).is_none() {
                self.store.selection = Some(crate::store::Selection::App(first));
            }
            self.page_state.apps.scroll_pending = true;
        }
        if let (Some(w), Some(p)) = (&self.window, &self.page) {
            w.makeFirstResponder(Some(&**p));
        }
        self.refresh();
    }

    pub fn show_page(&mut self, page: Page) {
        self.store.go(page);
        self.show_window();
    }

    fn build_window(&mut self) {
        let mtm = self.mtm;
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::FullSizeContentView;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1180.0, 780.0)),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Velm"));
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarAppearsTransparent(true);
        window.setMovableByWindowBackground(false);
        window.setExcludedFromWindowsMenu(true);
        window.setMinSize(NSSize::new(920.0, 600.0));
        window.setBackgroundColor(Some(&shade::BASE.ns()));
        window.setTabbingMode(objc2_app_kit::NSWindowTabbingMode::Disallowed);
        window.center();
        window.setFrameAutosaveName(ns_string!("VelmMainWindow"));
        with_delegate(|d| {
            let d: &Delegate = unsafe { &*(d as *const AnyObject as *const Delegate) };
            window.setDelegate(Some(ProtocolObject::from_ref(d)));
        });

        let content = window.contentView().unwrap();
        let bounds = content.bounds();
        let sidebar = CanvasView::new(mtm, Surface::Sidebar);
        sidebar.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SIDEBAR_WIDTH, bounds.size.height)));
        sidebar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        content.addSubview(&sidebar);

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(NSPoint::new(SIDEBAR_WIDTH, 0.0), NSSize::new(bounds.size.width - SIDEBAR_WIDTH, bounds.size.height)),
        );
        scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(true);
        scroll.setBackgroundColor(&shade::BASE.ns());
        scroll.setAutomaticallyAdjustsContentInsets(false);
        let page = CanvasView::new(mtm, Surface::Page);
        page.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), scroll.contentSize()));
        scroll.setDocumentView(Some(&page));
        content.addSubview(&scroll);
        // What the pointer rests on is looked at again as the page scrolls under it.
        let clip = scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        with_delegate(|d| {
            let center = objc2_foundation::NSNotificationCenter::defaultCenter();
            unsafe {
                center.addObserver_selector_name_object(d, sel!(pageScrolled:), Some(objc2_app_kit::NSViewBoundsDidChangeNotification), Some(&clip));
            }
        });

        self.sidebar = Some(sidebar);
        self.page = Some(page);
        self.page_scroll = Some(scroll);
        self.window = Some(window);
    }

    fn window_closed(&mut self) {
        self.store.set_window_visible(false);
        // A closed window is let go entirely, once it is off screen: the window server holds
        // on to a kept window's last frame, tens of megabytes, for as long as it exists. It is
        // built again, where it was, the next time it is asked for.
        post(|app| {
            if app.window.as_ref().is_some_and(|w| w.isVisible()) {
                return;
            }
            let Some(window) = app.window.take() else { return };
            window.setDelegate(None);
            if let Some(scroll) = app.page_scroll.take() {
                let center = objc2_foundation::NSNotificationCenter::defaultCenter();
                with_delegate(|d| unsafe {
                    center.removeObserver_name_object(d, Some(objc2_app_kit::NSViewBoundsDidChangeNotification), Some(&scroll.contentView()));
                });
            }
            for field in app.fields.values() {
                field.removeFromSuperview();
            }
            app.sidebar = None;
            app.page = None;
            if let Some(s) = app.surfaces.get_mut(&Surface::Page) {
                s.hits.clear();
            }
            drop(window);
        });
        if self.store.settings.hide_dock_icon {
            let ns_app = NSApplication::sharedApplication(self.mtm);
            post(move |_| {
                ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            });
        }
    }

    /// `velm://open` shows the window, optionally on a page, with Apps filtered or its busiest
    /// app selected.
    fn open_link(&mut self, url: &str, attempt: u32) {
        let Some(VelmLink { page, filter, select_top }) = VelmLink::parse(url) else { return };
        if filter.is_some() || select_top {
            if select_top && !self.store.has_data && attempt < 40 {
                let url = url.to_string();
                dispatch_after(0.25, move || post(move |app| app.open_link(&url, attempt + 1)));
                return;
            }
            // Matched the way the Apps page matches, so the busiest app picked is one it lists.
            let query = ProcessQuery::new(filter.as_deref().unwrap_or(""));
            let s = &self.store.snapshot;
            let by_pid: HashMap<_, _> = s.processes.processes.iter().map(|p| (p.pid, p)).collect();
            let ports = pages::apps::ports_by_pid(s);
            let candidates: Vec<_> = s
                .processes
                .apps
                .iter()
                .filter(|a| {
                    let members: Vec<_> = a.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
                    query.is_empty() || query.matches(&pages::apps::app_subject(a, &members, &ports), false, false)
                })
                .cloned()
                .collect();
            if let Some(top) = candidates.iter().filter(|_| select_top).max_by(|a, b| a.cpu.total_cmp(&b.cpu)) {
                let id = top.id.clone();
                self.store.reveal_app(&id);
            } else {
                self.store.go(Page::Apps);
            }
            if let Some(f) = filter {
                self.store.search = f.clone();
                if let Some(field) = self.fields.get("apps.search") {
                    field.setStringValue(&NSString::from_str(&f));
                }
            }
        } else if let Some(p) = page {
            self.store.go(p);
        }
        self.show_window();
    }

    fn build_menu(&self) {
        let mtm = self.mtm;
        let main = NSMenu::new(mtm);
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
        let sub = |title: &str, menu: &NSMenu| {
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(title));
            item.setSubmenu(Some(menu));
            main.addItem(&item);
        };

        let app_menu = NSMenu::new(mtm);
        targeted(&app_menu, "About Velm", sel!(showAbout:), "");
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));
        targeted(&app_menu, "Settings", sel!(showSettings:), ",");
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));
        let services = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Services"));
        add(&app_menu, "Services", None, "").setSubmenu(Some(&services));
        NSApplication::sharedApplication(mtm).setServicesMenu(Some(&services));
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&app_menu, "Hide Velm", Some(sel!(hide:)), "h");
        add(&app_menu, "Hide Others", Some(sel!(hideOtherApplications:)), "h")
            .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
        add(&app_menu, "Show All", Some(sel!(unhideAllApplications:)), "");
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&app_menu, "Quit Velm", Some(sel!(terminate:)), "q");
        sub("Velm", &app_menu);

        let file = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("File"));
        add(&file, "Close Window", Some(sel!(performClose:)), "w");
        sub("File", &file);

        let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Edit"));
        add(&edit, "Undo", Some(sel!(undo:)), "z");
        add(&edit, "Redo", Some(sel!(redo:)), "z").setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
        edit.addItem(&NSMenuItem::separatorItem(mtm));
        add(&edit, "Cut", Some(sel!(cut:)), "x");
        add(&edit, "Copy", Some(sel!(copy:)), "c");
        add(&edit, "Paste", Some(sel!(paste:)), "v");
        add(&edit, "Select All", Some(sel!(selectAll:)), "a");
        edit.addItem(&NSMenuItem::separatorItem(mtm));
        targeted(&edit, "Find", sel!(findApp:), "f");
        sub("Edit", &edit);

        let view = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("View"));
        // ⌘1 to ⌘9 for the monitor and hardware pages, ⌥⌘1 to ⌥⌘3 for the tools.
        let monitors = [Page::Overview, Page::Apps, Page::Cpu, Page::Memory, Page::Gpu, Page::Disk, Page::Network, Page::Battery, Page::Sensors];
        let tools = [Page::Developer, Page::Background, Page::Mole];
        for (pages, option) in [(&monitors[..], false), (&tools[..], true)] {
            if option {
                view.addItem(&NSMenuItem::separatorItem(mtm));
            }
            for (i, p) in pages.iter().enumerate() {
                let item = targeted(&view, page_title(*p), sel!(showPage:), &format!("{}", i + 1));
                if option {
                    item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
                }
                item.setTag(page_tag(*p));
                if let Some(img) = crate::ui::icons::template(crate::store::page_symbol(*p), 13.0, crate::ui::theme::Weight::Regular) {
                    item.setImage(Some(&img));
                }
            }
        }
        view.addItem(&NSMenuItem::separatorItem(mtm));
        // Not ⌘P: everywhere else on a Mac that prints.
        targeted(&view, "Pause Readings", sel!(togglePause:), "p").setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
        sub("View", &view);

        let window_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Window"));
        add(&window_menu, "Minimize", Some(sel!(performMiniaturize:)), "m");
        add(&window_menu, "Zoom", Some(sel!(performZoom:)), "");
        window_menu.addItem(&NSMenuItem::separatorItem(mtm));
        targeted(&window_menu, "Velm", sel!(showMainWindow:), "0");
        window_menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&window_menu, "Bring All to Front", Some(sel!(arrangeInFront:)), "");
        sub("Window", &window_menu);
        NSApplication::sharedApplication(mtm).setWindowsMenu(Some(&window_menu));

        // A Help menu gives every Mac app its menu search field.
        let help = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Help"));
        targeted(&help, "Filtering Apps", sel!(showHelp:), "");
        sub("Help", &help);
        NSApplication::sharedApplication(mtm).setHelpMenu(Some(&help));

        NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    }
}

fn page_tag(p: Page) -> isize {
    Page::ALL.iter().position(|x| *x == p).unwrap_or(0) as isize + 1
}

fn page_from_tag(t: isize) -> Option<Page> {
    Page::ALL.get((t - 1).max(0) as usize).copied()
}

/// Runs `f` on the main queue after `seconds`.
pub fn dispatch_after(seconds: f64, f: impl FnOnce() + Send + 'static) {
    let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_secs_f64(seconds.max(0.0))).unwrap_or(dispatch2::DispatchTime::NOW);
    let _ = dispatch2::DispatchQueue::main().after(when, f);
}

// MARK: - Entry points from the canvas views

pub fn draw(surface: Surface, bounds: Rect) {
    let done = with(|app| {
        // The page canvas fills the whole of its frame, which may be taller than its content.
        app.render(surface, bounds, false);
    });
    if done.is_none() {
        post(move |app| app.redraw(surface));
    }
}

fn top_hit(hits: &[Hit], p: Point) -> Option<&Hit> {
    hits.iter().rev().find(|h| h.rect.contains(p) && (h.click.is_some() || h.menu.is_some() || h.tip.is_some()))
        .or_else(|| hits.iter().rev().find(|h| h.rect.contains(p)))
}

/// The tooltip of the region at a point of a surface: the topmost region there, so a control
/// drawn over a row speaks for itself, and says nothing when it has nothing to say.
pub fn tip_at(surface: Surface, p: Point) -> Option<String> {
    with(|app| app.surfaces.get(&surface).and_then(|s| top_hit(&s.hits, p)).and_then(|h| h.tip.clone())).flatten()
}

pub fn mouse(surface: Surface, kind: MouseKind, p: Point) {
    let mut run: Option<Action> = None;
    with(|app| {
        let state = app.surfaces.entry(surface).or_default();
        let before_top = state.top;
        match kind {
            MouseKind::Exit => {
                state.mouse = None;
                state.top = None;
            }
            _ => state.mouse = Some(p),
        }
        let hit = state.mouse.and_then(|m| top_hit(&state.hits, m)).cloned();
        state.top = hit.as_ref().map(|h| h.id);
        match kind {
            MouseKind::Down => {
                state.pressed = hit.as_ref().filter(|h| h.click.is_some()).map(|h| h.id);
            }
            MouseKind::Up => {
                if let (Some(pid), Some(h)) = (state.pressed, &hit) && h.id == pid {
                    run = h.click.clone();
                }
                state.pressed = None;
            }
            MouseKind::Right => {
                run = hit.as_ref().and_then(|h| h.menu.clone());
            }
            _ => {}
        }
        let live = hit.as_ref().is_some_and(|h| h.click.is_none() && h.menu.is_none());
        // A chart under the pointer is redrawn as the pointer moves along it.
        if before_top != app.surfaces[&surface].top || live || !matches!(kind, MouseKind::Move) {
            app.redraw(surface);
        }
    });
    if let Some(a) = run {
        post(move |app| {
            a(app);
            app.refresh();
        });
    }
}

pub fn key(surface: Surface, event: &NSEvent) -> bool {
    let code = event.keyCode();
    with(|app| pages::key(app, surface, code)).unwrap_or(false)
}

// MARK: - The delegate

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_finish_launching(&self, _n: &NSNotification) {
            single_instance();
        }

        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            launched();
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _n: &NSNotification) {
            with(|app| app.store.stop());
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _n: &NSNotification) {
            // Back from System Settings or another app: what changed there shows.
            crate::notify::refresh_status();
            post(|app| {
                if app.store.page == Page::Mole && app.store.window_visible {
                    pages::mole::refresh(app);
                }
                app.refresh();
            });
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window(&self, _a: &NSApplication) -> bool {
            false
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _a: &NSApplication, _visible: bool) -> bool {
            post(App::show_window);
            true
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _a: &NSApplication, urls: &NSArray<NSURL>) {
            for url in urls.iter() {
                if let Some(s) = url.absoluteString() {
                    let s = s.to_string();
                    post(move |app| app.open_link(&s, 0));
                }
            }
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _n: &NSNotification) {
            post(App::window_closed);
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _n: &NSNotification) {
            post(|app| app.store.set_window_visible(false));
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _n: &NSNotification) {
            post(|app| {
                app.store.set_window_visible(true);
                app.refresh();
            });
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _n: &NSNotification) {
            post(App::refresh);
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_occlusion(&self, _n: &NSNotification) {
            post(|app| {
                let Some(w) = &app.window else { return };
                if w.isMiniaturized() {
                    return;
                }
                // A fully covered window does not need second-by-second updates.
                let visible = w.isVisible() && w.occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible);
                if app.store.window_visible != visible {
                    app.store.set_window_visible(visible);
                    if visible {
                        app.refresh();
                    }
                }
            });
        }
    }

    unsafe impl NSMenuItemValidation for Delegate {
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let action = item.action();
            if action == Some(sel!(togglePause:)) {
                let paused = with(|app| app.store.paused).unwrap_or(false);
                item.setTitle(&NSString::from_str(if paused { "Resume Readings" } else { "Pause Readings" }));
            }
            if action == Some(sel!(showPage:)) && let Some(page) = page_from_tag(item.tag()) {
                let (hidden, on) =
                    with(|app| (app.store.has_data && !app.store.is_available(page), app.store.page == page && app.store.window_visible))
                        .unwrap_or((false, false));
                item.setHidden(hidden);
                item.setState(if on { 1 } else { 0 });
            }
            true
        }
    }

    impl Delegate {
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            if let Some(a) = MENU_ACTIONS.with(|m| m.borrow().get(&tag).cloned()) {
                post(move |app| {
                    a(app);
                    app.refresh();
                });
            }
        }

        #[unsafe(method(showMainWindow:))]
        fn show_main_window(&self, _sender: Option<&AnyObject>) {
            post(App::show_window);
        }

        #[unsafe(method(togglePopover:))]
        fn toggle_popover(&self, _sender: Option<&AnyObject>) {
            with(App::toggle_popover);
        }

        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            post(|app| app.show_page(Page::Settings));
        }

        #[unsafe(method(showPage:))]
        fn show_page(&self, sender: &NSMenuItem) {
            if let Some(p) = page_from_tag(sender.tag()) {
                post(move |app| app.show_page(p));
            }
        }

        #[unsafe(method(togglePause:))]
        fn toggle_pause(&self, _sender: Option<&AnyObject>) {
            post(App::toggle_pause);
        }

        #[unsafe(method(findApp:))]
        fn find_app(&self, _sender: Option<&AnyObject>) {
            post(|app| {
                app.show_page(Page::Apps);
                app.store.search_focus_pending = true;
                pages::place_native(app);
            });
        }

        #[unsafe(method(showHelp:))]
        fn show_help(&self, _sender: Option<&AnyObject>) {
            post(|app| {
                app.store.show_filter_help = true;
                app.show_page(Page::Apps);
            });
        }

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            let mtm = self.mtm();
            let ns_app = NSApplication::sharedApplication(mtm);
            #[allow(deprecated)]
            ns_app.activateIgnoringOtherApps(true);
            ns_app.orderFrontStandardAboutPanel(None);
        }

        #[unsafe(method(panelResignedKey:))]
        fn panel_resigned_key(&self, _n: &NSNotification) {
            post(App::close_panel);
        }

        /// Scrolling moves the page's pixels as they are, without painting it again; only what
        /// the pointer rests on can change, so the pointer is told it moved over the page.
        #[unsafe(method(pageScrolled:))]
        fn page_scrolled(&self, _n: &NSNotification) {
            let Some((page, window)) = with(|app| app.page.clone().zip(app.window.clone())).flatten() else { return };
            let p = page.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            let p = Point::new(p.x, p.y);
            if Rect::from_ns(page.visibleRect()).contains(p) {
                mouse(Surface::Page, MouseKind::Move, p);
            } else if with(|app| app.surfaces.get(&Surface::Page).is_some_and(|s| s.mouse.is_some())) == Some(true) {
                mouse(Surface::Page, MouseKind::Exit, p);
            }
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn control_command(&self, control: &AnyObject, _text: &AnyObject, command: Sel) -> bool {
            let tag: isize = unsafe { msg_send![control, tag] };
            let down = tag == 1 && command == sel!(moveDown:);
            if down {
                post(App::focus_apps_list);
            }
            down
        }

        #[unsafe(method(searchChanged:))]
        fn search_changed(&self, sender: &objc2_app_kit::NSSearchField) {
            let text = sender.stringValue().to_string();
            let tag = sender.tag();
            post(move |app| {
                if tag == 2 {
                    app.store.mole.filter = text;
                } else {
                    app.store.search = text;
                }
                app.refresh();
            });
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Delegate> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// One Velm at a time: two would mean two menu bar items and two writers of one history.
fn single_instance() {
    let Some(identifier) = bundle_identifier() else { return };
    let running = objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(&identifier));
    let me = objc2_app_kit::NSRunningApplication::currentApplication();
    let others: Vec<_> = running.iter().filter(|r| r.processIdentifier() != me.processIdentifier()).collect();
    let Some(other) = others.first() else { return };
    // Whatever this launch was asked to do is handed to the copy already running.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let link = if args.iter().any(|a| a == "--hidden") {
        None
    } else {
        Some(arg(&args, "--tab").map_or("velm://open".to_string(), |p| format!("velm://open?tab={p}")))
    };
    if let (Some(link), Some(bundle)) = (link, other.bundleURL()) && let Some(url) = NSURL::URLWithString(&NSString::from_str(&link)) {
        let config = objc2_app_kit::NSWorkspaceOpenConfiguration::configuration();
        let urls = NSArray::from_slice(&[&*url]);
        NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler(&urls, &bundle, &config, None);
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    std::process::exit(0);
}

/// The value after a `--name` launch argument.
fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn launched() {
    let mtm = MainThreadMarker::new().unwrap();
    let settings = Settings::load();
    // Velm is built from shades of black, whatever the system appearance.
    let ns_app = NSApplication::sharedApplication(mtm);
    if let Some(dark) = objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameDarkAqua }) {
        ns_app.setAppearance(Some(&dark));
    }
    let launch_args: Vec<String> = std::env::args().skip(1).collect();
    let app = App {
        mtm,
        store: Store::new(settings),
        views: ViewState::default(),
        surfaces: HashMap::new(),
        window: None,
        sidebar: None,
        page: None,
        page_scroll: None,
        panel: None,
        panel_view: None,
        status_item: None,
        fields: HashMap::new(),
        monitors: Vec::new(),
        status_drawn: None,
        last_page: None,
        page_state: pages::PageState::default(),
    };
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    with(|app| {
        app.build_menu();
        app.build_status_item();
        crate::hotkey::apply(app.store.settings.hotkey);
        if let Some(p) = arg(&launch_args, "--tab").and_then(Page::parse) {
            app.store.go(p);
        } else if app.store.settings.open_last_page && let Some(p) = crate::settings::get_string("lastPage").and_then(|p| Page::parse(&p)) {
            app.store.go(p);
        }
        let quiet = launch_args.iter().any(|a| a == "--hidden") || !app.store.settings.open_window_at_launch;
        if quiet {
            ns_app.setActivationPolicy(if app.store.settings.hide_dock_icon {
                NSApplicationActivationPolicy::Accessory
            } else {
                NSApplicationActivationPolicy::Regular
            });
        } else {
            app.show_window();
        }
        crate::notify::setup();
        // Development aid: `velm --snapshot <folder> [--size 1180x900] [--only overview,cpu] [--wait 10]
        // [--range 1m] [--mouse 600,300]` in a debug build saves every page (or the ones named) as a
        // PNG, at that window size, once it has been measuring for that many seconds; with the
        // pages' charts over that range, and the pointer resting at that point of the page.
        if cfg!(debug_assertions) && let Some(dir) = arg(&launch_args, "--snapshot").map(str::to_owned) {
            app.store.refresh_sleep_log(true);
            app.store.refresh_background_items(true);
            pages::mole::refresh(app);
            let size = arg(&launch_args, "--size").and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))
            });
            let only: Option<Vec<Page>> = arg(&launch_args, "--only").map(|s| s.split(',').filter_map(Page::parse).collect());
            let wait = arg(&launch_args, "--wait").and_then(|s| s.parse::<f64>().ok()).unwrap_or(10.0);
            if let Some(r) = arg(&launch_args, "--range").and_then(|s| crate::store::ChartRange::LIVE.into_iter().chain(crate::store::ChartRange::LONG_TERM).find(|r| r.raw() == s)) {
                for p in Page::ALL {
                    app.store.ranges.insert(p, r);
                }
            }
            let mouse = arg(&launch_args, "--mouse").and_then(|s| {
                let (x, y) = s.split_once(',')?;
                Some(crate::ui::geom::Point::new(x.parse().ok()?, y.parse().ok()?))
            });
            SNAPSHOT_MOUSE.with(|m| m.set(mouse));
            SNAPSHOTTING.with(|s| s.set(true));
            if launch_args.iter().any(|a| a == "--gallery") {
                pages::gallery::enable();
            }
            // Each page drawn once now, so what its pages read in the background (the Battery
            // page's apps and sleep blockers) is in by the time it is saved.
            dispatch_after(2.0, {
                let only = only.clone();
                move || post(move |app| {
                    for p in Page::ALL.into_iter().filter(|p| only.as_ref().is_none_or(|o| o.contains(p))) {
                        if app.store.is_available(p) {
                            app.store.go(p);
                            app.refresh();
                        }
                    }
                })
            });
            dispatch_after(wait, move || post(move |app| app.write_snapshots(&dir, size.unwrap_or((1180.0, 900.0)), only.as_deref())));
        }
    });
}

impl App {
    fn write_snapshots(&mut self, dir: &str, size: (f64, f64), only: Option<&[Page]>) {
        let _ = std::fs::create_dir_all(dir);
        // The menu bar item, at its real size, for both menu bar shades.
        for (name, dark) in [("status-dark", true), ("status-light", false)] {
            let img = crate::status::image(&self.store, dark);
            if let Some(tiff) = img.TIFFRepresentation()
                && let Some(rep) = objc2_app_kit::NSBitmapImageRep::imageRepWithData(&tiff)
                && let Some(png) = unsafe { rep.representationUsingType_properties(objc2_app_kit::NSBitmapImageFileType::PNG, &objc2_foundation::NSDictionary::new()) }
            {
                let _ = std::fs::write(format!("{dir}/{name}.png"), png.to_vec());
            }
        }
        self.show_window();
        if let Some(w) = &self.window {
            w.setContentSize(NSSize::new(size.0, size.1));
        }
        for p in Page::ALL {
            if !self.store.is_available(p) || only.is_some_and(|o| !o.contains(&p)) {
                continue;
            }
            self.store.go(p);
            self.refresh();
            let Some(page) = self.page.clone() else { continue };
            let bounds = page.bounds();
            if let Some(rep) = page.bitmapImageRepForCachingDisplayInRect(bounds) {
                // Drawing calls back into the app, so it happens with the app free.
                let path = format!("{dir}/{}.png", p.raw());
                SNAPSHOTS.with(|s| s.borrow_mut().push((page, rep, path)));
            }
        }
        dispatch2::DispatchQueue::main().exec_async(|| {
            let jobs = SNAPSHOTS.with(|s| std::mem::take(&mut *s.borrow_mut()));
            for (page, rep, path) in jobs {
                let name = path.rsplit('/').next().unwrap_or("").trim_end_matches(".png").to_string();
                if let Some(p) = Page::parse(&name) {
                    with(|app| {
                        // The pointer may happen to rest over the window: a snapshot shows no hover,
                        // unless one was asked for.
                        for state in app.surfaces.values_mut() {
                            state.mouse = None;
                            state.top = None;
                        }
                        if let Some(m) = SNAPSHOT_MOUSE.with(|m| m.get()) && let Some(state) = app.surfaces.get_mut(&Surface::Page) {
                            state.mouse = Some(m);
                        }
                        app.store.go(p);
                        app.last_page = Some(p);
                        app.layout();
                    });
                }
                // The view paints its own layer, and caching reads the layer: it is painted for
                // this page first, or the picture would be the page last on screen.
                page.setNeedsDisplay(true);
                page.displayIfNeeded();
                let rep = page.bitmapImageRepForCachingDisplayInRect(page.bounds()).unwrap_or(rep);
                page.cacheDisplayInRect_toBitmapImageRep(page.bounds(), &rep);
                if let Some(data) = unsafe { rep.representationUsingType_properties(objc2_app_kit::NSBitmapImageFileType::PNG, &objc2_foundation::NSDictionary::new()) } {
                    let _ = std::fs::write(&path, data.to_vec());
                }
            }
            std::process::exit(0);
        });
    }
}

thread_local! {
    static SNAPSHOT_MOUSE: std::cell::Cell<Option<crate::ui::geom::Point>> = const { std::cell::Cell::new(None) };
    static SNAPSHOTTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SNAPSHOTS: RefCell<Vec<(Retained<CanvasView>, Retained<objc2_app_kit::NSBitmapImageRep>, String)>> = const { RefCell::new(Vec::new()) };
}

/// Starts the app's run loop. Never returns.
pub fn run() {
    let mtm = MainThreadMarker::new().expect("main thread");
    let ns_app = NSApplication::sharedApplication(mtm);
    let delegate = Delegate::new(mtm);
    ns_app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    DELEGATE.with(|d| *d.borrow_mut() = Some(delegate));
    ns_app.run();
}

/// A search field that reports every keystroke to the delegate.
pub fn make_search_field(placeholder: &str, tag: isize) -> Retained<objc2_app_kit::NSSearchField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = objc2_app_kit::NSSearchField::new(mtm);
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field.setTag(tag);
    field.setSendsSearchStringImmediately(true);
    field.setSendsWholeSearchString(false);
    field.setFont(Some(&crate::ui::font::font(crate::ui::theme::Typo::BODY)));
    with_delegate(|d| unsafe {
        field.setTarget(Some(d));
        // The delegate hears the field's arrow keys, so Down can step into the list below.
        let _: () = msg_send![&field, setDelegate: d];
    });
    unsafe { field.setAction(Some(sel!(searchChanged:))) };
    field
}

/// Places a native view (a text field) inside the page canvas, at a rectangle in its flipped space.
pub fn place_in_page(app: &App, view: &NSView, r: Option<Rect>) {
    let Some(page) = &app.page else { return };
    match r {
        Some(r) => {
            if unsafe { view.superview() }.is_none() {
                page.addSubview(view);
            }
            view.setFrame(r.ns());
            view.setHidden(false);
        }
        None => view.setHidden(true),
    }
}

/// Asks before doing something that cannot be undone. Returns true for the confirming button.
pub fn confirm(message: &str, info: &str, confirm_title: &str, destructive: bool) -> bool {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(info));
    let ok = alert.addButtonWithTitle(&NSString::from_str(confirm_title));
    ok.setHasDestructiveAction(destructive);
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.runModal() == 1000
}

/// Asks before doing something that cannot be undone, once the app is free to, then does it.
pub fn confirm_then(title: &str, message: &str, button: &'static str, then: impl FnOnce(&mut App) + 'static) {
    let (title, message) = (title.to_string(), message.to_string());
    run_free(move || {
        if confirm(&title, &message, button, true) {
            post(then);
        }
    });
}

/// Asks for the administrator password in Velm's own window, from any thread: an alert with a
/// secure field. None when the person cancels. The password is handed straight
/// back and never kept.
pub fn ask_password(title: &str, message: &str, wrong: bool) -> Option<String> {
    let (title, message) = (title.to_string(), message.to_string());
    let answer = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let slot = answer.clone();
    let ask = move || {
        let mtm = MainThreadMarker::new().unwrap();
        let alert = objc2_app_kit::NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(&title));
        let info = if wrong { format!("That password didn't work. {message}") } else { message };
        alert.setInformativeText(&NSString::from_str(&info));
        alert.addButtonWithTitle(ns_string!("OK"));
        alert.addButtonWithTitle(ns_string!("Cancel"));
        let field = objc2_app_kit::NSSecureTextField::initWithFrame(objc2_app_kit::NSSecureTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 24.0)));
        field.setPlaceholderString(Some(ns_string!("Password")));
        alert.setAccessoryView(Some(&field));
        alert.window().setInitialFirstResponder(Some(&field));
        NSApplication::sharedApplication(mtm).activate();
        if alert.runModal() == 1000 {
            let typed = field.stringValue().to_string();
            field.setStringValue(ns_string!(""));
            *slot.lock().unwrap() = Some(typed);
        }
    };
    if MainThreadMarker::new().is_some() {
        ask();
    } else {
        dispatch2::DispatchQueue::main().exec_sync(ask);
    }
    answer.lock().unwrap().take()
}

/// Opens a URL or file with the system.
pub fn open_url(url: &str) {
    if let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&u);
    }
}

pub fn reveal_in_finder(path: &str) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let urls = NSArray::from_slice(&[&*url]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
}

pub fn copy_to_clipboard(text: &str) {
    let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
    pb.clearContents();
    unsafe { pb.setString_forType(&NSString::from_str(text), objc2_app_kit::NSPasteboardTypeString) };
}
