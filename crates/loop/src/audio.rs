//! Core Audio's property calls, shared by the microphone toggle and the volume limit.

use std::ffi::c_void;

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
