//! Disk throughput and mounted volumes.
//!
//! Every block device keeps its own counts (`IOBlockStorageDriver`'s "Statistics"): bytes,
//! requests, the time those requests took, errors and retries, since it appeared. Each is
//! followed by its registry entry, so a drive plugged in adds only what it does from then on,
//! and one taken out keeps what it did in the session's totals. Disk images are listed but left
//! out of every figure: their reads and writes reach a drive as reads and writes of their file.

use crate::cf::{self, CFTypeRef, Value};
use crate::models::{BlockDevice, DeviceKind, DiskSnapshot, DriveInfo, IoCounters, IoRates, StartupLayout, VolumeInfo};
use crate::nvme::{self, DriveHealth};
use crate::sys::{ioreg, Date, DISTANT_PAST};
use std::collections::HashMap;
use std::ffi::CStr;

/// One reading of every device: each one's rates, the drives' together and the session's
/// totals (see `DiskSampler::tally`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tally {
    pub devices: Vec<BlockDevice>,
    pub rates: Option<IoRates>,
    pub session: IoCounters,
}

/// What does not change about a device while it is attached, and its counts at the last reading.
struct Tracked {
    device: BlockDevice,
    last: IoCounters,
    /// When `last` was read.
    read_at: Date,
}

pub struct DiskSampler {
    /// Each device by its driver's registry entry ID.
    devices: HashMap<u64, Tracked>,
    /// The drives' counts since the sampler's first reading, kept across drives coming and going.
    session: IoCounters,
    volumes: Vec<VolumeInfo>,
    startup: Option<StartupLayout>,
    /// The driver of the device the Mac starts from, found again with the volumes, and the
    /// device itself, whose health log is the one read.
    pub startup_driver: Option<u64>,
    startup_device: Option<u64>,
    /// The mount points the startup layout and IDs were read for; read again when they change.
    startup_mounts: Option<Vec<String>>,
    /// Read once: the drive does not change while the Mac runs.
    drive: Option<Option<DriveInfo>>,
    booted: Option<Date>,
    volumes_refreshed: Date,
    /// The least time between two asks for what each volume could purge. The ask goes through
    /// macOS's cache-delete service and is nearly all of a volume reading's cost (9 ms of
    /// processor of 9.2 on an M5 Pro), while what can be purged moves slowly; in between, the
    /// last answer is added to the free space read fresh.
    pub purgeable_interval: f64,
    /// What each volume could purge, by mount point, and when that was asked.
    purgeable: Vec<(String, u64)>,
    purgeable_refreshed: Date,
    /// How often to read the SSD's health log; None to leave it, as everywhere but the Disk page.
    pub health_interval: Option<f64>,
    health: Option<DriveHealth>,
    health_read: Date,
}

impl Default for DiskSampler {
    fn default() -> Self {
        DiskSampler {
            devices: HashMap::new(),
            session: IoCounters::default(),
            volumes: Vec::new(),
            startup: None,
            startup_driver: None,
            startup_device: None,
            startup_mounts: None,
            drive: None,
            booted: None,
            volumes_refreshed: DISTANT_PAST,
            purgeable_interval: 0.0,
            purgeable: Vec::new(),
            purgeable_refreshed: DISTANT_PAST,
            health_interval: None,
            health: None,
            health_read: DISTANT_PAST,
        }
    }
}

impl DiskSampler {
    pub fn sample(&mut self, now: Date) -> DiskSnapshot {
        let mut snapshot = DiskSnapshot::default();
        if now - self.volumes_refreshed > 20.0 {
            self.refresh_volumes(now);
            let mounts: Vec<String> = self.volumes.iter().map(|v| v.mount_point.clone()).collect();
            if self.startup_mounts.as_ref() != Some(&mounts) {
                self.startup = read_startup_layout();
                (self.startup_driver, self.startup_device) = startup_ids();
                self.startup_mounts = Some(mounts);
            }
            self.volumes_refreshed = now;
        }
        snapshot.volumes.clone_from(&self.volumes);
        snapshot.startup.clone_from(&self.startup);
        snapshot.drive.clone_from(self.drive.get_or_insert_with(read_drive));
        snapshot.booted = *self.booted.get_or_insert_with(boot_time);

        match self.health_interval {
            Some(every) if now - self.health_read >= every => {
                self.health = self.startup_device.and_then(nvme::read_health_of).or_else(nvme::read_health);
                self.health_read = now;
            }
            Some(_) => {}
            None => self.health_read = DISTANT_PAST,
        }
        if self.health_interval.is_some() {
            snapshot.health.clone_from(&self.health);
        }

        self.read_devices(&mut snapshot);
        snapshot.session = self.session;
        snapshot
    }

    /// Reads every device's counts, and from them each one's rates and the drives' together.
    fn read_devices(&mut self, snapshot: &mut DiskSnapshot) {
        let mut readings = Vec::with_capacity(self.devices.len());
        // Rates are over the time between two reads of the counts themselves, not between two
        // passes of the sampler, which spend a varying time on other readings first.
        let started = crate::sys::now();
        // Described while its registry entry is in hand, only the first time it is seen.
        let mut fresh = HashMap::new();
        ioreg::for_each("IOBlockStorageDriver", |driver| {
            let Some(id) = registry_id(driver) else { return };
            let Some(stats) = ioreg::property(driver, "Statistics") else { return };
            if !self.devices.contains_key(&id) {
                let Some(device) = describe(driver) else { return };
                fresh.insert(id, device);
            }
            readings.push((id, counters(&stats)));
        });
        let at = f64::midpoint(started, crate::sys::now());
        let tally = self.tally(&readings, at, |id| fresh.remove(&id));
        snapshot.counted_at = at;
        snapshot.devices = tally.devices;
        snapshot.rates = tally.rates;
        if let Some(r) = tally.rates {
            snapshot.read_rate = r.read_bytes;
            snapshot.write_rate = r.write_bytes;
        }
    }

    /// Takes one reading of every driver, by registry entry ID, read at `at`: each device's rates
    /// over the time since its own last reading, the drives' together and the session's totals.
    /// A device seen for the first time is described by `describe` and only starts from this
    /// reading; one missing from it is forgotten, what it did kept in the totals; one whose
    /// counts went back starts again. A reading no later than the last (the clock was set back)
    /// gives no rate. Disk images are listed but never added to the drives' figures.
    pub fn tally(&mut self, readings: &[(u64, IoCounters)], at: Date, mut describe: impl FnMut(u64) -> Option<BlockDevice>) -> Tally {
        let mut together: Option<IoRates> = None;
        for &(id, counters) in readings {
            // First seen: what it did before is its history, not this interval's, and it has no
            // rate until its next reading.
            let (tracked, change) = match self.devices.entry(id) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let tracked = e.into_mut();
                    let change = counters.since(&tracked.last).map(|d| (d, at - tracked.read_at));
                    (tracked, change)
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    let Some(device) = describe(id) else { continue };
                    (e.insert(Tracked { device, last: counters, read_at: at }), None)
                }
            };
            tracked.last = counters;
            tracked.read_at = at;
            tracked.device.counters = counters;
            tracked.device.startup = self.startup_driver == Some(id);
            tracked.device.rates = change.filter(|(_, seconds)| *seconds > 0.0).map(|(d, seconds)| IoRates::over(&d, seconds));
            let change = change.map(|(d, _)| d);
            if tracked.device.kind != DeviceKind::Image
                && let Some(d) = change
            {
                self.session.add(&d);
                if let Some(r) = tracked.device.rates {
                    together.get_or_insert_with(IoRates::default).add(&r);
                }
            }
        }
        // A device taken out is forgotten; what it did stays in the session's totals.
        self.devices.retain(|id, _| readings.iter().any(|(seen, _)| seen == id));
        let mut devices: Vec<BlockDevice> = self.devices.values().map(|t| t.device.clone()).filter(|d| d.size > 0 || d.counters != IoCounters::default()).collect();
        devices.sort_by(|a, b| (!a.startup, a.kind == DeviceKind::Image, &a.bsd).cmp(&(!b.startup, b.kind == DeviceKind::Image, &b.bsd)));
        Tally { devices, rates: together, session: self.session }
    }

    /// Reads the volumes again, asking what each could purge only once `purgeable_interval`
    /// has passed since the last ask.
    fn refresh_volumes(&mut self, now: Date) {
        let ask = now - self.purgeable_refreshed >= self.purgeable_interval;
        let mut volumes = volumes(ask);
        if ask {
            self.purgeable = volumes.iter().map(|(path, v)| (path.clone(), v.purgeable())).collect();
            self.purgeable_refreshed = now;
        } else {
            add_purgeable(&mut volumes, &self.purgeable);
        }
        self.volumes = volumes.into_iter().map(|(_, v)| v).collect();
    }
}

/// Adds the last answer of what each volume could purge, by mount point, to its free space read
/// fresh: what Finder counts as available, never more than the volume. A volume the last answer
/// didn't cover (mounted since) has nothing purgeable until the next ask.
pub fn add_purgeable(volumes: &mut [(String, VolumeInfo)], purgeable: &[(String, u64)]) {
    for (path, v) in volumes {
        let bytes = purgeable.iter().find(|(p, _)| p == path).map_or(0, |(_, bytes)| *bytes);
        v.available = v.free.saturating_add(bytes).min(v.total);
    }
}

/// A driver's "Statistics" as counts.
pub fn counters(stats: &Value) -> IoCounters {
    let n = |key: &str| stats.get(key).and_then(Value::as_u64).unwrap_or(0);
    IoCounters {
        bytes_read: n("Bytes (Read)"),
        bytes_written: n("Bytes (Write)"),
        reads: n("Operations (Read)"),
        writes: n("Operations (Write)"),
        read_ns: n("Total Time (Read)"),
        write_ns: n("Total Time (Write)"),
        read_errors: n("Errors (Read)"),
        write_errors: n("Errors (Write)"),
        read_retries: n("Retries (Read)"),
        write_retries: n("Retries (Write)"),
    }
}

/// Where a device is, from its protocol's characteristics.
pub fn device_kind(interconnect: &str, location: &str) -> DeviceKind {
    if location == "File" || interconnect == "Virtual Interface" {
        DeviceKind::Image
    } else if location == "Internal" {
        DeviceKind::Internal
    } else {
        DeviceKind::External
    }
}

/// A string property of a dictionary read from the registry, trimmed; empty when missing.
fn text(v: &Option<Value>, key: &str) -> String {
    v.as_ref().and_then(|v| v.get(key)).and_then(Value::as_str).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Whether a media entry is a whole disk rather than a partition.
fn is_whole_disk(media: u32) -> bool {
    matches!(ioreg::property(media, "Whole"), Some(Value::Bool(true)))
}

/// A media entry's BSD name and size in bytes.
fn media_identity(media: u32) -> (String, u64) {
    let bsd = ioreg::property(media, "BSD Name").as_ref().and_then(Value::as_str).unwrap_or_default().to_string();
    (bsd, ioreg::property(media, "Size").as_ref().and_then(Value::as_u64).unwrap_or(0))
}

/// A driver's device as `IOKit` describes it: the device is the driver's parent, the whole disk
/// its child. None for a driver with no device above it.
fn describe(driver: u32) -> Option<BlockDevice> {
    let parent = parent(driver)?;
    let protocol = ioreg::property(parent, "Protocol Characteristics");
    let characteristics = ioreg::property(parent, "Device Characteristics");
    ioreg::release(parent);
    let interconnect = text(&protocol, "Physical Interconnect");
    let mut device = BlockDevice {
        name: text(&characteristics, "Product Name"),
        kind: device_kind(&interconnect, &text(&protocol, "Physical Interconnect Location")),
        interconnect,
        ..Default::default()
    };
    ioreg::for_each_child(driver, "IOService", |media| {
        if device.bsd.is_empty() && is_whole_disk(media) {
            (device.bsd, device.size) = media_identity(media);
        }
    });
    Some(device)
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
    fn IORegistryEntryGetParentEntry(entry: u32, plane: *const std::ffi::c_char, parent: *mut u32) -> i32;
    fn IOObjectConformsTo(object: u32, class_name: *const std::ffi::c_char) -> u32;
    fn IOBSDNameMatching(main_port: u32, options: u32, bsd_name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
}

fn registry_id(entry: u32) -> Option<u64> {
    let mut id = 0u64;
    (unsafe { IORegistryEntryGetRegistryEntryID(entry, &raw mut id) } == 0).then_some(id)
}

/// An entry's parent in the service plane, released by the caller.
fn parent(entry: u32) -> Option<u32> {
    let plane = cf::cstr("IOService");
    let mut out = 0u32;
    (unsafe { IORegistryEntryGetParentEntry(entry, plane.as_ptr(), &raw mut out) } == 0 && out != 0).then_some(out)
}

fn conforms(entry: u32, class: &str) -> bool {
    let c = cf::cstr(class);
    unsafe { IOObjectConformsTo(entry, c.as_ptr()) != 0 }
}

/// The registry entry of a BSD device ("disk3s1s1"), released by the caller.
fn bsd_entry(name: &str) -> Option<u32> {
    let c = cf::cstr(name);
    crate::sys::ioreg::first_match(unsafe { IOBSDNameMatching(crate::sys::kIOMainPortDefault, 0, c.as_ptr()) }.cast())
}

/// From the startup volume's device up through APFS's container and the partition it sits on
/// to the drive: the block device's driver and the device itself, each released by the caller.
fn startup_chain() -> Option<(u32, u32)> {
    let mut entry = bsd_entry(&bsd_name("/")?)?;
    let mut driver = None;
    for _ in 0..16 {
        if conforms(entry, "IOBlockStorageDevice") {
            return if let Some(d) = driver { Some((d, entry)) } else {
                ioreg::release(entry);
                None
            };
        }
        let up = parent(entry);
        if conforms(entry, "IOBlockStorageDriver") {
            if let Some(old) = driver.replace(entry) {
                ioreg::release(old);
            }
        } else {
            ioreg::release(entry);
        }
        let Some(next) = up else {
            if let Some(d) = driver {
                ioreg::release(d);
            }
            return None;
        };
        entry = next;
    }
    ioreg::release(entry);
    if let Some(d) = driver {
        ioreg::release(d);
    }
    None
}

/// The registry IDs of the driver of the drive the Mac starts from, and of the drive itself.
fn startup_ids() -> (Option<u64>, Option<u64>) {
    let Some((driver, device)) = startup_chain() else { return (None, None) };
    let ids = (registry_id(driver), registry_id(device));
    ioreg::release(driver);
    ioreg::release(device);
    ids
}

/// When the Mac started, from `kern.boottime`.
pub fn boot_time() -> Date {
    let mut tv: libc::timeval = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::timeval>();
    let mut mib = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    let ok = unsafe { libc::sysctl(mib.as_mut_ptr(), 2, (&raw mut tv).cast(), &raw mut size, std::ptr::null_mut(), 0) } == 0;
    if ok { tv.tv_sec as f64 + f64::from(tv.tv_usec) / 1e6 } else { DISTANT_PAST }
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
    static kCFURLVolumeIsEncryptedKey: CFTypeRef;
}

fn resource(url: CFTypeRef, key: CFTypeRef) -> Option<Value> {
    let mut out: CFTypeRef = std::ptr::null();
    unsafe {
        if CFURLCopyResourcePropertyForKey(url, key, &raw mut out, std::ptr::null_mut()) == 0 {
            return None;
        }
        cf::Owned::new(out).map(|o| o.value())
    }
}

/// Every mounted volume a person would see in Finder, the startup disk first.
pub fn read_volumes() -> Vec<VolumeInfo> {
    volumes(true).into_iter().map(|(_, v)| v).collect()
}

/// Every volume a person would see, with its mount point, the startup disk first. Without
/// `purgeable`, what macOS could purge is not asked, and `available` is the free space alone.
fn volumes(purgeable: bool) -> Vec<(String, VolumeInfo)> {
    let mut result = Vec::new();
    unsafe {
        let mut mounts: *mut libc::statfs = std::ptr::null_mut();
        let n = libc::getmntinfo(&raw mut mounts, libc::MNT_NOWAIT);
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
            let free = resource(url.0, kCFURLVolumeAvailableCapacityKey).and_then(|v| v.as_u64()).unwrap_or(0);
            let important = if purgeable { resource(url.0, kCFURLVolumeAvailableCapacityForImportantUsageKey).and_then(|v| v.as_i64()).unwrap_or(0) } else { 0 };
            let available = if important > 0 { important as u64 } else { free };
            let said = |key| match resource(url.0, key) {
                Some(Value::Bool(b)) => Some(b),
                _ => None,
            };
            let flag = |key| said(key) == Some(true);
            let last = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("/").to_string();
            result.push((path.clone(), VolumeInfo {
                name: resource(url.0, kCFURLVolumeNameKey).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or(last),
                total,
                available: available.min(total),
                free: free.min(available).min(total),
                is_boot: path == "/",
                internal: flag(kCFURLVolumeIsInternalKey),
                ejectable: flag(kCFURLVolumeIsEjectableKey),
                // The kernel's mount flag: CoreFoundation calls the sealed system volume writable.
                read_only: m.f_flags & libc::MNT_RDONLY as u32 != 0,
                file_system: resource(url.0, kCFURLVolumeLocalizedFormatDescriptionKey)
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                mount_point: path.clone(),
                encrypted: said(kCFURLVolumeIsEncryptedKey),
            }));
        }
    }
    result.sort_by(|(_, a), (_, b)| (!a.is_boot, &a.name).cmp(&(!b.is_boot, &b.name)));
    result
}

/// The space one volume takes, by itself, within the container it shares (`ATTR_VOL_SPACEUSED`,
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
    let ok = unsafe { libc::getattrlist(c.as_ptr(), (&raw mut list).cast(), (&raw mut reply).cast(), size, 0) } == 0;
    let used = reply.used;
    (ok && reply.length as usize >= size && used >= 0).then_some(used as u64)
}

/// The device a path's volume is mounted from, its BSD name ("disk3s5").
fn bsd_name(path: &str) -> Option<String> {
    let c = cf::cstr(path);
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &raw mut fs) } != 0 {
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

/// The drive the Mac starts from: its model, how it connects and its size. Found by
/// following the startup volume down to its block device; failing that, the first internal one
/// that holds media, so a card reader is never taken for it.
pub fn read_drive() -> Option<DriveInfo> {
    if let Some((driver, device)) = startup_chain() {
        let drive = drive_info(device, driver);
        ioreg::release(driver);
        ioreg::release(device);
        if drive.is_some() {
            return drive;
        }
    }
    let mut candidates = Vec::new();
    ioreg::for_each("IOBlockStorageDevice", |device| {
        ioreg::for_each_child(device, "IOService", |driver| {
            candidates.extend(drive_info(device, driver));
        });
    });
    pick_drive(candidates)
}

/// Of every drive, the one to call the Mac's own when the startup volume can't be followed down:
/// the first internal one that holds media, else the first that does. One with no media (a card
/// reader with no card in) is never it, nor is a disk image.
pub fn pick_drive(candidates: Vec<DriveInfo>) -> Option<DriveInfo> {
    let usable = |d: &DriveInfo| d.size > 0 && d.interconnect != "Virtual Interface";
    let first_internal = candidates.iter().position(|d| usable(d) && d.internal);
    let index = first_internal.or_else(|| candidates.iter().position(usable))?;
    candidates.into_iter().nth(index)
}

/// A drive as `IOKit` describes its device and the whole disk under its driver.
fn drive_info(device: u32, driver: u32) -> Option<DriveInfo> {
    let protocol = ioreg::property(device, "Protocol Characteristics");
    let characteristics = ioreg::property(device, "Device Characteristics");
    let model = text(&characteristics, "Product Name");
    if model.is_empty() {
        return None;
    }
    let unmap = |entry| ioreg::property(entry, "IOStorageFeatures").as_ref().and_then(|f| f.get("Unmap")).and_then(Value::as_bool);
    // Said on the device itself, or on its whole-disk media.
    let mut drive = DriveInfo {
        model,
        interconnect: text(&protocol, "Physical Interconnect"),
        internal: text(&protocol, "Physical Interconnect Location") == "Internal",
        solid_state: text(&characteristics, "Medium Type") == "Solid State",
        trim: unmap(device),
        ..Default::default()
    };
    ioreg::for_each_child(driver, "IOService", |media| {
        if drive.size == 0 && is_whole_disk(media) {
            (drive.bsd, drive.size) = media_identity(media);
            drive.trim = drive.trim.or(unmap(media));
        }
    });
    Some(drive)
}
