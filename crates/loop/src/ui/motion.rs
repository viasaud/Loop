//! Loop's micro-animations. Two kinds, by what they move:
//!
//! - What is drawn on a canvas moves by being drawn again, a frame at a time, while it moves
//!   (`Tweens`): a colour fading, a toggle's thumb crossing, a switch's choice sliding to the
//!   option clicked, a checkbox filling, an app's details opening on Apps with the rows under
//!   them making room, the app rows gliding to their places when a column is clicked to sort
//!   (`Tweens::arm_slide`). A row or button lighting under the pointer is not tweened: it
//!   steps. Everything eases out along one strong curve (`EASE_OUT`, cubic-bezier(0.23, 1, 0.32, 1)),
//!   springs aside. A view asks `Ui::fade` or `Ui::glide` for where something is on
//!   its way to where it belongs; while anything is on its way the surface asks the display for frames
//!   (`CanvasView::keep_moving`), at up to 60 a second, and when nothing is, it asks for none. At
//!   rest a tween costs a lookup a pass.
//! - A menu or tooltip, a canvas of its own, fades in, moving a few points from the side it opens
//!   from (a menu also grows from `MENU_SCALE`, about the corner it opens from), and fades out:
//!   Core Animation moves the whole canvas, so nothing is drawn again.
//!
//! Nothing moves for a live reading, a page change or anything done from the keyboard:
//! what is first drawn, or changed while `Tweens::still_until` holds, is simply
//! where it belongs. A press shows at once, shrinking a control to `PRESS_SCALE` and easing back
//! over `PRESS_BACK`. Under Reduce Motion nothing travels or grows; colours
//! still fade. A debug build plays every animation `LOOP_SLOW_MOTION` times slower.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSNumber, NSString};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A control answering a click: a toggle, a switch's choice, a checkbox.
pub const CONTROL: f64 = 0.18;
/// Something opening or closing in place, and what is under it making room.
pub const OPEN: f64 = 0.24;
/// Something closing in place: quicker than it opened.
pub const CLOSE: f64 = 0.18;
/// A pressed control's scale, and how long it takes to ease back on release.
pub const PRESS_SCALE: f64 = 0.97;
pub const PRESS_BACK: f64 = 0.16;
/// A menu coming in grows from this scale.
pub const MENU_SCALE: f64 = 0.97;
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
    curve: Curve,
    /// How fast it was already going when set off, in its units per whole of `seconds`: a spring
    /// turned round mid-way carries on from it rather than stalling.
    velocity: f64,
}

/// How a value travels: easing out; springing a touch past where it belongs (Apple's bounce 0.2)
/// and settling; or springing with no bounce at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    EaseOut,
    Spring,
    Settle,
}

impl Tween {
    fn settled(to: f64, now: Instant, seen: u64) -> Tween {
        Tween { from: to, to, start: now, seconds: 0.0, seen, curve: Curve::EaseOut, velocity: 0.0 }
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
        if t >= 1.0 {
            return self.to;
        }
        let away = self.from - self.to;
        match self.curve {
            // Off at once, settling gently.
            Curve::EaseOut => self.from + (self.to - self.from) * ease_out_curve(t),
            Curve::Spring => self.to + spring(away, self.velocity, t),
            Curve::Settle => self.to + settle(away, self.velocity, t),
        }
    }

    /// How fast it is going at `now`, in its units a second.
    fn speed(&self, now: Instant) -> f64 {
        const DT: f64 = 0.002;
        match now.checked_sub(Duration::from_secs_f64(DT)) {
            Some(before) => (self.value(now) - self.value(before)) / DT,
            None => 0.0,
        }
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
    /// Whether something drawn this pass changes the page's height while it moves.
    reflow: bool,
    /// Until then, the app rows' places glide: set by a click on a column to sort by.
    slide_until: Option<Instant>,
}

impl Tweens {
    /// Begins a pass over a surface: values are read at `now`.
    pub fn begin(&mut self) {
        self.pass += 1;
        self.moving = false;
        self.reflow = false;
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

    /// Notes that what is drawn now changes the page's height as it moves, so the page is laid
    /// out again at each frame until it settles.
    pub fn mark_reflow(&mut self) {
        self.reflow = true;
    }

    /// Whether the last pass drew something changing the page's height.
    pub fn reflowing(&self) -> bool {
        self.reflow
    }

    /// The person clicked a column to sort by: the rows that change place glide for a moment.
    pub fn arm_slide(&mut self) {
        self.slide_until = Some(Instant::now() + Duration::from_millis(400));
    }

    /// Whether `arm_slide` is on, and no key was pressed since.
    pub fn sliding(&self) -> bool {
        let now = Instant::now();
        self.slide_until.is_some_and(|until| now < until) && !self.still_until.is_some_and(|until| now < until)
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
        self.ease_with(key, to, seconds, Curve::EaseOut)
    }

    /// As `ease`, travelling along `curve`.
    pub fn ease_with(&mut self, key: u64, to: f64, seconds: f64, curve: Curve) -> f64 {
        let now = Instant::now();
        let still = seconds <= 0.0 || self.still_until.is_some_and(|until| now < until);
        let pass = self.pass;
        let t = self.values.entry(key).or_insert_with(|| Tween::settled(to, now, pass));
        t.seen = pass;
        if t.to.total_cmp(&to).is_ne() {
            *t = if still { Tween::settled(to, now, pass) } else { {
                let seconds = played(seconds);
                Tween { from: t.value(now), to, start: now, seconds, seen: pass, curve, velocity: t.speed(now) * seconds }
            } };
        }
        if t.progress(now) < 1.0 {
            self.moving = true;
        }
        t.value(now)
    }
}

/// The strong ease-out, cubic-bezier(0.23, 1, 0.32, 1): `x1, y1, x2, y2`.
pub const EASE_OUT: [f64; 4] = [0.23, 1.0, 0.32, 1.0];

/// How far along `EASE_OUT` is at progress `t` (both 0 to 1).
fn ease_out_curve(t: f64) -> f64 {
    let [x1, y1, x2, y2] = EASE_OUT;
    let at = |a: f64, b: f64, s: f64| 3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s;
    let slope = |a: f64, b: f64, s: f64| 3.0 * (1.0 - s) * (1.0 - s) * a + 6.0 * (1.0 - s) * s * (b - a) + 3.0 * s * s * (1.0 - b);
    let t = t.clamp(0.0, 1.0);
    // Newton from t, then bisection if it strays.
    let mut s = t;
    for _ in 0..8 {
        let err = at(x1, x2, s) - t;
        if err.abs() < 1e-7 {
            return at(y1, y2, s);
        }
        let d = slope(x1, x2, s);
        if d.abs() < 1e-6 {
            break;
        }
        s -= err / d;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    s = t;
    for _ in 0..40 {
        if at(x1, x2, s) < t {
            lo = s;
        } else {
            hi = s;
        }
        s = f64::midpoint(lo, hi);
    }
    at(y1, y2, s)
}

/// How far from where it belongs a damped spring is at progress `t` (0 to 1), set off `away`
/// from it at `velocity` (units per whole run): about 1.5% past (Apple's bounce 0.2), settled by
/// the end.
fn spring(away: f64, velocity: f64, t: f64) -> f64 {
    const DAMPING: f64 = 0.8;
    const OMEGA: f64 = 7.75;
    let decay = DAMPING * OMEGA;
    let wd = OMEGA * (1.0 - DAMPING * DAMPING).sqrt();
    (-decay * t).exp() * (away * (wd * t).cos() + (velocity + decay * away) / wd * (wd * t).sin())
}

/// As `spring`, critically damped: it never passes where it belongs.
fn settle(away: f64, velocity: f64, t: f64) -> f64 {
    const OMEGA: f64 = 9.2;
    (-OMEGA * t).exp() * (away + (velocity + OMEGA * away) * t)
}

/// A tween's key: the key of what it belongs to, and which of its values it is.
pub fn key(of: u64, which: &str) -> u64 {
    let mut h = of ^ 0x9E37_79B9_7F4A_7C15;
    for b in which.bytes() {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517C_C1B7_2722_0A95);
    }
    h
}

static SLOW: std::sync::OnceLock<f64> = std::sync::OnceLock::new();

/// How many times slower animations play: `LOOP_SLOW_MOTION` in a debug build, else 1.
fn slow() -> f64 {
    if !cfg!(debug_assertions) {
        return 1.0;
    }
    *SLOW.get_or_init(|| std::env::var("LOOP_SLOW_MOTION").ok().and_then(|v| v.parse().ok()).filter(|v: &f64| *v >= 1.0).unwrap_or(1.0))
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

/// `EASE_OUT` for Core Animation.
fn ease_out() -> Option<Retained<AnyObject>> {
    let [x1, y1, x2, y2] = EASE_OUT.map(|v| v as f32);
    // The selector's parts are unnamed after the first, which `msg_send!` has no spelling for.
    let class: &objc2::runtime::AnyClass = class!(CAMediaTimingFunction);
    unsafe {
        let made: *mut AnyObject = objc2::runtime::MessageReceiver::send_message(class, objc2::sel!(functionWithControlPoints::::), (x1, y1, x2, y2));
        Retained::retain(made)
    }
}

/// Fades `layer` in from clear, starting `from_y` points below where it ends (above when
/// negative), in the window's flipped space: the layer's own space has y going up. A `menu` also
/// grows from `MENU_SCALE`, about its left edge and the side it travels from.
///
/// # Safety
/// `layer` is a live `CALayer`, used on the main thread.
pub unsafe fn appear(layer: *mut AnyObject, from_y: f64, menu: bool) {
    unsafe {
        animate(&*layer, "opacity", 0.0, 1.0, APPEAR, "loop.appear");
        if reduced() {
            return;
        }
        let mut travel = -from_y;
        if menu {
            // Scaling about the layer's anchor (a view's backing layer's is often its corner, not
            // its centre), then moving so the corner it opens from stays put: its left edge, and
            // its bottom when it opens upward (y goes up here), else its top.
            let bounds: objc2_foundation::NSRect = msg_send![layer, bounds];
            let anchor: objc2_foundation::NSPoint = msg_send![layer, anchorPoint];
            let grow = 1.0 - MENU_SCALE;
            let (w, h) = (bounds.size.width, bounds.size.height);
            animate(&*layer, "transform.scale", MENU_SCALE, 1.0, APPEAR, "loop.scale");
            let tx = -grow * anchor.x * w;
            if tx != 0.0 {
                animate(&*layer, "transform.translation.x", tx, 0.0, APPEAR, "loop.travel.x");
            }
            travel += if from_y > 0.0 { -grow * anchor.y * h } else { grow * (1.0 - anchor.y) * h };
        }
        if travel != 0.0 {
            animate(&*layer, "transform.translation.y", travel, 0.0, APPEAR, "loop.travel");
        }
    }
}

/// Fades `layer` out, leaving it clear.
///
/// # Safety
/// `layer` is a live `CALayer`, used on the main thread.
pub unsafe fn vanish(layer: *mut AnyObject) {
    unsafe {
        // From where a fade-in had got to, not from opaque.
        let shown: *mut AnyObject = msg_send![layer, presentationLayer];
        let from: f32 = if shown.is_null() { 1.0 } else { msg_send![shown, opacity] };
        let _: () = msg_send![layer, setOpacity: 0.0_f32];
        animate(&*layer, "opacity", f64::from(from), 0.0, VANISH, "loop.appear");
    }
}

unsafe fn animate(layer: &AnyObject, path: &str, from: f64, to: f64, seconds: f64, key: &str) {
    unsafe {
        let a: Retained<AnyObject> = msg_send![class!(CABasicAnimation), animationWithKeyPath: &*NSString::from_str(path)];
        let _: () = msg_send![&*a, setFromValue: &*NSNumber::new_f64(from)];
        let _: () = msg_send![&*a, setToValue: &*NSNumber::new_f64(to)];
        let _: () = msg_send![&*a, setDuration: played(seconds)];
        if let Some(curve) = ease_out() {
            let _: () = msg_send![&*a, setTimingFunction: &*curve];
        }
        let _: () = msg_send![layer, addAnimation: &*a, forKey: &*NSString::from_str(key)];
    }
}

#[cfg(test)]
mod tests {
    use super::{ease_out_curve, settle, spring};

    #[test]
    fn ease_out_is_strong_and_monotonic() {
        assert!(ease_out_curve(0.0).abs() < 1e-6);
        assert!((ease_out_curve(1.0) - 1.0).abs() < 1e-6);
        assert!(ease_out_curve(0.2) > 0.5);
        let mut last = 0.0;
        for i in 0..=200 {
            let v = ease_out_curve(f64::from(i) / 200.0);
            assert!(v >= last - 1e-9, "dips at {i}");
            last = v;
        }
    }

    #[test]
    fn springs_start_away_and_end_where_they_belong() {
        for f in [spring, settle] {
            assert!((f(-1.0, 0.0, 0.0) + 1.0).abs() < 1e-9);
            assert!(f(-1.0, 0.0, 1.0).abs() < 0.01);
        }
    }

    #[test]
    fn spring_passes_a_little_settle_never() {
        let samples = (0..=100).map(|i| f64::from(i) / 100.0);
        let most = samples.clone().map(|t| spring(-1.0, 0.0, t)).fold(f64::MIN, f64::max);
        assert!(most > 0.005 && most < 0.03, "overshoot {most}");
        assert!(samples.map(|t| settle(-1.0, 0.0, t)).all(|d| d <= 1e-9));
    }
}
