//! The Objective-C delegate `AppKit` calls back: the application's, the window's, the menus' and
//! the search fields'. Each callback hands its work to the app, mostly with `post`, and keeps
//! nothing of its own. Also launch: one copy at a time, then the app is built.

use super::menus::{page_from_tag, pause_title, run_menu_action};
use super::native::SearchField;
use super::{bundle_identifier, pointer, post, snapshot, with, App, WindowChange};
use crate::settings::Settings;
use crate::store::Store;
use crate::ui::canvas::{MouseKind, Surface};
use crate::ui::ctx::ViewState;
use crate::ui::geom::Point;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSMenuItem,
    NSMenuItemValidation, NSRunningApplication, NSSearchField, NSWindowDelegate, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSNotification, NSObject, NSObjectProtocol, NSString, NSURL};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use loop_core::link::PageId as Page;

/// How long after the last scroll step the page counts as at rest.
const SCROLL_REST: f64 = 0.08;

thread_local! {
    /// Counts scroll steps since the page was last at rest; zero while it is still.
    static SCROLL_TURN: Cell<u64> = const { Cell::new(0) };
    static DELEGATE: RefCell<Option<Retained<Delegate>>> = const { RefCell::new(None) };
}

/// Runs `f` with the delegate, once it is set up.
pub(super) fn with_delegate_class(f: impl FnOnce(&Delegate)) {
    DELEGATE.with(|d| {
        if let Some(d) = d.borrow().as_ref() {
            f(d);
        }
    });
}

/// Runs `f` with the delegate as a plain object: the target of a control or a menu item.
pub(super) fn with_delegate(f: impl FnOnce(&AnyObject)) {
    with_delegate_class(|d| f(d));
}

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
            crate::toggles::mic::shutdown();
            crate::toggles::cleaning::shutdown();
            crate::tweaks::shutdown();
            with(|app| app.store.stop());
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _n: &NSNotification) {
            // Back from System Settings or another app: what changed there shows.
            crate::notify::refresh_status();
            post(|app| {
                if !super::snapshot::active() {
                    crate::tweaks::apply(&app.store.settings.tweaks);
                }
                app.refresh();
            });
        }

        /// Off to another app: an open menu closes, as AppKit's own do.
        #[unsafe(method(applicationDidResignActive:))]
        fn did_resign_active(&self, _n: &NSNotification) {
            post(super::App::close_overlay);
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window(&self, _a: &NSApplication) -> bool {
            false
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _a: &NSApplication, visible: bool) -> bool {
            if visible && crate::tweaks::dock_click::minimizes_self() {
                post(|app| {
                    if let Some(w) = &app.window {
                        w.window.miniaturize(None);
                    }
                });
            } else {
                post(App::show_window);
            }
            true
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _a: &NSApplication, urls: &NSArray<NSURL>) {
            for url in urls {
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
            post(|app| app.window_changed(WindowChange::Minimized));
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _n: &NSNotification) {
            post(|app| app.window_changed(WindowChange::Restored));
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _n: &NSNotification) {
            post(App::refresh);
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_occlusion(&self, _n: &NSNotification) {
            // A fully covered window does not need second-by-second updates.
            post(|app| app.window_changed(WindowChange::Occlusion));
        }
    }

    unsafe impl NSMenuItemValidation for Delegate {
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let action = item.action();
            if action == Some(sel!(togglePause:)) {
                let paused = with(|app| app.store.paused).unwrap_or(false);
                item.setTitle(&NSString::from_str(pause_title(paused)));
            }
            if action == Some(sel!(showPage:)) && let Some(page) = page_from_tag(item.tag()) {
                let (hidden, on) =
                    with(|app| (app.store.has_data && !app.store.is_available(page), app.store.page == page && app.store.window_visible))
                        .unwrap_or((false, false));
                item.setHidden(hidden);
                item.setState(isize::from(on));
            }
            true
        }
    }

    impl Delegate {
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            run_menu_action(sender.tag());
        }

        #[unsafe(method(showMainWindow:))]
        fn show_main_window(&self, _sender: Option<&AnyObject>) {
            post(App::show_window);
        }

        #[unsafe(method(closeMainWindow:))]
        fn close_main_window(&self, _sender: Option<&AnyObject>) {
            post(App::close_window);
        }

        #[unsafe(method(statusClicked:))]
        fn status_clicked(&self, _sender: Option<&AnyObject>) {
            with(App::status_clicked);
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
                app.store.apps.requests.focus_search = true;
                crate::pages::place_native(app);
            });
        }

        #[unsafe(method(showHelp:))]
        fn show_help(&self, _sender: Option<&AnyObject>) {
            post(|app| {
                app.store.apps.show_filter_help = true;
                app.show_page(Page::Apps);
            });
        }

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            let ns_app = NSApplication::sharedApplication(self.mtm());
            #[allow(deprecated, reason = "the replacement `activate` is only polite, and Loop must come forward")]
            ns_app.activateIgnoringOtherApps(true);
            ns_app.orderFrontStandardAboutPanel(None);
        }

        /// macOS switched between light and dark: only the menu bar item follows it.
        #[unsafe(method(themeChanged:))]
        fn theme_changed(&self, _n: &NSNotification) {
            post(|app| {
                app.refresh();
            });
        }

        /// Scrolling moves the page's pixels as they are, without painting it again. What the
        /// pointer rests on is looked at only once the page comes to rest: a hover changing under
        /// a moving page would paint the whole canvas again at every row it passed.
        #[unsafe(method(pageScrolled:))]
        fn page_scrolled(&self, _n: &NSNotification) {
            // A tooltip stays with what it spoke for, which has moved.
            with(|app| {
                app.leave_tip();
                app.place_tiles();
            });
            let turn = SCROLL_TURN.with(|t| {
                t.set(t.get().wrapping_add(1));
                t.get()
            });
            super::dispatch_after(SCROLL_REST, move || {
                if SCROLL_TURN.with(Cell::get) == turn {
                    SCROLL_TURN.with(|t| t.set(0));
                    page_rested();
                }
            });
        }

        /// Down in the Apps search steps into the list below it.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn control_command(&self, control: &AnyObject, _text: &AnyObject, command: Sel) -> bool {
            let tag: isize = unsafe { msg_send![control, tag] };
            let down = SearchField::from_tag(tag) == Some(SearchField::AppsSearch) && command == sel!(moveDown:);
            if down {
                post(App::focus_apps_list);
            }
            down
        }

        /// A search field took or gave up the keyboard: its input's focus ring follows.
        #[unsafe(method(controlTextDidBeginEditing:))]
        fn text_began(&self, _n: &NSNotification) {
            post(super::App::refresh);
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn text_ended(&self, _n: &NSNotification) {
            post(super::App::refresh);
        }

        #[unsafe(method(searchChanged:))]
        fn search_changed(&self, sender: &NSSearchField) {
            let text = sender.stringValue().to_string();
            let Some(field) = SearchField::from_tag(sender.tag()) else { return };
            post(move |app| {
                match field {
                    SearchField::AppsSearch => app.store.apps.search = text,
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

/// Starts the app's run loop. Never returns.
pub fn run() {
    let mtm = super::mtm();
    let ns_app = NSApplication::sharedApplication(mtm);
    let delegate = Delegate::new(mtm);
    ns_app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    DELEGATE.with(|d| *d.borrow_mut() = Some(delegate));
    ns_app.run();
}

/// The value after a `--name` launch argument.
pub(super) fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// One Loop at a time: two would mean two menu bar items and two writers of one history.
fn single_instance() {
    let Some(identifier) = bundle_identifier() else { return };
    let running = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(&identifier));
    let me = NSRunningApplication::currentApplication().processIdentifier();
    let Some(other) = running.iter().find(|r| r.processIdentifier() != me) else { return };
    // Whatever this launch was asked to do is handed to the copy already running.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let link = if args.iter().any(|a| a == "--hidden") {
        None
    } else {
        Some(arg(&args, "--tab").map_or("loop://open".to_string(), |p| format!("loop://open?tab={p}")))
    };
    if let (Some(link), Some(bundle)) = (link, other.bundleURL()) && let Some(url) = NSURL::URLWithString(&NSString::from_str(&link)) {
        let config = NSWorkspaceOpenConfiguration::configuration();
        let urls = NSArray::from_slice(&[&*url]);
        NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler(&urls, &bundle, &config, None);
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    std::process::exit(0);
}

/// Builds the app once `AppKit` has finished launching: the store, the menus, the menu bar item,
/// and the window unless asked to start quietly.
fn launched() {
    crate::perf::mark("AppKit finished launching");
    crate::perf::watch_main();
    let mtm = super::mtm();
    let settings = Settings::load();
    let ns_app = NSApplication::sharedApplication(mtm);
    let args: Vec<String> = std::env::args().skip(1).collect();
    super::dispatch::install(App {
        mtm,
        store: Store::new(settings),
        views: ViewState::default(),
        sidebar_tweens: crate::ui::motion::Tweens::default(),
        surfaces: HashMap::new(),
        window: None,
        status_item: None,
        fields: HashMap::new(),
        status_drawn: None,
        last_page: None,
        placed: Vec::new(),
        refresh_queued: false,
        page_state: crate::pages::PageState::default(),
        overlay: super::overlay::Overlay::default(),
        notch: super::notch::Notch::default(),
    });
    // The menu bar item is light or dark as the menu bar is: told when macOS changes.
    with_delegate(|d| unsafe {
        objc2_foundation::NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
            d,
            sel!(themeChanged:),
            Some(&NSString::from_str("AppleInterfaceThemeChangedNotification")),
            None,
        );
    });
    with(|app| {
        app.build_menu();
        app.build_status_item();
        app.notch_sync();
        // A snapshot only draws: it changes nothing about the Mac, whatever its settings say.
        if arg(&args, "--snapshot").is_none() {
            crate::tweaks::apply(&app.store.settings.tweaks);
        }
        if let Some(p) = arg(&args, "--tab").and_then(Page::parse) {
            app.store.go(p);
        }
        let quiet = args.iter().any(|a| a == "--hidden") || !app.store.settings.open_window_at_launch;
        if quiet {
            ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        } else {
            app.show_window();
        }
        crate::notify::setup();
        super::power_source::watch();
        crate::perf::mark("menu bar item and window set up");
        snapshot::start(app, &args);
    });
}

/// Whether the page is scrolling: until it rests, the pointer moving over it changes nothing.
pub fn page_scrolling() -> bool {
    SCROLL_TURN.with(Cell::get) != 0
}

/// The page came to rest: the pointer is told it moved over what is now under it.
fn page_rested() {
    let rested = with(|app| {
        let w = app.window.as_ref()?;
        let p = w.doc.convertPoint_fromView(w.window.mouseLocationOutsideOfEventStream(), None);
        let p = Point::new(p.x, p.y);
        Some((p, app.page_shows(p), app.surfaces.get(&Surface::Page).is_some_and(|s| s.mouse.is_some())))
    });
    match rested.flatten() {
        Some((p, true, _)) => pointer(Surface::Page, MouseKind::Move, p),
        Some((p, false, true)) => pointer(Surface::Page, MouseKind::Exit, p),
        Some((_, false, false)) | None => {}
    }
}
