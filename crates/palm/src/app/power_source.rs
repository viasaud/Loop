//! Plugging the charger in or out, as macOS says it: the sampling thread is asked for a reading
//! at once, with the battery read afresh, so a peek of the charger shows as it happens rather
//! than at the next reading (on battery, readings are several seconds apart).

use super::post;
use std::ffi::c_void;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSNotificationCreateRunLoopSource(callback: extern "C" fn(*mut c_void), context: *mut c_void) -> *mut c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: *const c_void;
    fn CFRunLoopGetMain() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
}

/// Called on the main run loop whenever the power source changes.
extern "C" fn changed(_context: *mut c_void) {
    post(|app| app.store.sample_now());
}

/// Starts listening, for as long as Palm runs. Main thread only.
pub(super) fn watch() {
    // SAFETY: the source is made once and left on the main run loop, which keeps it for the life
    // of the app; `changed` takes no context.
    unsafe {
        let source = IOPSNotificationCreateRunLoopSource(changed, std::ptr::null_mut());
        if !source.is_null() {
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
        }
    }
}
