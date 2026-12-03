//! Velm's micro-animations. Two kinds, by what they move:
//!
//! - What is drawn on a canvas moves by being drawn again, a frame at a time, while it moves
//!   (`Tweens`): a row or button lighting and letting go, a toggle's thumb crossing, a switch's
//!   choice sliding to the option clicked, a checkbox filling, an app's details opening on Apps
//!   with the rows under them making room. A view asks `Ui::ease` for where something is on its way
//!   to where it belongs; while anything is on its way the surface asks the display for frames
//!   (`CanvasView::keep_moving`), at up to 60 a second, and when nothing is, it asks for none. At
//!   rest a tween costs a lookup a pass.
//! - A menu or tooltip, a canvas of its own, fades in, moving a few points from the side it opens
//!   from, and fades out: Core Animation moves the whole canvas, so nothing is drawn again.
//!
//! Nothing moves for a live reading, a page change or anything done from the keyboard
//! (DECISIONS D4): what is first drawn, or changed while `Tweens::still_until` holds, is simply
//! where it belongs. A press shows at once. Under Reduce Motion nothing travels or grows; colours
//! still fade. A debug build plays every animation `VELM_SLOW_MOTION` times slower.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSNumber, NSString};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Something lighting up under the pointer, or letting go.
pub const HOVER: f64 = 0.12;
/// A control answering a click: a toggle, a switch's choice, a checkbox.
pub const CONTROL: f64 = 0.18;
/// Something opening or closing in place, and what is under it making room.
pub const OPEN: f64 = 0.24;
/// A menu or tooltip coming in, and going.
pub const APPEAR: f64 = 0.14;
pub const VANISH: f64 = 0.1;
/// How far a menu travels coming in, and a tooltip.
pub const MENU_TRAVEL: f64 = 4.0;
pub const TIP_TRAVEL: f64 = 2.0;

/// One value on its way from `from` to `to`, set off at `start`.
#[derive(Clone, Copy, Debug)]
struct Tween {
    from: f64,
    to: f64,
    start: Instant,
    seconds: f64,
    /// The pass that last asked for it, for forgetting what is no longer drawn.
    seen: u64,
}

impl Tween {
    fn settled(to: f64, now: Instant, seen: u64) -> Tween {
        Tween { from: to, to, start: now, seconds: 0.0, seen }
    }

    /// How far along it is, 0 to 1.
    fn progress(&self, now: Instant) -> f64 {
        if self.seconds <= 0.0 {
            return 1.0;
        }
        (now.saturating_duration_since(self.start).as_secs_f64() / self.seconds).min(1.0)
    }

    fn value(&self, now: Instant) -> f64 {
        let t = self.progress(now);
        // Ease-out cubic: off at once, settling gently.
        self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(3))
    }
}

/// Every value a view is easing, by key: its rules are in the module comment. A value is first
/// seen where it belongs; once seen, a new target sets it moving from wherever it is.
#[derive(Default)]
pub struct Tweens {
    values: HashMap<u64, Tween>,
    /// Counts passes, to forget values no pass has asked for in a while.
    pass: u64,
    /// Until then, a value given a new target goes straight there: set for a page change and for
    /// anything done from the keyboard.
    still_until: Option<Instant>,
    /// Whether a value asked for this pass is still on its way.
    moving: bool,
}

impl Tweens {
    /// Begins a pass over a surface: values are read at `now`.
    pub fn begin(&mut self) {
        self.pass += 1;
        self.moving = false;
        // What no pass has asked for in a good while is no longer drawn.
        if self.pass.is_multiple_of(512) {
            let pass = self.pass;
            self.values.retain(|_, t| pass - t.seen < 512);
        }
    }

    /// Whether anything asked for since `begin` is still on its way.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// What changes from now until a moment from now goes straight where it belongs: a page
    /// change, a key pressed.
    pub fn hold_still(&mut self) {
        self.still_until = Some(Instant::now() + Duration::from_millis(60));
    }

    /// Forgets every value: a new page's are first seen where they belong.
    pub fn forget(&mut self) {
        self.values.clear();
        self.hold_still();
    }

    /// Where the value under `key` is on its way to `to`, taking `seconds` for a change.
    pub fn ease(&mut self, key: u64, to: f64, seconds: f64) -> f64 {
        let now = Instant::now();
        let still = seconds <= 0.0 || self.still_until.is_some_and(|until| now < until);
        let pass = self.pass;
        let t = self.values.entry(key).or_insert_with(|| Tween::settled(to, now, pass));
        t.seen = pass;
        if t.to != to {
            *t = if still { Tween::settled(to, now, pass) } else { Tween { from: t.value(now), to, start: now, seconds: played(seconds), seen: pass } };
        }
        if t.progress(now) < 1.0 {
            self.moving = true;
        }
        t.value(now)
    }
}

/// A tween's key: the key of what it belongs to, and which of its values it is.
pub fn key(of: u64, which: &str) -> u64 {
    let mut h = of ^ 0x9E37_79B9_7F4A_7C15;
    for b in which.bytes() {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517C_C1B7_2722_0A95);
    }
    h
}

/// How many times slower animations play: `VELM_SLOW_MOTION` in a debug build, else 1.
fn slow() -> f64 {
    if !cfg!(debug_assertions) {
        return 1.0;
    }
    static SLOW: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *SLOW.get_or_init(|| std::env::var("VELM_SLOW_MOTION").ok().and_then(|v| v.parse().ok()).filter(|v: &f64| *v >= 1.0).unwrap_or(1.0))
}

/// How long an animation of `seconds` plays, slowed in a debug build.
pub fn played(seconds: f64) -> f64 {
    seconds * slow()
}

/// Whether the person asked macOS to reduce motion (Accessibility, Display): dissolves stay, as
/// Apple's guidance has them replace movement, but nothing travels.
/// Asked of macOS at most once a second, as every pass wants it.
pub fn reduced() -> bool {
    thread_local! {
        static ASKED: std::cell::Cell<Option<(Instant, bool)>> = const { std::cell::Cell::new(None) };
    }
    ASKED.with(|asked| match asked.get() {
        Some((at, reduce)) if at.elapsed() < Duration::from_secs(1) => reduce,
        _ => {
            let workspace: Retained<AnyObject> = unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] };
            let reduce: bool = unsafe { msg_send![&*workspace, accessibilityDisplayShouldReduceMotion] };
            asked.set(Some((Instant::now(), reduce)));
            reduce
        }
    })
}

/// Core Animation's ease-out curve: quick to answer, gentle to settle.
fn ease_out() -> Retained<AnyObject> {
    unsafe { msg_send![class!(CAMediaTimingFunction), functionWithName: &*NSString::from_str("easeOut")] }
}

/// Fades `layer` in from clear, starting `from_y` points below where it ends (above when
/// negative), in the window's flipped space: the layer's own space has y going up.
///
/// # Safety
/// `layer` is a live `CALayer`, used on the main thread.
pub unsafe fn appear(layer: *mut AnyObject, from_y: f64) {
    unsafe {
        animate(&*layer, "opacity", 0.0, 1.0, APPEAR, "velm.appear");
        if from_y != 0.0 && !reduced() {
            animate(&*layer, "transform.translation.y", -from_y, 0.0, APPEAR, "velm.travel");
        }
    }
}

/// Fades `layer` out, leaving it clear.
///
/// # Safety
/// `layer` is a live `CALayer`, used on the main thread.
pub unsafe fn vanish(layer: *mut AnyObject) {
    unsafe {
        let _: () = msg_send![layer, setOpacity: 0.0_f32];
        animate(&*layer, "opacity", 1.0, 0.0, VANISH, "velm.appear");
    }
}

unsafe fn animate(layer: &AnyObject, path: &str, from: f64, to: f64, seconds: f64, key: &str) {
    unsafe {
        let a: Retained<AnyObject> = msg_send![class!(CABasicAnimation), animationWithKeyPath: &*NSString::from_str(path)];
        let _: () = msg_send![&*a, setFromValue: &*NSNumber::new_f64(from)];
        let _: () = msg_send![&*a, setToValue: &*NSNumber::new_f64(to)];
        let _: () = msg_send![&*a, setDuration: played(seconds)];
        let _: () = msg_send![&*a, setTimingFunction: &*ease_out()];
        let _: () = msg_send![layer, addAnimation: &*a, forKey: &*NSString::from_str(key)];
    }
}
