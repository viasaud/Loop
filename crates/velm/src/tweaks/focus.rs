//! Focus follows the mouse: the window under the pointer comes to the front.
//!
//! The tap only notes where the pointer is and, once per burst of movement, queues a check
//! on the Accessibility queue for after the chosen delay. Nothing runs while the pointer rests.

use super::ax::{self, Element};
use super::settings::Tweaks;
use super::tap::{bit, MOUSE_MOVED};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::{AcqRel, Relaxed}};

pub const MASK: u64 = bit(MOUSE_MOVED);

const WATCHER: u8 = 2;
/// A change of front app this recent was the person's (a click, ⌘Tab), so the pointer yields.
const YIELD_NS: u64 = 300_000_000;
/// How far up from the element under the pointer to look for its window.
const DEPTH: usize = 12;
const MENU_ROLES: [&str; 4] = ["AXMenu", "AXMenuItem", "AXMenuBar", "AXMenuBarItem"];

static ENABLED: AtomicBool = AtomicBool::new(false);
static WAIT_FOR_STOP: AtomicBool = AtomicBool::new(true);
static DELAY_NS: AtomicU64 = AtomicU64::new(0);
static X: AtomicU64 = AtomicU64::new(0);
static Y: AtomicU64 = AtomicU64::new(0);
static LAST_MOVE: AtomicU64 = AtomicU64::new(0);
/// Whether a check is already queued, so a burst of movement queues one.
static PENDING: AtomicBool = AtomicBool::new(false);
/// The app this tweak last brought forward, whose activation is not the person's doing.
static BROUGHT: AtomicI32 = AtomicI32::new(0);

/// Main thread only.
pub fn set(t: &Tweaks, trusted: bool) {
    let active = t.focus_follows_mouse && trusted;
    DELAY_NS.store(u64::try_from(t.focus_delay_ms.max(0)).unwrap_or(0) * 1_000_000, Relaxed);
    WAIT_FOR_STOP.store(t.focus_wait_for_stop, Relaxed);
    ENABLED.store(active, Relaxed);
    ax::track_front(WATCHER, active);
}

pub fn shutdown() {
    ENABLED.store(false, Relaxed);
    ax::track_front(WATCHER, false);
}

/// Called on the tap's thread for every event: reads and writes atomics, then returns.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if kind != MOUSE_MOVED || !ENABLED.load(Relaxed) {
        return true;
    }
    let (x, y) = ax::event_location(event);
    X.store(x.to_bits(), Relaxed);
    Y.store(y.to_bits(), Relaxed);
    LAST_MOVE.store(ax::now_ns(), Relaxed);
    if !PENDING.swap(true, AcqRel) {
        schedule(DELAY_NS.load(Relaxed));
    }
    true
}

/// How much longer to wait, `delay_ns` after the pointer stopped, once it has been `idle_ns`
/// still; none when the wait is over.
fn remaining(delay_ns: u64, idle_ns: u64) -> Option<u64> {
    (idle_ns < delay_ns).then(|| delay_ns - idle_ns)
}

/// Runs `fire` on the Accessibility queue after `ns` (at once for zero).
fn schedule(ns: u64) {
    if ns == 0 {
        ax::queue().exec_async(fire);
    } else if let Ok(when) = dispatch2::DispatchTime::try_from(std::time::Duration::from_nanos(ns)) {
        let _ = ax::queue().after(when, fire);
    } else {
        PENDING.store(false, Relaxed);
    }
}

fn fire() {
    if !ENABLED.load(Relaxed) {
        PENDING.store(false, Relaxed);
        return;
    }
    if WAIT_FOR_STOP.load(Relaxed) {
        let idle = ax::now_ns().saturating_sub(LAST_MOVE.load(Relaxed));
        if let Some(more) = remaining(DELAY_NS.load(Relaxed), idle) {
            schedule(more);
            return;
        }
    }
    PENDING.store(false, Relaxed);
    check();
}

/// Whether a window with `subrole` may take focus: standard windows and dialogs, and of Velm's
/// own windows only the standard ones (its panels and menus are not for focus to follow).
fn follows(subrole: Option<&str>, own: bool) -> bool {
    match subrole {
        Some("AXStandardWindow") => true,
        Some("AXDialog") => !own,
        _ => false,
    }
}

/// The window that holds `element`, or none for a menu or for what is on no window.
fn window_of(element: Element) -> Option<Element> {
    let mut current = element;
    for _ in 0..DEPTH {
        let role = current.string("AXRole")?;
        if MENU_ROLES.contains(&role.as_str()) {
            return None;
        }
        if role == "AXWindow" {
            return Some(current);
        }
        if let Some(window) = current.element("AXWindow") {
            return Some(window);
        }
        current = current.element("AXParent")?;
    }
    None
}

/// On the Accessibility queue: brings forward the window under the pointer, if it isn't already.
fn check() {
    if ax::any_button_down() {
        return;
    }
    let (activated, at) = ax::last_activation();
    if at != 0 && ax::now_ns().saturating_sub(at) < YIELD_NS && activated != BROUGHT.load(Relaxed) {
        return;
    }
    let (x, y) = (f64::from_bits(X.load(Relaxed)), f64::from_bits(Y.load(Relaxed)));
    let Some(window) = Element::system_wide().and_then(|s| s.at_position(x, y)).and_then(window_of) else { return };
    let Some(pid) = window.pid() else { return };
    if !follows(window.string("AXSubrole").as_deref(), pid == std::process::id() as i32) {
        return;
    }
    let Some(app) = Element::application(pid) else { return };
    // The common case: the pointer is moving about the window that already has focus.
    if pid == ax::front_pid() && app.element("AXFocusedWindow").is_some_and(|w| w.same(&window)) {
        return;
    }
    if ax::bundle_id(pid).as_deref() == Some("com.apple.dock") {
        return;
    }
    BROUGHT.store(pid, Relaxed);
    app.set_bool("AXFrontmost", true);
    window.raise();
    window.set_bool("AXMain", true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_runs_from_the_last_move() {
        assert_eq!(remaining(250, 0), Some(250));
        assert_eq!(remaining(250, 100), Some(150));
    }

    #[test]
    fn the_wait_is_over_once_the_pointer_has_been_still_long_enough() {
        assert_eq!(remaining(250, 250), None);
        assert_eq!(remaining(250, 900), None);
        assert_eq!(remaining(0, 0), None);
    }

    #[test]
    fn only_standard_windows_and_others_dialogs_take_focus() {
        assert!(follows(Some("AXStandardWindow"), true));
        assert!(follows(Some("AXDialog"), false));
        assert!(!follows(Some("AXDialog"), true));
        assert!(!follows(Some("AXSystemDialog"), false));
        assert!(!follows(None, false));
    }
}
