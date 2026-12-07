//! Locks the screen at once, with the call the Lock Screen menu item of the login window uses.

use crate::sys::private_symbol;

/// `int SACLockScreenImmediate(void)`.
type Lock = unsafe extern "C" fn() -> std::ffi::c_int;

/// Locks the screen. Main thread.
pub fn lock() {
    let found = private_symbol(c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login", c"SACLockScreenImmediate");
    let Some(at) = found else {
        eprintln!("velm: this macOS has no SACLockScreenImmediate; Lock Screen did nothing");
        return;
    };
    // SAFETY: the symbol is login.framework's `int SACLockScreenImmediate(void)`, which `Lock`
    // declares; it takes nothing.
    unsafe { std::mem::transmute::<*mut std::ffi::c_void, Lock>(at.as_ptr())() };
}
