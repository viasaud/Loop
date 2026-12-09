//! The notch summary: on a Mac with a camera notch, pointing at the notch grows a black panel out
//! of it with the lead readings (the Overview's) and the most serious alert going on; a click on
//! the panel opens the Overview.
//!
//! - Idle, one window sits exactly over the notch, above the menu bar, on every space, never key,
//!   showing only a black shape a little inside the notch, so it is hidden behind it but still
//!   there to be pointed at. Its canvas's tracking area is the hover.
//! - A pointer resting on it for `HOVER_DELAY` opens the panel: the window takes the panel's frame
//!   and the canvas springs the black shape out of the notch, wider first and then taller, its
//!   corners and the shoulders joining it to the display's top growing with it; the readings fade
//!   in once it is mostly open. Closing runs the other way, quicker and without bounce; a reverse
//!   mid-way carries on at the speed it had (`ui::motion`).
//! - While open, the pointer is looked for every `POLL`, in the notch or the panel; out of both
//!   for `LEAVE_DELAY` closes it, and the window shrinks back over the notch once it has shrunk.
//! - In the band beside the notch, Loop's mark on the left opens the Overview and a gear on the
//!   right opens Settings.
//! - Windows are made again when the displays change, and taken down when the setting goes off or
//!   no display has a notch.

use super::{dispatch_after, post, App};
use crate::kit::{active_alerts, lead_readings, stack_faded, Shown, TICK_H};
use crate::ui::canvas::{CanvasView, MouseKind, Surface};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion::{self, Curve, Tweens};
use crate::ui::paint::{Align, Painter, Path};
use crate::ui::theme::{palette, severity_color, text, Color};
use crate::ui::ctx::lit;
use crate::ui::widgets::{write, write_width};
use loop_core::insights::Severity;
use loop_core::link::PageId;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSScreen, NSStatusWindowLevel, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::time::Instant;

/// How long the pointer rests on the notch before the panel opens.
const HOVER_DELAY: f64 = 0.15;
/// How long the pointer is away from the notch and the panel before the panel closes.
const LEAVE_DELAY: f64 = 0.3;
/// How often the pointer is looked for while the panel is open.
const POLL: f64 = 0.08;

/// The panel's bottom corners, open, and the notch's own.
const RADIUS: f64 = 20.0;
const NOTCH_RADIUS: f64 = 9.0;
/// How far inside the notch's edges the idle shape stays, so none of it shows round them.
const INSET: f64 = 2.0;
/// The concave curves joining the open panel to the display's top edge, each side.
const SHOULDER: f64 = 8.0;
/// Opening: the width's spring, then the height's, trailing it; closing, quicker and without
/// bounce, the height first. Once open, a new reading's size eases in over `RESIZE`.
const OPEN_W: f64 = 0.4;
const OPEN_H: f64 = 0.44;
const RESIZE: f64 = 0.2;
/// How much bigger than the panel its window is, so the spring's overshoot is never cut off.
const ROOM: f64 = 1.04;
const CLOSE_W: f64 = 0.28;
const CLOSE_H: f64 = 0.22;
/// How far the readings travel down as they fade in.
const CONTENT_TRAVEL: f64 = 6.0;
/// Room beside the readings, and the least the panel reaches past each side of the notch.
const PAD_X: f64 = 24.0;
const BEYOND_NOTCH: f64 = 48.0;
/// Under the notch's band before the readings, under the last line, and between the readings and
/// the alert's line.
const PAD_TOP: f64 = 6.0;
const PAD_BOTTOM: f64 = 14.0;
const ALERT_GAP: f64 = 10.0;
/// Between two readings.
const GAP: f64 = 20.0;
/// The readings sit in a compact grid: at most this many to a row, rows `ROW_GAP` apart.
const COLUMNS: usize = 4;
const ROW_GAP: f64 = 14.0;
/// A reading's label, its figure and its gauge's bar, and what lies between figure and bar.
const LABEL_H: f64 = 16.0;
const FIGURE_H: f64 = 20.0;
const BAR_GAP: f64 = 6.0;
const BAR_H: f64 = TICK_H;
/// The least a reading's meter runs across.
const METER_MIN_W: f64 = 72.0;
const ALERT_H: f64 = 20.0;
/// The two buttons in the band beside the notch: how big Loop's icon and the gear are, at most.
const BAND_ICON: f64 = 22.0;
const SETTINGS_SYMBOL: &str = "gearshape";
/// How wide Loop's mark is drawn: about as heavy as the gear opposite it.
const MARK_W: f64 = 14.0;
/// The widest the alert's line gets.
const ALERT_MAX_W: f64 = 420.0;

const WIDE: u64 = 1;
const TALL: u64 = 2;
const FADE: u64 = 3;

/// Where the notch is: the display's top centre, in the screen's coordinates (y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    mid_x: f64,
    top_y: f64,
    notch_w: f64,
    notch_h: f64,
}

impl Geo {
    /// A frame of `w` by `h` hanging from the top of the display, centred on the notch.
    fn frame(self, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(self.mid_x - w / 2.0, self.top_y - h), NSSize::new(w, h))
    }

    /// Whether the screen point `p` (y up) is in a `w` by `h` frame hanging from the top; the
    /// display's top edge counts.
    fn holds(self, p: NSPoint, w: f64, h: f64) -> bool {
        (p.x - self.mid_x).abs() <= w / 2.0 && p.y <= self.top_y && p.y >= self.top_y - h
    }
}

/// The first display with a notch.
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

/// Whether a display has a notch, and so whether the setting means anything here.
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

/// The window over the notch and the canvas in it.
struct Placed {
    window: Retained<NSWindow>,
    view: Retained<CanvasView>,
}

/// What the notch summary holds: its window, whether the panel is open, and the timers' state.
#[derive(Default)]
pub struct Notch {
    placed: Option<Placed>,
    geo: Option<Geo>,
    target: Option<Retained<Target>>,
    /// The panel is open (or opening); closed, it is closing or shut.
    open: bool,
    /// Bumped by everything that makes a pending timer stale.
    stamp: u64,
    /// The panel's size, as last laid out (its window's is `window_size`).
    size: (f64, f64),
    /// When it last began opening.
    opened: Option<Instant>,
    /// What the open panel shows, as last laid out: built once a reading, not once a frame.
    layout: Option<Layout>,
    /// Since when the pointer has been away from the notch and the panel.
    away: Option<Instant>,
    pub tweens: Tweens,
}

impl Notch {
    pub fn view(&self) -> Option<&CanvasView> {
        self.placed.as_ref().map(|p| &*p.view)
    }
}

impl App {
    /// Makes the notch's window match the setting and the displays: none unless the setting is on
    /// and a display has a notch, and made again when the notch moved.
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
        self.notch.tweens = Tweens::default();
    }

    /// The pointer is on the notch's window: the panel opens once it has rested there a moment.
    fn notch_hovered(&mut self) {
        if self.notch.open {
            return;
        }
        // Back on the panel while it is still closing: it opens again at once, from where it is.
        if self.notch_closing() {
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
        self.notch_open();
    }

    /// Whether the panel is on its way back into the notch: shut, but its window still the
    /// panel's size (pointer moves reach it only over that window).
    fn notch_closing(&self) -> bool {
        let (Some(p), Some(geo)) = (&self.notch.placed, self.notch.geo) else { return false };
        !self.notch.open && p.window.frame().size.height > geo.notch_h + 1.0
    }

    /// Opens the panel, and starts watching for the pointer leaving it.
    fn notch_open(&mut self) {
        if self.notch.open || !self.store.has_data {
            return;
        }
        self.notch.open = true;
        self.notch.opened = Some(Instant::now());
        self.notch.stamp += 1;
        self.notch.away = None;
        self.notch_resize();
        self.redraw(Surface::Notch);
        let stamp = self.notch.stamp;
        dispatch_after(POLL, move || post(move |app| app.notch_watch(stamp)));
    }

    /// While open: closes the panel once the pointer has been away long enough.
    fn notch_watch(&mut self, stamp: u64) {
        let Some(geo) = self.notch.geo else { return };
        if stamp != self.notch.stamp || !self.notch.open {
            return;
        }
        let at = NSEvent::mouseLocation();
        let (w, h) = window_size(self.notch.size);
        if geo.holds(at, geo.notch_w, geo.notch_h) || geo.holds(at, w, h) {
            self.notch.away = None;
        } else if self.notch.away.get_or_insert_with(Instant::now).elapsed().as_secs_f64() >= LEAVE_DELAY {
            self.notch_close();
            return;
        }
        dispatch_after(POLL, move || post(move |app| app.notch_watch(stamp)));
    }

    /// The panel shrinks back into the notch, and then the window does.
    pub fn notch_close(&mut self) {
        if !self.notch.open {
            return;
        }
        self.notch.open = false;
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

    /// A new reading came in: an open panel shows it.
    pub(super) fn notch_refresh(&mut self) {
        if self.notch.open {
            self.notch_resize();
            self.redraw(Surface::Notch);
        }
    }

    /// Gives the window the panel's frame, as laid out now.
    fn notch_resize(&mut self) {
        let Some(geo) = self.notch.geo else { return };
        let layout = Layout::new(self, &Painter::new(true), geo);
        let panel = layout.size();
        self.notch.layout = Some(layout);
        let size = window_size(panel);
        if panel == self.notch.size && self.notch.open && self.notch.placed.as_ref().is_some_and(|p| p.window.frame().size.width >= size.0) {
            return;
        }
        self.notch.size = panel;
        if let Some(p) = &self.notch.placed {
            // While open it only grows, so a panel easing to a smaller size isn't cut off on its way.
            let now = p.window.frame().size;
            let (w, h) = if self.notch.open && now.height > geo.notch_h + 1.0 { (size.0.max(now.width), size.1.max(now.height)) } else { size };
            p.window.setFrame_display(geo.frame(w, h), false);
        }
    }
}

/// The pointer on the notch's canvas: resting on it opens the panel.
pub(super) fn pointer(app: &mut App, kind: MouseKind) {
    if kind == MouseKind::Move {
        app.notch_hovered();
    }
}

fn build(mtm: MainThreadMarker, geo: Geo) -> Placed {
    let frame = geo.frame(geo.notch_w, geo.notch_h);
    // SAFETY: a plain borderless window, owned here and closed by `notch_teardown`, never by AppKit on its own.
    let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(mtm.alloc(), frame, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false) };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    window.setHidesOnDeactivate(false);
    // Above the menu bar, on every space, out of Mission Control and Cmd-Tab.
    window.setLevel(NSStatusWindowLevel + 1);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    let view = CanvasView::new(mtm, Surface::Notch);
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    window.setContentView(Some(&view));
    window.setFrame_display(frame, false);
    window.orderFrontRegardless();
    Placed { window, view }
}

// MARK: Layout

/// The digits a figure's width always allows for.
const FIGURE_DIGITS: usize = 6;

/// One reading in the row: its label, its figure's number and unit, its colour and gauge.
struct Item {
    label: &'static str,
    number: String,
    unit: String,
    ink: Color,
    gauge: (f64, Color),
    /// Its width: the wider of its label and its figure.
    w: f64,
}

/// What the open panel is made of, and how big it is.
struct Layout {
    geo: Geo,
    items: Vec<Item>,
    /// The most serious alert going on: its words, in its colour.
    alert: Option<(String, Severity)>,
    /// How tall the readings' row is: none when no reading is shown.
    rows_h: f64,
    w: f64,
    h: f64,
}

impl Layout {
    fn new(app: &App, p: &Painter, geo: Geo) -> Layout {
        let st = &app.store;
        let chosen = &st.settings.notch_readings;
        let readings = if st.has_data { lead_readings(&st.snapshot, &st.insights, st.settings.fahrenheit) } else { Vec::new() };
        let width = |words: &str, style: text::Style| p.text_width(words, style.typo);
        let mut items: Vec<Item> = readings
            .into_iter()
            .filter(|r| chosen.iter().any(|c| c.label() == r.label))
            .filter_map(|r| {
                let Shown { figure: (number, unit), share, ink } = r.shown?;
                // Measured with the number padded to a fixed template, so the width does not
                // follow the reading (the type is monospaced).
                let template = "0".repeat(number.chars().count().max(FIGURE_DIGITS));
                let figure_w = width(&template, text::TITLE) + if unit.is_empty() { 0.0 } else { 3.0 + width(&unit, text::META) };
                let w = figure_w.max(width(r.label, text::META)).max(METER_MIN_W);
                let ink_now = r.alert.map_or(palette::GRAY_10, severity_color);
                Some(Item { label: r.label, number, unit, ink: ink_now, gauge: (share.clamp(0.0, 1.0), r.alert.map_or(ink, severity_color)), w })
            })
            .collect();
        // One column width for every reading, the widest one's, so their meters are all as long.
        let column = items.iter().map(|i| i.w).fold(0.0, f64::max);
        for item in &mut items {
            item.w = column;
        }
        let alert = if st.settings.notch_alert { active_alerts(&st.insights).first().map(|i| (i.title.clone(), i.severity)) } else { None };
        let rows = items.len().div_ceil(COLUMNS);
        let rows_h = if rows == 0 { 0.0 } else { rows as f64 * BLOCK_H + (rows - 1) as f64 * ROW_GAP };
        let row_w = grid_width(&items);
        let alert_w = alert.as_ref().map_or(0.0, |(t, _)| width(t, text::BODY).min(ALERT_MAX_W));
        let w = (row_w.max(alert_w) + PAD_X * 2.0).max(geo.notch_w + BEYOND_NOTCH * 2.0).ceil();
        let alert_h = alert.as_ref().map_or(0.0, |_| if items.is_empty() { ALERT_H } else { ALERT_GAP + ALERT_H });
        let h = geo.notch_h + PAD_TOP + rows_h + alert_h + PAD_BOTTOM;
        Layout { geo, items, alert, rows_h, w, h: h.ceil() }
    }

    /// The panel's size, without its shoulders.
    fn size(&self) -> (f64, f64) {
        (self.w, self.h)
    }
}

/// The window a panel of `panel` size needs: room for the spring's overshoot, and its shoulders.
fn window_size(panel: (f64, f64)) -> (f64, f64) {
    ((panel.0 * ROOM + SHOULDER * 2.0).ceil(), (panel.1 * ROOM).ceil())
}

/// A shape hanging from the top: round bottom corners, and `shoulder` points of concave curve
/// flaring out at each top corner to meet the display's edge.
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

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Draws the notch's canvas: idle, a black shape hidden just inside the notch; open or on its way,
/// the panel springing out of it, with its readings fading in once it is mostly open.
pub fn render(app: &App, ui: &mut Ui, bounds: Rect) -> f64 {
    let Some(geo) = app.notch.geo else { return 0.0 };
    let open = app.notch.open;
    let (shut_w, shut_h) = (geo.notch_w - INSET * 2.0, geo.notch_h - INSET);
    let (full_w, full_h) = app.notch.size;
    // Opening springs out; once open, a new reading's size just eases in; closing settles back.
    let settled = app.notch.opened.is_some_and(|at| at.elapsed().as_secs_f64() > OPEN_H + 0.05);
    let (w, h) = match (open, settled) {
        (true, false) => (ui.glide_with(WIDE, full_w, OPEN_W, Curve::Spring), ui.glide_with(TALL, full_h, OPEN_H, Curve::Spring)),
        (true, true) => (ui.glide_with(WIDE, full_w, RESIZE, Curve::EaseOut), ui.glide_with(TALL, full_h, RESIZE, Curve::EaseOut)),
        (false, _) => (ui.glide_with(WIDE, shut_w, CLOSE_W, Curve::Settle), ui.glide_with(TALL, shut_h, CLOSE_H, Curve::Settle)),
    };
    // How open it is, 0 to 1: the readings come in over the last part of it, and go at once.
    let grown = if full_h > shut_h { ((h - shut_h) / (full_h - shut_h)).clamp(0.0, 1.0) } else { 0.0 };
    let fade = ui.fade(FADE, f64::from(u8::from(open)), if open { motion::OPEN } else { motion::VANISH });
    let alpha = fade.min(((grown - 0.6) / 0.4).clamp(0.0, 1.0));
    if super::snapshot::active() {
        ui.p.fill_rect(bounds, palette::GRAY_6);
    }
    let (w, h) = (w.max(shut_w), h.max(shut_h));
    let panel = Rect::new(bounds.mid_x() - w / 2.0, 0.0, w, h);
    ui.p.fill(&hanging(panel, lerp(NOTCH_RADIUS - INSET, RADIUS, grown), SHOULDER * grown), Color::BLACK);
    if alpha > 0.01 {
        ui.p.save();
        ui.p.clip(panel);
        let built;
        let lay = if let Some(lay) = &app.notch.layout {
            lay
        } else {
            built = Layout::new(app, &ui.p, geo);
            &built
        };
        // Under Reduce Motion the readings only fade.
        let travel = if ui.reduce { 0.0 } else { CONTENT_TRAVEL };
        draw_content(ui, lay, bounds.mid_x(), (1.0 - alpha) * -travel, alpha);
        band_buttons(ui, geo, bounds.mid_x(), w, alpha);
        ui.p.restore();
    }
    0.0
}

/// In the band beside the notch, on the panel's edges as it is now (`w` wide): Loop's mark on the left,
/// opening the Overview, and the gear on the right, opening Settings; each closes the panel. They
/// fade in with the readings.
fn band_buttons(ui: &mut Ui, geo: Geo, mid_x: f64, w: f64, alpha: f64) {
    let size = BAND_ICON.min(geo.notch_h - 10.0);
    let cy = geo.notch_h / 2.0;
    let left = Rect::new(mid_x - w / 2.0 + PAD_X, cy - size / 2.0, size, size);
    let right = Rect::new(mid_x + w / 2.0 - PAD_X - size, cy - size / 2.0, size, size);
    let go = |page: PageId| {
        Some(action(move |app: &mut App| {
            app.notch_close();
            app.show_page(page);
        }))
    };
    // Loop's mark, the app icon's own drawing (`mark`), in white on the black.
    let (hover, held) = ui.hit(crate::ui::ctx::id("notch.open"), left.inset(-4.0, -4.0), go(PageId::Overview));
    // A solid shape reads brighter than the gear's thin lines in the same gray: a step darker at
    // rest, so the two read alike.
    let ink = if held { palette::GRAY_7 } else { palette::GRAY_8.mix(palette::GRAY_10, lit(hover)) };
    ui.p.fill(&crate::mark::path(Point::new(left.x + MARK_W / 2.0, left.mid_y()), MARK_W, false), ink.alpha(alpha));
    let (hover, held) = ui.hit(crate::ui::ctx::id("notch.settings"), right.inset(-4.0, -4.0), go(PageId::Settings));
    let ink = if held { palette::GRAY_8 } else { palette::GRAY_9.mix(palette::GRAY_10, lit(hover)) };
    ui.p.symbol(SETTINGS_SYMBOL, crate::ui::theme::icon::SIZE, ink.alpha(alpha), Point::new(right.mid_x(), right.mid_y()));
}

/// A reading's label, figure and meter, top to bottom.
const BLOCK_H: f64 = LABEL_H + FIGURE_H + BAR_GAP + BAR_H;

/// How wide the readings' grid is: its fullest row (every column is as wide).
fn grid_width(items: &[Item]) -> f64 {
    let across = items.len().min(COLUMNS);
    items.first().map_or(0.0, |i| i.w * across as f64 + GAP * across.saturating_sub(1) as f64)
}

fn draw_content(ui: &Ui, lay: &Layout, mid_x: f64, dy: f64, alpha: f64) {
    let dim = |s: text::Style| s.ink(s.ink.alpha(alpha));
    let (left, top) = (mid_x - grid_width(&lay.items) / 2.0, lay.geo.notch_h + PAD_TOP + dy);
    for (i, item) in lay.items.iter().enumerate() {
        // Row by row, left to right; a short last row starts at the left like the others.
        let x = left + (i % COLUMNS) as f64 * (item.w + GAP);
        let y = top + (i / COLUMNS) as f64 * (BLOCK_H + ROW_GAP);
        write(ui, dim(text::META), item.label, Rect::new(x, y, item.w + 8.0, LABEL_H), Align::Left);
        let fy = y + LABEL_H;
        let n = write(ui, dim(text::TITLE.ink(item.ink)), &item.number, Rect::new(x, fy, item.w + 40.0, FIGURE_H), Align::Left);
        if !item.unit.is_empty() {
            write(ui, dim(text::META), &item.unit, Rect::new(x + n + 3.0, fy + 2.0, item.w + 40.0, FIGURE_H - 2.0), Align::Left);
        }
        let (share, color) = item.gauge;
        stack_faded(ui, x, fy + FIGURE_H + BAR_GAP, item.w, BAR_H, &[(share * 100.0, color)], alpha);
    }
    let y = top;
    if let Some((title, severity)) = &lay.alert {
        let ay = y + lay.rows_h + if lay.items.is_empty() { 0.0 } else { ALERT_GAP };
        let w = write_width(ui, text::BODY, title).min(ALERT_MAX_W);
        write(ui, dim(text::BODY.ink(severity_color(*severity))), title, Rect::new(mid_x - w / 2.0, ay, w + 1.0, ALERT_H), Align::Center);
    }
}

// MARK: Snapshot

/// For a development snapshot: the panel open, on a made-up notch, in a view of its own, as big as
/// the panel with room round it. The caller draws it with the app free.
pub(super) fn snapshot_view(app: &mut App) -> Option<Retained<CanvasView>> {
    let geo = Geo { mid_x: 0.0, top_y: 0.0, notch_w: 190.0, notch_h: 32.0 };
    app.notch.geo = Some(geo);
    app.notch.open = true;
    if active_alerts(&app.store.insights).is_empty() {
        let since = app.store.snapshot.date - 600.0;
        app.store.insights.push(loop_core::insights::Insight { id: "cpu.saturated".into(), severity: Severity::Warning, title: "CPU is saturated".into(), detail: String::new(), symbol: String::new(), since, app_id: None });
    }
    let panel = Layout::new(app, &Painter::new(true), geo).size();
    app.notch.size = panel;
    let (w, h) = window_size(panel);
    let view = CanvasView::new(app.mtm, Surface::Notch);
    view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w + 40.0, h + 20.0)));
    Some(view)
}
