//! The notch summary: on a Mac with a camera notch, pointing at the notch grows a black panel out
//! of it with the lead readings and the most serious alert; a click opens the Overview.
//!
//! - Idle, a window over the notch (above the menu bar, on every space, never key) shows a black
//!   shape just inside it; resting on it for `HOVER_DELAY` springs the panel out. While open, the
//!   pointer leaving the window (`POLL` backing it up) and staying away for `LEAVE_DELAY` closes it.
//! - Light while open: it paints only when something changes (a reading's figures, the pointer
//!   on a button, a motion), meters take a new share at once, and the glass is touched only
//!   when its frame or strength changes.
//! - Content draws on a pane of clear glass (`sync_glass`) cut out of the black (`cut_pane`) and
//!   rimmed (`draw_pane`); a snapshot has no glass, so `draw_pane` fills a stand-in.
//! - A peek (`peek.rs`) opens the panel by itself for `PEEK_HOLD` with a new alert or the charger
//!   just plugged in, while Loop's window is not on show; icon and figure sit in the `ears`.
//! - The readings (`readings.rs`) have two band buttons: power swaps them for the open apps
//!   (`quit.rs`), calendar for a month (`month.rs`). A swap keeps the old state fading out
//!   (`Notch::leaving`); what leaves a list fades where it was (`trail.rs`).
//! - Windows are made again when the displays change, and taken down when the setting goes off or
//!   no display has a notch.

use super::{dispatch_after, post, App};
use crate::kit::{active_alerts, stack_on, unit_gap, TICK_H};
use crate::store::Peek;
use crate::ui::canvas::{CanvasView, MouseKind, Surface};
use crate::ui::ctx::{action, id, lit, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion::{self, Curve, Tweens};
use crate::ui::paint::{Align, Painter, Path};
use crate::ui::theme::{icon, palette, severity_color, text, vivid, Color, Typo};
use crate::ui::widgets::{write, write_width};
use loop_core::insights::Severity;
use loop_core::models::Pid;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplicationDidChangeScreenParametersNotification, NSView, NSGlassEffectView, NSGlassEffectViewStyle, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSScreen, NSStatusWindowLevel, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::cell::Cell;
use std::collections::HashSet;
use std::time::Instant;

/// Pointer rests on the notch before opening; away before closing. Leaving is told by the window;
/// `POLL` only backs that up while open.
const HOVER_DELAY: f64 = 0.15;
const LEAVE_DELAY: f64 = 0.3;
const POLL: f64 = 1.0;
/// A peek stays open at least this long.
const PEEK_HOLD: f64 = 4.0;

/// How far inside the notch the idle shape stays, and the shoulders joining the open panel to the
/// display's top.
const INSET: f64 = 2.0;
const SHOULDER: f64 = 8.0;
/// Springs: opening width then height; closing, quicker; `RESIZE` eases a new size once open.
const OPEN_H: f64 = 0.44;
const RESIZE: f64 = 0.2;
const CLOSE_W: f64 = 0.28;
const CLOSE_H: f64 = 0.22;
/// The window is this much bigger than the panel, so the spring's overshoot is never cut off.
const ROOM: f64 = 1.04;
const CONTENT_TRAVEL: f64 = 6.0;
/// Room beside the readings, a meter's bar height, the alert line's height, the power symbol.
const PAD_X: f64 = 24.0;
const BAR_H: f64 = TICK_H;
const ALERT_H: f64 = 20.0;
const QUIT_SYMBOL: &str = "power";
/// The alert's widest words, and the gap after its icon.
const ALERT_MAX_W: f64 = 420.0;
const ICON_GAP: f64 = 6.0;
/// The room between an ear's content and the panel's side.
const EAR_PAD: f64 = 14.0;
/// How far a figure sits below its line's middle, so its digits are on the band's middle.
const FIGURE_NUDGE: f64 = 0.5;
/// The corners of the notch's tiles: a quit row's tint, the Quit button and today's tile.
const TILE_RADIUS: f64 = 10.0;

/// Content sits on a glass pane (`STAND_IN` in a snapshot) `PANE_INSET` in from the panel's sides
/// and bottom, so the panel's corners (`PANEL_RADIUS`) are concentric with its own. `PANE_PAD` is
/// the room above and below a list or grid on it.
const PANE_INSET: f64 = 8.0;
const PANE_RADIUS: f64 = crate::ui::theme::material::MEDIUM_RADIUS;
const PANEL_RADIUS: f64 = PANE_RADIUS + PANE_INSET;
const PANE_PAD: f64 = 16.0;
/// From a `BODY` line's top to its capitals, so padding is measured to ink (`BASE_AIR`: the bottom).
const CAP_AIR: f64 = 4.5;
const STAND_IN: Color = palette::GRAY_2;
const PANE_TRACK: Color = palette::GRAY_10.alpha(0.2);
/// A reading's label, figure and unit on the pane: a step larger and heavier than the app's own.
const PANE_LABEL: text::Style = text::Style { typo: Typo { size: 13.0, weight: 500, ..text::META.typo }, ink: palette::GRAY_10 };
const PANE_FIGURE: text::Style = text::Style { typo: Typo { weight: 600, ..text::TITLE.typo }, ..text::TITLE };
const UNIT_ALPHA: f64 = 0.7;
const PANE_UNIT: text::Style = text::Style { typo: Typo { weight: 400, ..PANE_LABEL.typo }, ink: palette::GRAY_10.alpha(UNIT_ALPHA) };

/// Tween keys: panel width and height, content fade, a swapped-in view's fade, the calendar's
/// month, how strong the view a swap replaced still is, and the panel's own strength under Reduce Motion.
const WIDE: u64 = 1;
const TALL: u64 = 2;
const FADE: u64 = 3;
const VIEW: u64 = 4;
const MONTH: u64 = 5;
const LEAVE: u64 = 6;
const SHAPE: u64 = 7;
const MOSTLY_OPEN: f64 = 0.6;
const METER_FILL: f64 = 0.3;

/// Where the notch is: the display's top centre, in screen coordinates (y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    mid_x: f64,
    top_y: f64,
    notch_w: f64,
    notch_h: f64,
}

impl Geo {
    fn frame(self, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(self.mid_x - w / 2.0, self.top_y - h), NSSize::new(w, h))
    }

    /// Whether the screen point `p` (y up) is in a `w` by `h` frame hanging from the top.
    fn holds(self, p: NSPoint, w: f64, h: f64) -> bool {
        (p.x - self.mid_x).abs() <= w / 2.0 && p.y <= self.top_y && p.y >= self.top_y - h
    }
}

fn find(mtm: MainThreadMarker) -> Option<Geo> {
    NSScreen::screens(mtm).iter().find_map(|s| {
        let top = s.safeAreaInsets().top;
        let (left, right) = (s.auxiliaryTopLeftArea(), s.auxiliaryTopRightArea());
        let notch_w = right.origin.x - (left.origin.x + left.size.width);
        if top <= 0.0 || notch_w <= 0.0 {
            return None;
        }
        let f = s.frame();
        Some(Geo { mid_x: f.origin.x + f.size.width / 2.0, top_y: f.origin.y + f.size.height, notch_w, notch_h: top })
    })
}

pub fn present(mtm: MainThreadMarker) -> bool {
    find(mtm).is_some()
}

define_class!(
    /// Told when the displays change.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(screensChanged:))]
        fn screens_changed(&self, _n: &NSNotification) {
            post(App::notch_sync);
        }
    }
);

struct Placed {
    window: Retained<NSWindow>,
    view: Retained<CanvasView>,
    glass: Retained<NSGlassEffectView>,
    /// Where and how strong the glass was last put, so an unchanged frame leaves it alone.
    glass_at: Cell<Option<(Rect, f64, f64)>>,
}

struct Peeking {
    peek: Peek,
    since: Instant,
    /// When the panel first was mostly open for it, where its beats count from (set while drawing).
    mostly: Cell<Option<Instant>>,
    /// Which of its two lines (0 or 1) this peek is in, and the peek it replaced, in the other.
    slot: usize,
    previous: Option<Peek>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Readings,
    Quit,
    Calendar,
}

/// What the notch summary holds: its window, the panel's state and the timers'.
#[derive(Default)]
pub struct Notch {
    placed: Option<Placed>,
    geo: Option<Geo>,
    target: Option<Retained<Target>>,
    open: bool,
    /// Bumped by everything that makes a pending timer stale.
    stamp: u64,
    size: (f64, f64),
    /// When the panel last sprang to a size the person asked for (opening, a band button): it springs, not eases, until settled.
    sprung: Option<Instant>,
    /// What the open panel shows, built once a reading, not once a frame; and the state a swap
    /// just replaced, fading out (`LEAVE`).
    layout: Option<Layout>,
    leaving: Option<Layout>,
    away: Option<Instant>,
    /// Bumped by each new look for the pointer, so only the latest stays pending.
    watch: u64,
    /// The peek the panel opened for, kept while it closes; `serial` counts them so each one's
    /// motion is its own.
    peeking: Option<Peeking>,
    serial: u64,
    /// What the open panel shows, and in the calendar how many months from the current one.
    mode: Mode,
    month: i32,
    /// Scrolling: how far the gesture has gone, when it last moved, and whether it has stepped.
    scroll: (f64, Option<Instant>, bool),
    /// Apps the person has spared, and apps already asked to quit (hidden at once).
    spared: HashSet<Pid>,
    asked: HashSet<Pid>,
    /// Until when quitting is off, after a quit from a row (`QUIT_GUARD`).
    quit_guard: Option<Instant>,
    fake_apps: Option<Vec<QuitRow>>,
    pub tweens: Tweens,
}

impl Notch {
    pub fn view(&self) -> Option<&CanvasView> {
        self.placed.as_ref().map(|p| &*p.view)
    }
}

impl App {
    /// Makes the notch's window match the setting and the displays (made again when the notch moved).
    pub fn notch_sync(&mut self) {
        let enabled = self.store.settings.notch_summary;
        let geo = if enabled { find(self.mtm) } else { None };
        if !enabled && let Some(t) = self.notch.target.take() {
            // SAFETY: the target was added as an observer below.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(&t) };
        }
        if self.notch.placed.is_some() && self.notch.geo == geo {
            return;
        }
        self.notch_teardown();
        if enabled && self.notch.target.is_none() {
            let target: Retained<Target> = unsafe { msg_send![super(self.mtm.alloc::<Target>().set_ivars(())), init] };
            // SAFETY: the target is held here until the setting goes off.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(&target, sel!(screensChanged:), Some(NSApplicationDidChangeScreenParametersNotification), None);
            }
            self.notch.target = Some(target);
        }
        if let Some(geo) = geo {
            self.notch.geo = Some(geo);
            self.notch.placed = Some(build(self.mtm, geo));
        }
    }

    fn notch_teardown(&mut self) {
        if let Some(p) = self.notch.placed.take() {
            p.view.keep_moving(false);
            p.window.orderOut(None);
            p.window.close();
        }
        self.notch.geo = None;
        self.notch.open = false;
        self.notch.stamp += 1;
        self.notch.away = None;
        self.notch.peeking = None;
        self.notch.tweens = Tweens::default();
    }

    /// The pointer is on the notch's window: the panel opens once it has rested there.
    fn notch_hovered(&mut self) {
        if self.notch.open {
            return;
        }
        // Back on the panel while it is still closing: it opens again at once, from where it is.
        if self.notch_closing() {
            self.notch.peeking = None;
            self.notch_open();
            return;
        }
        let stamp = self.notch.stamp;
        dispatch_after(HOVER_DELAY, move || post(move |app| app.notch_rested(stamp)));
    }

    fn notch_rested(&mut self, stamp: u64) {
        let Some(geo) = self.notch.geo else { return };
        if stamp != self.notch.stamp || self.notch.open || !geo.holds(NSEvent::mouseLocation(), geo.notch_w, geo.notch_h) {
            return;
        }
        self.notch.peeking = None;
        self.notch_open();
    }

    fn notch_closing(&self) -> bool {
        let (Some(p), Some(geo)) = (&self.notch.placed, self.notch.geo) else { return false };
        !self.notch.open && p.window.frame().size.height > geo.notch_h + 1.0
    }

    fn notch_open(&mut self) {
        if self.notch.open || !self.store.has_data {
            return;
        }
        self.notch.open = true;
        self.notch.mode = Mode::Readings;
        self.notch.layout = None;
        self.notch.leaving = None;
        self.notch.spared.clear();
        self.notch.asked.clear();
        self.notch.quit_guard = None;
        self.notch.sprung = Some(Instant::now());
        self.notch.stamp += 1;
        self.notch.away = None;
        self.notch_relayout();
        self.notch_watch_now();
    }

    /// While open: closes the panel once the pointer has been away from it and the notch for
    /// `LEAVE_DELAY` (and a peek's `PEEK_HOLD` is over), else looks again when that could be. The
    /// pointer leaving the window starts a new look (`watch` drops the one pending); `POLL` is
    /// only the fallback while it is inside.
    fn notch_watch(&mut self, stamp: u64, watch: u64) {
        let Some(geo) = self.notch.geo else { return };
        if stamp != self.notch.stamp || watch != self.notch.watch || !self.notch.open {
            return;
        }
        let at = NSEvent::mouseLocation();
        let (w, h) = window_size(self.notch.size);
        let delay = if geo.holds(at, geo.notch_w, geo.notch_h) || geo.holds(at, w, h) {
            self.notch.away = None;
            POLL
        } else {
            let gone = self.notch.away.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
            let held = self.notch.peeking.as_ref().map_or(0.0, |p| PEEK_HOLD - p.since.elapsed().as_secs_f64());
            let wait = (LEAVE_DELAY - gone).max(held);
            if wait <= 0.0 && bench().is_none() {
                self.notch_close();
                return;
            }
            if wait <= 0.0 { POLL } else { wait + 0.01 }
        };
        dispatch_after(delay, move || post(move |app| app.notch_watch(stamp, watch)));
    }

    /// Looks for the pointer now, dropping the look pending: when it left the window, or the panel opened.
    fn notch_watch_now(&mut self) {
        self.notch.watch += 1;
        let (stamp, watch) = (self.notch.stamp, self.notch.watch);
        self.notch_watch(stamp, watch);
    }

    pub fn notch_close(&mut self) {
        if !self.notch.open {
            return;
        }
        self.notch.open = false;
        self.notch.mode = Mode::Readings;
        self.notch.stamp += 1;
        self.redraw(Surface::Notch);
        let stamp = self.notch.stamp;
        dispatch_after(CLOSE_W.max(CLOSE_H) + 0.05, move || {
            post(move |app| {
                if stamp != app.notch.stamp || app.notch.open {
                    return;
                }
                if let (Some(p), Some(geo)) = (&app.notch.placed, app.notch.geo) {
                    p.window.setFrame_display(geo.frame(geo.notch_w, geo.notch_h), false);
                }
                app.redraw(Surface::Notch);
            });
        });
    }

    /// Opens the panel for the store's pending peek if it can show one now (the panel shut or on a
    /// peek, Loop's window not on show); a stale one is dropped.
    fn notch_peek(&mut self) {
        let Some(peek) = self.store.peek.as_ref() else { return };
        if loop_core::sys::now() - peek.at > 10.0 {
            self.store.peek = None;
            return;
        }
        let busy = self.notch.open && self.notch.peeking.is_none();
        if self.notch.geo.is_none() || busy || self.store.window_visible || !self.store.has_data {
            return;
        }
        let Some(peek) = self.store.peek.take() else { return };
        let replaced = self.notch.peeking.take().filter(|_| self.notch.open);
        let (slot, mostly, previous) = if let Some(old) = replaced {
            (old.slot ^ 1, old.mostly, Some(old.peek))
        } else {
            self.notch.serial += 1;
            (0, Cell::new(None), None)
        };
        self.notch.peeking = Some(Peeking { peek, since: Instant::now(), mostly, slot, previous });
        self.notch_open();
    }

    /// A new reading: an open panel shows it, painted only if it looks any different.
    pub(super) fn notch_refresh(&mut self) {
        self.notch_peek();
        match bench() {
            Some("open") if !self.notch.open => self.notch_open(),
            Some("cycle") if self.notch.open => return self.notch_close(),
            Some("cycle") => return self.notch_open(),
            _ => {}
        }
        if self.notch.open && !self.notch_resize() {
            self.redraw(Surface::Notch);
        }
    }

    fn notch_relayout(&mut self) {
        self.notch_resize();
        self.redraw(Surface::Notch);
    }

    /// The band's button for `target` was pressed: its state replaces the one on show (the readings,
    /// if it is the one on show), which fades out as the new one fades in; back to the state still
    /// fading out, it returns from where it is.
    fn notch_switch(&mut self, target: Mode) {
        let next = if self.notch.mode == target { Mode::Readings } else { target };
        let t = &mut self.notch.tweens;
        // Read without retargeting: `VIEW` is on its way to 1, `LEAVE` to 0.
        let shown = t.ease(VIEW, 1.0, motion::APPEAR);
        let fading = t.ease(LEAVE, 0.0, motion::VANISH);
        // Back to the state still fading out: it comes back from where it is, as it was.
        let returning = fading > 0.01 && self.notch.leaving.as_ref().and_then(Layout::mode) == Some(next);
        t.ease(LEAVE, shown, 0.0);
        t.ease(VIEW, if returning { fading } else { 0.0 }, 0.0);
        t.ease(MONTH, 0.0, 0.0);
        self.notch.mode = next;
        self.notch.month = 0;
        let current = self.notch.layout.take();
        self.notch.layout = if returning { self.notch.leaving.take() } else { None };
        self.notch.leaving = current;
        self.notch.sprung = Some(Instant::now());
        self.notch_relayout();
    }

    /// Lays the panel out again and gives the window its size; true when it looks just as it did.
    fn notch_resize(&mut self) -> bool {
        let Some(geo) = self.notch.geo else { return false };
        let layout = Layout::new(self, &Painter::new(true), geo);
        let panel = (layout.w, layout.h);
        let same = self.notch.layout.as_ref().is_some_and(|was| layout.looks_like(was));
        layout.enter(&mut self.notch.tweens, self.notch.layout.as_ref());
        self.notch.layout = Some(layout);
        let size = window_size(panel);
        if panel == self.notch.size && self.notch.open && self.notch.placed.as_ref().is_some_and(|p| p.window.frame().size.width >= size.0) {
            return same;
        }
        self.notch.size = panel;
        if let Some(p) = &self.notch.placed {
            // While open it only grows, so a panel easing to a smaller size isn't cut off on its way.
            let now = p.window.frame().size;
            let (w, h) = if self.notch.open && now.height > geo.notch_h + 1.0 { (size.0.max(now.width), size.1.max(now.height)) } else { size };
            p.window.setFrame_display(geo.frame(w, h), false);
        }
        false
    }
}

/// For measuring what the panel costs (`Scripts/perf.sh`): `--notch open` holds it open, `--notch
/// cycle` opens and closes it at each reading.
fn bench() -> Option<&'static str> {
    static BENCH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    BENCH.get_or_init(|| super::delegate::arg(&std::env::args().collect::<Vec<_>>(), "--notch").map(str::to_owned)).as_deref()
}

pub(super) fn pointer(app: &mut App, kind: MouseKind) {
    match kind {
        MouseKind::Move => app.notch_hovered(),
        MouseKind::Exit if app.notch.open => app.notch_watch_now(),
        MouseKind::Exit | MouseKind::Down | MouseKind::Up | MouseKind::Drag | MouseKind::Right => {}
    }
}

fn build(mtm: MainThreadMarker, geo: Geo) -> Placed {
    let frame = geo.frame(geo.notch_w, geo.notch_h);
    // SAFETY: a plain borderless window, closed by `notch_teardown`, never by AppKit on its own.
    let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(mtm.alloc(), frame, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false) };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    window.setHidesOnDeactivate(false);
    window.setLevel(NSStatusWindowLevel + 1);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    let size = NSRect::new(NSPoint::new(0.0, 0.0), frame.size);
    let fill = NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
    let container = NSView::initWithFrame(mtm.alloc(), size);
    container.setAutoresizingMask(fill);
    let glass = NSGlassEffectView::initWithFrame(mtm.alloc(), size);
    glass.setStyle(NSGlassEffectViewStyle::Clear);
    glass.setCornerRadius(PANE_RADIUS);
    glass.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    glass.setHidden(true);
    let view = CanvasView::new(mtm, Surface::Notch);
    view.setFrame(size);
    view.setAutoresizingMask(fill);
    container.addSubview(&glass);
    container.addSubview(&view);
    window.setContentView(Some(&container));
    window.setFrame_display(frame, false);
    window.orderFrontRegardless();
    Placed { window, view, glass, glass_at: Cell::new(None) }
}

/// Puts the glass under `pane` (flipped canvas points, `height` tall) at `alpha`, or hides it.
fn sync_glass(app: &App, pane: Option<(Rect, f64)>, height: f64) {
    let Some(p) = &app.notch.placed else { return };
    let at = pane.map(|(r, alpha)| (r, alpha, height));
    if p.glass_at.replace(at) == at {
        return;
    }
    match pane {
        Some((r, alpha)) => {
            p.glass.setFrame(NSRect::new(NSPoint::new(r.x, height - r.max_y()), NSSize::new(r.w, r.h)));
            p.glass.setAlphaValue(alpha);
            p.glass.setHidden(false);
        }
        None => p.glass.setHidden(true),
    }
}

/// What the panel shows: the readings (`rows_h` is their height, none with no reading), a peek
/// (`Notch::peeking`), the open apps, or a month.
enum Content {
    Readings { items: Vec<Item>, alert: Trail<Line>, rows_h: f64 },
    Peek,
    Quit(QuitList),
    Calendar(Calendar),
}

/// Where and how strong a state is drawn: the panel's middle and width, how far down, how faint,
/// and whether it takes clicks and steps (not a state a swap is fading out).
#[derive(Clone, Copy)]
struct Stage {
    geo: Geo,
    mid_x: f64,
    w: f64,
    dy: f64,
    alpha: f64,
    live: bool,
}

struct Layout {
    geo: Geo,
    content: Content,
    w: f64,
    h: f64,
}

impl Layout {
    /// The band state this layout shows (none for a peek).
    fn mode(&self) -> Option<Mode> {
        match self.content {
            Content::Readings { .. } => Some(Mode::Readings),
            Content::Quit(_) => Some(Mode::Quit),
            Content::Calendar(_) => Some(Mode::Calendar),
            Content::Peek => None,
        }
    }

    fn new(app: &App, p: &Painter, geo: Geo) -> Layout {
        if let Some(shown) = &app.notch.peeking {
            return Layout::for_peek(shown, p, geo);
        }
        let before = app.notch.layout.as_ref().map(|l| &l.content);
        match app.notch.mode {
            Mode::Quit => Layout::for_quit(app, geo, before),
            Mode::Calendar => Layout::for_calendar(app, p, geo, before),
            Mode::Readings => Layout::readings(app, p, geo, before),
        }
    }

    /// Sets up what is new since `before` to fade in, once, as this layout replaces it.
    fn enter(&self, tweens: &mut Tweens, before: Option<&Layout>) {
        match &self.content {
            Content::Readings { items, alert, .. } => {
                if !matches!(before.map(|l| &l.content), Some(Content::Readings { .. })) {
                    for item in items {
                        tweens.ease(motion::key(item.key, "grow"), 0.0, 0.0);
                    }
                }
                alert.seed(tweens);
            }
            Content::Quit(q) => {
                q.rows.seed(tweens);
                q.empty.seed(tweens);
                q.button.seed(tweens);
                for (_, b) in &q.button.live {
                    b.label.seed(tweens);
                }
                if q.rows.moved() {
                    tweens.arm_slide();
                }
            }
            Content::Peek | Content::Calendar(_) => {}
        }
    }
}

/// The width of a panel with `content` `side` in from the pane's sides, at least the band's need.
fn panel_width(geo: Geo, content: f64, side: f64) -> f64 {
    (content + (side + PANE_INSET) * 2.0).max(geo.notch_w + 108.0 * 2.0).ceil()
}

/// The window a panel of `panel` size needs: room for overshoot and shoulders.
fn window_size(panel: (f64, f64)) -> (f64, f64) {
    ((panel.0 * ROOM + SHOULDER * 2.0).ceil(), (panel.1 * ROOM).ceil())
}

/// A shape hanging from the top: round bottom corners, concave `shoulder`s at the top corners.
fn hanging(r: Rect, radius: f64, shoulder: f64) -> Path {
    const K: f64 = 0.552_284_75;
    let radius = radius.min(r.w / 2.0).min(r.h).max(0.0);
    let shoulder = shoulder.min(r.h - radius).max(0.0);
    let (c, s) = (radius * K, shoulder * K);
    let (l, t, rt, b) = (r.x, r.y, r.max_x(), r.max_y());
    let path = Path::new();
    path.move_to(Point::new(l - shoulder, t));
    path.line_to(Point::new(rt + shoulder, t));
    path.curve_to(Point::new(rt, t + shoulder), Point::new(rt + shoulder - s, t), Point::new(rt, t + shoulder - s));
    path.line_to(Point::new(rt, b - radius));
    path.curve_to(Point::new(rt - radius, b), Point::new(rt, b - radius + c), Point::new(rt - radius + c, b));
    path.line_to(Point::new(l + radius, b));
    path.curve_to(Point::new(l, b - radius), Point::new(l + radius - c, b), Point::new(l, b - radius + c));
    path.line_to(Point::new(l, t + shoulder));
    path.curve_to(Point::new(l - shoulder, t), Point::new(l, t + shoulder - s), Point::new(l - shoulder + s, t));
    path.close();
    path
}

fn travel(ui: &Ui, by: f64) -> f64 {
    if ui.reduce { 0.0 } else { by }
}

fn meta_typo(size: f64, line: f64, weight: u16) -> Typo {
    Typo { size, line, weight, ..text::META.typo }
}

/// Draws the notch's canvas: idle, a black shape inside the notch; open, the panel springing out
/// of it, its content fading in once it is mostly open.
pub fn render(app: &App, ui: &mut Ui, bounds: Rect) -> f64 {
    let Some(geo) = app.notch.geo else { return 0.0 };
    let open = app.notch.open;
    let (shut_w, shut_h) = (geo.notch_w - INSET * 2.0, geo.notch_h - INSET);
    let (full_w, full_h) = app.notch.size;
    let settled = app.notch.sprung.is_some_and(|at| at.elapsed().as_secs_f64() > OPEN_H + 0.05);
    // Under Reduce Motion the panel doesn't grow: it is drawn at its size and dissolves.
    let dissolve = ui.fade(SHAPE, lit(open), if open { motion::OPEN } else { motion::VANISH });
    let (w, h) = match (open || (ui.reduce && dissolve > 0.01), settled) {
        (true, false) => (ui.glide_with(WIDE, full_w, 0.4, Curve::Spring), ui.glide_with(TALL, full_h, OPEN_H, Curve::Spring)),
        (true, true) => (ui.glide_with(WIDE, full_w, RESIZE, Curve::EaseOut), ui.glide_with(TALL, full_h, RESIZE, Curve::EaseOut)),
        (false, _) => (ui.glide_with(WIDE, shut_w, CLOSE_W, Curve::Settle), ui.glide_with(TALL, shut_h, CLOSE_H, Curve::Settle)),
    };
    let grown = if full_h > shut_h { ((h - shut_h) / (full_h - shut_h)).clamp(0.0, 1.0) } else { 0.0 };
    let fade = ui.fade(FADE, lit(open), if open { motion::OPEN } else { motion::VANISH });
    let alpha = fade.min(((grown - MOSTLY_OPEN) / (1.0 - MOSTLY_OPEN)).clamp(0.0, 1.0));
    if super::snapshot::active() {
        ui.p.fill_rect(bounds, palette::GRAY_6);
    }
    let (w, h) = (w.max(shut_w), h.max(shut_h));
    let panel = Rect::new(bounds.mid_x() - w / 2.0, 0.0, w, h);
    let built;
    let lay = if let Some(lay) = &app.notch.layout {
        lay
    } else {
        built = Layout::new(app, &ui.p, geo);
        &built
    };
    let beats = match (&lay.content, &app.notch.peeking) {
        (Content::Peek, Some(shown)) => Some(peek_motion(ui, shown, app.notch.serial, open, grown)),
        _ => None,
    };
    let (pane, pane_alpha) = (pane_rect(panel, geo), beats.as_ref().map_or(alpha, |m| m.words));
    let glass = (pane_alpha > 0.01 && pane.w > 1.0 && pane.h > 1.0).then_some(pane);
    let r0 = 9.0 - INSET;
    let shape = hanging(panel, r0 + (PANEL_RADIUS - r0) * grown, SHOULDER * grown);
    if let Some(pane) = glass {
        cut_pane(&shape, pane);
    }
    if ui.reduce {
        ui.p.fill(&hanging(Rect::new(bounds.mid_x() - shut_w / 2.0, 0.0, shut_w, shut_h), r0, 0.0), Color::BLACK);
    }
    ui.p.fill(&shape, Color::BLACK.alpha(if ui.reduce { dissolve } else { 1.0 }));
    if !super::snapshot::active() {
        sync_glass(app, glass.map(|pane| (pane, pane_alpha)), bounds.h);
    }
    if beats.as_ref().map_or(alpha > 0.01, |m| m.band > 0.01) {
        ui.p.save();
        ui.p.clip(panel);
        let travel = travel(ui, CONTENT_TRAVEL);
        if glass.is_some() {
            draw_pane(ui, pane, pane_alpha);
        }
        let stage = |dy: f64, alpha: f64, live: bool| Stage { geo, mid_x: bounds.mid_x(), w, dy, alpha, live };
        // The state a swap replaced fades out under the new one: drawn first, no clicks, no travel.
        if let Some(old) = &app.notch.leaving {
            let gone = alpha * ui.fade(LEAVE, 0.0, motion::VANISH);
            if gone > 0.01 {
                let hits = ui.hits.len();
                draw_state(ui, app, old, stage(0.0, gone, false));
                ui.hits.truncate(hits);
            }
        }
        let alpha = alpha * ui.fade(VIEW, 1.0, motion::APPEAR);
        match (&lay.content, app.notch.peeking.as_ref().zip(beats.as_ref())) {
            (Content::Peek, Some((shown, motion))) => {
                draw_peek(ui, lay, shown, motion, bounds.mid_x());
                if open {
                    peek_click(ui, panel);
                }
            }
            (Content::Peek, None) => {}
            _ => {
                let hits = ui.hits.len();
                draw_state(ui, app, lay, stage((1.0 - alpha) * -travel, alpha, open));
                if !open {
                    ui.hits.truncate(hits);
                }
            }
        }
        ui.p.restore();
    }
    0.0
}

/// One of the states the band's buttons swap between, as `st` has it (the quit list and calendar
/// have no band; `render` drops their hits while the panel closes).
fn draw_state(ui: &mut Ui, app: &App, lay: &Layout, st: Stage) {
    match &lay.content {
        Content::Readings { items, alert, rows_h } => {
            draw_readings(ui, items, alert, *rows_h, st);
            band_buttons(ui, st);
        }
        Content::Quit(q) => draw_quit(ui, app, q, st),
        Content::Calendar(c) => draw_calendar(ui, c, st),
        Content::Peek => {}
    }
}

fn band_buttons(ui: &mut Ui, st: Stage) {
    let Stage { geo, mid_x, w, alpha, .. } = st;
    let size = 22.0_f64.min(geo.notch_h - 10.0);
    let y = geo.notch_h / 2.0 - size / 2.0;
    let left = Rect::new(mid_x - w / 2.0 + PAD_X, y, size, size);
    let right = Rect::new(mid_x + w / 2.0 - PAD_X - size, y, size, size);
    for (key, symbol, target, r) in [("notch.quit", QUIT_SYMBOL, Mode::Quit, left), ("notch.calendar", "calendar", Mode::Calendar, right)] {
        let toggle = action(move |app: &mut App| app.notch_switch(target));
        symbol_button(ui, key, r, r.inset(-4.0, -4.0), (symbol, icon::SIZE), Some(palette::GRAY_8), alpha, toggle);
    }
}

/// A symbol button on `r`, hit in `hit`: lit under the pointer, `held_ink` while held (`press`).
fn symbol_button(ui: &mut Ui, key: &str, r: Rect, hit: Rect, (symbol, size): (&str, f64), held_ink: Option<Color>, alpha: f64, click: Action) {
    let id = id(key);
    let (hover, held) = ui.hit(id, hit, Some(click));
    let ink = held_ink.filter(|_| held).unwrap_or_else(|| palette::GRAY_9.mix(palette::GRAY_10, lit(hover)));
    press(ui, id, held, r);
    ui.p.symbol(symbol, size, ink.alpha(alpha), Point::new(r.mid_x(), r.mid_y()));
    ui.p.restore();
}

fn pane_rect(panel: Rect, geo: Geo) -> Rect {
    Rect::new(panel.x + PANE_INSET, geo.notch_h, panel.w - PANE_INSET * 2.0, panel.h - geo.notch_h - PANE_INSET)
}

/// Makes `pane` a hole in the black `shape`, for the glass to show through.
fn cut_pane(shape: &Path, pane: Rect) {
    shape.add_round(pane, PANE_RADIUS);
    shape.even_odd();
}

/// What fills the hole `cut_pane` made, `alpha` strong (a stand-in in a snapshot, else black as the
/// glass fades in), then the rim.
fn draw_pane(ui: &mut Ui, pane: Rect, alpha: f64) {
    let fill = if super::snapshot::active() { STAND_IN.alpha(alpha) } else { Color::BLACK.alpha(1.0 - alpha) };
    ui.p.fill_round(pane, PANE_RADIUS, fill);
    ui.p.stroke_round(pane, PANE_RADIUS, palette::GRAY_10.alpha(0.22 * alpha), 1.0);
}

/// Starts a button's press feedback: what is drawn next, until `ui.p.restore()`, shrinks about `r`
/// while `held` and springs back after.
fn press(ui: &mut Ui, key: u64, held: bool, r: Rect) {
    let down = ui.glide(motion::key(key, "press"), lit(held), if held { 0.0 } else { motion::PRESS_BACK });
    ui.p.save();
    ui.p.scale_about(r, 1.0 - (1.0 - motion::PRESS_SCALE) * down);
}

/// The ears beside the notch, in a panel `w` wide: `left` and `right` each draw in their ear's
/// rectangle (`EAR_PAD` in from the panel's side, up to the notch, `dy` down).
fn ears(ui: &mut Ui, geo: Geo, mid_x: f64, w: f64, dy: f64, left: impl FnOnce(&mut Ui, Rect), right: impl FnOnce(&mut Ui, Rect)) {
    let ear_w = (w - geo.notch_w) / 2.0 - EAR_PAD;
    left(ui, Rect::new(mid_x - w / 2.0 + EAR_PAD, dy, ear_w, geo.notch_h));
    right(ui, Rect::new(mid_x + geo.notch_w / 2.0, dy, ear_w, geo.notch_h));
}

/// A figure then its unit (`unit_gap` apart, the unit `drop` lower) in the line `y`, `h` tall: from
/// `x` rightwards or (`Align::Right`) so the unit ends at `x`. Returns their width.
fn figure_unit(ui: &Ui, (number, figure): (&str, text::Style), (unit, small): (&str, text::Style), (x, align): (f64, Align), (y, h, drop): (f64, f64, f64)) -> f64 {
    let (nw, uw, gap) = (write_width(ui, figure, number), if unit.is_empty() { 0.0 } else { write_width(ui, small, unit) }, unit_gap(unit));
    let x = if align == Align::Right { x - nw - gap - uw } else { x };
    write(ui, figure, number, Rect::new(x, y, nw + 1.0, h), Align::Left);
    if !unit.is_empty() {
        write(ui, small, unit, Rect::new(x + nw + gap, y + drop, uw + 1.0, h - drop), Align::Left);
    }
    nw + gap + uw
}

/// A figure and unit on the band's middle in `ear`, placed at `anchor` (see `figure_unit`).
fn ear_figure(ui: &Ui, figure: (&str, text::Style), unit: (&str, text::Style), ear: Rect, anchor: (f64, Align)) -> f64 {
    figure_unit(ui, figure, unit, anchor, (ear.mid_y() - ALERT_H / 2.0 + FIGURE_NUDGE, ALERT_H, 2.0))
}

mod month;
mod peek;
mod quit;
mod readings;
mod snapshot;
mod trail;
use month::{draw_calendar, Calendar};
use peek::{draw_peek, peek_click, peek_motion};
use quit::{draw_quit, QuitList, QuitRow};
use readings::{draw_readings, Item, Line};
use trail::Trail;
pub(super) use month::{scroll, SCROLL_STEP};
pub(super) use snapshot::{snapshot_calendar_view, snapshot_done, snapshot_peek_view, snapshot_quit_view, snapshot_view, snapshot_worst_view, Worst};
