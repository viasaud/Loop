//! Development aid, debug builds only: the Disk page drawn from a made-up reading, so states this
//! Mac is rarely in can be checked. `--snapshot <folder> --only disk --disk-case
//! <several|trouble|loading|empty>`: several volumes and drives with long names, a worn drive in
//! trouble, the first moments before two readings, and nothing mounted at all.

use std::sync::Mutex;
use loop_core::models::{BlockDevice, DeviceKind, DiskSnapshot, DriveInfo, IoCounters, IoRates, StartupLayout, VolumeInfo};
use loop_core::nvme::DriveHealth;

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

/// The made-up reading asked for, in a debug build.
pub fn disk() -> Option<DiskSnapshot> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let name = loop_core::sys::lock(&CASE).clone()?;
    match name.as_str() {
        "several" => Some(several()),
        "trouble" => Some(trouble()),
        "loading" => Some(DiskSnapshot { rates: None, health: None, read_rate: 0.0, write_rate: 0.0, devices: vec![ssd(None)], ..base() }),
        "empty" => Some(DiskSnapshot::default()),
        _ => None,
    }
}

const TB: u64 = 1_000_000_000_000;
const GB: u64 = 1_000_000_000;

fn rates() -> IoRates {
    IoRates { read_bytes: 41_200_000.0, write_bytes: 9_800_000.0, reads: 310.0, writes: 220.0, read_queue: 0.031, write_queue: 0.009 }
}

fn ssd(rates: Option<IoRates>) -> BlockDevice {
    BlockDevice { name: "APPLE SSD AP1024Z".into(), bsd: "disk0".into(), kind: DeviceKind::Internal, interconnect: "Apple Fabric".into(), size: TB, startup: true, rates, ..Default::default() }
}

fn macintosh_hd() -> VolumeInfo {
    VolumeInfo { name: "Macintosh HD".into(), total: 994 * GB, available: 612 * GB, free: 598 * GB, is_boot: true, internal: true, file_system: "APFS".into(), mount_point: "/".into(), encrypted: Some(true), ..Default::default() }
}

fn base() -> DiskSnapshot {
    DiskSnapshot {
        volumes: vec![macintosh_hd()],
        startup: Some(StartupLayout { system: 12 * GB, data: 340 * GB, swap: 4 * GB, encrypted: true }),
        drive: Some(DriveInfo { model: "APPLE SSD AP1024Z".into(), internal: true, solid_state: true, size: TB, bsd: "disk0".into(), ..Default::default() }),
        read_rate: 41_200_000.0,
        write_rate: 9_800_000.0,
        rates: Some(rates()),
        session: IoCounters { bytes_read: 18 * GB, bytes_written: 6 * GB, ..Default::default() },
        devices: vec![ssd(Some(rates()))],
        health: Some(DriveHealth {
            percent_used: 3,
            available_spare: 100,
            spare_threshold: 99,
            bytes_read: 48_000_000_000_000,
            bytes_written: 61_000_000_000_000,
            power_on_hours: 4_210,
            power_cycles: 1_204,
            unsafe_shutdowns: 31,
            temperature: Some(38.0),
            ..Default::default()
        }),
        // Up three days.
        booted: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) - 3.0 * 86_400.0,
        ..Default::default()
    }
}

/// The startup disk, a backup drive with a long name nearly full, a card and a read-only image's
/// volume, and the drives they are on.
fn several() -> DiskSnapshot {
    let mut d = base();
    d.volumes.push(VolumeInfo { name: "Time Machine Backups of the Studio Archive".into(), total: 4 * TB, available: 180 * GB, file_system: "APFS".into(), ejectable: true, encrypted: Some(true), mount_point: "/Volumes/Time Machine Backups of the Studio Archive".into(), ..Default::default() });
    d.volumes.push(VolumeInfo { name: "SD Card".into(), total: 128 * GB, available: 92 * GB, file_system: "ExFAT".into(), ejectable: true, mount_point: "/Volumes/SD Card".into(), ..Default::default() });
    d.volumes.push(VolumeInfo { name: "Installer".into(), total: 14 * GB, available: 0, file_system: "HFS+".into(), ejectable: true, read_only: true, mount_point: "/Volumes/Installer".into(), ..Default::default() });
    let quiet = IoRates::default();
    d.devices.push(BlockDevice { name: "Samsung Portable SSD T7 Shield".into(), bsd: "disk6".into(), kind: DeviceKind::External, interconnect: "USB".into(), size: 4 * TB, rates: Some(IoRates { read_bytes: 0.0, write_bytes: 182_000_000.0, writes: 1400.0, write_queue: 0.8, ..quiet }), ..Default::default() });
    d.devices.push(BlockDevice { name: "SD Card Reader".into(), bsd: "disk8".into(), kind: DeviceKind::External, interconnect: "Secure Digital".into(), size: 128 * GB, rates: Some(quiet), ..Default::default() });
    d.devices.push(BlockDevice { name: "Disk Image".into(), bsd: "disk9".into(), kind: DeviceKind::Image, size: 14 * GB, rates: Some(quiet), ..Default::default() });
    d
}

/// A worn drive warning of its spare blocks, after years too hot, with requests failing.
fn trouble() -> DiskSnapshot {
    let mut d = base();
    if let Some(h) = d.health.as_mut() {
        h.percent_used = 87;
        h.available_spare = 6;
        h.spare_threshold = 10;
        h.critical_warning = 0b0000_0101;
        h.warning_minutes = 1_200;
        h.critical_minutes = 34;
        h.media_errors = 3;
        h.temperature = Some(71.0);
    }
    d.devices[0].counters = IoCounters { read_errors: 2, write_errors: 41, write_retries: 9, ..Default::default() };
    d.volumes[0].available = 9 * GB;
    d.volumes[0].free = 8 * GB;
    d
}
