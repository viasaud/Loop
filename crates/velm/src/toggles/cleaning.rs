//! Cleaning mode: keys, media keys and scrolling do nothing until it is ended, so the keyboard
//! can be wiped. The pointer still moves and clicks.
//!
//! The swallowing is done by the shared event tap (`tweaks::tap`), which calls `on_event` first.
//! A full-screen overlay on every display (`cleaning_overlay`) says what is happening and has
//! the Unlock button. Five presses of Escape in a row also end it, and so does a time limit, so
//! the keyboard can't stay locked: with the tap down the keys work anyway.

use crate::tweaks::tap::{bit, FLAGS_CHANGED, KEY_DOWN, KEY_UP, SCROLL_WHEEL, SYSTEM_DEFINED};
use std::ffi::c_void;
use super::key_mode::KeyMode;

#[path = "cleaning_overlay.rs"]
mod overlay;

/// What the tap must watch while cleaning mode is on.
pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP) | bit(FLAGS_CHANGED) | bit(SCROLL_WHEEL) | bit(SYSTEM_DEFINED);

static MODE: KeyMode = KeyMode::new();

/// Whether cleaning mode is on.
pub fn is_on() -> bool {
    MODE.is_on()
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
    MODE.begin(end);
    overlay::show();
    apply();
}

/// Ends cleaning mode. Main thread.
pub fn end() {
    if !MODE.end() {
        return;
    }
    overlay::hide();
    apply();
}

/// Velm quits: the overlay goes. (The tap goes with `tweaks::shutdown`, or the process.)
pub fn shutdown() {
    MODE.end();
    overlay::hide();
}

/// Has the tap take the keys, or let go of them.
fn apply() {
    crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
}

/// Called on the tap's thread for every event it watches: false swallows it.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !is_on() || (kind != KEY_DOWN && kind != KEY_UP && kind != FLAGS_CHANGED && kind != SCROLL_WHEEL && kind != SYSTEM_DEFINED) {
        return true;
    }
    if kind == KEY_DOWN && MODE.escape_ends(event) {
        dispatch2::DispatchQueue::main().exec_async(end);
    }
    false
}
