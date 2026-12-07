//! Cat Mode: keys and media keys do nothing while it is on, so a cat on the keyboard can't type
//! into anything. Unlike Cleaning Mode it covers nothing. It ends when it is switched off (the
//! pointer and scrolling work throughout), and, as Cleaning Mode's failsafe does, after the same
//! time limit or five quick presses of Escape, or when Velm quits.
//!
//! The keys are swallowed by the shared event tap (`tweaks::tap`), which calls `on_event`. That
//! needs the Accessibility permission: without it, macOS is asked for it and the mode doesn't start.

use super::key_mode::KeyMode;
use crate::tweaks::tap::{bit, FLAGS_CHANGED, KEY_DOWN, KEY_UP, SYSTEM_DEFINED};
use std::ffi::c_void;

/// What the tap must watch while Cat Mode is on.
pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP) | bit(FLAGS_CHANGED) | bit(SYSTEM_DEFINED);

static MODE: KeyMode = KeyMode::new();

pub fn is_on() -> bool {
    MODE.is_on()
}

/// Turns Cat Mode on or off. Main thread.
pub fn set(on: bool) {
    if on && !crate::tweaks::trusted() {
        crate::tweaks::request_trust();
        return;
    }
    let changed = if on { MODE.begin(|| set(false)) } else { MODE.end() };
    if changed {
        crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }
}

/// Called on the tap's thread for every event it watches: false swallows it.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !(is_on() && matches!(kind, KEY_DOWN | KEY_UP | FLAGS_CHANGED | SYSTEM_DEFINED)) {
        return true;
    }
    if kind == KEY_DOWN && MODE.escape_ends(event) {
        // Keys work again from this event on, even if the main thread is stuck; the tap's mask
        // is narrowed once it runs.
        MODE.end();
        crate::app::post_send(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }
    false
}
