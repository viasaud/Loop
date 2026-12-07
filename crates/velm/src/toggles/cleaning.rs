//! Cleaning mode: keys, media keys and scrolling do nothing until it is ended, so the keyboard
//! can be wiped. The pointer still moves and clicks.
//!
//! The swallowing is done by the shared event tap (`tweaks::tap`), which calls `on_event` first.
//! A full-screen overlay on every display (`cleaning_overlay`) says what is happening and has
//! the Unlock button. Five presses of Escape in a row also end it, and so does a time limit, so
//! the keyboard can't stay locked: with the tap down the keys work anyway.

use crate::tweaks::tap::{bit, FLAGS_CHANGED, KEY_DOWN, KEY_UP, SCROLL_WHEEL, SYSTEM_DEFINED};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[path = "cleaning_overlay.rs"]
mod overlay;

/// What the tap must watch while cleaning mode is on.
pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP) | bit(FLAGS_CHANGED) | bit(SCROLL_WHEEL) | bit(SYSTEM_DEFINED);

/// Cleaning mode ends by itself after this long.
pub const FAILSAFE_SECS: f64 = 600.0;
pub const ESCAPE_KEYCODE: i64 = 53;
/// Escape presses that end it, and the time they must come within.
const ESCAPE_PRESSES: u32 = 5;
const ESCAPE_WITHIN_MS: u64 = 3000;
/// CGEventField: kCGKeyboardEventKeycode and kCGKeyboardEventAutorepeat.
const KEYCODE: u32 = 9;
const AUTOREPEAT: u32 = 8;

static ON: AtomicBool = AtomicBool::new(false);
/// Which run of cleaning mode is on, so an old run's time limit doesn't end a newer one.
static RUN: AtomicU64 = AtomicU64::new(0);
static ESCAPES: Mutex<EscapeCounter> = Mutex::new(EscapeCounter::new());
static EPOCH: OnceLock<Instant> = OnceLock::new();

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
}

/// Counts Escape presses that come close together.
pub struct EscapeCounter {
    count: u32,
    first_ms: u64,
}

impl EscapeCounter {
    pub const fn new() -> EscapeCounter {
        EscapeCounter { count: 0, first_ms: 0 }
    }

    /// An Escape press at `now_ms`; true when it is the one that ends cleaning mode.
    pub fn press(&mut self, now_ms: u64) -> bool {
        if self.count == 0 || now_ms.saturating_sub(self.first_ms) > ESCAPE_WITHIN_MS {
            self.count = 0;
            self.first_ms = now_ms;
        }
        self.count += 1;
        if self.count >= ESCAPE_PRESSES {
            self.count = 0;
            return true;
        }
        false
    }

    /// Any other key breaks the run.
    pub fn other_key(&mut self) {
        self.count = 0;
    }
}

pub fn now_ms() -> u64 {
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Whether cleaning mode is on.
pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Starts cleaning mode. Main thread. It needs the Accessibility permission to hold the keys:
/// without it, macOS is asked for it and cleaning mode doesn't start.
pub fn start() {
    if is_on() {
        return;
    }
    if !crate::tweaks::trusted() {
        crate::tweaks::request_trust();
        return;
    }
    *ESCAPES.lock().unwrap_or_else(|e| e.into_inner()) = EscapeCounter::new();
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    ON.store(true, Ordering::Relaxed);
    overlay::show();
    crate::app::dispatch_after(FAILSAFE_SECS, move || {
        if RUN.load(Ordering::Relaxed) == run {
            end();
        }
    });
    apply();
}

/// Ends cleaning mode. Main thread.
pub fn end() {
    if !ON.swap(false, Ordering::Relaxed) {
        return;
    }
    RUN.fetch_add(1, Ordering::Relaxed);
    overlay::hide();
    apply();
}

/// Velm quits: the overlay goes. (The tap goes with `tweaks::shutdown`, or the process.)
pub fn shutdown() {
    ON.store(false, Ordering::Relaxed);
    overlay::hide();
}

/// Has the tap take the keys, or let go of them.
fn apply() {
    crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
}

/// For a key-down on the tap's thread: counts it, and says whether it is the Escape press that ends
/// the mode. Held-down repeats count for nothing. Shared with Cat Mode.
pub fn escape_ends(escapes: &Mutex<EscapeCounter>, event: *mut c_void) -> bool {
    // SAFETY: `event` is the live event the tap was handed, read on the tap's thread.
    let (keycode, repeat) = unsafe { (CGEventGetIntegerValueField(event, KEYCODE), CGEventGetIntegerValueField(event, AUTOREPEAT) != 0) };
    if repeat {
        return false;
    }
    let mut escapes = escapes.lock().unwrap_or_else(|e| e.into_inner());
    if keycode != ESCAPE_KEYCODE {
        escapes.other_key();
        return false;
    }
    escapes.press(now_ms())
}

/// Called on the tap's thread for every event it watches: false swallows it.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !is_on() || (kind != KEY_DOWN && kind != KEY_UP && kind != FLAGS_CHANGED && kind != SCROLL_WHEEL && kind != SYSTEM_DEFINED) {
        return true;
    }
    if kind == KEY_DOWN && escape_ends(&ESCAPES, event) {
        dispatch2::DispatchQueue::main().exec_async(end);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_quick_escapes_end_it() {
        let mut c = EscapeCounter::new();
        assert!(!c.press(0));
        assert!(!c.press(500));
        assert!(!c.press(1000));
        assert!(!c.press(1500));
        assert!(c.press(2000));
    }

    #[test]
    fn slow_escapes_do_not() {
        let mut c = EscapeCounter::new();
        for t in [0, 1000, 2000, 3000] {
            assert!(!c.press(t));
        }
        assert!(!c.press(3500));
    }

    #[test]
    fn another_key_starts_the_count_again() {
        let mut c = EscapeCounter::new();
        for t in [0, 100, 200, 300] {
            assert!(!c.press(t));
        }
        c.other_key();
        assert!(!c.press(400));
        for t in [500, 600, 700] {
            assert!(!c.press(t));
        }
        assert!(c.press(800));
    }

    #[test]
    fn the_count_starts_again_after_ending() {
        let mut c = EscapeCounter::new();
        for t in [0, 1, 2, 3] {
            c.press(t);
        }
        assert!(c.press(4));
        assert!(!c.press(5));
    }
}
