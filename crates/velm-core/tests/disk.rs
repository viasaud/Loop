//! The Disk page's readings. First the arithmetic and the per-drive bookkeeping, fed made-up
//! counts so every case is pinned to the byte: drives coming and going, a counter that starts
//! again, disk images left out, several drives summed. Then the readings on this Mac checked
//! against macOS's own tools (`ioreg`, `diskutil`, `df`), each asked before and after Velm so a
//! figure that moves while the test runs must land between the two. Nothing here loads the Mac.

use std::time::Duration;
use velm_core::cf::{self, Value};
use velm_core::disk::{self, add_purgeable, device_kind, pick_drive, DiskSampler};
use velm_core::nvme::DriveHealth;
use velm_core::processes::counter_rate;
use velm_core::sys;
use velm_core::models::{BlockDevice, DeviceKind, DriveInfo, IoCounters, IoRates, VolumeInfo};

// MARK: - Arithmetic

#[test]
fn disk_counts_give_rates_latency_and_queue() {
    let before = IoCounters { bytes_read: 1_000, reads: 10, read_ns: 5_000_000, writes: 4, bytes_written: 8_192, write_ns: 400_000, ..Default::default() };
    let after = IoCounters { bytes_read: 41_960, reads: 20, read_ns: 6_000_000, writes: 4, bytes_written: 8_192, write_ns: 400_000, ..Default::default() };
    let change = after.since(&before).unwrap();
    assert_eq!((change.bytes_read, change.reads, change.read_ns), (40_960, 10, 1_000_000));
    let r = IoRates::over(&change, 2.0);
    assert_eq!((r.read_bytes, r.reads), (20_480.0, 5.0));
    // 1 ms of request time over 10 requests: 100 µs each; over 2 s, 0.0005 waiting on average.
    assert!((r.read_latency().unwrap() - 100e-6).abs() < 1e-12);
    assert!((r.read_queue - 0.0005).abs() < 1e-12);
    assert_eq!(r.write_latency(), None);
    // A count that went back is a device reset, not a huge interval.
    assert_eq!(before.since(&after), None);
}

#[test]
fn both_directions_take_the_time_of_every_request() {
    // 10 reads of 100 µs and 30 writes of 20 µs: 1.6 ms over 40 requests, 40 µs each, not the
    // 60 µs an average of the two averages would say.
    let d = IoCounters { reads: 10, read_ns: 1_000_000, writes: 30, write_ns: 600_000, ..Default::default() };
    let r = IoRates::over(&d, 1.0);
    assert!((r.latency().unwrap() - 40e-6).abs() < 1e-12);
    assert_eq!(IoRates::default().latency(), None);
}

#[test]
fn counts_add_without_wrapping() {
    let mut total = IoCounters { bytes_read: u64::MAX - 1, reads: 3, read_errors: 1, write_retries: 2, ..Default::default() };
    total.add(&IoCounters { bytes_read: 5, reads: 4, write_errors: 2, ..Default::default() });
    assert_eq!((total.bytes_read, total.reads), (u64::MAX, 7));
    assert_eq!((total.errors(), total.retries()), (3, 2));
}

#[test]
fn disk_images_are_told_from_drives() {
    assert_eq!(device_kind("Virtual Interface", "File"), DeviceKind::Image);
    assert_eq!(device_kind("Apple Fabric", "Internal"), DeviceKind::Internal);
    assert_eq!(device_kind("Secure Digital", "Internal"), DeviceKind::Internal);
    assert_eq!(device_kind("USB", "External"), DeviceKind::External);
    assert_eq!(device_kind("Thunderbolt", "External"), DeviceKind::External);
}

#[test]
fn the_drivers_statistics_are_read_by_their_own_names() {
    let mut stats = cf::Dict::new();
    for (key, n) in [
        ("Bytes (Read)", 894_189_899_776i64),
        ("Bytes (Write)", 1_450_950_320_128),
        ("Operations (Read)", 31_470_037),
        ("Operations (Write)", 70_325_660),
        ("Total Time (Read)", 4_917_454_563_950),
        ("Total Time (Write)", 4_576_141_144_012),
        ("Errors (Read)", 1),
        ("Errors (Write)", 2),
        ("Retries (Read)", 3),
        ("Retries (Write)", 4),
        // Always 0 on macOS: not the time a request took, and never read as one.
        ("Latency Time (Read)", 99),
    ] {
        stats.insert(key.to_string(), Value::Int(n));
    }
    let c = disk::counters(&Value::Dict(stats));
    assert_eq!(
        c,
        IoCounters {
            bytes_read: 894_189_899_776,
            bytes_written: 1_450_950_320_128,
            reads: 31_470_037,
            writes: 70_325_660,
            read_ns: 4_917_454_563_950,
            write_ns: 4_576_141_144_012,
            read_errors: 1,
            write_errors: 2,
            read_retries: 3,
            write_retries: 4,
        }
    );
}

// MARK: - Bookkeeping

const SSD: u64 = 1;
const STICK: u64 = 2;
const IMAGE: u64 = 3;

fn device(id: u64) -> Option<BlockDevice> {
    let (name, bsd, kind) = match id {
        SSD => ("APPLE SSD", "disk0", DeviceKind::Internal),
        STICK => ("USB stick", "disk9", DeviceKind::External),
        IMAGE => ("Disk Image", "disk4", DeviceKind::Image),
        _ => return None,
    };
    Some(BlockDevice { name: name.into(), bsd: bsd.into(), kind, size: 1 << 30, ..Default::default() })
}

fn io(read: u64, written: u64) -> IoCounters {
    IoCounters { bytes_read: read, bytes_written: written, reads: read / 4096, writes: written / 4096, read_ns: read, write_ns: written, ..Default::default() }
}

#[test]
fn a_first_reading_is_only_where_each_device_starts() {
    let mut s = DiskSampler::default();
    let t = s.tally(&[(SSD, io(800 << 30, 1 << 40))], 100.0, device);
    assert_eq!(t.rates, None);
    assert_eq!(t.session, IoCounters::default());
    assert_eq!(t.devices.len(), 1);
    assert_eq!(t.devices[0].counters, io(800 << 30, 1 << 40));
    assert_eq!(t.devices[0].rates, None);
}

#[test]
fn rates_are_the_change_over_the_time_between_reads_and_the_session_its_sum() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(1 << 30, 1 << 30))], 100.0, device);
    let t = s.tally(&[(SSD, io((1 << 30) + 8192, (1 << 30) + 409_600))], 102.0, device);
    let r = t.rates.unwrap();
    assert_eq!((r.read_bytes, r.write_bytes), (4096.0, 204_800.0));
    assert_eq!((r.reads, r.writes), (1.0, 50.0));
    assert_eq!((t.session.bytes_read, t.session.bytes_written), (8192, 409_600));
    let t = s.tally(&[(SSD, io((1 << 30) + 16_384, (1 << 30) + 409_600))], 103.0, device);
    assert_eq!((t.session.bytes_read, t.session.bytes_written), (16_384, 409_600));
    assert_eq!(t.rates.unwrap().write_bytes, 0.0);
}

#[test]
fn a_read_that_came_late_divides_by_the_time_it_really_covered() {
    // The sampler's passes are a second apart, but this pass spent 250 ms on other readings
    // before reaching the counts: 1.25 s of I/O, not 1.
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    let t = s.tally(&[(SSD, io(1_280_000, 0))], 101.25, device);
    assert_eq!(t.rates.unwrap().read_bytes, 1_024_000.0);
    // Then a prompt one, 0.75 s later.
    let t = s.tally(&[(SSD, io(1_280_000 + 768_000, 0))], 102.0, device);
    assert_eq!(t.rates.unwrap().read_bytes, 1_024_000.0);
}

#[test]
fn each_device_is_timed_from_its_own_last_reading() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    s.tally(&[(SSD, io(0, 0)), (STICK, io(0, 0))], 101.0, device);
    let t = s.tally(&[(SSD, io(4096, 0)), (STICK, io(4096, 0))], 103.0, device);
    // The SSD's last reading was 2 s ago, the stick's too; both cover 2 s.
    for d in &t.devices {
        assert_eq!(d.rates.unwrap().read_bytes, 2048.0, "{}", d.bsd);
    }
}

#[test]
fn a_clock_set_back_gives_no_rate_but_keeps_the_bytes() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    let t = s.tally(&[(SSD, io(4096, 0))], 100.0, device);
    assert_eq!(t.rates, None);
    assert_eq!(t.session.bytes_read, 4096);
    let t = s.tally(&[(SSD, io(8192, 0))], 50.0, device);
    assert_eq!(t.rates, None);
    assert_eq!(t.session.bytes_read, 8192);
    // And from the new time on, rates again.
    let t = s.tally(&[(SSD, io(12_288, 0))], 51.0, device);
    assert_eq!(t.rates.unwrap().read_bytes, 4096.0);
}

#[test]
fn a_disk_image_is_listed_but_never_counted() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0)), (IMAGE, io(0, 0))], 100.0, device);
    // The image read 1 MB; the SSD read the same 1 MB of its file, and a little more.
    let t = s.tally(&[(SSD, io(1_052_672, 0)), (IMAGE, io(1 << 20, 0))], 101.0, device);
    assert_eq!(t.rates.unwrap().read_bytes, 1_052_672.0);
    assert_eq!(t.session.bytes_read, 1_052_672);
    let image = t.devices.iter().find(|d| d.kind == DeviceKind::Image).unwrap();
    assert_eq!(image.rates.unwrap().read_bytes, f64::from(1 << 20));
    // Listed after the drives.
    assert_eq!(t.devices.last().unwrap().kind, DeviceKind::Image);
}

#[test]
fn with_only_disk_images_the_drives_have_no_rate() {
    let mut s = DiskSampler::default();
    s.tally(&[(IMAGE, io(0, 0))], 100.0, device);
    let t = s.tally(&[(IMAGE, io(1 << 20, 0))], 101.0, device);
    assert_eq!(t.rates, None);
    assert_eq!(t.session, IoCounters::default());
}

#[test]
fn a_drive_plugged_in_brings_no_history_with_it() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    s.tally(&[(SSD, io(4096, 0))], 101.0, device);
    // A stick that has read 30 GB in its life on other Macs appears.
    let t = s.tally(&[(SSD, io(8192, 0)), (STICK, io(30 << 30, 0))], 102.0, device);
    assert_eq!(t.rates.unwrap().read_bytes, 4096.0);
    assert_eq!(t.session.bytes_read, 8192);
    assert_eq!(t.devices.iter().find(|d| d.bsd == "disk9").unwrap().rates, None);
    // From then on what it does counts.
    let t = s.tally(&[(SSD, io(8192, 0)), (STICK, io((30 << 30) + 65_536, 0))], 103.0, device);
    assert_eq!(t.rates.unwrap().read_bytes, 65_536.0);
    assert_eq!(t.session.bytes_read, 8192 + 65_536);
}

#[test]
fn a_drive_taken_out_keeps_what_it_did_in_the_session() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0)), (STICK, io(0, 0))], 100.0, device);
    s.tally(&[(SSD, io(4096, 0)), (STICK, io(0, 1 << 30))], 101.0, device);
    let t = s.tally(&[(SSD, io(4096, 0))], 102.0, device);
    assert_eq!(t.session.bytes_written, 1 << 30);
    assert_eq!(t.devices.len(), 1);
    assert_eq!(t.rates.unwrap().write_bytes, 0.0);
    // Plugged in again, it starts afresh from its counts then.
    let t = s.tally(&[(SSD, io(4096, 0)), (STICK, io(0, 1 << 30))], 103.0, device);
    assert_eq!(t.session.bytes_written, 1 << 30);
    assert_eq!(t.devices.iter().find(|d| d.bsd == "disk9").unwrap().rates, None);
}

#[test]
fn a_counter_that_starts_again_costs_one_interval_not_a_spike() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(1 << 30, 0))], 100.0, device);
    let t = s.tally(&[(SSD, io(4096, 0))], 101.0, device);
    assert_eq!(t.rates, None);
    assert_eq!(t.session, IoCounters::default());
    assert_eq!(t.devices[0].counters, io(4096, 0));
    let t = s.tally(&[(SSD, io(12_288, 0))], 102.0, device);
    assert_eq!(t.rates.unwrap().read_bytes, 8192.0);
    assert_eq!(t.session.bytes_read, 8192);
}

#[test]
fn one_count_going_back_is_a_reset_of_the_whole_device() {
    // Only the error count went back; every other count grew. The device was reset, so none of
    // its counts are this interval's.
    let mut s = DiskSampler::default();
    let before = IoCounters { read_errors: 3, ..io(0, 0) };
    s.tally(&[(SSD, before)], 100.0, device);
    let t = s.tally(&[(SSD, io(1 << 20, 0))], 101.0, device);
    assert_eq!(t.rates, None);
    assert_eq!(t.session, IoCounters::default());
}

#[test]
fn several_drives_add_up_and_their_latency_weighs_every_request() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, IoCounters::default()), (STICK, IoCounters::default())], 100.0, device);
    let ssd = IoCounters { reads: 90, read_ns: 90 * 50_000, bytes_read: 90 * 4096, ..Default::default() };
    let stick = IoCounters { reads: 10, read_ns: 10 * 2_000_000, bytes_read: 10 * 65_536, ..Default::default() };
    let t = s.tally(&[(SSD, ssd), (STICK, stick)], 101.0, device);
    let r = t.rates.unwrap();
    assert_eq!(r.reads, 100.0);
    assert_eq!(r.read_bytes, f64::from(90 * 4096 + 10 * 65_536));
    // (4.5 ms + 20 ms) over 100 requests.
    assert!((r.read_latency().unwrap() - 245e-6).abs() < 1e-12);
    assert!((r.read_queue - 0.0245).abs() < 1e-12);
    // The session holds every count, errors and retries included.
    let mut errors = ssd;
    errors.write_errors = 2;
    errors.read_retries = 5;
    let t = s.tally(&[(SSD, errors), (STICK, stick)], 102.0, device);
    assert_eq!((t.session.errors(), t.session.retries()), (2, 5));
    assert_eq!(t.session.read_ns, 90 * 50_000 + 10 * 2_000_000);
}

#[test]
fn the_startup_drive_is_marked_and_listed_first() {
    let mut s = DiskSampler::default();
    s.set_startup_driver(Some(STICK));
    let t = s.tally(&[(SSD, io(1, 0)), (IMAGE, io(1, 0)), (STICK, io(1, 0))], 100.0, device);
    let order: Vec<_> = t.devices.iter().map(|d| (d.bsd.as_str(), d.startup)).collect();
    assert_eq!(order, [("disk9", true), ("disk0", false), ("disk4", false)]);
}

#[test]
fn a_reader_with_no_card_in_is_not_listed() {
    let mut s = DiskSampler::default();
    let empty = |_| Some(BlockDevice { name: "Built In SDXC Reader".into(), ..Default::default() });
    assert_eq!(s.tally(&[(9, IoCounters::default())], 100.0, empty).devices, [] as [velm_core::models::BlockDevice; 0]);
}

#[test]
fn a_driver_that_cannot_be_described_is_left_out_until_it_can() {
    let mut s = DiskSampler::default();
    let t = s.tally(&[(SSD, io(0, 0)), (77, io(1 << 30, 0))], 100.0, device);
    assert_eq!(t.devices.len(), 1);
    let t = s.tally(&[(SSD, io(4096, 0)), (77, io(2 << 30, 0))], 101.0, device);
    assert_eq!(t.session.bytes_read, 4096);
}

// MARK: - Free space and the drive

fn volume(path: &str, total: u64, free: u64) -> (String, VolumeInfo) {
    (path.to_string(), VolumeInfo { name: path.into(), total, free, available: free, mount_point: path.into(), ..Default::default() })
}

#[test]
fn the_last_purgeable_answer_is_added_to_free_space_read_fresh() {
    let mut volumes = vec![volume("/", 1000, 700), volume("/Volumes/Backup", 500, 100), volume("/Volumes/New", 300, 50)];
    add_purgeable(&mut volumes, &[("/".into(), 25), ("/Volumes/Backup".into(), 450)]);
    // Finder's figure, never more than the volume; one mounted since the ask has none yet.
    assert_eq!(volumes.iter().map(|(_, v)| v.available).collect::<Vec<_>>(), [725, 500, 50]);
    assert_eq!(volumes[0].1.purgeable(), 25);
    assert_eq!(volumes[2].1.purgeable(), 0);
}

fn drive(model: &str, internal: bool, size: u64, interconnect: &str) -> DriveInfo {
    DriveInfo { model: model.into(), internal, size, interconnect: interconnect.into(), ..Default::default() }
}

#[test]
fn the_fallback_drive_is_never_an_empty_reader_or_an_image() {
    let reader = drive("Built In SDXC Reader", true, 0, "Secure Digital");
    let image = drive("Disk Image", false, 400 << 20, "Virtual Interface");
    let stick = drive("USB stick", false, 64 << 30, "USB");
    let ssd = drive("APPLE SSD AP1024Z", true, 1_000_555_581_440, "Apple Fabric");
    assert_eq!(pick_drive(vec![reader.clone(), image.clone(), stick.clone(), ssd.clone()]).unwrap().model, ssd.model);
    // With no internal drive holding media, the first that does.
    assert_eq!(pick_drive(vec![reader.clone(), image.clone(), stick.clone()]).unwrap().model, stick.model);
    assert_eq!(pick_drive(vec![reader, image]), None);
    assert_eq!(pick_drive(Vec::new()), None);
}

#[test]
fn a_counter_that_went_back_is_no_process_rate() {
    // The same process number handed to a new process: its counts are its own, smaller ones.
    assert_eq!(counter_rate(4096, 1 << 40, 1.0), 0.0);
    assert_eq!(counter_rate(1 << 20, 0, 2.0), 524_288.0);
    assert_eq!(counter_rate(1 << 20, 0, 0.0), 0.0);
}

// MARK: - The health log

#[test]
fn every_field_of_the_health_log_comes_from_its_own_offset() {
    // Each field set to a value no other has, the ones Velm leaves unread among them, so a field
    // read from its neighbour's place fails.
    let mut log = vec![0u8; 512];
    log[0] = 0b0001_0010; // too hot, backup failed
    log[1..3].copy_from_slice(&318u16.to_le_bytes());
    log[3] = 97;
    log[4] = 10;
    log[5] = 4;
    let wide = |log: &mut Vec<u8>, at: usize, v: u128| log[at..at + 16].copy_from_slice(&v.to_le_bytes());
    wide(&mut log, 32, 1_001);
    wide(&mut log, 48, 2_002);
    wide(&mut log, 64, 3_003);
    wide(&mut log, 80, 4_004);
    wide(&mut log, 96, 5_005);
    wide(&mut log, 112, 6_006);
    wide(&mut log, 128, 7_007);
    wide(&mut log, 144, 8_008);
    wide(&mut log, 160, 9_009);
    wide(&mut log, 176, 10_010);
    log[192..196].copy_from_slice(&11u32.to_le_bytes());
    log[196..200].copy_from_slice(&12u32.to_le_bytes());
    let h = DriveHealth::parse(&log).unwrap();
    assert_eq!((h.critical_warning, h.available_spare, h.spare_threshold, h.percent_used), (0b0001_0010, 97, 10, 4));
    assert!((h.temperature.unwrap() - 44.85).abs() < 1e-9);
    assert_eq!((h.bytes_read, h.bytes_written), (1_001 * 512_000, 2_002 * 512_000));
    assert_eq!((h.power_cycles, h.power_on_hours, h.unsafe_shutdowns), (6_006, 7_007, 8_008));
    assert_eq!(h.media_errors, 9_009);
    assert_eq!((h.warning_minutes, h.critical_minutes), (11, 12));
    assert_eq!(h.warnings(), vec!["too hot", "cache backup failed"]);
    // The other three warning bits, and a composite of 0 K: a drive that gives no temperature.
    log[0] = 0b0000_1101;
    log[1..3].copy_from_slice(&0u16.to_le_bytes());
    let h = DriveHealth::parse(&log).unwrap();
    assert_eq!(h.warnings(), vec!["running out of spare space", "reliability degraded", "read-only"]);
    assert_eq!(h.temperature, None);
}

#[test]
fn a_health_log_too_short_for_its_fields_is_none() {
    assert!(DriveHealth::parse(&[0u8; 199]).is_none());
    assert!(DriveHealth::parse(&[0u8; 200]).is_some());
}

#[test]
fn data_units_past_any_real_drive_do_not_overflow() {
    let mut log = vec![0u8; 512];
    log[48..64].copy_from_slice(&u128::MAX.to_le_bytes());
    assert_eq!(DriveHealth::parse(&log).unwrap().bytes_written, u128::MAX);
}

// MARK: - Against macOS's own tools

/// A system tool's property list output, read as Velm reads property lists.
fn plist(tool: &str, args: &[&str]) -> Value {
    let out = sys::run_tool(tool, args, Duration::from_secs(20)).unwrap_or_else(|| panic!("{tool} ran"));
    cf::plist_from_bytes(&out).unwrap_or_else(|| panic!("{tool} printed a property list"))
}

fn diskutil(target: &str) -> Value {
    plist("/usr/sbin/diskutil", &["info", "-plist", target])
}

fn u(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or_else(|| panic!("{key} in {v:?}"))
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_else(|| panic!("{key} in {v:?}"))
}

fn flag(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

/// The whole disk the startup volume is on, as `diskutil` follows it: through APFS's physical
/// store where there is one.
fn startup_whole_disk() -> String {
    let root = diskutil("/");
    let store = root.get("APFSPhysicalStores").and_then(Value::as_array).and_then(|s| s.first()).and_then(|s| s.get("APFSPhysicalStore")).and_then(Value::as_str);
    let part = store.unwrap_or_else(|| text(&root, "ParentWholeDisk")).to_string();
    text(&diskutil(&part), "ParentWholeDisk").to_string()
}

#[test]
fn the_startup_drive_is_the_one_diskutil_names() {
    let whole = startup_whole_disk();
    let info = diskutil(&whole);
    let drive = disk::read_drive().expect("a startup drive");
    assert_eq!(drive.bsd, whole);
    assert_eq!(drive.model, text(&info, "MediaName").trim());
    assert_eq!(drive.size, u(&info, "Size"));
    assert_eq!(Some(drive.internal), flag(&info, "Internal"));
    assert_eq!(Some(drive.solid_state), flag(&info, "SolidState"));
}

#[test]
fn the_startup_volume_reads_as_diskutil_says() {
    let info = diskutil("/");
    let v = disk::read_volumes().into_iter().find(|v| v.is_boot).expect("the startup volume");
    assert_eq!(v.mount_point, "/");
    assert_eq!(v.total, u(&info, "TotalSize"));
    assert!(v.file_system.to_lowercase().contains(text(&info, "FilesystemType")), "{} against {}", v.file_system, text(&info, "FilesystemType"));
    assert_eq!(v.name, text(&info, "VolumeName"));
}

#[test]
fn free_space_is_the_containers_as_diskutil_counts_it() {
    // Free space moves by the megabyte while anything writes, so Velm's must fall between two
    // of diskutil's, give or take what moved in between.
    let free = || u(&diskutil("/"), "APFSContainerFree");
    let before = free();
    let v = disk::read_volumes().into_iter().find(|v| v.is_boot).unwrap();
    let after = free();
    let slack = before.abs_diff(after) + (64 << 20);
    let (low, high) = (before.min(after).saturating_sub(slack), before.max(after) + slack);
    assert!(low <= v.free && v.free <= high, "diskutil said {before} then {after}, Velm {}", v.free);
    assert!(v.available >= v.free && v.available <= v.total);
}

#[test]
fn the_startup_layout_is_what_each_volume_takes() {
    let Some(layout) = disk::read_startup_layout() else { return };
    // The sealed system volume never changes while the Mac runs: diskutil's figure to the byte.
    if let Some(used) = diskutil("/").get("CapacityInUse").and_then(Value::as_u64) {
        assert_eq!(layout.system, used);
    }
    let data = diskutil("/System/Volumes/Data");
    assert_eq!(layout.encrypted, flag(&data, "FileVault").unwrap_or(false));
    let data_used = u(&data, "CapacityInUse");
    assert!(layout.data.abs_diff(data_used) < 256 << 20, "Data volume: diskutil {data_used}, Velm {}", layout.data);
}

/// Every driver's statistics by the BSD name of the whole disk under it, as `ioreg` prints them.
fn ioreg_counts() -> Vec<(String, IoCounters)> {
    let drivers = plist("/usr/sbin/ioreg", &["-r", "-c", "IOBlockStorageDriver", "-d", "2", "-a", "-l"]);
    let mut out = Vec::new();
    for d in drivers.as_array().expect("a list of drivers") {
        let children = d.get("IORegistryEntryChildren").and_then(Value::as_array).unwrap_or(&[]);
        let Some(bsd) = children.iter().find_map(|m| m.get("BSD Name").and_then(Value::as_str)) else { continue };
        let Some(stats) = d.get("Statistics") else { continue };
        out.push((bsd.to_string(), disk::counters(stats)));
    }
    out
}

#[test]
fn every_devices_counts_are_its_drivers_own() {
    let before = ioreg_counts();
    let mut sampler = DiskSampler::default();
    let snapshot = sampler.sample(sys::now());
    let after = ioreg_counts();
    assert_ne!(snapshot.devices, [] as [velm_core::models::BlockDevice; 0]);
    let whole = startup_whole_disk();
    assert_eq!(snapshot.devices.iter().filter(|d| d.startup).map(|d| d.bsd.as_str()).collect::<Vec<_>>(), [whole.as_str()]);
    for dev in &snapshot.devices {
        let find = |list: &[(String, IoCounters)]| list.iter().find(|(b, _)| *b == dev.bsd).map_or_else(|| panic!("{} in ioreg", dev.bsd), |(_, c)| *c);
        let (a, b, v) = (find(&before), find(&after), dev.counters);
        // Each count only grows: Velm's, read between ioreg's two, must lie between them.
        for (name, lo, mid, hi) in [
            ("bytes read", a.bytes_read, v.bytes_read, b.bytes_read),
            ("bytes written", a.bytes_written, v.bytes_written, b.bytes_written),
            ("reads", a.reads, v.reads, b.reads),
            ("writes", a.writes, v.writes, b.writes),
            ("read time", a.read_ns, v.read_ns, b.read_ns),
            ("write time", a.write_ns, v.write_ns, b.write_ns),
            ("errors", a.errors(), v.errors(), b.errors()),
            ("retries", a.retries(), v.retries(), b.retries()),
        ] {
            assert!(lo <= mid && mid <= hi, "{} {name}: ioreg {lo} then {hi}, Velm {mid}", dev.bsd);
        }
        let info = diskutil(&dev.bsd);
        let kind_ok = match dev.kind {
            DeviceKind::Image => info.get("VirtualOrPhysical").and_then(Value::as_str) == Some("Virtual"),
            DeviceKind::Internal => flag(&info, "Internal") == Some(true),
            DeviceKind::External => flag(&info, "Internal") == Some(false),
        };
        assert!(kind_ok, "{} is not {:?}", dev.bsd, dev.kind);
    }
}

#[test]
fn a_second_reading_is_each_drives_change_over_the_time_between_reads() {
    let mut sampler = DiskSampler::default();
    let first = sampler.sample(sys::now());
    std::thread::sleep(Duration::from_secs(1));
    let second = sampler.sample(sys::now());
    let rates = second.rates.expect("rates after two readings");
    let seconds = second.counted_at - first.counted_at;
    assert!(seconds > 0.9 && seconds < 2.0, "{seconds} s between reads");
    // The drives' figures are the sum of each drive's change; disk images add nothing.
    let mut change = IoCounters::default();
    for dev in second.devices.iter().filter(|d| d.kind != DeviceKind::Image) {
        let then = first.devices.iter().find(|d| d.bsd == dev.bsd).expect("same drives").counters;
        change.add(&dev.counters.since(&then).expect("counts only grow"));
    }
    assert_eq!(second.session, change);
    let close = |rate: f64, count: u64| (rate * seconds - count as f64).abs() <= 1e-6 * (count as f64).max(1.0);
    assert!(close(rates.read_bytes, change.bytes_read), "{} × {seconds} against {}", rates.read_bytes, change.bytes_read);
    assert!(close(rates.write_bytes, change.bytes_written));
    assert!(close(rates.reads, change.reads) && close(rates.writes, change.writes));
    assert!(close(rates.read_queue * 1e9, change.read_ns) && close(rates.write_queue * 1e9, change.write_ns));
    assert_eq!((second.read_rate, second.write_rate), (rates.read_bytes, rates.write_bytes));
}

#[test]
fn every_volume_finder_would_show_is_listed_and_no_other() {
    // `mount` marks what Finder hides "nobrowse"; Velm lists the rest that have any size.
    let out = String::from_utf8(sys::run_tool("/sbin/mount", &[], Duration::from_secs(20)).expect("mount")).unwrap();
    let mut shown: Vec<String> = out
        .lines()
        .filter(|l| !l.contains("nobrowse"))
        .filter_map(|l| l.split(" on ").nth(1).and_then(|rest| rest.rsplit_once(" (")).map(|(path, _)| path.to_string()))
        .filter(|path| u(&diskutil(path), "TotalSize") > 0)
        .collect();
    shown.sort();
    let mut velm: Vec<String> = disk::read_volumes().into_iter().map(|v| v.mount_point).collect();
    velm.sort();
    assert_eq!(velm, shown);
}

#[test]
fn every_volume_reads_as_diskutil_says() {
    let volumes = disk::read_volumes();
    assert!(volumes[0].is_boot, "the startup disk comes first");
    for v in &volumes {
        let info = diskutil(&v.mount_point);
        assert_eq!(v.total, u(&info, "TotalSize"), "{}", v.mount_point);
        assert_eq!(v.name, text(&info, "VolumeName"), "{}", v.mount_point);
        assert_eq!(Some(v.internal), flag(&info, "Internal"), "{}", v.mount_point);
        assert_eq!(Some(v.read_only), flag(&info, "WritableVolume").map(|w| !w), "{}", v.mount_point);
        assert!(v.free <= v.available && v.available <= v.total, "{}", v.mount_point);
    }
}

#[test]
fn the_swap_volume_and_what_macos_keeps_are_diskutils_figures() {
    let Some(before) = disk::read_startup_layout() else { return };
    let vm = diskutil("/System/Volumes/VM");
    let after = disk::read_startup_layout().unwrap();
    // Swap files grow and shrink only now and then: diskutil's figure between Velm's two.
    let vm_used = u(&vm, "CapacityInUse");
    assert!(before.swap.min(after.swap) <= vm_used && vm_used <= before.swap.max(after.swap), "VM: diskutil {vm_used}, Velm {} then {}", before.swap, after.swap);

    // macOS's own share beyond the system volume: the container's used space less the System,
    // Data and VM volumes, which is Preboot, Recovery, Update and snapshots.
    let list = plist("/usr/sbin/diskutil", &["apfs", "list", "-plist"]);
    let root = text(&diskutil("/"), "DeviceIdentifier").to_string();
    let containers = list.get("Containers").and_then(Value::as_array).unwrap();
    let container = containers
        .iter()
        .find(|c| c.get("Volumes").and_then(Value::as_array).unwrap().iter().any(|v| root.starts_with(text(v, "DeviceIdentifier"))))
        .expect("the startup container");
    let by_role = |role: &str| -> u64 {
        container.get("Volumes").and_then(Value::as_array).unwrap().iter().filter(|v| v.get("Roles").and_then(Value::as_array).is_some_and(|r| r.iter().any(|x| x.as_str() == Some(role)))).map(|v| u(v, "CapacityInUse")).sum()
    };
    let boot = disk::read_volumes().into_iter().find(|v| v.is_boot).unwrap();
    let support = after.support(boot.total, boot.free);
    let named = by_role("Preboot") + by_role("Recovery") + by_role("Update");
    // What the named volumes hold, and at most what nothing names (snapshots and the
    // container's own records), give or take what was written between the reads.
    let used = u(container, "CapacityCeiling") - u(container, "CapacityFree");
    let unnamed = used - container.get("Volumes").and_then(Value::as_array).unwrap().iter().map(|v| u(v, "CapacityInUse")).sum::<u64>();
    let slack = 512 << 20;
    assert!(support + slack >= named, "macOS's share {support} below Preboot, Recovery and Update's {named}");
    assert!(support <= named + unnamed + slack, "macOS's share {support} above {named} named and {unnamed} unnamed");
    assert_eq!(by_role("System"), after.system);
}

#[test]
fn the_drive_is_the_one_system_information_describes() {
    let out = sys::run_tool("/usr/sbin/system_profiler", &["SPNVMeDataType", "-json"], Duration::from_secs(30)).expect("system_profiler");
    let json: serde_json::Value = serde_json::from_slice(&out).expect("json");
    let drive = disk::read_drive().expect("a startup drive");
    let Some(entry) = json["SPNVMeDataType"].as_array().into_iter().flatten().flat_map(|c| c["_items"].as_array().into_iter().flatten()).find(|d| d["bsd_name"].as_str() == Some(drive.bsd.as_str())) else {
        return; // Not an NVMe drive.
    };
    assert_eq!(drive.model, entry["device_model"].as_str().unwrap().trim());
    assert_eq!(drive.size, entry["size_in_bytes"].as_u64().unwrap());
    if let Some(trim) = entry["spnvme_trim_support"].as_str() {
        assert_eq!(drive.trim, Some(trim == "Yes"));
    }
    // The health log Velm reads is the startup drive's, and it is the one macOS verifies.
    let health = velm_core::nvme::read_health().expect("an NVMe drive keeps a health log");
    if entry["smart_status"].as_str() == Some("Verified") {
        assert!(health.warnings().is_empty(), "{:?}", health.warnings());
    }
}

#[test]
fn the_health_log_is_read_only_while_asked_for() {
    let mut sampler = DiskSampler::default();
    assert_eq!(sampler.sample(sys::now()).health, None);
    sampler.health_interval = Some(30.0);
    let first = sampler.sample(sys::now()).health;
    if velm_core::nvme::read_health().is_none() {
        return;
    }
    let first = first.expect("read once asked for");
    // Held between reads, then left out again once the page closes.
    assert_eq!(sampler.sample(sys::now()).health.as_ref().map(|h| h.power_cycles), Some(first.power_cycles));
    sampler.health_interval = None;
    assert_eq!(sampler.sample(sys::now()).health, None);
}

#[test]
fn no_process_reads_or_writes_at_an_impossible_rate() {
    // A counter subtracted across two different processes once read as exabytes a second.
    let mut processes = velm_core::processes::ProcessSampler::default();
    let traffic = std::collections::HashMap::new();
    processes.sample(0.0, sys::now(), &traffic);
    std::thread::sleep(Duration::from_secs(1));
    let list = processes.sample(1.0, sys::now(), &traffic).expect("a process list");
    for p in &list.processes {
        for rate in [p.disk_read_rate, p.disk_write_rate] {
            assert!((0.0..64e9).contains(&rate), "{} ({}) at {rate} bytes a second", p.name, p.pid);
        }
    }
}

#[test]
fn the_health_log_agrees_with_the_drives_own_counts() {
    let Some(h) = velm_core::nvme::read_health() else { return };
    let mut sampler = DiskSampler::default();
    let snapshot = sampler.sample(sys::now());
    let ssd = snapshot.devices.iter().find(|d| d.startup).expect("startup drive");
    // A life's data units can never be fewer than this boot's bytes (each unit is 512,000
    // bytes, rounded up by the drive).
    assert!(h.bytes_written + 512_000 >= u128::from(ssd.counters.bytes_written), "life {} < boot {}", h.bytes_written, ssd.counters.bytes_written);
    assert!(h.bytes_read + 512_000 >= u128::from(ssd.counters.bytes_read), "life {} < boot {}", h.bytes_read, ssd.counters.bytes_read);
    if let Some(t) = h.temperature {
        assert!((0.0..=100.0).contains(&t), "{t} °C");
        // Whole kelvins, so the °C figure is a kelvin count less 273.15.
        assert!(((t + 273.15) - (t + 273.15).round()).abs() < 1e-9);
    }
    assert!(h.available_spare <= 100);
}
