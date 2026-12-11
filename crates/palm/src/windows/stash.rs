//! Window stashing: a shortcut tucks the focused window against the side of its screen, leaving a
//! sliver; resting the pointer on the sliver slides the window out, and leaving it tucks it back.
//!
//! Everything but the pointer's position lives on the main thread. The shared event tap watches
//! mouse moves only while a window is stashed (`active`); each move queues one `moved` here, which
//! starts a dwell, and the dwell's check, a little later, acts if the pointer is still where it was.

use super::{focused, push_undo, screen_of, screens, Rect, Window};
use crate::tweaks::ax::{self, Element};
use crate::tweaks::tap::{bit, MOUSE_MOVED};
use crate::tweaks::{Tweak, Tweaks};
use dispatch2::DispatchQueue;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use palm_core::windows::{hit_zone, outside, revealed, stash_edge, tucked, Edge, SLIVER};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::{AcqRel, Relaxed}};
use std::time::Duration;

pub const MASK: u64 = bit(MOUSE_MOVED);

/// How long the pointer rests on a sliver before the window slides out, and how long it stays
/// away from a revealed window before that tucks back.
const REVEAL_AFTER: Duration = Duration::from_millis(150);
const TUCK_AFTER: Duration = Duration::from_millis(300);
/// How far past the sliver the pointer still counts as on it, and how far outside a revealed
/// window it must be to count as gone.
const NEAR: f64 = 4.0;
const LEAVE: f64 = 20.0;
/// A slide: this many position steps this far apart (about 150 ms in all).
const STEPS: u32 = 6;
const STEP: Duration = Duration::from_millis(25);

/// Whether any window is stashed, for the tap's thread to read.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static X: AtomicU64 = AtomicU64::new(0);
static Y: AtomicU64 = AtomicU64::new(0);
static MOVE_QUEUED: AtomicBool = AtomicBool::new(false);
/// Counts slides and dwells, so a step or check that finds a newer one gives up.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// One stashed window.
struct Stashed {
    window: Element,
    pid: i32,
    edge: Edge,
    /// The frame to give back on unstashing.
    original: Rect,
    /// The screen it is stashed on, whole.
    screen: Rect,
    visible: Rect,
    /// Where it is tucked (as read back), and whether it is out instead.
    tucked: Rect,
    out: bool,
}

/// What the pointer is waiting to do, and since when.
#[derive(Clone, Copy, PartialEq)]
struct Dwell {
    index_of: usize,
    reveal: bool,
    generation: u64,
}

thread_local! {
    static STASHED: RefCell<Vec<Stashed>> = const { RefCell::new(Vec::new()) };
    static DWELL: RefCell<Option<Dwell>> = const { RefCell::new(None) };
}

/// Whether the tap should deliver mouse moves.
pub fn active() -> bool {
    ACTIVE.load(Relaxed)
}

/// Main thread only: `set` of the tap's watcher. Nothing stays stashed once the keys are off.
pub fn set(t: &Tweaks, trusted: bool) {
    if !(t.has(Tweak::WindowKeys) && trusted) {
        unstash_all();
    }
}

/// Called on the tap's thread for every event: notes where the pointer is, queues one `moved`.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if kind == MOUSE_MOVED && active() {
        let (x, y) = ax::event_location(event);
        X.store(x.to_bits(), Relaxed);
        Y.store(y.to_bits(), Relaxed);
        if !MOVE_QUEUED.swap(true, AcqRel) {
            DispatchQueue::main().exec_async(moved);
        }
    }
    true
}

fn pointer() -> (f64, f64) {
    (f64::from_bits(X.load(Relaxed)), f64::from_bits(Y.load(Relaxed)))
}

/// Keeps `ACTIVE` true to the list, and asks for the tap to follow when it changed.
fn refresh(list: &[Stashed]) {
    if ACTIVE.swap(!list.is_empty(), Relaxed) != list.is_empty() {
        crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }
}

fn alive(pid: i32) -> bool {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some_and(|a| !a.isTerminated())
}

/// The shortcut for `edge`: tucks the focused window there, or brings it back if it is stashed.
pub fn toggle(edge: Edge) {
    let Some(window) = focused() else { return };
    if unstash(&window) {
        return;
    }
    stash(&window, edge);
}

/// The shortcut that brings the focused window back, if it is stashed.
pub fn restore_focused() {
    if let Some(window) = focused() {
        unstash(&window);
    }
}

fn stash(window: &Window, wanted: Edge) {
    let Some(current) = window.frame() else { return };
    let Some(pid) = window.0.pid() else { return };
    let list = screens();
    let Some(at) = screen_of(&list, current) else { return };
    let (screen, visible) = (list[at].frame, list[at].visible);
    let all: Vec<Rect> = list.iter().map(|s| s.frame).collect();
    let edge = stash_edge(current, wanted, screen, visible, &all);
    push_undo(window, current);
    let goal = tucked(current, edge, screen, visible);
    window.0.set_position(goal.x, goal.y);
    let tucked = settle(&window.0, goal, edge, screen);
    STASHED.with(|s| {
        let mut list = s.borrow_mut();
        list.push(Stashed { window: window.0.duplicate(), pid, edge, original: current, screen, visible, tucked, out: false });
        refresh(&list);
    });
}

/// Reads the window back after it was moved to `goal` and, if the system left more or less of it
/// on screen than the sliver, moves it once more to make up the difference. The frame it ends at.
fn settle(window: &Element, goal: Rect, edge: Edge, screen: Rect) -> Rect {
    let Some(mut now) = window.frame().map(|r| Rect::new(r.x, r.y, r.w, r.h)) else { return goal };
    let shown = |r: Rect| match edge {
        Edge::Left => r.x + r.w - screen.x,
        Edge::Right => screen.x + screen.w - r.x,
    };
    let missing = shown(now).min(now.w) - SLIVER.min(now.w);
    if missing.abs() > 2.0 {
        let x = if edge == Edge::Left { now.x - missing } else { now.x + missing };
        window.set_position(x, now.y);
        if let Some(r) = window.frame() {
            now = Rect::new(r.x, r.y, r.w, r.h);
        }
    }
    now
}

/// Gives `window` its old frame back, if stashed. Says whether it was.
fn unstash(window: &Window) -> bool {
    let taken = STASHED.with(|s| {
        let mut list = s.borrow_mut();
        let at = list.iter().position(|e| e.window.same(&window.0))?;
        let entry = list.remove(at);
        refresh(&list);
        Some(entry)
    });
    let Some(entry) = taken else { return false };
    GENERATION.fetch_add(1, Relaxed);
    DWELL.with(|d| *d.borrow_mut() = None);
    Window(entry.window).set_frame(entry.original);
    true
}

/// Every window comes back at once, as the tweak ends or Palm quits.
pub fn unstash_all() {
    let all = STASHED.with(|s| std::mem::take(&mut *s.borrow_mut()));
    if all.is_empty() {
        return;
    }
    GENERATION.fetch_add(1, Relaxed);
    DWELL.with(|d| *d.borrow_mut() = None);
    ACTIVE.store(false, Relaxed);
    for e in all {
        if alive(e.pid) {
            Window(e.window).set_frame(e.original);
        }
    }
}

/// What the pointer at `x`, `y` is waiting to do: reveal a tucked window it is on, or tuck back a
/// revealed one it has left. Judged from the frames kept, with no call to another app.
fn intent(list: &[Stashed], x: f64, y: f64) -> Option<(usize, bool)> {
    list.iter().enumerate().find_map(|(i, e)| {
        if e.out {
            let frame = revealed(e.tucked, e.edge, e.visible);
            outside(frame, x, y, LEAVE).then_some((i, false))
        } else {
            hit_zone(e.tucked, e.edge, e.screen, NEAR).contains(x, y).then_some((i, true))
        }
    })
}

/// The pointer moved: starts, keeps or drops the dwell it is part of.
fn moved() {
    MOVE_QUEUED.store(false, Relaxed);
    let (x, y) = pointer();
    let now = STASHED.with(|s| {
        let mut list = s.borrow_mut();
        let before = list.len();
        list.retain(|e| alive(e.pid));
        if list.len() != before {
            refresh(&list);
        }
        intent(&list, x, y)
    });
    let Some((index_of, reveal)) = now else {
        DWELL.with(|d| *d.borrow_mut() = None);
        return;
    };
    let keep = DWELL.with(|d| d.borrow().is_some_and(|d| d.index_of == index_of && d.reveal == reveal));
    if keep || (reveal && ax::any_button_down()) {
        return;
    }
    let generation = GENERATION.fetch_add(1, Relaxed) + 1;
    DWELL.with(|d| *d.borrow_mut() = Some(Dwell { index_of, reveal, generation }));
    let wait = if reveal { REVEAL_AFTER } else { TUCK_AFTER };
    if let Ok(when) = dispatch2::DispatchTime::try_from(wait) {
        DispatchQueue::main().after(when, move || due(generation)).ok();
    }
}

/// The wait is over: acts if the pointer has stayed and nothing newer began.
fn due(generation: u64) {
    let Some(dwell) = DWELL.with(|d| d.borrow().filter(|d| d.generation == generation)) else { return };
    DWELL.with(|d| *d.borrow_mut() = None);
    let (x, y) = pointer();
    let step = STASHED.with(|s| {
        let mut list = s.borrow_mut();
        // The window may have closed, which the app learns only by asking it.
        let open = list.get(dwell.index_of).is_some_and(|e| e.window.frame().is_some());
        if !open {
            if dwell.index_of < list.len() {
                list.remove(dwell.index_of);
                refresh(&list);
            }
            return None;
        }
        if intent(&list, x, y) != Some((dwell.index_of, dwell.reveal)) {
            return None;
        }
        let e = &mut list[dwell.index_of];
        e.out = dwell.reveal;
        let goal = if e.out { revealed(e.tucked, e.edge, e.visible) } else { e.tucked };
        Some((e.window.duplicate(), e.pid, goal, e.out))
    });
    let Some((window, pid, goal, out)) = step else { return };
    if out {
        bring_forward(&window, pid);
    }
    begin_slide(window, goal, out);
}

/// Raises the window and brings its app to the front.
fn bring_forward(window: &Element, pid: i32) {
    window.raise();
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        #[allow(deprecated, reason = "the replacement `activate` is only polite, and the window must come forward")]
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}

/// Starts a slide of `window` to `goal`, from where it is now.
fn begin_slide(window: Element, goal: Rect, out: bool) {
    let Some(from) = window.frame() else { return };
    slide(window, from.x, goal, out, GENERATION.fetch_add(1, Relaxed) + 1, 1);
}

/// Step `step` of a slide from `start` (an x) to `goal`, eased out; the last puts the window there
/// and, for a tuck, reads it back. A slide a newer one overtook stops.
fn slide(window: Element, start: f64, goal: Rect, out: bool, generation: u64, step: u32) {
    if GENERATION.load(Relaxed) != generation {
        return;
    }
    let last = step >= STEPS;
    let eased = if last { 1.0 } else { 1.0 - (1.0 - f64::from(step) / f64::from(STEPS)).powi(3) };
    window.set_position(start + (goal.x - start) * eased, goal.y);
    if last {
        if !out {
            STASHED.with(|s| {
                if let Some(e) = s.borrow_mut().iter_mut().find(|e| e.window.same(&window)) {
                    e.tucked = settle(&window, goal, e.edge, e.screen);
                }
            });
        }
    } else if let Ok(when) = dispatch2::DispatchTime::try_from(STEP) {
        DispatchQueue::main().after(when, move || slide(window, start, goal, out, generation, step + 1)).ok();
    }
}
