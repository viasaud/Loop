//! What Cleaning Mode and Cat Mode share: a mode that swallows keys through the event tap, and
//! must never leave the keyboard dead. It ends by its own time limit, by five quick presses of
//! Escape, or when its owner ends it.
//!
//! ```text
//!   off ── begin ──▶ on ── end / time limit / five Escapes ──▶ off
//! ```
//!
//! Every way of ending goes through `end`, which also retires the run's time limit.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::tweaks::cg::CGEventGetIntegerValueField;
use crate::tweaks::tap::{AUTOREPEAT, KEYCODE, KEY_DOWN};

/// A mode ends by itself after this long.
const FAILSAFE_SECS: f64 = 600.0;
const ESCAPE_KEYCODE: i64 = 53;
/// Escape presses that end it, and the time they must come within.
const ESCAPE_PRESSES: u32 = 5;
const ESCAPE_WITHIN_MS: u64 = 3000;

static EPOCH: OnceLock<Instant> = OnceLock::new();

pub struct KeyMode {
    on: AtomicBool,
    /// Which run is on, so an old run's time limit doesn't end a newer one.
    run: AtomicU64,
    escapes: Mutex<EscapeCounter>,
}

impl KeyMode {
    pub const fn new() -> KeyMode {
        KeyMode { on: AtomicBool::new(false), run: AtomicU64::new(0), escapes: Mutex::new(EscapeCounter::new()) }
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Turns it on, and has `limit` called on the main thread when the time limit passes with
    /// this run still on. False when it already was on. Main thread.
    pub fn begin(&'static self, limit: fn()) -> bool {
        if self.on.swap(true, Ordering::Relaxed) {
            return false;
        }
        *crate::sys::locked(&self.escapes) = EscapeCounter::new();
        let run = self.run.fetch_add(1, Ordering::Relaxed) + 1;
        crate::app::dispatch_after(FAILSAFE_SECS, move || {
            if self.run.load(Ordering::Relaxed) == run {
                limit();
            }
        });
        true
    }

    /// Turns it off, from any thread. False when it was off.
    pub fn end(&self) -> bool {
        if !self.on.swap(false, Ordering::Relaxed) {
            return false;
        }
        self.run.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Whether the mode may start: it needs the Accessibility permission to hold the keys, and
    /// without it macOS is asked for it. Main thread.
    pub fn can_start() -> bool {
        let trusted = crate::tweaks::trusted();
        if !trusted {
            crate::tweaks::request_trust();
        }
        trusted
    }

    /// Has the tap take the keys, or let go of them. Main thread.
    pub fn apply_tap() {
        crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }

    /// For every event the tap hands the mode, on the tap's thread: when it is the Escape press
    /// that ends the mode, the mode ends here at once, so keys work again even if the main thread
    /// is stuck, and `finished` runs on the main thread for the rest.
    pub fn escape(&self, kind: u32, event: *mut c_void, finished: fn()) {
        if kind == KEY_DOWN && self.escape_ends(event) {
            self.end();
            dispatch2::DispatchQueue::main().exec_async(finished);
        }
    }

    /// For a key-down on the tap's thread: counts it, and says whether it is the Escape press that
    /// ends the mode. Held-down repeats count for nothing.
    fn escape_ends(&self, event: *mut c_void) -> bool {
        // SAFETY: `event` is the live event the tap was handed, read on the tap's thread.
        let (keycode, repeat) = unsafe { (CGEventGetIntegerValueField(event, KEYCODE), CGEventGetIntegerValueField(event, AUTOREPEAT) != 0) };
        if repeat {
            return false;
        }
        let mut escapes = crate::sys::locked(&self.escapes);
        if keycode != ESCAPE_KEYCODE {
            escapes.other_key();
            return false;
        }
        escapes.press(now_ms())
    }
}

/// Counts Escape presses that come close together.
struct EscapeCounter {
    count: u32,
    first_ms: u64,
}

impl EscapeCounter {
    const fn new() -> EscapeCounter {
        EscapeCounter { count: 0, first_ms: 0 }
    }

    /// An Escape press at `now_ms`; true when it is the one that ends the mode.
    fn press(&mut self, now_ms: u64) -> bool {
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
    fn other_key(&mut self) {
        self.count = 0;
    }
}

fn now_ms() -> u64 {
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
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

    #[test]
    fn ending_twice_ends_once() {
        static MODE: KeyMode = KeyMode::new();
        assert!(!MODE.end());
        MODE.on.store(true, Ordering::Relaxed);
        assert!(MODE.end());
        assert!(!MODE.end());
    }
}
