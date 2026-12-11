//! The application: the window, the menu bar item, and the plumbing that hands drawing, pointer
//! and key events to the views.
//!
//! - `dispatch`: the one `App`, and how work reaches it from callbacks and other threads.
//! - `delegate`: what `AppKit` calls back, and launch.
//! - `menus`: the main menu, and the menu bar item's menu.
//! - `dialogs`: alerts that confirm, tell, or ask for a password.
//! - `native`: search fields, opening files and links, the clipboard.
//! - `notch`: the summary that grows out of the camera notch.
//! - `overlay`: the menus and tooltips Loop draws over the window.
//! - `snapshot`: saving pages as pictures, for development.

mod calendar;
mod delegate;
mod dialogs;
mod dispatch;
mod menus;
mod native;
mod notch;
mod overlay;
mod power_source;
pub mod sidebar;
mod snapshot;
mod tiles;

pub use delegate::run;
pub use dialogs::{act, ask, confirm_then, notice, Pending};
pub use dispatch::{dispatch_after, mtm, job, job_then, post, post_send, run_free, with};
pub use notch::present as notch_present;
pub use overlay::{choice_menu_under, dismiss_overlay, on_menu_anchor, popup_menu};
pub use native::{bundle_identifier, copy_to_clipboard, make_search_field, open_url, place_in_page, reveal_in_finder, style_search_field, SearchField};

use crate::pages;
use crate::store::Store;
use crate::ui::canvas::{CanvasView, DocumentView, MouseKind, Surface};
use crate::ui::ctx::{Action, Hit, Ui, ViewState};
use crate::ui::geom::{Point, Rect};
use crate::ui::scroller::ScrollKnob;
use crate::ui::theme::{palette, material};
use delegate::{with_delegate, with_delegate_class};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAppearanceCustomization,
    NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions, NSBackingStoreType, NSBox, NSBoxType, NSEvent, NSEventMask,
    NSScrollView, NSSearchField, NSStatusBar, NSStatusItem,
    NSView, NSViewBoundsDidChangeNotification, NSWindow, NSWindowOcclusionState, NSWindowStyleMask, NSWindowTabbingMode, NSWindowTitleVisibility,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use std::collections::HashMap;
use loop_core::insights::{Health, Insight};
use loop_core::link::{PageId as Page, LoopLink};
use loop_core::models::Snapshot;
use loop_core::query::{ProcessQuery, Scope};

pub const SIDEBAR_WIDTH: f64 = 208.0;
/// The window's one width: the sidebar and a page of one column. Every page is laid out to fit it.
pub const WINDOW_W: f64 = 920.0;
/// The window's one height: taller than the sidebar's every page, its Settings row and its
/// footer (680 points), so none of them overlap (`sidebar`).
pub const WINDOW_H: f64 = 780.0;

/// What the pointer is doing over one surface, and where its hit regions are.
#[derive(Default)]
pub struct SurfaceState {
    /// What each of its canvases last drew: the page's tiles (`tiles`), or the one canvas.
    pub passes: Vec<tiles::Pass>,
    pub mouse: Option<Point>,
    pub pressed: Option<u64>,
    /// The topmost region under the pointer, and where it is: regions sharing an id (the rows
    /// of a list dragged into order) are told apart by place.
    pub top: Option<(u64, Rect)>,
    /// Something drawn in the last pass was still on its way (`ui::motion`).
    pub moving: bool,
}

/// What just happened to the window, as `AppKit` tells it: see `App::window_changed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowChange {
    Shown,
    Closed,
    Minimized,
    Restored,
    /// Covered or uncovered by other windows, the app hidden or shown, the screen locked.
    Occlusion,
}

/// The window and the views in it, built together and let go together.
pub struct MainWindow {
    pub window: Retained<NSWindow>,
    sidebar: Retained<CanvasView>,
    /// The scroll view's document, as tall as the page, and in it the page's canvas in tiles
    /// over what is on show (`tiles`): the first always there, the rest as many as it takes.
    doc: Retained<DocumentView>,
    page: Retained<CanvasView>,
    tiles: std::cell::RefCell<Vec<Retained<CanvasView>>>,
    scroll: Retained<NSScrollView>,
    knob: Retained<ScrollKnob>,
    /// The sidebar's gray under the whole window, and the ring around the page's panel: drawn
    /// views, not the window's background and a layer's border, so a snapshot shows them too.
    backdrop: Retained<NSBox>,
    edge: Retained<crate::ui::edge::PanelEdge>,
    /// The canvas of the menu or tooltip that is open, and under a menu the view that catches a
    /// click elsewhere.
    overlay: overlay::Shown,
    /// The menu or tooltip last closed, while it fades out.
    leaving: Option<overlay::OverlayView>,
}

impl MainWindow {
    /// Scrolls the page to `y`, never past its end: a clip view scrolled beyond its document
    /// shows only the empty background.
    fn scroll_to(&self, y: f64) {
        let clip = self.scroll.contentView();
        let doc = self.doc.frame().size.height;
        let y = y.min(doc - clip.bounds().size.height).max(0.0);
        clip.scrollToPoint(NSPoint::new(0.0, y));
        self.scroll.reflectScrolledClipView(&clip);
    }
}

impl MainWindow {
    /// Colours the window's frame: a view's colour is fixed when set.
    fn paint_frame(&self) {
        self.window.setBackgroundColor(Some(&palette::GRAY_2.ns()));
        self.backdrop.setFillColor(&palette::GRAY_2.ns());
        self.scroll.setBackgroundColor(&palette::GRAY_1.ns());
    }

    /// Sets the page's panel `inset` points in from the window's top, right and bottom edges,
    /// the sidebar's gray running on round it as its frame (`settings::WINDOW_FRAME`). Its
    /// edge (`ui::edge`: a ring, and a shade cast inside, as the panel sits inside the window) lies
    /// over the scroll view, a point past it, and never takes a click.
    fn place_panel(&self, inset: f64) {
        let Some(content) = self.window.contentView() else { return };
        let b = content.bounds();
        let panel = NSRect::new(
            NSPoint::new(SIDEBAR_WIDTH, inset),
            NSSize::new((b.size.width - SIDEBAR_WIDTH - inset).max(0.0), (b.size.height - inset * 2.0).max(0.0)),
        );
        if self.scroll.frame() == panel {
            return;
        }
        self.scroll.setFrame(panel);
        self.knob.place(panel);
        self.edge.place(panel);
    }
}

/// A plain box of colour, drawn by `AppKit`, that follows the window's size.
fn frame_box(mtm: MainThreadMarker, frame: NSRect, radius: f64, border: f64) -> Retained<NSBox> {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
    b.setCornerRadius(radius);
    b.setBorderWidth(border);
    b.setFillColor(&objc2_app_kit::NSColor::clearColor());
    b.setBorderColor(&objc2_app_kit::NSColor::clearColor());
    b.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    b
}

pub struct App {
    pub mtm: MainThreadMarker,
    pub store: Store,
    pub views: ViewState,
    /// The sidebar's own tweens, kept through a page change so its highlight can glide to the
    /// page clicked while the page itself shows at once.
    pub sidebar_tweens: crate::ui::motion::Tweens,
    pub surfaces: HashMap<Surface, SurfaceState>,
    /// None until first shown, and again once closed: see `window_closed`.
    pub window: Option<MainWindow>,
    status_item: Option<Retained<NSStatusItem>>,
    pub fields: HashMap<&'static str, Retained<NSSearchField>>,
    /// The menu bar image's key and spoken label, as last set.
    status_drawn: Option<(String, String)>,
    last_page: Option<Page>,
    /// Where the page's cards stood at its last layout, for holding the scroll position.
    placed: Vec<crate::kit::Placed>,
    /// A `refresh` is queued for the next run-loop turn.
    refresh_queued: bool,
    pub page_state: pages::PageState,
    /// The menu or tooltip floating over the window, if any.
    pub overlay: overlay::Overlay,
    /// The summary over the camera notch, if this Mac has one and it is on.
    pub notch: notch::Notch,
}

impl App {
    /// Called when a reading comes in.
    pub fn ingest(&mut self, snapshot: Snapshot, values: HashMap<loop_core::history::MetricKey, f64>, health: Health, insights: Vec<Insight>, minute_finished: bool) {
        self.store.ingest(snapshot, values, health, insights, minute_finished);
        self.refresh();
        crate::perf::mark("first reading on show");
    }

    /// Brings everything on show up to date with the store, once on the next run-loop turn
    /// however many times it is asked for before then.
    pub fn refresh(&mut self) {
        if !std::mem::replace(&mut self.refresh_queued, true) {
            post(|app| {
                app.refresh_queued = false;
                app.refresh_now();
            });
        }
    }

    /// `refresh`, at once: for a caller that draws or lays out right after.
    pub fn refresh_now(&mut self) {
        self.refresh_status_item();
        self.notch_refresh();
        if self.store.window_visible {
            if self.last_page != Some(self.store.page) {
                self.last_page = Some(self.store.page);
                // A page change shows at once, however it came.
                self.views.tweens.forget();
                pages::page_changed(self);
                if let Some(w) = &self.window {
                    w.scroll_to(0.0);
                }
            }
            self.layout();
            self.redraw(Surface::Sidebar);
            self.redraw(Surface::Page);
        }
    }

    /// A later look at a surface's spare pixel buffers, from the canvas itself.
    pub fn settle_buffers(&self, surface: Surface) {
        for v in self.canvases(surface) {
            v.settle_done();
        }
    }

    /// The display is about to show a frame and something on `surface` is on its way: the page
    /// is laid out again if what moves changes its height, and drawn.
    fn next_frame(&mut self, surface: Surface) {
        // Only what changes the page's height needs it measured again at each frame.
        let reflowing = self.surfaces.get(&Surface::Page).is_some_and(|s| s.passes.iter().any(|t| t.reflow));
        if surface == Surface::Page && (reflowing || self.views.tweens.reflowing()) {
            self.layout();
        }
        self.redraw(surface);
    }

    pub fn redraw(&self, surface: Surface) {
        for v in self.canvases(surface) {
            v.setNeedsDisplay(true);
        }
    }

    /// Every canvas a surface is drawn in: the page's tiles, or the one.
    fn canvases(&self, surface: Surface) -> Vec<Retained<CanvasView>> {
        match (surface, &self.window) {
            (Surface::Page, Some(w)) => w.page_canvases(),
            _ => self.canvas(surface).map(objc2::Message::retain).into_iter().collect(),
        }
    }

    fn canvas(&self, surface: Surface) -> Option<&CanvasView> {
        if surface == Surface::Notch {
            return self.notch.view();
        }
        let w = self.window.as_ref()?;
        Some(match surface {
            Surface::Sidebar => &w.sidebar,
            Surface::Notch => return None,
            Surface::Page => &w.page,
            Surface::Overlay => w.overlay.view()?,
        })
    }

    /// Trades the views' tweens for the ones a surface keeps of its own (the sidebar's and the
    /// notch's), and back: they must outlast the page's, which are forgotten with each page.
    fn swap_own_tweens(&mut self, surface: Surface, views: &mut ViewState) {
        match surface {
            Surface::Sidebar => std::mem::swap(&mut views.tweens, &mut self.sidebar_tweens),
            Surface::Notch => std::mem::swap(&mut views.tweens, &mut self.notch.tweens),
            Surface::Page | Surface::Overlay => {}
        }
    }

    /// Renders a surface: measuring when `dry`, drawing otherwise. Returns its height.
    fn render(&mut self, surface: Surface, bounds: Rect, dry: bool) -> f64 {
        let started = crate::perf::enabled().then(std::time::Instant::now);
        let state = self.surfaces.entry(surface).or_default();
        let (mouse, pressed) = (state.mouse, state.pressed);
        let mut views = std::mem::take(&mut self.views);
        self.swap_own_tweens(surface, &mut views);
        views.tweens.begin();
        let (h, hits) = {
            let mut ui = Ui::new(dry, mouse, pressed, &mut views);
            ui.still = snapshot::active();
            ui.reduce = crate::ui::motion::reduced();
            ui.view = (!dry && surface == Surface::Page).then_some(bounds);
            let guided = !dry && matches!(surface, Surface::Sidebar | Surface::Page) && crate::ui::guides::enabled();
            if guided {
                crate::ui::guides::begin();
            }
            let h = match surface {
                Surface::Sidebar => sidebar::render(self, &mut ui, bounds),
                Surface::Page => pages::render_page(self, &mut ui, bounds),
                Surface::Overlay => overlay::render(self, &mut ui, bounds),
                Surface::Notch => notch::render(self, &mut ui, bounds),
            };
            if guided {
                crate::ui::guides::finish(&ui.p, bounds, if surface == Surface::Page { "page" } else { "sidebar" }, &ui.hits);
            }
            (h, ui.hits)
        };
        let (moving, reflow) = (views.tweens.moving(), views.tweens.reflowing());
        self.swap_own_tweens(surface, &mut views);
        self.views = views;
        if !dry {
            let state = self.surfaces.entry(surface).or_default();
            // The page's tiles each keep their own pass, and it moves while any of them does.
            if surface != Surface::Page {
                state.passes.clear();
            }
            state.record(tiles::Pass { rect: bounds, hits, moving, reflow });
            let moving = state.passes.iter().any(|t| t.moving);
            let stopped = state.moving && !moving;
            state.moving = moving;
            if let Some(v) = self.canvas(surface) {
                v.keep_moving(moving);
            }
            // Laid out at its own height again once still: while moving it only grows.
            if stopped && surface == Surface::Page {
                post(|app| {
                    app.layout();
                    app.redraw(Surface::Page);
                });
            }
        }
        if let Some(started) = started {
            crate::perf::record(surface, self.store.page, dry, started.elapsed(), h);
        }
        h
    }

    /// The card the reader is at, and how far its top is below the top of what is shown: the first
    /// card (by a name no other card has) whose bottom is on show or below. None at the very top,
    /// where growth below is what the reader should see, while the reader is scrolling (the
    /// pointer's wheel is the one moving the page then), or when no named card is there.
    fn scroll_anchor(&self, scroll: &NSScrollView) -> Option<(u64, f64)> {
        let top = scroll.contentView().bounds().origin.y;
        if top <= 0.5 || delegate::page_scrolling() {
            return None;
        }
        let (key, card_top, _) = *self.placed.iter().find(|p| p.2 > top + 1.0)?;
        // A name two cards share can't say which one it was.
        (self.placed.iter().filter(|p| p.0 == key).count() == 1).then_some((key, card_top - top))
    }

    /// Sizes the page to its content, and places its native fields.
    pub fn layout(&mut self) {
        let Some((scroll, doc)) = self.window.as_ref().map(|w| (w.scroll.clone(), w.doc.clone())) else { return };
        let size = scroll.contentSize();
        let bounds = Rect::new(0.0, 0.0, size.width, size.height);
        // As tall as what the page shows, not the window: below a short page the scroll view's
        // own background, the same shade, fills in, and the canvas has that many fewer pixels to
        // paint and keep. A snapshot keeps the window's full height.
        let anchor = self.scroll_anchor(&scroll);
        crate::kit::begin_placing();
        let content = self.render(Surface::Page, bounds, true).ceil();
        self.placed = crate::kit::take_placed();
        let frame = doc.frame();
        let moving = self.surfaces.get(&Surface::Page).is_some_and(|s| s.moving);
        let h = if snapshot::active() {
            content.max(size.height)
        } else if moving {
            // While something moves, the canvas only grows, and in steps, so that its pixels
            // aren't made anew at every frame; it takes its own height again once still.
            ((content / 256.0).ceil() * 256.0).max(frame.size.height)
        } else {
            content.max(1.0)
        };
        if (frame.size.height - h).abs() > 0.5 || (frame.size.width - size.width).abs() > 0.5 {
            doc.setFrameSize(NSSize::new(size.width, h));
        }
        if let (Some((key, offset)), Some(w)) = (anchor, &self.window)
            && let Some(now) = self.placed.iter().find(|p| p.0 == key)
        {
            // Held to the card it showed: what changed above it moves the scroll, not the card.
            let at = now.1 - offset;
            if (at - scroll.contentView().bounds().origin.y).abs() > 0.5 {
                w.scroll_to(at);
            }
        }
        self.place_tiles();
        pages::place_native(self);
        if self.store.apps.requests.scroll && let Some((y, h)) = self.page_state.apps.open_y {
            self.store.apps.requests.scroll = false;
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
            if let (Some(t), Some(w)) = (target, &self.window) {
                w.scroll_to(t);
            }
        }
    }

    // MARK: The menu bar item

    fn build_status_item(&mut self) {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
        if let Some(button) = item.button(self.mtm) {
            with_delegate(|d| unsafe { button.setTarget(Some(d)) });
            unsafe { button.setAction(Some(sel!(statusClicked:))) };
            button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
        }
        self.status_item = Some(item);
        self.refresh_status_item();
    }

    pub fn refresh_status_item(&mut self) {
        let Some(item) = self.status_item.clone() else { return };
        let Some(button) = item.button(self.mtm) else { return };
        let label = crate::status::accessibility_label(&self.store);
        let dark = button.effectiveAppearance().name().to_string().contains("Dark");
        let look = crate::status::look(&self.store, crate::status::Bar { dark, awake: crate::toggles::awake::is_on() });
        let key = look.key();
        // A new image is drawn only when it would look different: macOS then redraws the item
        // in every display's menu bar. The spoken label follows every reading by itself.
        let (same_look, same_label) = match &self.status_drawn {
            Some((k, l)) => (*k == key && button.image().is_some(), *l == label),
            None => (false, false),
        };
        if !same_look {
            button.setImage(Some(&crate::status::image(&look)));
        }
        if !same_label {
            button.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        }
        self.status_drawn = Some((key, label));
    }

    pub fn settings_changed(&mut self) {
        self.store.settings.save();
        crate::tweaks::apply(&self.store.settings.tweaks);
        self.store.update_options();
        self.status_drawn = None;
        self.notch_sync();
        self.refresh();
    }

    /// A click on the menu bar item shows its menu.
    fn status_clicked(&mut self) {
        self.show_status_menu();
    }

    pub fn toggle_pause(&mut self) {
        let p = !self.store.paused;
        self.store.set_paused(p);
        self.status_drawn = None;
        self.refresh();
    }

    pub fn quit(&mut self) {
        let app = NSApplication::sharedApplication(self.mtm);
        // Stopped here, inside the app: `terminate` runs `will_terminate` while the app is borrowed,
        // where it can't reach it. `stop` does nothing the second time.
        post(move |app_| {
            app_.store.stop();
            app.terminate(None);
        });
    }

    // MARK: The window

    pub fn show_window(&mut self) {
        let ns_app = NSApplication::sharedApplication(self.mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        if self.window.is_none() {
            self.window = Some(self.build_window());
        }
        self.window_changed(WindowChange::Shown);
        self.last_page = None;
        if let Some(w) = &self.window {
            w.window.makeKeyAndOrderFront(None);
            w.window.makeFirstResponder(Some(&*w.sidebar));
        }
        #[allow(deprecated, reason = "the replacement `activate` is only polite, and Loop must come forward")]
        ns_app.activateIgnoringOtherApps(true);
        self.refresh_now();
    }

    /// ⌘Q: looks like quitting (the window, the Dock icon and the menus go, and the app before
    /// takes over) while Loop keeps running in the menu bar. Opening the window brings the Dock
    /// icon back.
    pub fn close_window(&mut self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.window.isVisible()) {
            w.window.performClose(None);
        }
        let ns_app = NSApplication::sharedApplication(self.mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        ns_app.deactivate();
    }

    /// Moves the keyboard from the Apps search into its list, opening the first row if none is.
    pub fn focus_apps_list(&mut self) {
        if self.store.page != Page::Apps {
            return;
        }
        if let Some(first) = self.page_state.apps.order.first().cloned() {
            if pages::apps::open_app(self).is_none() {
                self.store.apps.selection = Some(crate::pages::apps::Selection::App(first));
            }
            self.store.apps.requests.scroll = true;
        }
        if let Some(w) = &self.window {
            w.window.makeFirstResponder(Some(&*w.page));
        }
        self.refresh();
    }

    pub fn show_page(&mut self, page: Page) {
        self.store.go(page);
        self.show_window();
    }

    /// The titled window itself: dark, centred, its saved frame restored and its delegate set.
    fn window_chrome(mtm: MainThreadMarker) -> Retained<NSWindow> {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::FullSizeContentView;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WINDOW_W, WINDOW_H)),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Loop"));
        // Dark whatever the system is, so the parts AppKit draws (scrollers, fields, menus) match.
        // Only the window: the menu bar item is drawn for the menu bar's own appearance.
        window.setAppearance(unsafe { objc2_app_kit::NSAppearance::appearanceNamed(objc2_app_kit::NSAppearanceNameDarkAqua) }.as_deref());
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarAppearsTransparent(true);
        window.setMovableByWindowBackground(false);
        window.setExcludedFromWindowsMenu(true);
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        window.center();
        window.setFrameAutosaveName(ns_string!("LoopMainWindow"));
        // Only where it was is remembered: a frame saved at another size takes the one size,
        // keeping its top edge.
        let mut f = window.frame();
        if f.size.width != WINDOW_W || f.size.height != WINDOW_H {
            f.origin.y += f.size.height - WINDOW_H;
            f.size = NSSize::new(WINDOW_W, WINDOW_H);
            window.setFrame_display(f, false);
        }
        with_delegate_class(|d| window.setDelegate(Some(ProtocolObject::from_ref(d))));
        window
    }

    /// The page's panel: a scroll view clipped to rounded corners, over a document holding the
    /// page's canvas. Placed by `place_panel`.
    fn page_panel(mtm: MainThreadMarker, content: &NSView, bounds: NSRect) -> (Retained<NSScrollView>, Retained<DocumentView>, Retained<CanvasView>) {
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), bounds);
        scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        scroll.setDrawsBackground(true);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        // The page is clipped to the panel's rounded corners.
        scroll.setWantsLayer(true);
        if let Some(layer) = scroll.layer() {
            layer.setCornerRadius(material::MEDIUM_RADIUS);
            layer.setMasksToBounds(true);
        }
        let page = CanvasView::new(mtm, Surface::Page);
        let doc = DocumentView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), scroll.contentSize()));
        page.setFrame(doc.bounds());
        doc.addSubview(&page);
        scroll.setDocumentView(Some(&doc));
        content.addSubview(&scroll);
        (scroll, doc, page)
    }

    /// What the pointer rests on is looked at again as the page scrolls under it.
    fn observe_page_scroll(scroll: &NSScrollView) {
        let clip = scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        with_delegate(|d| unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                d,
                sel!(pageScrolled:),
                Some(NSViewBoundsDidChangeNotification),
                Some(&clip),
            );
        });
    }

    fn build_window(&self) -> MainWindow {
        let mtm = self.mtm;
        let window = Self::window_chrome(mtm);
        let content = window.contentView().unwrap_or_else(|| {
            let view = NSView::new(mtm);
            window.setContentView(Some(&view));
            view
        });
        let bounds = content.bounds();
        let backdrop = frame_box(mtm, bounds, 0.0, 0.0);
        content.addSubview(&backdrop);
        let sidebar = CanvasView::new(mtm, Surface::Sidebar);
        sidebar.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SIDEBAR_WIDTH, bounds.size.height)));
        sidebar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        content.addSubview(&sidebar);

        let (scroll, doc, page) = Self::page_panel(mtm, &content, bounds);
        // Its edge over it: the ring, and the shade cast inside it, still as the page scrolls.
        let edge = crate::ui::edge::PanelEdge::new(mtm);
        content.addSubview(&edge);
        let knob = ScrollKnob::attach(mtm, &scroll, &content);
        Self::observe_page_scroll(&scroll);

        let w = MainWindow { window, sidebar, doc, page, tiles: std::cell::RefCell::new(Vec::new()), scroll, knob, backdrop, edge, overlay: overlay::Shown::None, leaving: None };
        w.paint_frame();
        w.place_panel(crate::settings::WINDOW_FRAME);
        w
    }

    /// The one place that decides whether the window is on show, which sets how fast and how
    /// much Loop samples (`Store::update_options`). Shown and restored count at once: `AppKit`
    /// reports the window uncovered only a moment later, and the page has to draw now.
    fn window_changed(&mut self, change: WindowChange) {
        let visible = match change {
            WindowChange::Shown | WindowChange::Restored => true,
            WindowChange::Closed | WindowChange::Minimized => false,
            WindowChange::Occlusion => {
                // A minimized window keeps its own state until it is restored.
                let Some(w) = self.window.as_ref().map(|w| &w.window).filter(|w| !w.isMiniaturized()) else { return };
                w.isVisible() && w.occlusionState().contains(NSWindowOcclusionState::Visible)
            }
        };
        let uncovered = visible && !self.store.window_visible;
        self.store.set_window_visible(visible);
        // `show_window` draws for itself once the window is in front.
        if (uncovered && change == WindowChange::Occlusion) || change == WindowChange::Restored {
            self.refresh();
        }
    }

    fn window_closed(&mut self) {
        self.window_changed(WindowChange::Closed);
        // A closed window is let go entirely, once it is off screen: the window server holds
        // on to a kept window's last frame, tens of megabytes, for as long as it exists. It is
        // built again, where it was, the next time it is asked for.
        post(|app| {
            if app.window.as_ref().is_some_and(|w| w.window.isVisible()) {
                return;
            }
            let Some(w) = app.window.take() else { return };
            w.window.setDelegate(None);
            with_delegate(|d| unsafe {
                NSNotificationCenter::defaultCenter().removeObserver_name_object(
                    d,
                    Some(NSViewBoundsDidChangeNotification),
                    Some(&w.scroll.contentView()),
                );
            });
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(&w.knob) };
            for field in app.fields.values() {
                field.removeFromSuperview();
            }
            if let Some(s) = app.surfaces.get_mut(&Surface::Page) {
                s.passes.clear();
            }
            // A menu or tip left open belonged to the window that is going; its canvas went with it.
            app.overlay = overlay::Overlay::Closed;
            if let Some(s) = app.surfaces.get_mut(&Surface::Overlay) {
                *s = Default::default();
            }
        });
        let ns_app = NSApplication::sharedApplication(self.mtm);
        post(move |app| {
            // Not while a window is up again (reopened before this ran).
            if app.window.as_ref().is_none_or(|w| !w.window.isVisible()) {
                ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            }
        });
    }

    /// `loop://open` shows the window, optionally on a page, with Apps filtered or its busiest
    /// app selected.
    fn open_link(&mut self, url: &str, attempt: u32) {
        let Some(LoopLink { page, filter, select_top }) = LoopLink::parse(url) else { return };
        if filter.is_some() || select_top {
            // The busiest app can't be picked before the first reading: try again shortly.
            if select_top && !self.store.has_data && attempt < 40 {
                let url = url.to_string();
                dispatch_after(0.25, move || post(move |app| app.open_link(&url, attempt + 1)));
                return;
            }
            let busiest = if select_top { self.busiest_app_matching(filter.as_deref().unwrap_or("")) } else { None };
            match busiest {
                Some(id) => self.store.reveal_app(&id),
                None => self.store.go(Page::Apps),
            }
            if let Some(f) = filter {
                pages::apps::set_search(self, f);
            }
        } else if let Some(p) = page {
            self.store.go(p);
        }
        self.show_window();
    }

    /// The app using the most CPU of those `filter` matches, matched the way the Apps page
    /// matches, so the app picked is one it lists.
    fn busiest_app_matching(&self, filter: &str) -> Option<String> {
        let query = ProcessQuery::new(filter);
        let s = &self.store.snapshot;
        let by_pid: HashMap<_, _> = s.processes.processes.iter().map(|p| (p.pid, p)).collect();
        let ports = pages::apps::ports_by_pid(s);
        s.processes
            .apps
            .iter()
            .filter(|a| {
                let members: Vec<_> = a.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
                query.is_empty() || query.matches(&pages::apps::app_subject(a, &members, &ports), Scope::All)
            })
            .max_by(|a, b| a.cpu.total_cmp(&b.cpu))
            .map(|a| a.id.clone())
    }
}

// MARK: - Entry points from the canvas views

pub fn draw(surface: Surface, bounds: Rect) {
    // The page canvas fills the whole of its frame, which may be taller than its content.
    if with(|app| app.render(surface, bounds, false)).is_none() {
        post(move |app| app.redraw(surface));
    }
}

/// The region at a point: the topmost one that does something, or else the topmost one there.
fn top_hit(hits: &[Hit], p: Point) -> Option<&Hit> {
    hits.iter()
        .rev()
        .find(|h| h.rect.contains(p) && (h.click.is_some() || h.menu.is_some() || h.tip.is_some()))
        .or_else(|| hits.iter().rev().find(|h| h.rect.contains(p)))
}


/// How far a wheel's notch counts as scrolling over the notch's panel: a whole step.
pub const NOTCH_SCROLL_STEP: f64 = notch::SCROLL_STEP;

/// A scroll over the notch's panel.
pub fn notch_scroll(dy: f64, began: bool) {
    with(|app| notch::scroll(app, dy, began));
}

/// What the pointer did, or where it now is as the page scrolls under it.
pub fn pointer(surface: Surface, kind: MouseKind, p: Point) {
    // Under a scrolling page, hovers wait for it to rest (`delegate::page_scrolling`).
    if surface == Surface::Page && kind == MouseKind::Move && delegate::page_scrolling() {
        return;
    }
    let mut run: Option<Action> = None;
    with(|app| {
        // Out of one of the page's tiles into the next is still over the page.
        let kind = if surface == Surface::Page && kind == MouseKind::Exit && app.page_shows(p) { MouseKind::Move } else { kind };
        let state = app.surfaces.entry(surface).or_default();
        let before_top = state.top;
        state.mouse = if kind == MouseKind::Exit { None } else { Some(p) };
        let hit = state.mouse.and_then(|m| top_hit(state.hits_at(m), m)).cloned();
        state.top = hit.as_ref().map(|h| (h.id, h.rect));
        if surface == Surface::Notch {
            notch::pointer(app, kind);
        }
        let state = app.surfaces.entry(surface).or_default();
        match kind {
            MouseKind::Down => {
                state.pressed = hit.as_ref().filter(|h| h.click.is_some()).map(|h| h.id);
                // Round a menu's panel is room for its shadow, over whatever is under it (a select
                // pressed again): a click there is outside the menu, and closes it.
                if surface == Surface::Overlay && hit.is_none() {
                    post(App::close_overlay);
                }
            }
            MouseKind::Up => {
                if let (Some(pid), Some(h)) = (state.pressed, &hit) && h.id == pid {
                    run.clone_from(&h.click);
                }
                state.pressed = None;
            }
            MouseKind::Right => {
                run = hit.as_ref().and_then(|h| h.menu.clone());
            }
            MouseKind::Drag | MouseKind::Move | MouseKind::Exit => {}
        }
        let moved_top = before_top != state.top;
        let live = hit.as_ref().is_some_and(|h| h.click.is_none() && h.menu.is_none());
        // A chart under the pointer is redrawn as the pointer moves along it.
        if moved_top || live || kind != MouseKind::Move {
            app.redraw(surface);
        }
        // The topmost region there speaks for itself in a tooltip, so a control drawn over a row
        // says its own; one with nothing to say closes any tooltip showing.
        if !matches!(surface, Surface::Overlay | Surface::Notch) {
            match (&hit, kind) {
                (Some(h), MouseKind::Move) if h.tip.is_some() => app.rest_on_tip(surface, h.id, h.rect, h.tip.clone().unwrap_or_default()),
                _ => app.leave_tip(),
            }
        }
    });
    if let Some(a) = run {
        post(move |app| {
            let started = std::time::Instant::now();
            a(app);
            crate::perf::slow("click action", started.elapsed());
            let started = std::time::Instant::now();
            app.refresh();
            crate::perf::slow("refresh after click", started.elapsed());
        });
    }
}

pub fn key(surface: Surface, event: &NSEvent) -> bool {
    let code = event.keyCode();
    if surface == Surface::Overlay {
        return with(|app| app.overlay_key(code)).unwrap_or(false);
    }
    if surface == Surface::Notch {
        return false;
    }
    with(|app| {
        // What a key changes shows at once.
        app.views.tweens.hold_still();
        pages::key(app, surface, code)
    })
    .unwrap_or(false)
}

/// The display is about to show a frame, and something on `surface` is moving.
pub fn frame_due(surface: Surface) {
    with(|app| app.next_frame(surface));
}
