//! The Disk page's readings, from made-up counts: the arithmetic, the per-drive bookkeeping
//! (drives coming and going, a counter that starts again, disk images left out, several drives
//! summed), free space and the SSD's health log. The real Mac is read in `smoke.rs`.

use velm_core::cf::{self, Value};
use velm_core::disk::{self, add_purgeable, device_kind, pick_drive, DiskSampler};
use velm_core::models::{BlockDevice, DeviceKind, DriveInfo, IoCounters, IoRates, StartupLayout, VolumeInfo};
use velm_core::nvme::DriveHealth;
use velm_core::processes::counter_rate;

#[test]
fn disk_counts_give_rates_latency_and_queue_and_add_without_wrapping() {
    let before = IoCounters { bytes_read: 1_000, reads: 10, read_ns: 5_000_000, writes: 4, bytes_written: 8_192, write_ns: 400_000, ..Default::default() };
    let after = IoCounters { bytes_read: 41_960, reads: 20, read_ns: 6_000_000, writes: 4, bytes_written: 8_192, write_ns: 400_000, ..Default::default() };
    let change = after.since(&before).unwrap();
    assert_eq!((change.bytes_read, change.reads, change.read_ns), (40_960, 10, 1_000_000));
    let r = IoRates::over(&change, 2.0);
    assert_eq!((r.read_bytes, r.reads), (20_480.0, 5.0));
    assert!((r.read_latency().unwrap() - 100e-6).abs() < 1e-12 && (r.read_queue - 0.0005).abs() < 1e-12);
    assert_eq!(r.write_latency(), None);
    assert_eq!(before.since(&after), None, "a count that went back is a device reset");
    // 10 reads of 100 µs and 30 writes of 20 µs: 40 µs each, not an average of the two averages.
    let d = IoCounters { reads: 10, read_ns: 1_000_000, writes: 30, write_ns: 600_000, ..Default::default() };
    assert!((IoRates::over(&d, 1.0).latency().unwrap() - 40e-6).abs() < 1e-12 && IoRates::default().latency().is_none());
    let mut total = IoCounters { bytes_read: u64::MAX - 1, reads: 3, read_errors: 1, write_retries: 2, ..Default::default() };
    total.add(&IoCounters { bytes_read: 5, reads: 4, write_errors: 2, ..Default::default() });
    assert_eq!((total.bytes_read, total.reads, total.errors(), total.retries()), (u64::MAX, 7, 3, 2));
    for (interconnect, location, kind) in [("Virtual Interface", "File", DeviceKind::Image), ("Apple Fabric", "Internal", DeviceKind::Internal), ("Secure Digital", "Internal", DeviceKind::Internal), ("USB", "External", DeviceKind::External), ("Thunderbolt", "External", DeviceKind::External)] {
        assert_eq!(device_kind(interconnect, location), kind);
    }
    assert_eq!((counter_rate(4096, 1 << 40, 1.0), counter_rate(1 << 20, 0, 2.0), counter_rate(1 << 20, 0, 0.0)), (0.0, 524_288.0, 0.0));
}

#[test]
fn the_drivers_statistics_are_read_by_their_own_names() {
    let stats: cf::Dict = [
        ("Bytes (Read)", 894_189_899_776i64), ("Bytes (Write)", 1_450_950_320_128), ("Operations (Read)", 31_470_037), ("Operations (Write)", 70_325_660),
        ("Total Time (Read)", 4_917_454_563_950), ("Total Time (Write)", 4_576_141_144_012), ("Errors (Read)", 1), ("Errors (Write)", 2),
        ("Retries (Read)", 3), ("Retries (Write)", 4), ("Latency Time (Read)", 99), // always 0 on macOS, never read as a request time
    ]
    .into_iter()
    .map(|(k, n)| (k.to_string(), Value::Int(n)))
    .collect();
    assert_eq!(
        disk::counters(&Value::Dict(stats)),
        IoCounters {
            bytes_read: 894_189_899_776, bytes_written: 1_450_950_320_128, reads: 31_470_037, writes: 70_325_660, read_ns: 4_917_454_563_950,
            write_ns: 4_576_141_144_012, read_errors: 1, write_errors: 2, read_retries: 3, write_retries: 4,
        }
    );
}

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
fn rates_are_the_change_over_the_time_each_read_covered_and_the_session_its_sum() {
    let mut s = DiskSampler::default();
    let t = s.tally(&[(SSD, io(1 << 30, 1 << 30))], 100.0, device);
    assert!(t.rates.is_none() && t.session == IoCounters::default() && t.devices[0].counters == io(1 << 30, 1 << 30) && t.devices[0].rates.is_none());
    let t = s.tally(&[(SSD, io((1 << 30) + 8192, (1 << 30) + 409_600))], 102.0, device);
    let r = t.rates.unwrap();
    assert_eq!(((r.read_bytes, r.write_bytes, r.reads, r.writes), (t.session.bytes_read, t.session.bytes_written)), ((4096.0, 204_800.0, 1.0, 50.0), (8192, 409_600)));
    let t = s.tally(&[(SSD, io((1 << 30) + 16_384, (1 << 30) + 409_600))], 103.0, device);
    assert_eq!((t.session.bytes_read, t.rates.unwrap().write_bytes), (16_384, 0.0));

    // A read that came 250 ms late divides by the time it really covered.
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    assert_eq!(s.tally(&[(SSD, io(1_280_000, 0))], 101.25, device).rates.unwrap().read_bytes, 1_024_000.0);
    assert_eq!(s.tally(&[(SSD, io(2_048_000, 0))], 102.0, device).rates.unwrap().read_bytes, 1_024_000.0);

    // A clock set back gives no rate but keeps the bytes.
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    for (at, read, bytes) in [(100.0, 4096, 4096), (50.0, 8192, 8192)] {
        let t = s.tally(&[(SSD, io(read, 0))], at, device);
        assert_eq!((t.rates, t.session.bytes_read), (None, bytes));
    }
    assert_eq!(s.tally(&[(SSD, io(12_288, 0))], 51.0, device).rates.unwrap().read_bytes, 4096.0);
}

#[test]
fn a_counter_that_starts_again_costs_one_interval_not_a_spike() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(1 << 30, 0))], 100.0, device);
    let t = s.tally(&[(SSD, io(4096, 0))], 101.0, device);
    assert!(t.rates.is_none() && t.session == IoCounters::default() && t.devices[0].counters == io(4096, 0));
    let t = s.tally(&[(SSD, io(12_288, 0))], 102.0, device);
    assert_eq!((t.rates.unwrap().read_bytes, t.session.bytes_read), (8192.0, 8192));
    // One count going back (only the errors) is a reset of the whole device.
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, IoCounters { read_errors: 3, ..io(0, 0) })], 100.0, device);
    let t = s.tally(&[(SSD, io(1 << 20, 0))], 101.0, device);
    assert!(t.rates.is_none() && t.session == IoCounters::default());
}

#[test]
fn images_drives_coming_and_going_and_unlisted_drivers_are_handled() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0)), (IMAGE, io(0, 0))], 100.0, device);
    let t = s.tally(&[(SSD, io(1_052_672, 0)), (IMAGE, io(1 << 20, 0))], 101.0, device);
    assert_eq!((t.rates.unwrap().read_bytes, t.session.bytes_read), (1_052_672.0, 1_052_672));
    assert_eq!(t.devices.iter().find(|d| d.kind == DeviceKind::Image).unwrap().rates.unwrap().read_bytes, f64::from(1 << 20));
    assert_eq!(t.devices.last().unwrap().kind, DeviceKind::Image, "listed after the drives");
    let mut s = DiskSampler::default();
    s.tally(&[(IMAGE, io(0, 0))], 100.0, device);
    let t = s.tally(&[(IMAGE, io(1 << 20, 0))], 101.0, device);
    assert!(t.rates.is_none() && t.session == IoCounters::default());

    // A stick that has read 30 GB elsewhere brings no history; each device is timed from its own last reading.
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, io(0, 0))], 100.0, device);
    s.tally(&[(SSD, io(4096, 0))], 101.0, device);
    let t = s.tally(&[(SSD, io(8192, 0)), (STICK, io(30 << 30, 0))], 102.0, device);
    assert_eq!((t.rates.unwrap().read_bytes, t.session.bytes_read), (4096.0, 8192));
    assert!(t.devices.iter().find(|d| d.bsd == "disk9").unwrap().rates.is_none());
    let t = s.tally(&[(SSD, io(8192, 0)), (STICK, io((30 << 30) + 65_536, 0))], 103.0, device);
    assert_eq!((t.rates.unwrap().read_bytes, t.session.bytes_read), (65_536.0, 8192 + 65_536));
    // Taken out, it keeps what it did in the session; plugged in again it starts afresh.
    let t = s.tally(&[(SSD, io(8192, 0)), (STICK, io((30 << 30) + 65_536, 1 << 30))], 104.0, device);
    let t2 = s.tally(&[(SSD, io(8192, 0))], 105.0, device);
    assert_eq!((t.session.bytes_written, t2.session.bytes_written, t2.devices.len(), t2.rates.unwrap().write_bytes), (1 << 30, 1 << 30, 1, 0.0));
    assert!(s.tally(&[(SSD, io(8192, 0)), (STICK, io(0, 1 << 30))], 106.0, device).devices.iter().find(|d| d.bsd == "disk9").unwrap().rates.is_none());

    // The startup drive is marked and first; a reader with no card and an undescribable driver are left out.
    let mut s = DiskSampler::default();
    s.startup_driver = Some(STICK);
    let t = s.tally(&[(SSD, io(1, 0)), (IMAGE, io(1, 0)), (STICK, io(1, 0)), (77, io(1 << 30, 0))], 100.0, device);
    assert_eq!(t.devices.iter().map(|d| (d.bsd.as_str(), d.startup)).collect::<Vec<_>>(), [("disk9", true), ("disk0", false), ("disk4", false)]);
    let empty = |_| Some(BlockDevice { name: "Built In SDXC Reader".into(), ..Default::default() });
    assert!(DiskSampler::default().tally(&[(9, IoCounters::default())], 100.0, empty).devices.is_empty());
}

#[test]
fn several_drives_add_up_and_their_latency_weighs_every_request() {
    let mut s = DiskSampler::default();
    s.tally(&[(SSD, IoCounters::default()), (STICK, IoCounters::default())], 100.0, device);
    let ssd = IoCounters { reads: 90, read_ns: 90 * 50_000, bytes_read: 90 * 4096, ..Default::default() };
    let stick = IoCounters { reads: 10, read_ns: 10 * 2_000_000, bytes_read: 10 * 65_536, ..Default::default() };
    let r = s.tally(&[(SSD, ssd), (STICK, stick)], 101.0, device).rates.unwrap();
    assert_eq!((r.reads, r.read_bytes), (100.0, f64::from(90 * 4096 + 10 * 65_536)));
    assert!((r.read_latency().unwrap() - 245e-6).abs() < 1e-12 && (r.read_queue - 0.0245).abs() < 1e-12);
    let errors = IoCounters { write_errors: 2, read_retries: 5, ..ssd };
    let t = s.tally(&[(SSD, errors), (STICK, stick)], 102.0, device);
    assert_eq!((t.session.errors(), t.session.retries(), t.session.read_ns), (2, 5, 90 * 50_000 + 10 * 2_000_000));
}

#[test]
fn free_space_adds_the_last_purgeable_answer_and_the_fallback_drive_is_never_an_empty_reader_or_an_image() {
    let volume = |path: &str, total: u64, free: u64| (path.to_string(), VolumeInfo { name: path.into(), total, free, available: free, mount_point: path.into(), ..Default::default() });
    let mut volumes = vec![volume("/", 1000, 700), volume("/Volumes/Backup", 500, 100), volume("/Volumes/New", 300, 50)];
    add_purgeable(&mut volumes, &[("/".into(), 25), ("/Volumes/Backup".into(), 450)]);
    assert_eq!((volumes.iter().map(|(_, v)| v.available).collect::<Vec<_>>(), (volumes[0].1.purgeable(), volumes[2].1.purgeable())), (vec![725, 500, 50], (25, 0)));

    let drive = |model: &str, internal: bool, size: u64, interconnect: &str| DriveInfo { model: model.into(), internal, size, interconnect: interconnect.into(), ..Default::default() };
    let reader = drive("Built In SDXC Reader", true, 0, "Secure Digital");
    let image = drive("Disk Image", false, 400 << 20, "Virtual Interface");
    let stick = drive("USB stick", false, 64 << 30, "USB");
    let ssd = drive("APPLE SSD AP1024Z", true, 1_000_555_581_440, "Apple Fabric");
    assert_eq!(pick_drive(vec![reader.clone(), image.clone(), stick.clone(), ssd.clone()]).unwrap().model, ssd.model);
    assert_eq!(pick_drive(vec![reader.clone(), image.clone(), stick.clone()]).unwrap().model, stick.model);
    assert_eq!((pick_drive(vec![reader, image]), pick_drive(Vec::new())), (None, None));
}

#[test]
fn every_field_of_the_health_log_comes_from_its_own_offset() {
    // Each field a value no other has, so a field read from its neighbour's place fails.
    let mut log = vec![0u8; 512];
    log[0] = 0b0001_0010; // too hot, backup failed
    log[1..3].copy_from_slice(&318u16.to_le_bytes());
    log[3..6].copy_from_slice(&[97, 10, 4]);
    for (at, v) in [(32, 1_001u128), (48, 2_002), (64, 3_003), (80, 4_004), (96, 5_005), (112, 6_006), (128, 7_007), (144, 8_008), (160, 9_009), (176, 10_010)] {
        log[at..at + 16].copy_from_slice(&v.to_le_bytes());
    }
    log[192..196].copy_from_slice(&11u32.to_le_bytes());
    log[196..200].copy_from_slice(&12u32.to_le_bytes());
    let h = DriveHealth::parse(&log).unwrap();
    assert_eq!((h.critical_warning, h.available_spare, h.spare_threshold, h.percent_used), (0b0001_0010, 97, 10, 4));
    assert!((h.temperature.unwrap() - 44.85).abs() < 1e-9);
    assert_eq!((h.bytes_read, h.bytes_written, h.power_cycles, h.power_on_hours, h.unsafe_shutdowns, h.media_errors), (1_001 * 512_000, 2_002 * 512_000, 6_006, 7_007, 8_008, 9_009));
    assert_eq!((h.warning_minutes, h.critical_minutes, h.warnings()), (11, 12, vec!["too hot", "cache backup failed"]));
    log[0] = 0b0000_1101;
    log[1..3].copy_from_slice(&0u16.to_le_bytes());
    let h = DriveHealth::parse(&log).unwrap();
    assert_eq!((h.warnings(), h.temperature), (vec!["running out of spare space", "reliability degraded", "read-only"], None));
    assert!(DriveHealth::parse(&[0u8; 199]).is_none() && DriveHealth::parse(&[0u8; 200]).is_some());
    let mut huge = vec![0u8; 512];
    huge[48..64].copy_from_slice(&u128::MAX.to_le_bytes());
    assert_eq!(DriveHealth::parse(&huge).unwrap().bytes_written, u128::MAX);
}

#[test]
fn the_startup_layout_names_what_no_mounted_volume_does_and_property_lists_are_read() {
    let layout = StartupLayout { system: 20, data: 100, swap: 5, encrypted: true };
    assert_eq!((layout.support(500, 300), layout.support(500, 490), layout.support(100, 0)), (75, 0, 0));
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Name</key><string>disk3</string><key>Size</key><integer>994662584320</integer><key>Stores</key><array><dict><key>On</key><true/></dict></array></dict></plist>"#;
    let Some(Value::Dict(d)) = cf::plist_from_bytes(xml) else { panic!("a dictionary") };
    assert_eq!((d.get("Name"), d.get("Size")), (Some(&Value::Str("disk3".into())), Some(&Value::Int(994_662_584_320))));
    assert!(matches!(d.get("Stores"), Some(Value::Array(a)) if a.len() == 1) && cf::plist_from_bytes(b"not a plist").is_none());
}
