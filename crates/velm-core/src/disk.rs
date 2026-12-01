//! Disk throughput and mounted volumes.

use crate::cf::{self, CFTypeRef, Value};
use crate::models::{DiskSnapshot, DriveInfo, StartupLayout, VolumeInfo};
use crate::sys::{ioreg, Date, DISTANT_PAST};
use std::ffi::CStr;

pub struct DiskSampler {
    last_read: Option<u64>,
    last_write: Option<u64>,
    first_read: u64,
    first_write: u64,
    volumes: Vec<VolumeInfo>,
    startup: Option<StartupLayout>,
    /// Read once: the drive does not change while the Mac runs.
    drive: Option<Option<DriveInfo>>,
    volumes_refreshed: Date,
}

impl Default for DiskSampler {
    fn default() -> Self {
        DiskSampler {
            last_read: None,
            last_write: None,
            first_read: 0,
            first_write: 0,
            volumes: Vec::new(),
            startup: None,
            drive: None,
            volumes_refreshed: DISTANT_PAST,
        }
    }
}

impl DiskSampler {
    pub fn sample(&mut self, interval: f64, now: Date) -> DiskSnapshot {
        let mut snapshot = DiskSnapshot::default();
        if now - self.volumes_refreshed > 20.0 {
            self.volumes = read_volumes();
            self.startup = read_startup_layout();
            self.volumes_refreshed = now;
        }
        snapshot.volumes = self.volumes.clone();
        snapshot.startup = self.startup.clone();
        snapshot.drive = self.drive.get_or_insert_with(read_drive).clone();

        let (mut read, mut write) = (0u64, 0u64);
        ioreg::for_each("IOBlockStorageDriver", |entry| {
            let Some(stats) = ioreg::property(entry, "Statistics") else { return };
            read += stats.get("Bytes (Read)").and_then(Value::as_u64).unwrap_or(0);
            write += stats.get("Bytes (Write)").and_then(Value::as_u64).unwrap_or(0);
        });
        match (self.last_read, self.last_write) {
            (Some(lr), Some(lw)) if interval > 0.0 => {
                snapshot.read_rate = read.saturating_sub(lr) as f64 / interval;
                snapshot.write_rate = write.saturating_sub(lw) as f64 / interval;
            }
            _ => {
                self.first_read = read;
                self.first_write = write;
            }
        }
        self.last_read = Some(read);
        self.last_write = Some(write);
        snapshot.total_read = read.saturating_sub(self.first_read);
        snapshot.total_written = write.saturating_sub(self.first_write);
        snapshot
    }
}

#[allow(non_upper_case_globals)]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCopyResourcePropertyForKey(url: CFTypeRef, key: CFTypeRef, value: *mut CFTypeRef, error: *mut CFTypeRef) -> u8;
    static kCFURLVolumeNameKey: CFTypeRef;
    static kCFURLVolumeTotalCapacityKey: CFTypeRef;
    static kCFURLVolumeAvailableCapacityKey: CFTypeRef;
    static kCFURLVolumeAvailableCapacityForImportantUsageKey: CFTypeRef;
    static kCFURLVolumeLocalizedFormatDescriptionKey: CFTypeRef;
    static kCFURLVolumeIsInternalKey: CFTypeRef;
    static kCFURLVolumeIsEjectableKey: CFTypeRef;
    static kCFURLVolumeIsReadOnlyKey: CFTypeRef;
}

fn resource(url: CFTypeRef, key: CFTypeRef) -> Option<Value> {
    let mut out: CFTypeRef = std::ptr::null();
    unsafe {
        if CFURLCopyResourcePropertyForKey(url, key, &mut out, std::ptr::null_mut()) == 0 {
            return None;
        }
        cf::Owned::new(out).map(|o| o.value())
    }
}

/// Every mounted volume a person would see in Finder, the startup disk first.
pub fn read_volumes() -> Vec<VolumeInfo> {
    let mut result = Vec::new();
    unsafe {
        let mut mounts: *mut libc::statfs = std::ptr::null_mut();
        let n = libc::getmntinfo(&mut mounts, libc::MNT_NOWAIT);
        if n <= 0 || mounts.is_null() {
            return result;
        }
        for m in std::slice::from_raw_parts(mounts, n as usize) {
            // Hidden volumes (the system's own, such as VM and Preboot) are skipped, as Finder does.
            if m.f_flags & libc::MNT_DONTBROWSE as u32 != 0 {
                continue;
            }
            let path = CStr::from_ptr(m.f_mntonname.as_ptr()).to_string_lossy().into_owned();
            let Some(url) = cf::file_url(&path, true) else { continue };
            let total = resource(url.0, kCFURLVolumeTotalCapacityKey).and_then(|v| v.as_u64()).unwrap_or(0);
            if total == 0 {
                continue;
            }
            let important = resource(url.0, kCFURLVolumeAvailableCapacityForImportantUsageKey).and_then(|v| v.as_i64()).unwrap_or(0);
            let available = if important > 0 {
                important as u64
            } else {
                resource(url.0, kCFURLVolumeAvailableCapacityKey).and_then(|v| v.as_u64()).unwrap_or(0)
            };
            let free = resource(url.0, kCFURLVolumeAvailableCapacityKey).and_then(|v| v.as_u64()).unwrap_or(0);
            let flag = |key| matches!(resource(url.0, key), Some(Value::Bool(true)));
            let last = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("/").to_string();
            result.push(VolumeInfo {
                name: resource(url.0, kCFURLVolumeNameKey).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or(last),
                total,
                available: available.min(total),
                free: free.min(available).min(total),
                is_boot: path == "/",
                internal: flag(kCFURLVolumeIsInternalKey),
                ejectable: flag(kCFURLVolumeIsEjectableKey),
                read_only: flag(kCFURLVolumeIsReadOnlyKey),
                file_system: resource(url.0, kCFURLVolumeLocalizedFormatDescriptionKey)
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
            });
        }
    }
    result.sort_by(|a, b| (!a.is_boot, &a.name).cmp(&(!b.is_boot, &b.name)));
    result
}

/// The space one volume takes, by itself, within the container it shares (ATTR_VOL_SPACEUSED,
/// what `df` reports per APFS volume). `path` is anywhere on the volume.
pub fn space_used(path: &str) -> Option<u64> {
    #[repr(C, packed(4))]
    struct Reply {
        length: u32,
        used: libc::off_t,
    }
    let c = cf::cstr(path);
    let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
    list.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    list.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_SPACEUSED;
    let mut reply = Reply { length: 0, used: 0 };
    let size = std::mem::size_of::<Reply>();
    let ok = unsafe { libc::getattrlist(c.as_ptr(), (&mut list as *mut libc::attrlist).cast(), (&mut reply as *mut Reply).cast(), size, 0) } == 0;
    let used = reply.used;
    (ok && reply.length as usize >= size && used >= 0).then_some(used as u64)
}

/// The device a path's volume is mounted from, its BSD name ("disk3s5").
fn bsd_name(path: &str) -> Option<String> {
    let c = cf::cstr(path);
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut fs) } != 0 {
        return None;
    }
    let from = unsafe { CStr::from_ptr(fs.f_mntfromname.as_ptr()) }.to_string_lossy().into_owned();
    from.strip_prefix("/dev/").map(str::to_owned)
}

/// The startup disk's APFS volumes, each measured by itself: macOS's sealed volume at /, the
/// Data volume and the VM volume. None before Catalina's split, or off APFS.
pub fn read_startup_layout() -> Option<StartupLayout> {
    const DATA: &str = "/System/Volumes/Data";
    let data_device = bsd_name(DATA)?;
    // Only a Data volume of its own, not / itself seen through a firmlink.
    if bsd_name("/").is_some_and(|root| root == data_device) {
        return None;
    }
    let mut encrypted = false;
    ioreg::for_each("AppleAPFSVolume", |entry| {
        if ioreg::property(entry, "BSD Name").as_ref().and_then(Value::as_str) == Some(data_device.as_str()) {
            encrypted = matches!(ioreg::property(entry, "Encrypted"), Some(Value::Bool(true)));
        }
    });
    Some(StartupLayout {
        system: space_used("/")?,
        data: space_used(DATA)?,
        swap: bsd_name("/System/Volumes/VM").filter(|d| *d != data_device).and_then(|_| space_used("/System/Volumes/VM")).unwrap_or(0),
        encrypted,
    })
}

/// The Mac's own drive: the first internal block device, its model, how it connects and its size.
pub fn read_drive() -> Option<DriveInfo> {
    let mut found: Option<DriveInfo> = None;
    ioreg::for_each("IOBlockStorageDevice", |entry| {
        if found.as_ref().is_some_and(|d| d.internal) {
            return;
        }
        let protocol = ioreg::property(entry, "Protocol Characteristics");
        let device = ioreg::property(entry, "Device Characteristics");
        let text = |v: &Option<Value>, key: &str| v.as_ref().and_then(|v| v.get(key)).and_then(Value::as_str).map(|s| s.trim().to_string()).unwrap_or_default();
        let model = text(&device, "Product Name");
        if model.is_empty() {
            return;
        }
        // The whole disk sits two levels under: device, then its driver, then the media.
        let mut size = 0u64;
        let unmap = |entry| ioreg::property(entry, "IOStorageFeatures").as_ref().and_then(|f| f.get("Unmap")).and_then(Value::as_bool);
        // On the device itself, or on its whole-disk media.
        let mut trim = unmap(entry);
        ioreg::for_each_child(entry, "IOService", |driver| {
            ioreg::for_each_child(driver, "IOService", |media| {
                if size == 0 && matches!(ioreg::property(media, "Whole"), Some(Value::Bool(true))) {
                    size = ioreg::property(media, "Size").as_ref().and_then(Value::as_u64).unwrap_or(0);
                    trim = trim.or(unmap(media));
                }
            });
        });
        let candidate = DriveInfo {
            model,
            interconnect: text(&protocol, "Physical Interconnect"),
            internal: text(&protocol, "Physical Interconnect Location") == "Internal",
            solid_state: text(&device, "Medium Type") == "Solid State",
            size,
            trim,
        };
        if found.is_none() || candidate.internal {
            found = Some(candidate);
        }
    });
    found
}
