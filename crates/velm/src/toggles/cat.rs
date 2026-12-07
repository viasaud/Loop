//! Cat Mode: keys and media keys do nothing while it is on, so a cat on the keyboard can't type
//! into anything. Unlike Cleaning Mode it covers nothing. It ends when it is switched off (the
//! pointer and scrolling work throughout), and, as Cleaning Mode's failsafe does, after the same
//! time limit or five quick presses of Escape, or when Velm quits.
//!
//! The keys are swallowed by the shared event tap (`tweaks::tap`), which calls `on_event`. That
//! needs the Accessibility permission: without it, macOS is asked for it and the mode doesn't start.

use super::key_mode::KeyMode;
use crate::tweaks::tap::{bit, wants, FLAGS_CHANGED, KEY_DOWN, KEY_UP, SYSTEM_DEFINED};
use std::ffi::c_void;

/// What the tap must watch while Cat Mode is on.
pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP) | bit(FLAGS_CHANGED) | bit(SYSTEM_DEFINED);

static MODE: KeyMode = KeyMode::new();

pub fn is_on() -> bool {
    MODE.is_on()
}

/// Turns Cat Mode on or off. Main thread.
pub fn set(on: bool) {
    if on && !KeyMode::can_start() {
        return;
    }
    let changed = if on { MODE.begin(|| set(false)) } else { MODE.end() };
    if changed {
        KeyMode::apply_tap();
    }
}

/// Called on the tap's thread for every event it watches: false swallows it.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !(is_on() && wants(MASK, kind)) {
        return true;
    }
    // The tap's mask is narrowed once the main thread runs `apply_tap`.
    MODE.escape(kind, event, KeyMode::apply_tap);
    false
}
