//! Keeps the Mac and its display awake while on, with a power assertion.
//!
//! The assertion is "prevent user-idle display sleep", which also keeps the system from sleeping
//! when idle. It needs no administrator rights, doesn't touch the lid, and macOS drops it when
//! Loop exits, so quitting can't leave the Mac awake.

use objc2_foundation::NSString;
use std::cell::Cell;
use std::ffi::c_void;

const ASSERTION_TYPE: &str = "PreventUserIdleDisplaySleep";
const ASSERTION_NAME: &str = "Loop is keeping the Mac awake";
/// kIOPMAssertionLevelOn.
const LEVEL_ON: u32 = 255;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: *const c_void, level: u32, name: *const c_void, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

thread_local! {
    /// The assertion held, if any (0 is never a valid id).
    static ASSERTION: Cell<u32> = const { Cell::new(0) };
}

/// Whether Loop is keeping the Mac awake.
pub fn is_on() -> bool {
    ASSERTION.with(Cell::get) != 0
}

/// Starts or stops keeping the Mac awake. Main thread.
pub fn set(on: bool) {
    if on == is_on() {
        return;
    }
    if on {
        let kind = NSString::from_str(ASSERTION_TYPE);
        let name = NSString::from_str(ASSERTION_NAME);
        let mut id = 0u32;
        // SAFETY: NSString is toll-free bridged to CFString, and both strings outlive the call,
        // which copies them; `id` is a valid out-pointer for the assertion's id.
        let status = unsafe { IOPMAssertionCreateWithName((&raw const *kind).cast(), LEVEL_ON, (&raw const *name).cast(), &raw mut id) };
        if status == 0 {
            ASSERTION.with(|a| a.set(id));
        }
    } else {
        let id = ASSERTION.with(|a| a.replace(0));
        // SAFETY: `id` came from a successful create and is released once.
        unsafe { IOPMAssertionRelease(id) };
    }
}
