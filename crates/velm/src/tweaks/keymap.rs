//! The HID-level key remapping `hidutil` does, for the super key: the chosen key becomes F18.
//! macOS keeps the mapping until it is removed or the Mac restarts, and it needs no password.
//!
//! The `IOKit` functions are private but stable; they are looked up with `dlsym`, so a Mac
//! without them leaves the key alone. Only entries for our own key are ever added or removed:
//! the rest of the user's mapping is read and written back as it was.

use crate::sys::{private_fn, CFRelease};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::ffi::{c_void, CStr};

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

const IOKIT: &CStr = c"/System/Library/Frameworks/IOKit.framework/IOKit";

type CreateClient = unsafe extern "C" fn(*const c_void) -> *const AnyObject;
type CopyProperty = unsafe extern "C" fn(*const AnyObject, *const NSString) -> *mut AnyObject;
type SetProperty = unsafe extern "C" fn(*const AnyObject, *const NSString, *const AnyObject) -> bool;

/// The number under `key` in the mapping entry `dict`.
fn number_at(dict: &NSDictionary, key: &NSString) -> Option<u64> {
    Some(dict.objectForKey(key)?.downcast::<NSNumber>().ok()?.longLongValue().cast_unsigned())
}

/// Reads the current mapping, lets `change` rewrite it, and sets the result.
fn edit(change: impl FnOnce(&[Pair]) -> Vec<Pair>) -> bool {
    // SAFETY: each symbol is given the type IOKit declares for it, after a missing check.
    let found = unsafe { (private_fn::<CreateClient>(IOKIT, c"IOHIDEventSystemClientCreateSimpleClient"), private_fn::<CopyProperty>(IOKIT, c"IOHIDEventSystemClientCopyProperty"), private_fn::<SetProperty>(IOKIT, c"IOHIDEventSystemClientSetProperty")) };
    let (Some(create), Some(copy), Some(set)) = found else { return false };
    // SAFETY: Create returns an owned client, or null, released below; NSArray, NSDictionary and
    // NSNumber are the CFArray, CFDictionary and CFNumber IOKit hands over and takes.
    unsafe {
        let client = create(std::ptr::null());
        if client.is_null() {
            return false;
        }
        let (property, src, dst) = (NSString::from_str("UserKeyMapping"), NSString::from_str("HIDKeyboardModifierMappingSrc"), NSString::from_str("HIDKeyboardModifierMappingDst"));
        let current: Vec<Retained<AnyObject>> = Retained::from_raw(copy(client, &raw const *property))
            .and_then(|current| current.downcast::<NSArray>().ok())
            .map(|entries| entries.iter().collect())
            .unwrap_or_default();
        let pair = |e: &Retained<AnyObject>| {
            let e = e.downcast_ref::<NSDictionary>()?;
            Some((number_at(e, &src)?, number_at(e, &dst)?))
        };
        let existing: Vec<Pair> = current.iter().filter_map(pair).collect();
        // An entry that isn't a source and destination pair is not ours to drop.
        let mut entries: Vec<Retained<AnyObject>> = current.iter().filter(|e| pair(e).is_none()).cloned().collect();
        entries.extend(change(&existing).into_iter().map(|(s, d)| {
            let entry: Retained<NSDictionary<NSString, NSNumber>> = NSDictionary::from_retained_objects(&[&*src, &*dst], &[NSNumber::new_i64(s.cast_signed()), NSNumber::new_i64(d.cast_signed())]);
            Retained::cast_unchecked::<AnyObject>(entry)
        }));
        let done = set(client, &raw const *property, Retained::as_ptr(&NSArray::from_retained_slice(&entries)).cast());
        CFRelease(client.cast());
        done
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
