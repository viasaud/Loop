//! Small helpers shared by the toggles and tweaks: looking up private system calls, releasing
//! CoreFoundation objects, and taking a lock that a panic elsewhere may have poisoned.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRelease(object: *const c_void);
}

/// Looks up `name` in the system library at `path`, for the private calls the toggles and tweaks
/// use: they are stable, but not declared anywhere, so a Mac that lacks one gets None and the
/// feature does nothing. The library stays loaded for good, so the address stays valid.
pub fn private_symbol(path: &CStr, name: &CStr) -> Option<NonNull<c_void>> {
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    // SAFETY: both strings are NUL-terminated and outlive the calls; dlopen and dlsym take any
    // path and name, and return null for one they don't know, which `NonNull::new` refuses.
    unsafe {
        let lib = dlopen(path.as_ptr(), RTLD_LAZY);
        if lib.is_null() {
            return None;
        }
        NonNull::new(dlsym(lib, name.as_ptr()))
    }
}

/// `private_symbol` as the function type `F` the symbol has, which the caller states.
///
/// # Safety
/// `F` must be a function-pointer type with the symbol's real signature.
pub unsafe fn private_fn<F: Copy>(path: &CStr, name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    let at = private_symbol(path, name)?.as_ptr();
    // SAFETY: the caller vouches for `F`, and the assert above makes it pointer-sized.
    Some(unsafe { std::mem::transmute_copy(&at) })
}

/// Locks `m`, whether or not a thread panicked holding it: what it guards stays usable.
pub fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
