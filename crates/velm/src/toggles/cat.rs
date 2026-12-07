//! Cat Mode: keys and media keys do nothing while it is on, so a cat on the keyboard can't type
//! into anything. Unlike Cleaning Mode it covers nothing. It ends when it is switched off (the
//! pointer and scrolling work throughout), and, as Cleaning Mode's failsafe does, after the same
//! time limit or five quick presses of Escape, or when Velm quits.
//!
//! The keys are swallowed by the shared event tap (`tweaks::tap`), which calls `on_event`. That
//! needs the Accessibility permission: without it, macOS is asked for it and the mode doesn't start.

use crate::toggles::cleaning::{escape_ends, EscapeCounter, FAILSAFE_SECS};
use crate::tweaks::tap::{bit, FLAGS_CHANGED, KEY_DOWN, KEY_UP, SYSTEM_DEFINED};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

/// What the tap must watch while Cat Mode is on.
pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP) | bit(FLAGS_CHANGED) | bit(SYSTEM_DEFINED);

static ON: AtomicBool = AtomicBool::new(false);
/// Which run of Cat Mode is on, so an old run's time limit doesn't end a newer one.
static RUN: AtomicU64 = AtomicU64::new(0);
static ESCAPES: Mutex<EscapeCounter> = Mutex::new(EscapeCounter::new());

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Turns Cat Mode on or off. Main thread.
pub fn set(on: bool) {
    if on && !crate::tweaks::trusted() {
        crate::tweaks::request_trust();
        return;
    }
    if ON.swap(on, Ordering::Relaxed) != on {
        let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
        if on {
            *ESCAPES.lock().unwrap_or_else(|e| e.into_inner()) = EscapeCounter::new();
            crate::app::dispatch_after(FAILSAFE_SECS, move || {
                if RUN.load(Ordering::Relaxed) == run {
                    set(false);
                }
            });
        }
        crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }
}

/// Called on the tap's thread for every event it watches: false swallows it.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !(is_on() && matches!(kind, KEY_DOWN | KEY_UP | FLAGS_CHANGED | SYSTEM_DEFINED)) {
        return true;
    }
    if kind == KEY_DOWN && escape_ends(&ESCAPES, event) {
        // Keys work again from this event on, even if the main thread is stuck; the tap's mask
        // is narrowed once it runs.
        ON.store(false, Ordering::Relaxed);
        RUN.fetch_add(1, Ordering::Relaxed);
        crate::app::post_send(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }
    false
}
