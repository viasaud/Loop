//! The disk page: how much is moving to and from the drives now and over the range, where the
//! startup disk's space has gone, then the apps doing the reading and writing, then the drive in
//! its rows: how warm it is, how long its reads and writes take, how worn it is, its lifetime
//! counts, and any trouble it reports, shown only when there is some. With more than one drive
//! attached, each one's share of what is moving.
//!
//! Every figure is a count the system keeps: the block drivers' "Statistics" (bytes, requests,
//! the time they took, errors and retries), the SSD's NVMe health log and the volumes' own
//! resource values. Disk images are never added to a figure: what they read and write reaches the
//! drive holding their file, and is counted there. What the drive is (its model, connection,
//! format) is on the Specs page.

use crate::kit::{kind_table, percent_text, tables_below, Fact, MeterFigure, Kind, breakdown, flow_at, flow_chart, flow_color, held_peak, Space, top_apps_under, lead, Stat, words, count, count128, flow_parts, flow_total, per_second};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::load_color;
use crate::ui::ctx::Ui;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{metrics, HEALTHY_HUE};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::models::{BlockDevice, DeviceKind, DiskSnapshot, IoRates, StartupLayout, VolumeInfo};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    figure: |st| st.snapshot.disk.boot().map(|b| format!("{} free", velm_core::format::storage(b.available))).unwrap_or_default(),
    reads: Reads { drive_health: true, ..Reads::NONE },
    explains: |alert| alert == "disk.low",
    ..Page::new(PageId::Disk, "Disk", "internaldrive", Group::Hardware, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(PageId::Disk);
    let d = &st.snapshot.disk;
    let now = st.snapshot.date;
    let reads = st.series_steps(MetricKey::DiskRead, range, 360);
    let writes = st.series_steps(MetricKey::DiskWrite, range, 360);
    let mut chart = flow_chart("disk.chart", HEALTHY_HUE, ("Write", "Read"), reads, &writes, 256.0 * 1024.0, &fmt::rate, range, now);
    // Of the line as drawn, so the peak is always its tallest step.
    let peak = held_peak(&chart.series[0].points, now - range.seconds());
    chart.quiet_text = "No disk activity";

    let since = fmt::when(st.started, now);
    let s = &d.session;
    let peak_tip = format!(
        "Highest combined read and write rate {}{}",
        st.span_label(range),
        peak.as_ref().map(|p| format!(": {} bytes per second at {}", fmt::count(fmt::whole(p.value)), fmt::when(p.date, now))).unwrap_or_default()
    );
    let stats = [
        Stat::new("Peak", peak.map_or("—".into(), |p| fmt::rate(p.value)), peak_tip),
        Stat::new("Latency", d.rates.and_then(|r| r.latency()).map_or("—".into(), latency), latency_tip(d.rates)),
        Stat::new("Transferred", fmt::bytes(s.bytes_read.saturating_add(s.bytes_written)), format!("{} read and {} written since Velm opened at {since}", fmt::bytes(s.bytes_read), fmt::bytes(s.bytes_written))),
    ];
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => flow_at(HEALTHY_HUE, ("read", "write"), flow_total, fmt::rate, range, date, v),
        None => {
            let (r, w) = flow_parts(d.read_rate, d.write_rate);
            (flow_total(d.read_rate, d.write_rate), flow_color(HEALTHY_HUE, d.read_rate, d.write_rate), format!("Read {r} · write {w}"))
        }
    };
    let (lead_h, moment) = lead(ui, st, PageId::Disk, chart, &stats, read, x, y, w);
    let mut cy = y + lead_h;
    cy += top_apps_under(app, ui, AppMetric::Disk, "Disk", range, moment, x, cy, w, |ui, x, y, w| storage(ui, d, x, y, w));

    let title = d.drive.as_ref().map_or("Drive", |dr| dr.model.as_str());
    let sections = [("disk.drive", title, drive_rows(d, st.settings.fahrenheit, now)), ("disk.drives", "Drives", drives(d))];
    cy += tables_below(ui, x, cy, w, None, &sections);
    cy - y
}

/// The startup drive in rows: how warm it is, how long its reads and writes take, how worn it is
/// and its lifetime counts; then a row for each kind of trouble it reports, only when there is
/// some.
fn drive_rows(d: &DiskSnapshot, fahrenheit: bool, now: f64) -> Vec<Fact> {
    let mut f = Vec::new();
    let health = d.health.as_ref();
    if let Some(h) = health {
        let warnings = h.warnings();
        if !warnings.is_empty() {
            f.push(Fact::new("Warning", words::capitalized(&warnings.join(", ")), "The critical warning in the drive's health log"));
        }
        if let Some(t) = h.temperature {
            f.push(Fact::new("Temperature", fmt::temperature(t, fahrenheit), format!("Reported by the SSD as {:.0} K in its health log, updated every 30 seconds", t + 273.15)));
        }
    }
    f.push(takes(d.rates, Direction::Read));
    f.push(takes(d.rates, Direction::Write));
    if let Some(h) = health {
        f.push(Fact::new(
            "Wear",
            format!("{}% of rated life used", h.percent_used),
            "The drive's own estimate of how much of its rated endurance is used",
        ));
        f.push(Fact::new("Spare", format!("{}%", h.available_spare), format!("Spare blocks the drive has left; it warns when that falls below {}%", h.spare_threshold)));
        f.push(Fact::new("Written", words::big(h.bytes_written), "Everything written to the drive over its life"));
        f.push(Fact::new("Read", words::big(h.bytes_read), "Everything read from the drive over its life"));
        f.push(Fact::new("Powered on", format!("{} h", count128(h.power_on_hours)), "Hours the drive has been powered over its life"));
        f.push(Fact::new("Power cycles", count128(h.power_cycles), "How many times the drive has been powered on over its life"));
        f.push(Fact::new("Unsafe shutdowns", count128(h.unsafe_shutdowns), "Times the drive lost power without being told to shut down first"));
        if h.warning_minutes > 0 || h.critical_minutes > 0 {
            f.push(Fact::new(
                "Time overheating",
                format!("{} min", count(h.warning_minutes as u64 + h.critical_minutes as u64)),
                format!("Over its life: {} min at or above its warning temperature and {} min at or above its critical temperature", count(h.warning_minutes as u64), count(h.critical_minutes as u64)),
            ));
        }
        if h.media_errors > 0 {
            f.push(Fact::new("Media errors", count128(h.media_errors), "How many times in its life the drive couldn't recover stored data"));
        }
    }
    if let Some(dev) = d.devices.iter().find(|dev| dev.startup) {
        let c = &dev.counters;
        if c.errors() > 0 || c.retries() > 0 {
            f.push(Fact::new(
                "Errors",
                format!("{} failed · {} retried", count(c.errors()), count(c.retries())),
                format!(
                    "Failed requests since the Mac started at {}: {} and {}. Retried: {} and {}",
                    fmt::when(d.booted, now),
                    words::counted(c.read_errors, "read"),
                    words::counted(c.write_errors, "write"),
                    words::counted(c.read_retries, "read"),
                    words::counted(c.write_retries, "write")
                ),
            ));
        }
    }
    f
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Read,
    Write,
}

/// How long one direction's requests took over the last reading, on average.
fn takes(rates: Option<IoRates>, dir: Direction) -> Fact {
    let (name, nothing) = match dir {
        Direction::Read => ("Read latency", "No reads since the previous reading"),
        Direction::Write => ("Write latency", "No writes since the previous reading"),
    };
    let Some(r) = rates else { return Fact::new(name, "—", "Waiting for the next reading") };
    let (bytes, ops, queue) = match dir {
        Direction::Read => (r.read_bytes, r.reads, r.read_queue),
        Direction::Write => (r.write_bytes, r.writes, r.write_queue),
    };
    if ops <= 0.0 {
        return Fact::new(name, "Idle", nothing);
    }
    Fact::new(
        name,
        latency(queue / ops),
        format!(
            "Average time from a request reaching the drive until it completes, since the previous reading: {} requests per second averaging {}",
            per_second(ops),
            fmt::bytes_f(bytes / ops)
        ),
    )
}

/// Each drive and how much is moving through it, when there is more than one to tell apart.
/// Disk images are left out, as from every figure.
fn drives(d: &DiskSnapshot) -> Vec<Fact> {
    let physical: Vec<&BlockDevice> = d.devices.iter().filter(|dev| dev.kind != DeviceKind::Image).collect();
    if physical.len() < 2 {
        return Vec::new();
    }
    physical.into_iter().map(device).collect()
}

fn device(dev: &BlockDevice) -> Fact {
    let name = if dev.name.is_empty() { dev.bsd.clone() } else { dev.name.clone() };
    let value = match dev.rates {
        Some(r) if !words::flow_idle(r.read_bytes, r.write_bytes) => flow_total(r.read_bytes, r.write_bytes),
        Some(_) => "Idle".to_string(),
        None => "—".to_string(),
    };
    let mut what = vec![dev.kind.label().to_string()];
    if !dev.interconnect.is_empty() {
        what.push(dev.interconnect.clone());
    }
    if dev.size > 0 {
        what.push(fmt::storage(dev.size));
    }
    if dev.startup {
        what.push("startup disk".into());
    }
    let mut lines = vec![what.join(", ")];
    if let Some(r) = dev.rates {
        let (read, write) = flow_parts(r.read_bytes, r.write_bytes);
        let each = r.latency().map(|l| format!(" averaging {}", latency(l))).unwrap_or_default();
        lines.push(format!("Now: reading {read}, writing {write}, {} requests per second{each}", per_second(r.ops())));
    }
    let c = &dev.counters;
    lines.push(format!("Since it was connected: {} read, {} written", fmt::bytes(c.bytes_read), fmt::bytes(c.bytes_written)));
    Fact::new(name, value, lines.join("\n"))
}

/// Below the disk page's line: where the startup disk's space has gone, as the memory page
/// breaks down memory, then any other volumes mounted.
fn storage(ui: &mut Ui, d: &DiskSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    let Some(boot) = d.boot() else {
        return kind_table(ui, "disk.kind", "Storage", None, "No volumes mounted", &[], None, x, y, w);
    };
    cy += storage_breakdown(ui, boot, d.startup.as_ref(), x, cy, w);

    let others: Vec<_> = d.volumes.iter().filter(|v| !std::ptr::eq(*v, boot)).collect();
    if !others.is_empty() {
        cy += metrics::SECTION_GAP;
        cy += other_volumes(ui, &others, x, cy, w);
    }
    cy - y
}

/// The startup disk's space by kind, each a row with its share of the disk, then the whole as
/// one long tick meter. Without the APFS layout (an older macOS, another file system) the used
/// space is one kind.
fn storage_breakdown(ui: &mut Ui, v: &VolumeInfo, layout: Option<&StartupLayout>, x: f64, y: f64, w: f64) -> f64 {
    let (kinds, parts) = breakdown(space_kinds(v, layout), v.total.max(1) as f64, fmt::storage);
    kind_table(ui, "disk.kind", &v.name, Some("% of disk"), "", &kinds, Some(&parts), x, y, w)
}

/// The startup disk's space by kind, in bytes, adding up to the whole disk.
fn space_kinds(v: &VolumeInfo, layout: Option<&StartupLayout>) -> Vec<Space> {
    let purgeable = v.purgeable();
    // Free outright; purgeable space is shown on its own.
    let free = v.available - purgeable;
    let mut kinds: Vec<Space> = match layout {
        Some(l) => {
            let support = l.support(v.total, free);
            // What can be purged comes out of the Data volume; any more than it holds is in
            // snapshots, counted with macOS's share, so it comes out of that instead.
            let apps = l.data.saturating_sub(purgeable);
            let beyond = purgeable - (l.data - apps);
            vec![
                Space::used("Apps & data", apps, PARTS[0], format!("Everything on the Data volume ({}) except what macOS can purge", fmt::storage(l.data))),
                Space::used(
                    "macOS",
                    l.system + support.saturating_sub(beyond),
                    PARTS[1],
                    format!("The sealed system volume ({}), with {} more in Preboot, Recovery, Update and snapshots", fmt::storage(l.system), fmt::storage(support)),
                ),
                Space::used("Swap", l.swap, PARTS[2], "The VM volume, which holds swap files and the sleep image"),
            ]
        }
        None => vec![Space::used("Used", v.total.saturating_sub(v.available), PARTS[0], "Space in use, as Finder counts it")],
    };
    if purgeable > 0 {
        kinds.push(Space::used("Purgeable", purgeable, PARTS[3], "Caches, iCloud copies and old updates that macOS removes when it needs space. Finder counts this as available"));
    }
    kinds.push(Space::free(free, format!("{} including purgeable space, as Finder counts it", fmt::storage(v.available))));
    kinds
}

/// Volumes besides the startup disk, as the memory page lists its kinds: each a dot and name,
/// its free space, and how full it is as a tick meter that turns yellow, then red, as it fills.
fn other_volumes(ui: &mut Ui, volumes: &[&VolumeInfo], x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = volumes.iter().copied().map(other_volume).collect();
    kind_table(ui, "disk.volume", "Other volumes", Some("Used"), "", &kinds, None, x, y, w)
}

/// A volume besides the startup disk as a row: its free space, and how full it is, with what it
/// is and where it is mounted on hover.
fn other_volume(v: &VolumeInfo) -> Kind {
    let used = v.used_fraction();
    let color = load_color(HEALTHY_HUE.main, used);
    let f = MeterFigure { text: percent_text(used * 100.0), fraction: used, active: true, color };
    let mut traits = vec![if v.internal { "Internal" } else { "External" }];
    if v.ejectable {
        traits.push("ejectable");
    }
    if v.read_only {
        traits.push("read-only");
    }
    if v.encrypted == Some(true) {
        traits.push("encrypted");
    }
    let tip = format!("{} of {} used · {} · {}\nMounted at {}", fmt::storage(v.used()), fmt::storage(v.total), v.file_system, traits.join(", "), v.mount_point);
    Kind::new(&v.name, format!("{} free", fmt::storage(v.available)), tip, f)
}

/// How long a request took: in microseconds below a millisecond, with as many decimals as a
/// three-figure reading needs.
fn latency(seconds: f64) -> String {
    let us = seconds * 1e6;
    match us {
        u if u < 10.0 => format!("{u:.1} µs"),
        u if u < 1000.0 => format!("{u:.0} µs"),
        u if u < 10_000.0 => format!("{:.2} ms", u / 1000.0),
        u if u < 100_000.0 => format!("{:.1} ms", u / 1000.0),
        u => format!("{:.0} ms", u / 1000.0),
    }
}

fn latency_tip(r: Option<IoRates>) -> String {
    let each = |l: Option<f64>, what: &str| l.map_or_else(|| format!("no {what}s"), |l| format!("{what}s {}", latency(l)));
    match r {
        Some(r) if r.ops() > 0.0 => format!(
            "Average time per request across all drives since the previous reading, at {} requests per second: {}, {}",
            per_second(r.ops()),
            each(r.read_latency(), "read"),
            each(r.write_latency(), "write")
        ),
        Some(_) => "No requests since the previous reading".into(),
        None => "Waiting for the next reading".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::sum_series;
    use velm_core::models::IoCounters;
    use velm_core::nvme::DriveHealth;

    #[test]
    fn latency_keeps_three_figures_in_its_unit() {
        assert_eq!(latency(3.92899e-6), "3.9 µs");
        assert_eq!(latency(39.2899e-6), "39 µs");
        assert_eq!(latency(156.3e-6), "156 µs");
        assert_eq!(latency(1.2449e-3), "1.24 ms");
        assert_eq!(latency(12.46e-3), "12.5 ms");
        assert_eq!(latency(0.4567), "457 ms");
    }

    /// Over the last second: 4 reads of 13 KB taking 188 µs each, 1,863 writes of 44.6 KB
    /// taking 39 µs each.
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
        DiskSnapshot { rates: Some(rates()), devices: vec![ssd()], health: Some(healthy()), booted: 1_794_892_023.0, ..Default::default() }
    }

    fn names(f: &[Fact]) -> Vec<&str> {
        f.iter().map(|f| f.name.as_str()).collect()
    }

    fn row<'a>(f: &'a [Fact], name: &str) -> &'a Fact {
        f.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn a_healthy_drive_shows_its_health_and_lifetime_counts() {
        let f = drive_rows(&disk(), false, 0.0);
        assert_eq!(names(&f), ["Temperature", "Read latency", "Write latency", "Wear", "Spare", "Written", "Read", "Powered on", "Power cycles", "Unsafe shutdowns"]);
        assert_eq!(row(&f, "Temperature").value, "36°C");
        assert!(row(&f, "Temperature").tip.contains("309 K"));
        assert_eq!(row(&f, "Read latency").value, "188 µs");
        assert_eq!(row(&f, "Write latency").value, "39 µs");
        assert!(row(&f, "Write latency").tip.ends_with("1,863 requests per second averaging 44 KB"), "{}", row(&f, "Write latency").tip);
        assert_eq!(row(&f, "Wear").value, "0% of rated life used");
        assert_eq!(row(&drive_rows(&disk(), true, 0.0), "Temperature").value, "97°F");
    }

    #[test]
    fn trouble_gets_a_row_only_when_there_is_some() {
        let mut d = disk();
        let h = d.health.as_mut().unwrap();
        h.critical_warning = 0b0000_0110;
        h.warning_minutes = 1200;
        h.critical_minutes = 34;
        h.media_errors = 3;
        d.devices[0].counters = IoCounters { read_errors: 1, write_errors: 1233, write_retries: 5, ..Default::default() };
        let f = drive_rows(&d, false, d.booted + 60.0);
        assert_eq!(names(&f), ["Warning", "Temperature", "Read latency", "Write latency", "Wear", "Spare", "Written", "Read", "Powered on", "Power cycles", "Unsafe shutdowns", "Time overheating", "Media errors", "Errors"]);
        assert_eq!(row(&f, "Warning").value, "Too hot, reliability degraded");
        assert_eq!(row(&f, "Time overheating").value, "1,234 min");
        assert!(row(&f, "Time overheating").tip.contains("1,200 min at or above its warning temperature and 34 min at or above its critical temperature"));
        assert_eq!(row(&f, "Media errors").value, "3");
        assert_eq!(row(&f, "Errors").value, "1,234 failed · 5 retried");
        assert!(row(&f, "Errors").tip.ends_with("1 read and 1,233 writes. Retried: 0 reads and 5 writes"));
    }

    #[test]
    fn errors_on_another_drive_are_not_the_startup_drives() {
        let mut d = disk();
        d.devices[0].startup = false;
        d.devices[0].counters.write_errors = 9;
        assert!(names(&drive_rows(&d, false, 0.0)).iter().all(|n| *n != "Errors"));
    }

    #[test]
    fn without_a_health_log_only_the_drivers_figures_show() {
        let d = DiskSnapshot { health: None, ..disk() };
        assert_eq!(names(&drive_rows(&d, false, 0.0)), ["Read latency", "Write latency"]);
    }

    #[test]
    fn a_direction_with_no_requests_is_idle_and_before_two_readings_unknown() {
        let quiet = IoRates { reads: 0.0, read_queue: 0.0, read_bytes: 0.0, ..rates() };
        assert_eq!(takes(Some(quiet), Direction::Read).value, "Idle");
        assert_eq!(takes(Some(quiet), Direction::Read).tip, "No reads since the previous reading");
        assert_eq!(takes(None, Direction::Write).value, "—");
        assert_eq!(takes(None, Direction::Write).tip, "Waiting for the next reading");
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

    #[test]
    fn the_headline_latency_splits_reads_from_writes() {
        assert!(latency_tip(Some(rates())).ends_with("1,867 requests per second: reads 188 µs, writes 39 µs"), "{}", latency_tip(Some(rates())));
        let only_writes = IoRates { reads: 0.0, read_queue: 0.0, ..rates() };
        assert!(latency_tip(Some(only_writes)).ends_with("no reads, writes 39 µs"));
        assert_eq!(latency_tip(Some(IoRates::default())), "No requests since the previous reading");
        assert_eq!(latency_tip(None), "Waiting for the next reading");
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
        let k = other_volume(&v);
        assert_eq!(k.amount, "200 GB free");
        assert_eq!(k.figure.text, percent_text(90.0));
        assert_eq!(k.figure.fraction, 0.9);
        // 90% full is past the load threshold: the meter warns.
        assert_eq!(k.figure.color, load_color(HEALTHY_HUE.main, 0.9));
        assert_eq!(k.tip, "1.80 TB of 2.00 TB used · ExFAT · External, ejectable, read-only, encrypted\nMounted at /Volumes/Backup");
    }

    #[test]
    fn the_peak_is_the_tallest_step_the_line_draws() {
        use velm_core::history::TimedValue;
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
}
