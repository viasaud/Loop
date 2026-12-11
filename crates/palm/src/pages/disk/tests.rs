use super::drive::{device, drives, life, trouble};
use super::*;
use crate::kit::{flow_total, Fact};
use crate::kit::load_color;
use palm_core::models::{BlockDevice, DeviceKind, IoCounters};
use palm_core::nvme::DriveHealth;

#[test]
fn latency_keeps_three_figures_in_its_unit() {
    assert_eq!(latency(3.92899e-6), "3.9 µs");
    assert_eq!(latency(39.2899e-6), "39 µs");
    assert_eq!(latency(156.3e-6), "156 µs");
    assert_eq!(latency(1.2449e-3), "1.24 ms");
    assert_eq!(latency(12.46e-3), "12.5 ms");
    assert_eq!(latency(0.4567), "457 ms");
}

/// Over the last second: 4 reads of 13 KB taking 188 µs each, 1,863 writes of 44.6 KB taking
/// 39 µs each.
fn rates() -> IoRates {
    IoRates { read_bytes: 53_248.0, write_bytes: 83_046_400.0, reads: 4.0, writes: 1863.0, read_queue: 0.000_752_498, write_queue: 0.072_601_899 }
}

fn ssd() -> BlockDevice {
    BlockDevice { name: "APPLE SSD AP1024Z".into(), bsd: "disk0".into(), kind: DeviceKind::Internal, interconnect: "Apple Fabric".into(), size: 1_000_555_581_440, startup: true, rates: Some(rates()), ..Default::default() }
}

fn healthy() -> DriveHealth {
    DriveHealth { temperature: Some(309.0 - 273.15), available_spare: 100, spare_threshold: 99, bytes_written: 10_967_149_056_000, bytes_read: 8_864_228_864_000, ..Default::default() }
}

fn disk() -> DiskSnapshot {
    DiskSnapshot { rates: Some(rates()), read_rate: 53_248.0, write_rate: 83_046_400.0, devices: vec![ssd()], health: Some(healthy()), booted: 1_794_892_023.0, ..Default::default() }
}

fn names(f: &[Fact]) -> Vec<&str> {
    f.iter().map(|f| f.name.as_str()).collect()
}

fn gauge<'a>(g: &'a [drive::Gauge], name: &str) -> &'a drive::Gauge {
    g.iter().find(|g| g.fact.name == name).unwrap_or_else(|| panic!("no {name}"))
}

fn live(d: &DiskSnapshot) -> Moment {
    Moment { when: None, read: d.read_rate, write: d.write_rate, rates: d.rates, live: true }
}

fn figure(c: &SheetCell) -> String {
    c.figure.iter().map(|(n, u)| if u.is_empty() { n.clone() } else { format!("{n} {u}") }).collect()
}

#[test]
fn the_activity_reads_out_each_direction_and_how_long_it_takes() {
    let cells = activity_cells(&live(&disk()), 128.0 * 1024.0 * 1024.0);
    let labels: Vec<&str> = cells.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Read", "Write", "Read latency", "Write latency"]);
    assert_eq!(figure(&cells[2]), "188 µs");
    assert_eq!(figure(&cells[3]), "39 µs");
    assert_eq!(cells[1].tip.as_deref(), Some("1,863 write requests per second averaging 44 KB"));
    // Against the chart's top: 79.2 MB/s of 128 MB/s.
    let meter = cells[1].meter.as_ref().unwrap()[0].0;
    assert!((meter - 61.87).abs() < 0.1, "{meter}");
}

#[test]
fn a_moment_on_the_chart_says_when_and_has_no_latency_kept() {
    let m = Moment { when: Some("14:02".into()), read: 1024.0, write: 0.0, rates: None, live: false };
    let cells = activity_cells(&m, 256.0 * 1024.0);
    assert_eq!(cells[0].label, "14:02");
    assert_eq!(figure(&cells[2]), "—");
    assert!(cells[2].tip.is_none() && cells[0].tip.is_none());
}

#[test]
fn a_direction_with_no_requests_is_idle_and_before_two_readings_unknown() {
    let quiet = IoRates { reads: 0.0, read_queue: 0.0, read_bytes: 0.0, ..rates() };
    let reads: fn(&IoRates) -> (f64, f64) = |r| (r.reads, r.read_queue);
    assert_eq!(takes(Some(quiet), "reads", reads), ("Idle".into(), Some("No reads since the previous reading".into())));
    assert_eq!(takes(None, "writes", reads), ("—".into(), Some("Waiting for the next reading".into())));
}

#[test]
fn the_chart_top_is_a_round_binary_figure_over_the_busiest_column() {
    assert_eq!(chart_top(0.0), CHART_FLOOR);
    assert_eq!(chart_top(1.0), CHART_FLOOR);
    assert_eq!(chart_top(100.0 * 1024.0 * 1024.0), 128.0 * 1024.0 * 1024.0);
    assert!(chart_top(1.3e9) >= 1.3e9);
}

#[test]
fn a_healthy_drive_shows_its_health_and_lifetime_counts() {
    let g = life(&healthy(), false);
    let f: Vec<Fact> = g.iter().map(|g| Fact::new(&g.fact.name, &g.fact.value, &g.fact.tip)).collect();
    assert_eq!(names(&f), ["Temperature", "Wear", "Spare", "Unsafe shutdowns", "Written", "Read", "Powered on", "Power cycles"]);
    assert_eq!(gauge(&g, "Temperature").fact.value, "36°C");
    assert!(gauge(&g, "Temperature").fact.tip.contains("36°C"));
    assert_eq!(gauge(&g, "Wear").fact.value, "0%");
    assert_eq!(gauge(&g, "Wear").meter, Some((0.0, load_color(role::HEALTHY, 0.0))));
    assert_eq!(gauge(&g, "Spare").meter, Some((1.0, role::HEALTHY)));
    assert_eq!(gauge(&life(&healthy(), true), "Temperature").fact.value, "97°F");
}

#[test]
fn a_worn_drive_short_of_spare_blocks_says_so_on_its_gauges() {
    let worn = DriveHealth { percent_used: 87, available_spare: 6, spare_threshold: 10, ..healthy() };
    let g = life(&worn, false);
    assert_eq!(gauge(&g, "Wear").meter, Some((0.87, load_color(role::HEALTHY, 0.87))));
    assert_eq!(gauge(&g, "Spare").meter, Some((0.06, role::ERROR)));
    // Past its rated life a drive keeps a full gauge.
    let spent = DriveHealth { percent_used: 140, ..healthy() };
    assert_eq!(gauge(&life(&spent, false), "Wear").meter.unwrap().0, 1.0);
}

#[test]
fn trouble_gets_a_cell_only_when_there_is_some() {
    assert!(trouble(&disk(), 0.0).is_empty());
    let mut d = disk();
    let h = d.health.as_mut().unwrap();
    h.warning_minutes = 1200;
    h.critical_minutes = 34;
    h.media_errors = 3;
    d.devices[0].counters = IoCounters { read_errors: 1, write_errors: 1233, write_retries: 5, ..Default::default() };
    let t = trouble(&d, d.booted + 60.0);
    let f: Vec<Fact> = t.iter().map(|(f, _)| Fact::new(&f.name, &f.value, &f.tip)).collect();
    assert_eq!(names(&f), ["Time overheating", "Media errors", "Failed requests", "Retried requests"]);
    assert_eq!(f[0].value, "1,234 min");
    assert!(f[0].tip.contains("1,200 of them at or above its warning temperature and 34 at or above its critical temperature"));
    assert_eq!(f[1].value, "3");
    assert_eq!(f[2].value, "1,234");
    assert!(f[2].tip.ends_with("1 read and 1,233 writes"), "{}", f[2].tip);
    assert!(f[3].tip.ends_with("0 reads and 5 writes"), "{}", f[3].tip);
    assert_eq!(t.iter().map(|t| t.1).collect::<Vec<_>>(), [role::WARNING, role::ERROR, role::ERROR, role::WARNING]);
}

#[test]
fn errors_on_another_drive_are_not_the_startup_drives() {
    let mut d = disk();
    d.devices[0].startup = false;
    d.devices[0].counters.write_errors = 9;
    assert!(trouble(&d, 0.0).is_empty());
}

#[test]
fn drives_are_listed_only_when_there_are_two_to_tell_apart() {
    let image = BlockDevice { name: "Disk Image".into(), bsd: "disk4".into(), kind: DeviceKind::Image, size: 1 << 30, ..Default::default() };
    let mut d = DiskSnapshot { devices: vec![ssd(), image.clone(), image], ..Default::default() };
    // One drive and disk images: nothing to tell apart, and images are never listed.
    assert!(drives(&d).is_empty());
    let stick = BlockDevice { name: "USB stick".into(), bsd: "disk9".into(), kind: DeviceKind::External, interconnect: "USB".into(), size: 64_000_000_000, rates: Some(IoRates::default()), ..Default::default() };
    d.devices.push(stick);
    let f = drives(&d);
    assert_eq!(names(&f), ["APPLE SSD AP1024Z", "USB stick"]);
    assert_eq!(f[0].value, flow_total(53_248.0, 83_046_400.0));
    assert_eq!(f[1].value, "Idle");
    let lines: Vec<&str> = f[0].tip.lines().collect();
    assert_eq!(lines[0], "Internal, Apple Fabric, 1.00 TB, startup disk");
    assert!(lines[1].starts_with("Now: reading 0.1 MB/s, writing 79.2 MB/s, 1,867 requests per second averaging "), "{}", lines[1]);
    assert_eq!(f[1].tip.lines().next().unwrap(), "External, USB, 64 GB");
    // Before its second reading a drive has no rate to show; one with no name goes by its device.
    assert_eq!(device(&BlockDevice { bsd: "disk7".into(), ..Default::default() }).value, "—");
    assert_eq!(device(&BlockDevice { bsd: "disk7".into(), ..Default::default() }).name, "disk7");
}

fn macintosh_hd() -> (VolumeInfo, StartupLayout) {
    let v = VolumeInfo { name: "Macintosh HD".into(), total: 994_610_155_520, available: 789_941_193_533, free: 779_127_046_144, is_boot: true, ..Default::default() };
    let l = StartupLayout { system: 13_760_925_696, data: 187_000_000_000, swap: 2_147_483_648, encrypted: true };
    (v, l)
}

#[test]
fn the_breakdown_adds_up_to_the_disk_to_the_byte() {
    let (v, l) = macintosh_hd();
    let sum = |kinds: Vec<Space>| kinds.iter().map(|k| k.bytes).sum::<u64>();
    assert_eq!(sum(space_kinds(&v, Some(&l))), v.total);
    assert_eq!(sum(space_kinds(&v, None)), v.total);
    // More purgeable than the Data volume holds: the rest is in snapshots, macOS's share.
    let small = StartupLayout { data: 5_000_000_000, ..l.clone() };
    let kinds = space_kinds(&v, Some(&small));
    assert_eq!(kinds[0].bytes, 0);
    assert_eq!(sum(kinds), v.total);
    // Without what can be purged, the free space is all of what is available.
    let plain = VolumeInfo { free: 0, ..v.clone() };
    assert_eq!(sum(space_kinds(&plain, Some(&l))), v.total);
    // Off APFS: used and free.
    let backup = VolumeInfo { total: 2_000_000_000_000, available: 1_500_000_000_000, ..Default::default() };
    assert_eq!(space_kinds(&backup, None).iter().map(|k| (k.name, k.bytes)).collect::<Vec<_>>(), [("Used", 500_000_000_000), ("Free", 1_500_000_000_000)]);
}

#[test]
fn the_other_volumes_are_all_but_the_startup_disk() {
    let (boot, _) = macintosh_hd();
    let backup = VolumeInfo { name: "Backup".into(), ..Default::default() };
    let d = DiskSnapshot { volumes: vec![backup.clone(), boot], ..Default::default() };
    assert_eq!(other_volumes(&d).iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Backup"]);
    assert!(other_volumes(&DiskSnapshot::default()).is_empty());
}

#[test]
fn another_volume_shows_its_free_space_and_how_full_it_is() {
    let v = VolumeInfo {
        name: "Backup".into(),
        total: 2_000_000_000_000,
        available: 200_000_000_000,
        file_system: "ExFAT".into(),
        ejectable: true,
        read_only: true,
        encrypted: Some(true),
        mount_point: "/Volumes/Backup".into(),
        ..Default::default()
    };
    let c = volume_cell(&v);
    assert_eq!(c.label, "Backup");
    assert_eq!(figure(&c), "200 GB free");
    // Read-only, it can't fill any further: its meter stays quiet.
    assert_eq!(c.meter, Some(vec![(90.0, crate::ui::theme::palette::GRAY_8)]));
    // 90% full is past the load threshold: a writable volume's meter warns.
    let writable = volume_cell(&VolumeInfo { read_only: false, ..v.clone() });
    assert_eq!(writable.meter, Some(vec![(90.0, load_color(role::HEALTHY, 0.9))]));
    assert_eq!(c.tip.as_deref(), Some("1.80 TB of 2.00 TB used · ExFAT · External, ejectable, read-only, encrypted\nMounted at /Volumes/Backup"));
}

#[test]
fn the_peak_is_the_tallest_step_the_line_draws() {
    use palm_core::history::TimedValue;
    let at = |date, value| TimedValue { date, value };
    let reads = [at(100.0, 1_000.0), at(101.0, 5_000.0), at(102.0, 2_000.0)];
    let writes = [at(100.0, 500.0), at(101.0, 500.0), at(102.0, 9_000.0)];
    let total = sum_series(&reads, &writes);
    let peak = held_peak(&total, 100.0).unwrap();
    assert_eq!((peak.date, peak.value), (102.0, 11_000.0));
    // A step that began before the range but still shows counts; one that ended before it does not.
    assert_eq!(held_peak(&total, 101.5).unwrap().value, 11_000.0);
    let past = [at(10.0, 1e9), at(100.0, 1.0)];
    assert_eq!(held_peak(&past, 100.0).unwrap().value, 1.0);
}
