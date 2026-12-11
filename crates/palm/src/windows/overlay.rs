//! What the window menu draws: a small glass disc at the pointer with an arc turned to the chosen direction,
//! and a clear Liquid Glass pane with a rim where the window would go (the notch's material).

use super::{to_appkit, Action, Rect};
use crate::ui::geom::{Point, Rect as Frame};
use crate::ui::paint::{Painter, Path};
use crate::ui::theme::{material, palette, Color};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, Encoding, RefEncode};
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions, NSBezierPath,
    NSAnimationContext, NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSFloatingWindowLevel,
    NSGlassEffectView, NSGlassEffectViewStyle, NSStatusWindowLevel, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSNumber, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CAMediaTimingFunction, kCAMediaTimingFunctionEaseOut};
use palm_core::windows::RADIAL;
use std::cell::Cell;

/// The ring's window is this wide and tall; the disc fills it.
const RING: f64 = 72.0;
/// The arc runs along the inside of the rim: its centre line this far in, this wide, this many degrees long.
const ARC_INSET: f64 = 5.0;
const ARC_WIDTH: f64 = 3.0;
const ARC_SPAN: f64 = 50.0;
/// The centre dot's full radius; at rest it is this fraction of it, and this faint.
const DOT_R: f64 = 5.0;
const DOT_REST_SCALE: f64 = 0.6;
const DOT_REST_ALPHA: f64 = 0.35;
/// How long the arc takes to turn, and to fade out.
const TURN: f64 = 0.12;
const FADE: f64 = 0.1;
/// How long the preview takes to move to a new place.
const GLIDE: f64 = 0.12;
const RADIUS: f64 = material::MEDIUM_RADIUS;

/// A borderless window that shows something and takes no events, on every Space, above windows.
fn window(mtm: MainThreadMarker, frame: NSRect, level: isize) -> Retained<NSWindow> {
    // SAFETY: a plain borderless window, closed by `close`, never by AppKit on its own.
    let w = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(mtm.alloc(), frame, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false) };
    unsafe { w.setReleasedWhenClosed(false) };
    w.setOpaque(false);
    w.setBackgroundColor(Some(&NSColor::clearColor()));
    w.setHasShadow(false);
    w.setIgnoresMouseEvents(true);
    w.setHidesOnDeactivate(false);
    w.setLevel(level);
    w.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    w
}

fn shut(w: &NSWindow) {
    w.orderOut(None);
    w.close();
}

// MARK: Ring

/// An opaque Core Graphics object, for the encodings `msg_send!` checks.
#[repr(C)]
struct CgColor {
    _private: [u8; 0],
}
#[repr(C)]
struct CgPath {
    _private: [u8; 0],
}
// SAFETY: the encodings are those Objective-C gives these Core Graphics types.
unsafe impl RefEncode for CgColor {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}
// SAFETY: as above.
unsafe impl RefEncode for CgPath {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGPath", &[]));
}

/// A shape layer filling the ring's square, drawing `path` (in the ring's space, y up) with `stroke`
/// lines of `width` or, when `width` is zero, filled; it turns and scales about the centre.
fn shape(path: &NSBezierPath, color: Color, width: f64) -> Retained<AnyObject> {
    let size = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(RING, RING));
    let layer: Retained<AnyObject> = unsafe { msg_send![class!(CAShapeLayer), layer] };
    let ink: *mut CgColor = unsafe { msg_send![&*color.ns(), CGColor] };
    let cg: *mut CgPath = unsafe { msg_send![path, CGPath] };
    let none: *mut CgColor = std::ptr::null_mut();
    // SAFETY: a fresh layer, set up on the main thread; the colour and path are live while it copies them.
    unsafe {
        let _: () = msg_send![&*layer, setBounds: size];
        let _: () = msg_send![&*layer, setPosition: NSPoint::new(RING / 2.0, RING / 2.0)];
        let _: () = msg_send![&*layer, setPath: cg];
        if width > 0.0 {
            let _: () = msg_send![&*layer, setFillColor: none];
            let _: () = msg_send![&*layer, setStrokeColor: ink];
            let _: () = msg_send![&*layer, setLineWidth: width];
            let _: () = msg_send![&*layer, setLineCap: &*NSString::from_str("round")];
        } else {
            let _: () = msg_send![&*layer, setFillColor: ink];
            let _: () = msg_send![&*layer, setStrokeColor: none];
        }
    }
    layer
}

/// Moves `layer`'s `key` to `to` over `seconds`: the value changes at once, the animation eases it there.
fn drive(layer: &AnyObject, key: &str, to: f64, seconds: f64) {
    drive_from(layer, key, None, to, seconds);
}

/// As `drive`, starting from `from` when given. A turn must say where it starts: the layer reads
/// its angle back wrapped into a half turn either way, so a turn past it would spin the long way.
fn drive_from(layer: &AnyObject, key: &str, from: Option<f64>, to: f64, seconds: f64) {
    // SAFETY: a live layer, used on the main thread; the transaction only holds back the implicit animation.
    unsafe {
        let path = NSString::from_str(key);
        let from: f64 = from.unwrap_or_else(|| match msg_send![layer, valueForKeyPath: &*path] {
            Some::<Retained<AnyObject>>(n) => msg_send![&*n, doubleValue],
            None => to,
        });
        let _: () = msg_send![class!(CATransaction), begin];
        let _: () = msg_send![class!(CATransaction), setDisableActions: true];
        let _: () = msg_send![layer, setValue: &*NSNumber::new_f64(to), forKeyPath: &*path];
        let _: () = msg_send![class!(CATransaction), commit];
        if seconds > 0.0 {
            crate::ui::motion::animate(layer, key, from, to, seconds, key);
        }
    }
}

/// The shortest way round from `from` to `to`, both in radians: the angle to turn by.
fn short_way(from: f64, to: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let d = (to - from).rem_euclid(tau);
    if d > tau / 2.0 { d - tau } else { d }
}

/// The ring at the pointer: a disc of clear glass, a bright arc on its rim facing the chosen
/// direction, and a dot at the centre that Maximize fills.
pub struct Ring {
    window: Retained<NSWindow>,
    arc: Retained<AnyObject>,
    dot: Retained<AnyObject>,
    /// Where the arc is turned to, in radians (counter-clockwise, as the layer has it, never wrapped).
    turn: Cell<f64>,
    lit: Cell<Option<Action>>,
    arc_shown: Cell<bool>,
}

impl Ring {
    /// Shows the ring centred on `at`, in the desktop's top-left space.
    pub fn new(mtm: MainThreadMarker, at: (f64, f64)) -> Ring {
        let size = Rect::new(at.0 - RING / 2.0, at.1 - RING / 2.0, RING, RING);
        let frame = to_appkit(size).unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(RING, RING)));
        let w = window(mtm, frame, NSStatusWindowLevel + 1);
        let bounds = NSRect::new(NSPoint::new(0.0, 0.0), frame.size);
        let fill = NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
        let container = NSView::initWithFrame(mtm.alloc(), bounds);
        let glass = NSGlassEffectView::initWithFrame(mtm.alloc(), bounds);
        glass.setStyle(NSGlassEffectViewStyle::Clear);
        glass.setCornerRadius(RING / 2.0);
        glass.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
        glass.setAutoresizingMask(fill);
        // The rim, the arc and the dot are layers of one view over the glass; its layer is y up.
        // The rim is a layer inset by half its width, so it lies wholly inside the glass's edge.
        let marks = NSView::initWithFrame(mtm.alloc(), bounds);
        marks.setWantsLayer(true);
        marks.setAutoresizingMask(fill);
        let centre = NSPoint::new(RING / 2.0, RING / 2.0);
        let line = NSBezierPath::bezierPath();
        let r = RING / 2.0 - ARC_INSET;
        line.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(centre, r, -ARC_SPAN / 2.0, ARC_SPAN / 2.0, false);
        let disc = NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(centre.x - DOT_R, centre.y - DOT_R), NSSize::new(DOT_R * 2.0, DOT_R * 2.0)));
        let edge = NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(0.5, 0.5), NSSize::new(RING - 1.0, RING - 1.0)));
        let rim = shape(&edge, palette::GRAY_10.alpha(0.22), 1.0);
        let arc = shape(&line, palette::GRAY_10, ARC_WIDTH);
        let dot = shape(&disc, palette::GRAY_10, 0.0);
        if let Some(host) = marks.layer() {
            for layer in [&rim, &arc, &dot] {
                let _: () = unsafe { msg_send![&*host, addSublayer: &**layer] };
            }
        }
        drive(&arc, "opacity", 0.0, 0.0);
        drive(&dot, "opacity", DOT_REST_ALPHA, 0.0);
        drive(&dot, "transform.scale", DOT_REST_SCALE, 0.0);
        container.setWantsLayer(true);
        container.addSubview(&glass);
        container.addSubview(&marks);
        w.setContentView(Some(&container));
        w.orderFrontRegardless();
        Ring { window: w, arc, dot, turn: Cell::new(0.0), lit: Cell::new(None), arc_shown: Cell::new(false) }
    }

    pub fn highlight(&self, action: Option<Action>) {
        if self.lit.replace(action) == action {
            return;
        }
        let direction = action.and_then(|a| RADIAL.iter().position(|d| *d == a));
        if let Some(i) = direction {
            // Clockwise on screen is clockwise from east here; the layer counts the other way.
            let to = -(i as f64 * 45.0).to_radians();
            let was = self.arc_shown.replace(true);
            let before = self.turn.get();
            let next = if was { before + short_way(before, to) } else { to };
            self.turn.set(next);
            drive_from(&self.arc, "transform.rotation.z", Some(before), next, if was { TURN } else { 0.0 });
            drive(&self.arc, "opacity", 1.0, if was { 0.0 } else { FADE });
        } else {
            self.arc_shown.set(false);
            drive(&self.arc, "opacity", 0.0, FADE);
        }
        let full = action == Some(Action::Maximize);
        drive(&self.dot, "opacity", if full { 1.0 } else { DOT_REST_ALPHA }, TURN);
        drive(&self.dot, "transform.scale", if full { 1.0 } else { DOT_REST_SCALE }, TURN);
    }

    pub fn close(&self) {
        shut(&self.window);
    }
}

/// A flat stand-in for the ring in `r` (a square), for the review picture: the disc and rim, the
/// arc facing `lit` and the dot, which Maximize fills.
pub fn draw_ring(p: &Painter, r: Frame, lit: Option<Action>) {
    let c = Point::new(r.mid_x(), r.mid_y());
    p.circle(c, RING / 2.0, palette::GRAY_2);
    draw_rim(p, Frame::new(c.x - RING / 2.0, c.y - RING / 2.0, RING, RING), RING / 2.0);
    let full = lit == Some(Action::Maximize);
    if let Some(i) = lit.and_then(|a| RADIAL.iter().position(|d| *d == a)) {
        const STEPS: usize = 12;
        let path = Path::new();
        let centre = i as f64 * 45.0;
        for step in 0..=STEPS {
            let deg = centre - ARC_SPAN / 2.0 + ARC_SPAN * step as f64 / STEPS as f64;
            let at = Point::new(c.x + (RING / 2.0 - ARC_INSET) * deg.to_radians().cos(), c.y + (RING / 2.0 - ARC_INSET) * deg.to_radians().sin());
            if step == 0 { path.move_to(at) } else { path.line_to(at) }
        }
        p.stroke(&path, palette::GRAY_10, ARC_WIDTH);
    }
    let (radius, color) = if full { (DOT_R, palette::GRAY_10) } else { (DOT_R * DOT_REST_SCALE, palette::GRAY_10.alpha(DOT_REST_ALPHA)) };
    p.circle(c, radius, color);
}

// MARK: Preview

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = f64]
    struct RimView;

    impl RimView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            draw_rim(&Painter::new(false), Frame::from_ns(self.bounds()), *self.ivars());
        }
    }
);

/// The rim round a pane or the ring, with corners of `radius`, as the notch's pane has.
pub fn draw_rim(p: &Painter, r: Frame, radius: f64) {
    p.stroke_round(r, radius, palette::GRAY_10.alpha(0.22), 1.0);
}

/// Where the focused window would go.
pub struct Pane {
    window: Retained<NSWindow>,
    shown: Cell<bool>,
}

impl Pane {
    pub fn new(mtm: MainThreadMarker) -> Pane {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
        let w = window(mtm, frame, NSFloatingWindowLevel);
        let fill = NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
        let container = NSView::initWithFrame(mtm.alloc(), frame);
        container.setAutoresizingMask(fill);
        let glass = NSGlassEffectView::initWithFrame(mtm.alloc(), frame);
        glass.setStyle(NSGlassEffectViewStyle::Clear);
        glass.setCornerRadius(RADIUS);
        glass.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
        glass.setAutoresizingMask(fill);
        let rim: Retained<RimView> = unsafe { msg_send![super(mtm.alloc::<RimView>().set_ivars(RADIUS)), initWithFrame: frame] };
        rim.setAutoresizingMask(fill);
        container.addSubview(&glass);
        container.addSubview(&rim);
        w.setContentView(Some(&container));
        Pane { window: w, shown: Cell::new(false) }
    }

    /// Puts the pane at `to` (the desktop's top-left space): at once the first time, then gliding.
    pub fn show(&self, to: Rect, glide: bool) {
        let Some(frame) = to_appkit(to) else { return };
        if !self.shown.replace(true) || !glide {
            self.window.setFrame_display(frame, true);
            self.window.orderFrontRegardless();
            return;
        }
        let window = &self.window;
        let change = block2::RcBlock::new(move |ctx: std::ptr::NonNull<NSAnimationContext>| {
            // SAFETY: the context is live for the duration of the block.
            let ctx = unsafe { ctx.as_ref() };
            ctx.setDuration(GLIDE);
            // SAFETY: the constant is a framework-owned name.
            ctx.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(unsafe { kCAMediaTimingFunctionEaseOut })));
            // SAFETY: the animator proxy is used at once, on this thread.
            let proxy: Retained<AnyObject> = unsafe { msg_send![&**window, animator] };
            let _: () = unsafe { msg_send![&*proxy, setFrame: frame, display: true] };
        });
        NSAnimationContext::runAnimationGroup(&change);
    }

    pub fn close(&self) {
        shut(&self.window);
    }
}

/// A picture of the menu for review: three desktops side by side, each with one window, the
/// preview where the menu puts it and the ring at the pointer lit for that action.
pub fn sample() -> Option<Retained<objc2_app_kit::NSBitmapImageRep>> {
    const W: f64 = 400.0;
    const H: f64 = 260.0;
    const GAP_BETWEEN: f64 = 8.0;
    let scenes = [(Action::Maximize, Frame::new(0.0, 0.0, W, H)), (Action::RightHalf, Frame::new(W / 2.0, 0.0, W / 2.0, H)), (Action::TopLeft, Frame::new(0.0, 0.0, W / 2.0, H / 2.0))];
    let (total_w, total_h) = (W * 3.0 + GAP_BETWEEN * 2.0, H);
    crate::ui::paint::bitmap(crate::ui::num::to_px(total_w * 2.0), crate::ui::num::to_px(total_h * 2.0), Some(NSSize::new(total_w, total_h)), |_| {
        // The bitmap is drawn bottom-up; the views draw top-down, so flip it as they are.
        let flip = objc2_foundation::NSAffineTransform::transform();
        flip.translateXBy_yBy(0.0, total_h);
        flip.scaleXBy_yBy(1.0, -1.0);
        flip.concat();
        let p = Painter::new(false);
        p.fill_rect(Frame::new(0.0, 0.0, total_w, total_h), palette::GRAY_0);
        for (i, (action, to)) in scenes.into_iter().enumerate() {
            let x = i as f64 * (W + GAP_BETWEEN);
            let at = |r: Frame| Frame::new(r.x + x, r.y, r.w, r.h);
            p.fill_rect(at(Frame::new(0.0, 0.0, W, H)), palette::GRAY_1);
            let window = at(Frame::new(70.0, 50.0, 190.0, 140.0));
            p.fill_round(window, RADIUS, palette::GRAY_3);
            p.stroke_round(window, RADIUS, palette::GRAY_5, 1.0);
            let to = at(to);
            p.fill_round(to, RADIUS, palette::GRAY_2.alpha(0.8));
            draw_rim(&p, to, RADIUS);
            let c = Point::new(x + 250.0, 150.0);
            draw_ring(&p, Frame::new(c.x - RING / 2.0, c.y - RING / 2.0, RING, RING), Some(action));
        }
    })
}
