//! Mutes every microphone through Core Audio, and says whether it is muted.
//!
//! A device with a settable mute switch gets it set. One without (many USB microphones) has its
//! input volume remembered and set to zero instead, and put back when unmuted. While muted, a
//! listener on the device list mutes inputs plugged in later. Quitting leaves the microphones
//! as the person set them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

const SYSTEM_OBJECT: u32 = 1;
const GLOBAL: u32 = 0x676C_6F62; // 'glob'
const INPUT: u32 = 0x696E_7074; // 'inpt'
const DEVICES: u32 = 0x6465_7623; // 'dev#'
const STREAMS: u32 = 0x7374_6D23; // 'stm#'
const MUTE: u32 = 0x6D75_7465; // 'mute'
const VOLUME: u32 = 0x766F_6C6D; // 'volm'
/// The most channels looked at when a device has no master control.
const MAX_CHANNEL: u32 = 8;
/// The volume given back to a microphone that was already at zero when unmuted, with no level
/// remembered.
const DEFAULT_LEVEL: f32 = 0.5;

type Listener = extern "C" fn(u32, u32, *const Address, *mut c_void) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(object: u32, address: *const Address) -> u8;
    fn AudioObjectIsPropertySettable(object: u32, address: *const Address, settable: *mut u8) -> i32;
    fn AudioObjectGetPropertyDataSize(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32) -> i32;
    fn AudioObjectGetPropertyData(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioObjectSetPropertyData(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: u32, data: *const c_void) -> i32;
    fn AudioObjectAddPropertyListener(object: u32, address: *const Address, listener: Listener, client: *mut c_void) -> i32;
    fn AudioObjectRemovePropertyListener(object: u32, address: *const Address, listener: Listener, client: *mut c_void) -> i32;
}

thread_local! {
    /// Whether Velm has the microphones muted (not whether they are, which is `is_muted`).
    static MUTED: Cell<bool> = const { Cell::new(false) };
    /// The volumes of devices muted by volume, by device and channel, to put back.
    static VOLUMES: RefCell<HashMap<(u32, u32), f32>> = RefCell::new(HashMap::new());
}

fn input(selector: u32, element: u32) -> Address {
    Address { selector, scope: INPUT, element }
}

fn has(device: u32, a: &Address) -> bool {
    // SAFETY: `a` is a valid address for the call's duration.
    unsafe { AudioObjectHasProperty(device, a) != 0 }
}

fn settable(device: u32, a: &Address) -> bool {
    let mut yes = 0u8;
    // SAFETY: `a` and `yes` are valid for the call's duration.
    has(device, a) && unsafe { AudioObjectIsPropertySettable(device, a, &mut yes) } == 0 && yes != 0
}

fn read<T: Default + Copy>(object: u32, a: &Address) -> Option<T> {
    let mut value = T::default();
    let mut size = size_of::<T>() as u32;
    // SAFETY: `value` is `size` bytes of writable memory, which Core Audio fills at most.
    let status = unsafe { AudioObjectGetPropertyData(object, a, 0, std::ptr::null(), &mut size, (&raw mut value).cast()) };
    (status == 0 && size as usize == size_of::<T>()).then_some(value)
}

fn write<T>(object: u32, a: &Address, value: T) -> bool {
    // SAFETY: `value` is `size_of::<T>()` readable bytes, copied by the call.
    unsafe { AudioObjectSetPropertyData(object, a, 0, std::ptr::null(), size_of::<T>() as u32, (&raw const value).cast()) == 0 }
}

/// Every audio device that has an input stream.
fn input_devices() -> Vec<u32> {
    let a = Address { selector: DEVICES, scope: GLOBAL, element: 0 };
    let mut size = 0u32;
    // SAFETY: `a` and `size` are valid for the call.
    if unsafe { AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &a, 0, std::ptr::null(), &mut size) } != 0 {
        return Vec::new();
    }
    let mut ids = vec![0u32; size as usize / size_of::<u32>()];
    // SAFETY: `ids` has room for `size` bytes, which the call is told.
    let status = unsafe { AudioObjectGetPropertyData(SYSTEM_OBJECT, &a, 0, std::ptr::null(), &mut size, ids.as_mut_ptr().cast()) };
    if status != 0 {
        return Vec::new();
    }
    ids.truncate(size as usize / size_of::<u32>());
    ids.retain(|&d| {
        let streams = input(STREAMS, 0);
        let mut bytes = 0u32;
        // SAFETY: valid address and out-pointer.
        unsafe { AudioObjectGetPropertyDataSize(d, &streams, 0, std::ptr::null(), &mut bytes) == 0 && bytes > 0 }
    });
    ids
}

/// The elements of a control to use: the master (0) if it can be set, else each channel that can.
fn controls(device: u32, selector: u32) -> Vec<u32> {
    if settable(device, &input(selector, 0)) {
        return vec![0];
    }
    (1..=MAX_CHANNEL).filter(|&c| settable(device, &input(selector, c))).collect()
}

/// Mutes `device` by its mute switch, or else by its volume, remembering the volume.
fn mute_device(device: u32) {
    let switches = controls(device, MUTE);
    if !switches.is_empty() {
        for e in switches {
            write(device, &input(MUTE, e), 1u32);
        }
        return;
    }
    for e in controls(device, VOLUME) {
        let a = input(VOLUME, e);
        let Some(v) = read::<f32>(device, &a) else { continue };
        // A volume already at zero is the person's, or ours from before: keep what was remembered.
        if v > 0.0 {
            VOLUMES.with(|m| m.borrow_mut().insert((device, e), v));
            write(device, &a, 0.0f32);
        }
    }
}

/// Unmutes `device`: its mute switch off, or its volume put back (to `DEFAULT_LEVEL` when it was
/// already at zero and nothing was remembered, so unmuting always makes it hear).
fn unmute_device(device: u32) {
    let switches = controls(device, MUTE);
    if !switches.is_empty() {
        for e in switches {
            write(device, &input(MUTE, e), 0u32);
        }
        return;
    }
    for e in controls(device, VOLUME) {
        let a = input(VOLUME, e);
        let level = VOLUMES.with(|m| m.borrow_mut().remove(&(device, e))).or_else(|| (read::<f32>(device, &a) == Some(0.0)).then_some(DEFAULT_LEVEL));
        if let Some(level) = level {
            write(device, &a, level);
        }
    }
}

/// Whether `device` reads as muted: all its mute switches on, or else all its volumes at zero.
/// None when it has nothing Velm can set.
fn device_muted(device: u32) -> Option<bool> {
    let switches = controls(device, MUTE);
    if !switches.is_empty() {
        return Some(switches.iter().all(|&e| read::<u32>(device, &input(MUTE, e)) == Some(1)));
    }
    let volumes = controls(device, VOLUME);
    (!volumes.is_empty()).then(|| volumes.iter().all(|&e| read::<f32>(device, &input(VOLUME, e)) == Some(0.0)))
}

/// Whether the microphones read as muted, as `set_muted` makes them: every input that can be
/// muted or turned down is.
pub fn is_muted() -> bool {
    let states: Vec<bool> = input_devices().into_iter().filter_map(device_muted).collect();
    !states.is_empty() && states.iter().all(|&m| m)
}

/// Mutes (or unmutes) every input device. Main thread.
pub fn set_muted(on: bool) {
    let was = MUTED.with(|m| m.replace(on));
    if on {
        input_devices().into_iter().for_each(mute_device);
        // One listener only: a repeated mute must not add another.
        if !was {
            watch(true);
        }
    } else {
        watch(false);
        input_devices().into_iter().for_each(unmute_device);
        // A device unplugged since has nothing to restore.
        VOLUMES.with(|m| m.borrow_mut().clear());
    }
}

/// Velm quits: stops watching for new devices and leaves the microphones as they are.
pub fn shutdown() {
    watch(false);
}

fn devices_address() -> Address {
    Address { selector: DEVICES, scope: GLOBAL, element: 0 }
}

/// Starts or stops the listener on the device list. It exists only while muted.
fn watch(on: bool) {
    let a = devices_address();
    // SAFETY: `a` is valid for the call; `devices_changed` is a plain function that lives for the
    // whole run and takes no client data, so add and remove name the same listener.
    unsafe {
        if on {
            AudioObjectAddPropertyListener(SYSTEM_OBJECT, &a, devices_changed, std::ptr::null_mut());
        } else {
            AudioObjectRemovePropertyListener(SYSTEM_OBJECT, &a, devices_changed, std::ptr::null_mut());
        }
    }
}

/// Core Audio calls this on a thread of its own when a device appears or goes: the work is
/// handed to the main thread.
extern "C" fn devices_changed(_object: u32, _count: u32, _addresses: *const Address, _client: *mut c_void) -> i32 {
    dispatch2::DispatchQueue::main().exec_async(|| {
        if MUTED.with(Cell::get) {
            input_devices().into_iter().for_each(mute_device);
        }
    });
    0
}
