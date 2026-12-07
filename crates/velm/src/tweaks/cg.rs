//! CoreGraphics' event calls and the few CoreFoundation ones the tweaks share.

use std::ffi::c_void;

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
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFArrayGetCount(array: *const c_void) -> isize;
    pub fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    pub fn CFEqual(a: *const c_void, b: *const c_void) -> bool;
}
