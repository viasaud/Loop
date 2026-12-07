//! The HID-level key remapping `hidutil` does, for the super key: the chosen key becomes F18.
//! macOS keeps the mapping until it is removed or the Mac restarts, and it needs no password.
//!
//! The IOKit functions are private but stable; they are looked up with `dlsym`, so a Mac
//! without them leaves the key alone. Only entries for our own key are ever added or removed:
//! the rest of the user's mapping is read and written back as it was.

use std::ffi::{c_char, c_void, CStr};

/// The HID usage (page 7, keyboard) of F18, which the source key is turned into.
pub const F18: u64 = 0x7_0000_006D;

/// One remapping: the usage that is pressed, and the usage it becomes.
pub type Pair = (u64, u64);

/// `existing` with any entry for `src` replaced by one turning it into F18.
pub fn merged(existing: &[Pair], src: u64) -> Vec<Pair> {
    let mut out: Vec<Pair> = existing.iter().copied().filter(|&(s, _)| s != src).collect();
    out.push((src, F18));
    out
}

/// `existing` without the entry we added for `src`; a different mapping of the same key stays.
pub fn unmerged(existing: &[Pair], src: u64) -> Vec<Pair> {
    existing.iter().copied().filter(|&pair| pair != (src, F18)).collect()
}

/// Makes `src` act as F18. False if the mapping couldn't be set.
pub fn apply(src: u64) -> bool {
    edit(|existing| merged(existing, src))
}

/// Takes away the F18 mapping of `src`, leaving every other entry. False if it couldn't be set.
pub fn remove(src: u64) -> bool {
    edit(|existing| unmerged(existing, src))
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFAllocatorDefault: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    static kCFTypeArrayCallBacks: u8;
    fn CFStringCreateWithCString(allocator: *const c_void, c_str: *const c_char, encoding: u32) -> *const c_void;
    fn CFNumberCreate(allocator: *const c_void, kind: isize, value: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> bool;
    fn CFDictionaryCreate(allocator: *const c_void, keys: *const *const c_void, values: *const *const c_void, count: isize, key_callbacks: *const u8, value_callbacks: *const u8) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFArrayCreate(allocator: *const c_void, values: *const *const c_void, count: isize, callbacks: *const u8) -> *const c_void;
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFGetTypeID(object: *const c_void) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFRelease(object: *const c_void);
}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: i32 = 2;
const UTF8: u32 = 0x0800_0100;
/// kCFNumberSInt64Type.
const SINT64: isize = 4;

type CreateClient = unsafe extern "C" fn(*const c_void) -> *const c_void;
type CopyProperty = unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void;
type SetProperty = unsafe extern "C" fn(*const c_void, *const c_void, *const c_void) -> bool;

/// A CoreFoundation object released when it goes out of scope.
struct Owned(*const c_void);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the object came from a Create or Copy call and is released once, here.
            unsafe { CFRelease(self.0) };
        }
    }
}

fn string(s: &CStr) -> Owned {
    // SAFETY: `s` is NUL-terminated and outlives the call, which copies it.
    Owned(unsafe { CFStringCreateWithCString(kCFAllocatorDefault, s.as_ptr(), UTF8) })
}

fn number(n: u64) -> Owned {
    let value = n as i64;
    // SAFETY: the pointer is to a live i64, which CFNumberCreate copies.
    Owned(unsafe { CFNumberCreate(kCFAllocatorDefault, SINT64, (&raw const value).cast()) })
}

/// Reads the number under `key` in `dict`, if there is one.
fn number_at(dict: *const c_void, key: &Owned) -> Option<u64> {
    let mut value = 0i64;
    // SAFETY: `dict` is a live CFDictionary; the value, if any, is a CFNumber, read into a live i64.
    unsafe {
        let n = CFDictionaryGetValue(dict, key.0);
        (!n.is_null() && CFNumberGetValue(n, SINT64, (&raw mut value).cast())).then_some(value as u64)
    }
}

/// Reads the current mapping, lets `change` rewrite it, and sets the result.
fn edit(change: impl FnOnce(&[Pair]) -> Vec<Pair>) -> bool {
    // SAFETY: the library path and symbol names are NUL-terminated literals; each symbol is
    // given the type IOKit declares for it, after a null (missing) check. Every object made or
    // copied below is owned by an `Owned` or released before returning.
    unsafe {
        let lib = dlopen(c"/System/Library/Frameworks/IOKit.framework/IOKit".as_ptr(), RTLD_NOW);
        if lib.is_null() {
            return false;
        }
        let create = dlsym(lib, c"IOHIDEventSystemClientCreateSimpleClient".as_ptr());
        let copy = dlsym(lib, c"IOHIDEventSystemClientCopyProperty".as_ptr());
        let set = dlsym(lib, c"IOHIDEventSystemClientSetProperty".as_ptr());
        if create.is_null() || copy.is_null() || set.is_null() {
            return false;
        }
        let create = std::mem::transmute::<*mut c_void, CreateClient>(create);
        let copy = std::mem::transmute::<*mut c_void, CopyProperty>(copy);
        let set = std::mem::transmute::<*mut c_void, SetProperty>(set);

        let client = Owned(create(kCFAllocatorDefault));
        if client.0.is_null() {
            return false;
        }
        let property = string(c"UserKeyMapping");
        let src_key = string(c"HIDKeyboardModifierMappingSrc");
        let dst_key = string(c"HIDKeyboardModifierMappingDst");

        let current = Owned(copy(client.0, property.0));
        let mut existing = Vec::new();
        if !current.0.is_null() && CFGetTypeID(current.0) == CFArrayGetTypeID() {
            for i in 0..CFArrayGetCount(current.0) {
                let entry = CFArrayGetValueAtIndex(current.0, i);
                if let (Some(s), Some(d)) = (number_at(entry, &src_key), number_at(entry, &dst_key)) {
                    existing.push((s, d));
                }
            }
        }

        let dicts: Vec<Owned> = change(&existing)
            .into_iter()
            .map(|(s, d)| {
                let (s, d) = (number(s), number(d));
                let keys = [src_key.0, dst_key.0];
                let values = [s.0, d.0];
                Owned(CFDictionaryCreate(kCFAllocatorDefault, keys.as_ptr(), values.as_ptr(), 2, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks))
            })
            .collect();
        let items: Vec<*const c_void> = dicts.iter().map(|d| d.0).collect();
        let array = Owned(CFArrayCreate(kCFAllocatorDefault, items.as_ptr(), items.len() as isize, &raw const kCFTypeArrayCallBacks));
        set(client.0, property.0, array.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS: u64 = 0x7_0000_0039;
    const OTHER: Pair = (0x7_0000_00E4, 0x7_0000_0039);

    #[test]
    fn merging_keeps_other_entries_and_replaces_our_key() {
        let existing = [OTHER, (CAPS, 0x7_0000_00E0)];
        assert_eq!(merged(&existing, CAPS), vec![OTHER, (CAPS, F18)]);
    }

    #[test]
    fn merging_twice_gives_one_entry() {
        let once = merged(&[], CAPS);
        assert_eq!(merged(&once, CAPS), once);
    }

    #[test]
    fn unmerging_removes_only_what_we_added() {
        assert_eq!(unmerged(&[OTHER, (CAPS, F18)], CAPS), vec![OTHER]);
        // A mapping of the same key that isn't ours stays.
        let theirs = (CAPS, 0x7_0000_00E0);
        assert_eq!(unmerged(&[theirs], CAPS), vec![theirs]);
        assert_eq!(unmerged(&[(CAPS, F18)], 0x7_0000_00E7), vec![(CAPS, F18)]);
    }
}
