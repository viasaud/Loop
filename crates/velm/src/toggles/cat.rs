//! Cat Mode: keys and media keys do nothing while it is on, so a cat on the keyboard can't type
//! into anything. Unlike Cleaning Mode it covers nothing and ends only when it is switched off
//! (the pointer and scrolling work throughout, so the switch is always in reach), or Velm quits.
//!
//! The keys are swallowed by the shared event tap (`tweaks::tap`), which calls `on_event`. That
//! needs the Accessibility permission: without it, macOS is asked for it and the mode doesn't start.

use crate::tweaks::tap::{bit, FLAGS_CHANGED, KEY_DOWN, KEY_UP, SYSTEM_DEFINED};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the tap must watch while Cat Mode is on.
pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP) | bit(FLAGS_CHANGED) | bit(SYSTEM_DEFINED);

static ON: AtomicBool = AtomicBool::new(false);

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
        crate::app::post(|app| crate::tweaks::apply(&app.store.settings.tweaks));
    }
}

/// Called on the tap's thread for every event it watches: false swallows it.
pub fn on_event(kind: u32, _event: *mut c_void) -> bool {
    !(is_on() && matches!(kind, KEY_DOWN | KEY_UP | FLAGS_CHANGED | SYSTEM_DEFINED))
}
