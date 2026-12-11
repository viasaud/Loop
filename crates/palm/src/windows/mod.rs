//! Window snapping: moves and resizes the focused window of any app, by keyboard shortcuts
//! (`keys`) or by whatever else calls `apply`. Needs the Accessibility permission.
//!
//! Where a window goes is decided in `palm_core::windows`, with the origin at the desktop's top
//! left. This module reads the window and the screens, converts AppKit's bottom-left screens to
//! that origin in `screens` (the one place), and keeps the undo stack.

mod keys;
pub mod menu;
mod overlay;
mod session;
pub mod stash;

use crate::tweaks::ax::Element;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::{NSPoint, NSRect, NSSize};
pub use palm_core::windows::{Action, Rect};
use palm_core::windows::{move_between, target, from_bottom_left};
use std::cell::RefCell;

pub use keys::BINDINGS;
pub use overlay::sample;

/// How many frames each window remembers, and how many windows are remembered.
const UNDO_DEPTH: usize = 20;
const UNDO_WINDOWS: usize = 32;

/// A window of another app, as Accessibility offers it.
pub struct Window(Element);

impl Window {
    /// Where the window is, from the desktop's top left.
    pub fn frame(&self) -> Option<Rect> {
        self.0.frame().map(|r| Rect::new(r.x, r.y, r.w, r.h))
    }

    /// Puts the window at `r`. Size goes first, then position, then size again: an app may clamp
    /// the size on a screen edge, or move the window when it grows past one.
    pub fn set_frame(&self, r: Rect) -> bool {
        let first = self.0.set_size(r.w, r.h);
        let moved = self.0.set_position(r.x, r.y);
        let last = self.0.set_size(r.w, r.h);
        first || moved || last
    }
}

/// The focused window of the app in front.
pub fn focused() -> Option<Window> {
    // The system-wide element's focused app is often missing (and always is for Palm itself), so
    // the app in front is asked directly.
    let app = front_app().and_then(Element::application).or_else(|| Element::system_wide()?.element("AXFocusedApplication"))?;
    app.element("AXFocusedWindow").or_else(|| app.element("AXMainWindow")).map(Window)
}

/// The pid of the app in front.
fn front_app() -> Option<i32> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: plain accessors on the shared workspace and the NSRunningApplication it returns.
    unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let front: Option<Retained<AnyObject>> = msg_send![&*workspace, frontmostApplication];
        front.map(|app| msg_send![&*app, processIdentifier])
    }
}

/// What the undo stack remembers of one window.
struct Past {
    window: Element,
    frames: Vec<Rect>,
}

thread_local! {
    /// The windows moved lately, the least recent first; each holds its frames, the latest last.
    static UNDO: RefCell<Vec<Past>> = const { RefCell::new(Vec::new()) };
}

/// Remembers `before` as the frame to go back to for `window`.
pub fn push_undo(window: &Window, before: Rect) {
    UNDO.with(|u| {
        let mut all = u.borrow_mut();
        let known = all.iter().position(|p| p.window.same(&window.0));
        let at = known.unwrap_or_else(|| {
            if all.len() == UNDO_WINDOWS {
                all.remove(0);
            }
            all.push(Past { window: window.0.duplicate(), frames: Vec::new() });
            all.len() - 1
        });
        let frames = &mut all[at].frames;
        if frames.last() != Some(&before) {
            frames.push(before);
            if frames.len() > UNDO_DEPTH {
                frames.remove(0);
            }
        }
    });
}

/// The frame `window` would go back to, and whether to take it off the stack.
fn last_frame(window: &Window, take: bool) -> Option<Rect> {
    UNDO.with(|u| {
        let mut all = u.borrow_mut();
        let at = all.iter().position(|p| p.window.same(&window.0))?;
        let frames = &mut all[at].frames;
        let frame = if take { frames.pop() } else { frames.last().copied() };
        if frames.is_empty() {
            all.remove(at);
        }
        frame
    })
}

/// One screen: its whole frame, and the visible part (the menu bar and Dock left out), both from
/// the desktop's top left.
struct Screen {
    frame: Rect,
    visible: Rect,
}

/// The primary screen's height, which the flip between AppKit's bottom-left and the desktop's
/// top-left origin is made by.
fn primary_height(mtm: MainThreadMarker) -> Option<f64> {
    NSScreen::screens(mtm).iter().next().map(|s| s.frame().size.height)
}

/// `r`, from the desktop's top left, as an AppKit frame (the one place windows go that way).
fn to_appkit(r: Rect) -> Option<NSRect> {
    let flipped = from_bottom_left(r, primary_height(MainThreadMarker::new()?)?);
    Some(NSRect::new(NSPoint::new(flipped.x, flipped.y), NSSize::new(flipped.w, flipped.h)))
}

/// The screens, left to right. AppKit counts y up from the primary screen's bottom left, so each
/// is flipped here, by the primary screen's height, and nowhere else.
fn screens() -> Vec<Screen> {
    let Some(mtm) = MainThreadMarker::new() else { return Vec::new() };
    let all = NSScreen::screens(mtm);
    let Some(height) = primary_height(mtm) else { return Vec::new() };
    let flip = |r: objc2_foundation::NSRect| from_bottom_left(Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height), height);
    let mut list: Vec<Screen> = all.iter().map(|s| Screen { frame: flip(s.frame()), visible: flip(s.visibleFrame()) }).collect();
    list.sort_by(|a, b| a.frame.x.total_cmp(&b.frame.x).then(a.frame.y.total_cmp(&b.frame.y)));
    list
}

/// The index of the screen holding the middle of `window`, else the one nearest it.
fn screen_of(list: &[Screen], window: Rect) -> Option<usize> {
    let (cx, cy) = window.centre();
    let distance = |s: &Screen| {
        let (sx, sy) = s.frame.centre();
        (sx - cx).hypot(sy - cy)
    };
    list.iter().position(|s| s.frame.contains(cx, cy)).or_else(|| (0..list.len()).min_by(|&a, &b| distance(&list[a]).total_cmp(&distance(&list[b]))))
}

/// Where `action` would put `window`, which is now at `current`. For `Undo`, the frame it would go
/// back to.
fn plan(action: Action, window: &Window, current: Rect) -> Option<Rect> {
    if action == Action::Undo {
        return last_frame(window, false);
    }
    let list = screens();
    let here = screen_of(&list, current)?;
    if matches!(action, Action::NextScreen | Action::PreviousScreen) {
        let n = list.len();
        if n < 2 {
            return None;
        }
        let there = if action == Action::NextScreen { (here + 1) % n } else { (here + n - 1) % n };
        return Some(move_between(current, list[here].visible, list[there].visible));
    }
    Some(target(action, current, list[here].visible))
}

/// Moves the focused window for `action`, remembering where it was so `Undo` can bring it back.
/// Says whether a window was moved.
pub fn apply(action: Action) -> bool {
    let Some(window) = focused() else { return false };
    let Some(current) = window.frame() else { return false };
    let Some(to) = plan(action, &window, current) else { return false };
    if action == Action::Undo {
        return last_frame(&window, true).is_some_and(|before| window.set_frame(before));
    }
    if to.matches(&current) {
        return false;
    }
    push_undo(&window, current);
    window.set_frame(to)
}
