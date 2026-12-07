//! Small helpers shared by the toggles and tweaks: looking up private system calls, the
//! CoreGraphics, CoreFoundation and Core Audio calls they share, and taking a lock that a panic
//! elsewhere may have poisoned.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard};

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

// MARK: CoreGraphics and CoreFoundation, for the tweaks

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    pub fn CGEventCreate(source: *const c_void) -> *mut c_void;
    pub fn CGEventCreateKeyboardEvent(source: *mut c_void, keycode: u16, down: bool) -> *mut c_void;
    pub fn CGEventSourceCreate(state: i32) -> *mut c_void;
    pub fn CGEventSetType(event: *mut c_void, kind: u32);
    pub fn CGEventGetFlags(event: *mut c_void) -> u64;
    pub fn CGEventSetFlags(event: *mut c_void, flags: u64);
    pub fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    pub fn CGEventPost(tap: u32, event: *mut c_void);
    pub fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRelease(object: *const c_void);
    pub fn CFArrayGetCount(array: *const c_void) -> isize;
    pub fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    pub fn CFEqual(a: *const c_void, b: *const c_void) -> bool;
    pub static kCFBooleanTrue: *const c_void;
    pub static kCFBooleanFalse: *const c_void;
    pub static kCFTypeDictionaryKeyCallBacks: u8;
    pub static kCFTypeDictionaryValueCallBacks: u8;
    pub fn CFDictionaryCreate(allocator: *const c_void, keys: *const *const c_void, values: *const *const c_void, count: isize, key_callbacks: *const u8, value_callbacks: *const u8) -> *const c_void;
}

// MARK: Core Audio, for the microphone toggle and the volume limit

#[repr(C)]
pub struct Address {
    pub selector: u32,
    pub scope: u32,
    pub element: u32,
}

pub const SYSTEM_OBJECT: u32 = 1;
pub const GLOBAL: u32 = 0x676C_6F62; // 'glob'
pub const INPUT: u32 = 0x696E_7074; // 'inpt'
pub const OUTPUT: u32 = 0x6F75_7470; // 'outp'

pub type Listener = extern "C" fn(u32, u32, *const Address, *mut c_void) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(object: u32, address: *const Address) -> u8;
    fn AudioObjectIsPropertySettable(object: u32, address: *const Address, settable: *mut u8) -> i32;
    pub fn AudioObjectGetPropertyDataSize(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32) -> i32;
    pub fn AudioObjectGetPropertyData(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioObjectSetPropertyData(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: u32, data: *const c_void) -> i32;
    pub fn AudioObjectAddPropertyListener(object: u32, address: *const Address, listener: Listener, client: *mut c_void) -> i32;
    pub fn AudioObjectRemovePropertyListener(object: u32, address: *const Address, listener: Listener, client: *mut c_void) -> i32;
}

/// Whether `device` has the property and it can be set.
pub fn settable(device: u32, a: &Address) -> bool {
    let mut yes = 0u8;
    // SAFETY: `a` and `yes` are valid for the call's duration.
    unsafe { AudioObjectHasProperty(device, a) != 0 && AudioObjectIsPropertySettable(device, a, &raw mut yes) == 0 && yes != 0 }
}

/// The property's value, if it has one of exactly `T`'s size.
pub fn read<T: Default + Copy>(object: u32, a: &Address) -> Option<T> {
    let mut value = T::default();
    let mut size = u32::try_from(size_of::<T>()).ok()?;
    // SAFETY: `value` is `size` bytes of writable memory, which Core Audio fills at most.
    let status = unsafe { AudioObjectGetPropertyData(object, a, 0, std::ptr::null(), &raw mut size, (&raw mut value).cast()) };
    (status == 0 && usize::try_from(size) == Ok(size_of::<T>())).then_some(value)
}

/// Sets the property; whether Core Audio took it.
pub fn write<T>(object: u32, a: &Address, value: &T) -> bool {
    let Ok(size) = u32::try_from(size_of::<T>()) else { return false };
    // SAFETY: `value` is `size` readable bytes, copied by the call.
    unsafe { AudioObjectSetPropertyData(object, a, 0, std::ptr::null(), size, std::ptr::from_ref(value).cast()) == 0 }
}
