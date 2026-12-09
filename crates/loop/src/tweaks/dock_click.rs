//! Clicking the Dock icon of the app in front minimizes its windows.
//!
//! The tap only notes where a click started and ends, and hands a real click to the
//! Accessibility queue; everything that asks another app anything happens there.

use super::ax::{self, Element, Rect};
use super::settings::{Tweak, Tweaks};
use super::tap::{bit, wants, LEFT_MOUSE_DOWN, LEFT_MOUSE_UP};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

pub const MASK: u64 = bit(LEFT_MOUSE_DOWN) | bit(LEFT_MOUSE_UP);

const WATCHER: u8 = 1;

/// A press and release this close in time and place is a click, not a drag to reorder the Dock.
const CLICK_NS: u64 = 500_000_000;
const CLICK_SLOP: f64 = 4.0;
/// How long the Dock's rectangle is trusted before a click outside it asks again: short, so a
/// Dock that was just resized or moved is found within a second, yet clicks elsewhere cost at
/// most one lookup in that time.
const RECT_TTL_NS: u64 = 1_000_000_000;

/// Whether a click on the front app's Dock icon minimizes it.
static ON: AtomicBool = AtomicBool::new(false);
static DOWN_VALID: AtomicBool = AtomicBool::new(false);
static DOWN_X: AtomicU64 = AtomicU64::new(0);
static DOWN_Y: AtomicU64 = AtomicU64::new(0);
static DOWN_AT: AtomicU64 = AtomicU64::new(0);
/// The app in front when the button went down: the Dock changes it by the time it comes up.
static DOWN_FRONT: AtomicI32 = AtomicI32::new(0);
/// The Dock's list of icons on screen and when it was read; none for never.
static RECT: Mutex<Option<(Rect, u64)>> = Mutex::new(None);
/// The latest click waiting for the Accessibility queue: x, y, the app in front, whether the Dock's
/// rectangle is to be read again. A burst of clicks queues one block, which takes the last.
static CLICK: Mutex<Option<(f64, f64, i32, bool)>> = Mutex::new(None);

/// Main thread only.
pub fn set(t: &Tweaks, trusted: bool) {
    let on = t.has(Tweak::DockMinimize) && trusted;
    ON.store(on, Relaxed);
    DOWN_VALID.store(false, Relaxed);
    ax::track_front(WATCHER, on);
}

/// Called on the tap's thread for every event: reads and writes atomics and takes two locks held for a moment, then returns.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !wants(MASK, kind) || !ON.load(Relaxed) {
        return true;
    }
    let (x, y) = ax::event_location(event);
    let now = ax::now_ns();
    if kind == LEFT_MOUSE_DOWN {
        DOWN_X.store(x.to_bits(), Relaxed);
        DOWN_Y.store(y.to_bits(), Relaxed);
        DOWN_AT.store(now, Relaxed);
        DOWN_FRONT.store(ax::front_pid(), Relaxed);
        // ⌘-click is "Show in Finder" and the others have meanings of their own: only a plain click counts.
        DOWN_VALID.store(!ax::has_modifiers(event), Relaxed);
        return true;
    }
    if !DOWN_VALID.swap(false, Relaxed) || ax::has_modifiers(event) {
        return true;
    }
    let (dx, dy) = (x - f64::from_bits(DOWN_X.load(Relaxed)), y - f64::from_bits(DOWN_Y.load(Relaxed)));
    let front = DOWN_FRONT.load(Relaxed);
    if front <= 0 || !is_click(dx, dy, now.saturating_sub(DOWN_AT.load(Relaxed))) {
        return true;
    }
    let cached = *crate::sys::locked(&RECT);
    let test = dock_test(x, y, cached.map(|c| c.0), cached.map_or(0, |c| now.saturating_sub(c.1)));
    if test != Test::Outside {
        // One small block for the clicks that landed on the Dock (or whose Dock position is unknown).
        let queued = crate::sys::locked(&CLICK).replace((x, y, front, test == Test::Refresh)).is_some();
        if !queued {
            ax::queue().exec_async(|| {
                let click = crate::sys::locked(&CLICK).take();
                if let Some((x, y, front, refresh)) = click {
                    work(x, y, front, refresh);
                }
            });
        }
    }
    true
}

/// Whether a press and release `dx`, `dy` points and `elapsed_ns` apart make a click.
fn is_click(dx: f64, dy: f64, elapsed_ns: u64) -> bool {
    elapsed_ns <= CLICK_NS && dx.abs() <= CLICK_SLOP && dy.abs() <= CLICK_SLOP
}

#[derive(Debug, PartialEq)]
enum Test {
    /// On the Dock as last read.
    Inside,
    /// Off the Dock, and the reading is recent enough to believe.
    Outside,
    /// Off the Dock as last read, but that is unknown or old: the Dock may have moved.
    Refresh,
}

/// Where a click lands against the Dock's rectangle `rect`, read `age_ns` ago.
fn dock_test(x: f64, y: f64, rect: Option<Rect>, age_ns: u64) -> Test {
    match rect {
        Some(r) if r.contains(x, y) => Test::Inside,
        Some(_) if age_ns < RECT_TTL_NS => Test::Outside,
        _ => Test::Refresh,
    }
}

/// Reads the Dock's list of icons again: its first child that is an `AXList`.
fn refresh_rect() -> Option<Rect> {
    let pid = objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(&objc2_foundation::NSString::from_str("com.apple.dock")).iter().next()?.processIdentifier();
    let list = Element::application(pid)?.elements("AXChildren").into_iter().find(|c| c.string("AXRole").as_deref() == Some("AXList"))?;
    let rect = list.frame()?;
    *crate::sys::locked(&RECT) = Some((rect, ax::now_ns()));
    Some(rect)
}

/// On the Accessibility queue: checks the click was on an app's Dock icon, then acts.
fn work(x: f64, y: f64, front: i32, refresh: bool) {
    if refresh && !refresh_rect().is_some_and(|r| r.contains(x, y)) {
        return;
    }
    let Some(app_path) = Element::system_wide().and_then(|s| s.at_position(x, y)).and_then(|item| {
        let is_app = item.string("AXRole").as_deref() == Some("AXDockItem") && item.string("AXSubrole").as_deref() == Some("AXApplicationDockItem");
        is_app.then(|| item.path("AXURL")).flatten()
    }) else {
        return;
    };
    let wanted = app_path.trim_end_matches('/');
    let running = objc2_app_kit::NSWorkspace::sharedWorkspace().runningApplications();
    let pid = running.iter().find(|a| a.bundleURL().and_then(|u| u.path()).is_some_and(|p| p.to_string().trim_end_matches('/') == wanted)).map(|a| a.processIdentifier());
    // Only the icon of the app that was already in front: clicking another icon just switches to it.
    // Loop's own windows are AppKit's, reachable only from the main thread: `minimizes_self` does those.
    if pid != Some(front) || front == own_pid() {
        return;
    }
    if ON.load(Relaxed) {
        minimize(front);
    }
}

fn own_pid() -> i32 {
    i32::try_from(std::process::id()).unwrap_or(-1)
}

/// Whether the Dock's reopen of Loop comes from a plain click on its icon while Loop was in front,
/// so Loop minimizes its window itself. Main thread.
pub fn minimizes_self() -> bool {
    ON.load(Relaxed) && DOWN_FRONT.load(Relaxed) == own_pid() && ax::now_ns().saturating_sub(DOWN_AT.load(Relaxed)) < 2 * CLICK_NS + RECT_TTL_NS
}

/// The app's standard windows that are not minimized, in the order the app lists them.
fn open_windows(app: &Element) -> Vec<Element> {
    app.elements("AXWindows")
        .into_iter()
        .filter(|w| w.string("AXSubrole").as_deref() == Some("AXStandardWindow") && w.bool("AXMinimized") != Some(true))
        .collect()
}

/// Minimizes every standard window. If they are all minimized already macOS restores them itself.
fn minimize(pid: i32) {
    let Some(app) = Element::application(pid) else { return };
    for window in open_windows(&app) {
        window.set_bool("AXMinimized", true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCK: Rect = Rect { x: 100.0, y: 900.0, w: 800.0, h: 80.0 };

    #[test]
    fn a_quick_still_press_is_a_click() {
        assert!(is_click(0.0, 0.0, 100_000_000));
        assert!(is_click(-3.0, 4.0, CLICK_NS));
    }

    #[test]
    fn a_drag_or_a_hold_is_not() {
        assert!(!is_click(30.0, 0.0, 100_000_000));
        assert!(!is_click(0.0, -5.0, 100_000_000));
        assert!(!is_click(0.0, 0.0, CLICK_NS + 1));
    }

    #[test]
    fn a_click_inside_the_dock_is_inside_however_old_the_reading() {
        assert_eq!(dock_test(500.0, 920.0, Some(DOCK), 60_000_000_000), Test::Inside);
    }

    #[test]
    fn a_click_outside_with_a_fresh_reading_is_outside() {
        assert_eq!(dock_test(500.0, 300.0, Some(DOCK), 500_000_000), Test::Outside);
    }

    #[test]
    fn a_click_outside_with_a_stale_or_missing_reading_asks_again() {
        assert_eq!(dock_test(500.0, 300.0, Some(DOCK), RECT_TTL_NS), Test::Refresh);
        assert_eq!(dock_test(500.0, 300.0, None, 0), Test::Refresh);
    }
}
