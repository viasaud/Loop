//! The SSD's own health log (`NVMe` SMART / Health Information, log page 2): how worn it is,
//! how much has been written to it over its life, how long it has been on. macOS hands it to
//! any user through the `NVMeSMARTLib` plug-in the drive's `IOKit` entry names, the way
//! `smartctl` reads it; no root is needed. Read once each time the Specs page opens, and every
//! half a minute while the Disk page is open.

use crate::cf::{CFTypeRef, Value};
use crate::sys::ioreg;
use std::ffi::c_void;

/// What the drive says of itself.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DriveHealth {
    /// The share of the drive's rated endurance used, as the drive estimates it; can pass 100.
    pub percent_used: u8,
    /// Spare blocks left, and the level below which the drive warns.
    pub available_spare: u8,
    pub spare_threshold: u8,
    /// Bits of the critical warning byte: spare low, too hot, unreliable, read-only, backup.
    pub critical_warning: u8,
    pub bytes_read: u128,
    pub bytes_written: u128,
    pub power_on_hours: u128,
    pub power_cycles: u128,
    pub unsafe_shutdowns: u128,
    pub media_errors: u128,
    /// The drive's composite temperature, °C; None when it reports none.
    pub temperature: Option<f64>,
    /// Minutes spent at or above its warning, and its critical, temperature.
    pub warning_minutes: u32,
    pub critical_minutes: u32,
}

impl DriveHealth {
    /// Parses the 512-byte log page. Data units are thousands of 512-byte blocks; the
    /// temperature is in kelvins, 0 when the drive reports none.
    pub fn parse(log: &[u8]) -> Option<DriveHealth> {
        if log.len() < 200 {
            return None;
        }
        let wide = |at: usize| u128::from_le_bytes(crate::sys::rd(log, at));
        let word = |at: usize| u32::from_le_bytes(crate::sys::rd(log, at));
        let kelvin = |at: usize| Some(u16::from_le_bytes(crate::sys::rd(log, at))).filter(|k| *k > 0).map(|k| f64::from(k) - 273.15);
        Some(DriveHealth {
            temperature: kelvin(1),
            warning_minutes: word(192),
            critical_minutes: word(196),
            critical_warning: log[0],
            available_spare: log[3],
            spare_threshold: log[4],
            percent_used: log[5],
            bytes_read: wide(32).saturating_mul(512_000),
            bytes_written: wide(48).saturating_mul(512_000),
            power_cycles: wide(112),
            power_on_hours: wide(128),
            unsafe_shutdowns: wide(144),
            media_errors: wide(160),
        })
    }

    /// What is wrong, in words, from the critical warning bits; empty when nothing is.
    pub fn warnings(&self) -> Vec<&'static str> {
        [(0, "running out of spare space"), (1, "too hot"), (2, "reliability degraded"), (3, "read-only"), (4, "cache backup failed")]
            .into_iter()
            .filter(|(bit, _)| self.critical_warning & (1 << bit) != 0)
            .map(|(_, w)| w)
            .collect()
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UuidBytes([u8; 16]);

/// `IOCFPlugInInterface`, `IOKit`'s plug-in vtable.
#[repr(C)]
struct PlugIn {
    _reserved: *mut c_void,
    query_interface: unsafe extern "C" fn(*mut c_void, UuidBytes, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    release: unsafe extern "C" fn(*mut c_void) -> u32,
}

/// `IONVMeSMARTInterface`, as `NVMeSMARTLib` lays it out.
#[repr(C)]
struct SmartInterface {
    _reserved: *mut c_void,
    query_interface: unsafe extern "C" fn(*mut c_void, UuidBytes, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    release: unsafe extern "C" fn(*mut c_void) -> u32,
    version: u16,
    revision: u16,
    smart_read_data: unsafe extern "C" fn(*mut c_void, *mut u8) -> i32,
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOCreatePlugInInterfaceForService(service: u32, plugin_type: CFTypeRef, interface_type: CFTypeRef, out: *mut *mut *mut PlugIn, score: *mut i32) -> i32;
    fn IODestroyPlugInInterface(interface: *mut *mut PlugIn) -> i32;
    fn IORegistryEntryIDMatching(entry_id: u64) -> *mut c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFUUIDGetConstantUUIDWithBytes(
        alloc: CFTypeRef,
        b0: u8, b1: u8, b2: u8, b3: u8, b4: u8, b5: u8, b6: u8, b7: u8,
        b8: u8, b9: u8, b10: u8, b11: u8, b12: u8, b13: u8, b14: u8, b15: u8,
    ) -> CFTypeRef;
}

fn uuid(b: [u8; 16]) -> CFTypeRef {
    unsafe { CFUUIDGetConstantUUIDWithBytes(std::ptr::null(), b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]) }
}

/// kIONVMeSMARTUserClientTypeID, kIOCFPlugInInterfaceID and kIONVMeSMARTInterfaceID.
const SMART_CLIENT: [u8; 16] = [0xAA, 0x0F, 0xA6, 0xF9, 0xC2, 0xD6, 0x45, 0x7F, 0xB1, 0x0B, 0x59, 0xA1, 0x32, 0x53, 0x29, 0x2F];
const PLUGIN_INTERFACE: [u8; 16] = [0xC2, 0x44, 0xE8, 0x58, 0x10, 0x9C, 0x11, 0xD4, 0x91, 0xD4, 0x00, 0x50, 0xE4, 0xC6, 0x42, 0x6F];
const SMART_INTERFACE: [u8; 16] = [0xCC, 0xD1, 0xDB, 0x19, 0xFD, 0x9A, 0x4D, 0xAF, 0xBF, 0x95, 0x12, 0x45, 0x4B, 0x23, 0x0A, 0xB6];

/// The health log of the first internal `NVMe` drive that offers one.
pub fn read_health() -> Option<DriveHealth> {
    let mut found = None;
    ioreg::for_each("IOBlockStorageDevice", |entry| {
        if found.is_some() || !matches!(ioreg::property(entry, "NVMe SMART Capable"), Some(Value::Bool(true))) {
            return;
        }
        let internal = ioreg::property(entry, "Protocol Characteristics").and_then(|p| p.get("Physical Interconnect Location").and_then(Value::as_str).map(|s| s.trim() == "Internal"));
        if internal == Some(false) {
            return;
        }
        found = unsafe { read_log(entry) }.and_then(|log| DriveHealth::parse(&log));
    });
    found
}

/// The health log of one drive, by its device's registry entry ID; None when it keeps none.
pub fn read_health_of(registry_id: u64) -> Option<DriveHealth> {
    let entry = ioreg::first_match(unsafe { IORegistryEntryIDMatching(registry_id) })?;
    let capable = matches!(ioreg::property(entry, "NVMe SMART Capable"), Some(Value::Bool(true)));
    let health = if capable { unsafe { read_log(entry) }.and_then(|log| DriveHealth::parse(&log)) } else { None };
    ioreg::release(entry);
    health
}

/// The drive's SMART client lets one caller in at a time and refuses the rest: four threads
/// reading at once got nothing back for 105 of 160 reads, one thread for none of 40. Loop's own
/// reads (the Disk page's sampler, Specs) take turns, and a read refused by another process (an
/// installed Loop, a disk tool) is asked twice more. Only drives that say they keep the log are
/// asked, so a refusal means busy, not "no log".
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe fn read_log(service: u32) -> Option<Vec<u8>> {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if let Some(log) = unsafe { read_log_once(service) } {
            return Some(log);
        }
    }
    None
}

unsafe fn read_log_once(service: u32) -> Option<Vec<u8>> {
    unsafe {
        let mut plugin: *mut *mut PlugIn = std::ptr::null_mut();
        let mut score = 0i32;
        if IOCreatePlugInInterfaceForService(service, uuid(SMART_CLIENT), uuid(PLUGIN_INTERFACE), &raw mut plugin, &raw mut score) != 0 || plugin.is_null() || (*plugin).is_null() {
            return None;
        }
        let mut smart: *mut *mut SmartInterface = std::ptr::null_mut();
        let ok = ((**plugin).query_interface)(plugin.cast(), UuidBytes(SMART_INTERFACE), (&raw mut smart).cast()) == 0;
        let mut log = vec![0u8; 512];
        let read = ok && !smart.is_null() && !(*smart).is_null() && ((**smart).smart_read_data)(smart.cast(), log.as_mut_ptr()) == 0;
        if ok && !smart.is_null() && !(*smart).is_null() {
            ((**smart).release)(smart.cast());
        }
        IODestroyPlugInInterface(plugin);
        read.then_some(log)
    }
}
