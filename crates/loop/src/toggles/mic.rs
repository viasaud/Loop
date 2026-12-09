//! Mutes every microphone through Core Audio, and says whether it is muted.
//!
//! A device with a settable mute switch gets it set. One without (many USB microphones) has its
//! input volume remembered and set to zero instead, and put back when unmuted. While muted, a
//! listener on the device list mutes inputs plugged in later. Quitting leaves the microphones
//! as the person set them; the remembered volumes are saved, so a muted microphone is given its
//! level back even after Loop was quit or relaunched in between.

use std::cell::Cell;
use std::collections::HashMap;
use crate::sys::{read, settable, write, Address, AudioObjectAddPropertyListener, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectRemovePropertyListener, GLOBAL, INPUT, SYSTEM_OBJECT};
use std::ffi::c_void;

const DEVICES: u32 = 0x6465_7623; // 'dev#'
const STREAMS: u32 = 0x7374_6D23; // 'stm#'
const MUTE: u32 = 0x6D75_7465; // 'mute'
const VOLUME: u32 = 0x766F_6C6D; // 'volm'
/// The most channels looked at when a device has no master control.
const MAX_CHANNEL: u32 = 8;
/// The volume given back to a microphone that was already at zero when unmuted, with no level
/// remembered.
const DEFAULT_LEVEL: f32 = 0.5;

thread_local! {
    /// Whether Loop has the microphones muted (not whether they are, which is `is_muted`).
    static MUTED: Cell<bool> = const { Cell::new(false) };
}

/// Where the volumes of devices muted by volume are saved, by `volume_key`.
const SAVED_KEY: &str = "micVolumesJSON";
const UID: u32 = 0x7569_6420; // 'uid '

/// The saved volumes to put back. Empty when there are none or they cannot be read.
fn saved_volumes() -> HashMap<String, f32> {
    crate::settings::get_data(SAVED_KEY).and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn save_volumes(map: &HashMap<String, f32>) {
    let data = if map.is_empty() { None } else { serde_json::to_vec(map).ok() };
    crate::settings::set_data(SAVED_KEY, data.as_deref());
}

/// A device's volume channel as a saved key. The device UID, not its id, which changes between
/// launches.
fn volume_key(uid: &str, channel: u32) -> String {
    format!("{uid}#{channel}")
}

/// The device's persistent UID.
fn device_uid(device: u32) -> Option<String> {
    let raw = read::<usize>(device, &Address { selector: UID, scope: GLOBAL, element: 0 }).filter(|p| *p != 0)?;
    // SAFETY: Core Audio hands over a retained CFString for this property; it is toll-free
    // bridged to NSString, and the `Retained` takes over the one reference.
    let s = unsafe { objc2::rc::Retained::from_raw(raw as *mut objc2_foundation::NSString) }?;
    Some(s.to_string())
}

fn input(selector: u32, element: u32) -> Address {
    Address { selector, scope: INPUT, element }
}

/// Every audio device that has an input stream.
fn input_devices() -> Vec<u32> {
    let a = Address { selector: DEVICES, scope: GLOBAL, element: 0 };
    let mut size = 0u32;
    // SAFETY: `a` and `size` are valid for the call.
    if unsafe { AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &raw const a, 0, std::ptr::null(), &raw mut size) } != 0 {
        return Vec::new();
    }
    let mut ids = vec![0u32; usize::try_from(size).unwrap_or(0) / size_of::<u32>()];
    // SAFETY: `ids` has room for `size` bytes, which the call is told.
    let status = unsafe { AudioObjectGetPropertyData(SYSTEM_OBJECT, &raw const a, 0, std::ptr::null(), &raw mut size, ids.as_mut_ptr().cast()) };
    if status != 0 {
        return Vec::new();
    }
    ids.truncate(usize::try_from(size).unwrap_or(0) / size_of::<u32>());
    ids.retain(|&d| {
        let streams = input(STREAMS, 0);
        let mut bytes = 0u32;
        // SAFETY: valid address and out-pointer.
        unsafe { AudioObjectGetPropertyDataSize(d, &raw const streams, 0, std::ptr::null(), &raw mut bytes) == 0 && bytes > 0 }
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

/// Mutes or unmutes `device` by its mute switch, or else by its volume. Muting remembers the
/// volume; unmuting puts it back (to `DEFAULT_LEVEL` when it was already at zero and nothing was
/// remembered, so unmuting always makes it hear).
fn mute_device(device: u32, on: bool) {
    let switches = controls(device, MUTE);
    if !switches.is_empty() {
        for e in switches {
            write(device, &input(MUTE, e), &u32::from(on));
        }
        return;
    }
    // Without a UID the level cannot be kept across launches; it is still muted and restored by
    // the default.
    let uid = device_uid(device);
    let mut saved = saved_volumes();
    let before = saved.clone();
    for e in controls(device, VOLUME) {
        let a = input(VOLUME, e);
        let key = uid.as_deref().map(|u| volume_key(u, e));
        if on {
            // A volume already at zero is the person's, or ours from before: keep what was remembered.
            if let Some(v) = read::<f32>(device, &a).filter(|v| *v > 0.0) {
                // Saved before the volume drops, so a quit in between loses nothing.
                if let Some(k) = &key {
                    saved.insert(k.clone(), v);
                    save_volumes(&saved);
                }
                write(device, &a, &0.0f32);
            }
        } else if let Some(level) = key.as_ref().and_then(|k| saved.get(k).copied()).or_else(|| (read::<f32>(device, &a) == Some(0.0)).then_some(DEFAULT_LEVEL)) {
            // The entry goes once the level is back.
            if write(device, &a, &level)
                && let Some(k) = &key
            {
                saved.remove(k);
            }
        }
    }
    if saved != before {
        save_volumes(&saved);
    }
}

/// Whether `device` reads as muted: all its mute switches on, or else all its volumes at zero.
/// None when it has nothing Loop can set.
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
        mute_all(true);
        // One listener only: a repeated mute must not add another.
        if !was {
            watch(true);
        }
    } else {
        watch(false);
        // A device unplugged since keeps its saved level, for when it is back.
        mute_all(false);
    }
}

/// Mutes or unmutes every input device.
fn mute_all(on: bool) {
    for d in input_devices() {
        mute_device(d, on);
    }
}

/// Loop quits: stops watching for new devices and leaves the microphones as they are.
pub fn shutdown() {
    watch(false);
}

/// Starts or stops the listener on the device list. It exists only while muted.
fn watch(on: bool) {
    let a = Address { selector: DEVICES, scope: GLOBAL, element: 0 };
    // SAFETY: `a` is valid for the call; `devices_changed` is a plain function that lives for the
    // whole run and takes no client data, so add and remove name the same listener.
    unsafe {
        if on {
            AudioObjectAddPropertyListener(SYSTEM_OBJECT, &raw const a, devices_changed, std::ptr::null_mut());
        } else {
            AudioObjectRemovePropertyListener(SYSTEM_OBJECT, &raw const a, devices_changed, std::ptr::null_mut());
        }
    }
}

/// Core Audio calls this on a thread of its own when a device appears or goes: the work is
/// handed to the main thread.
extern "C" fn devices_changed(_object: u32, _count: u32, _addresses: *const Address, _client: *mut c_void) -> i32 {
    dispatch2::DispatchQueue::main().exec_async(|| {
        if MUTED.with(Cell::get) {
            mute_all(true);
        }
    });
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_tell_devices_and_channels_apart() {
        assert_ne!(volume_key("AppleUSB:1", 0), volume_key("AppleUSB:1", 1));
        assert_ne!(volume_key("AppleUSB:1", 1), volume_key("AppleUSB:2", 1));
    }

    #[test]
    fn saved_levels_round_trip_as_json() {
        let map = HashMap::from([(volume_key("BuiltInMic", 0), 0.75f32)]);
        let back: HashMap<String, f32> = serde_json::from_slice(&serde_json::to_vec(&map).unwrap()).unwrap();
        assert_eq!(back, map);
    }
}
