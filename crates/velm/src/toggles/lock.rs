//! Locks the screen at once, with the call the Lock Screen menu item of the login window uses.

/// Locks the screen. Main thread.
pub fn lock() {
    // SAFETY: `int SACLockScreenImmediate(void)`, which the type declares.
    let found = unsafe { crate::sys::private_fn::<unsafe extern "C" fn() -> i32>(c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login", c"SACLockScreenImmediate") };
    match found {
        // SAFETY: it takes nothing.
        Some(lock) => drop(unsafe { lock() }),
        None => eprintln!("velm: this macOS has no SACLockScreenImmediate; Lock Screen did nothing"),
    }
}
