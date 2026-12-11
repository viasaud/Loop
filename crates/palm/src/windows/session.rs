//! One open window menu, on the main thread: where the pointer started, the window it would move,
//! and the two overlays (the ring at the pointer, the preview where the window would go).

use super::overlay::{Pane, Ring};
use super::{focused, menu, plan, push_undo, Action, Rect, Window};
use objc2_foundation::MainThreadMarker;
use palm_core::windows::radial_action;
use std::cell::RefCell;

/// How far, in points, the pointer must move from where the menu opened to leave Maximize.
pub const DEAD: f64 = 25.0;

/// The window the menu would move: where it was, and where it would go now.
struct Target {
    window: Window,
    start: Rect,
    preview: Rect,
}

struct Session {
    origin: (f64, f64),
    action: Option<Action>,
    target: Option<Target>,
    ring: Ring,
    pane: Pane,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Opens the menu at `origin`, where the pointer was as the key went down, on the focused window.
pub fn begin(origin: (f64, f64)) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    cancel();
    let target = focused().and_then(|window| {
        let start = window.frame()?;
        Some(Target { window, start, preview: start })
    });
    let (ring, pane) = (Ring::new(mtm, origin), Pane::new(mtm));
    SESSION.with_borrow_mut(|s| *s = Some(Session { origin, action: None, target, ring, pane }));
    moved();
}

/// The pointer moved: the sector it points into is the action, and the preview follows it.
pub fn moved() {
    let (x, y) = menu::location();
    SESSION.with_borrow_mut(|s| {
        let Some(s) = s else { return };
        let action = radial_action(x - s.origin.0, y - s.origin.1, DEAD);
        if s.action == Some(action) {
            return;
        }
        let first = s.action.is_none();
        s.action = Some(action);
        s.ring.highlight(Some(action));
        if let Some(t) = &mut s.target
            && let Some(to) = plan(action, &t.window, t.start)
        {
            t.preview = to;
            s.pane.show(to, !first);
        }
    });
}

/// A left click: the same action again, from where the preview is, which steps through its sizes.
pub fn click() {
    SESSION.with_borrow_mut(|s| {
        let Some(s) = s else { return };
        let (Some(action), Some(t)) = (s.action, &mut s.target) else { return };
        if let Some(to) = plan(action, &t.window, t.preview) {
            t.preview = to;
            s.pane.show(to, true);
        }
    });
}

/// The key was let go: the window goes where the preview shows, and the menu closes.
pub fn finish() {
    let Some(s) = SESSION.with_borrow_mut(Option::take) else { return };
    s.ring.close();
    s.pane.close();
    if let Some(t) = s.target
        && !t.preview.matches(&t.start)
    {
        push_undo(&t.window, t.start);
        t.window.set_frame(t.preview);
    }
}

/// Closes the menu and leaves the window as it was.
pub fn cancel() {
    if let Some(s) = SESSION.with_borrow_mut(Option::take) {
        s.ring.close();
        s.pane.close();
    }
}
