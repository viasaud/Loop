//! Formatting, history, filters, parsers, grouping and insights, from fixed inputs.

use std::collections::HashMap;
use std::sync::Arc;
use loop_core::format as fmt;
use loop_core::history::{self, HistoryStore, Keep, MetricKey, MinuteRecord, RingBuffer};
use loop_core::insights::{Insight, InsightEngine, Severity};
use loop_core::ioreport::{choose_table, decode_table};
use loop_core::models::*;
use loop_core::network::parse_nettop_line;
use loop_core::processes::{self, bundle_path, display_name, is_loopback_v4, is_loopback_v6, is_system_path};
use loop_core::query::{self, ProcessQuery, QuerySubject, Scope};
use loop_core::{sys, time};

const MB: f64 = 1024.0 * 1024.0;
const GB: u64 = 1 << 30;

/// Rows of (what the formatter wrote, what it should have written).
fn table(rows: &[(String, &str)]) {
    for (got, want) in rows {
        assert_eq!(got, want);
    }
}

#[test]
fn sizes_keep_one_precision_per_unit_and_never_four_digits() {
    table(&[
        (fmt::bytes(0), "0 B"), (fmt::bytes(999), "999 B"), (fmt::bytes(1024), "1 KB"), (fmt::bytes(250 << 20), "250.0 MB"),
        (fmt::bytes(1536 << 20), "1.50 GB"), (fmt::bytes(24 * GB), "24.00 GB"), (fmt::bytes(1010 << 20), "0.99 GB"), (fmt::bytes_f(999.96 * MB), "0.98 GB"),
        (fmt::bytes_f(999.94 * MB), "999.9 MB"), (fmt::bytes_f(f64::NAN), "0 B"), (fmt::capacity(24 * GB), "24 GB"), (fmt::capacity(1536 << 20), "1.5 GB"),
        (fmt::storage(995_000_000_000), "995 GB"), (fmt::storage(1_500_000), "2 MB"), (fmt::storage(999_600_000), "1 GB"), (fmt::storage(999_400_000), "999 MB"), (fmt::storage(2_000_000_000_000), "2.00 TB"),
        (fmt::rate(-50.0), "0 KB/s"), (fmt::rate(500.0), "<1 KB/s"), (fmt::rate(2048.0), "2 KB/s"), (fmt::rate(3.44 * MB), "3.4 MB/s"),
        (fmt::rate(999.6 * 1024.0), "1.0 MB/s"), (fmt::power(9.996), "10.0 W"), (fmt::power(9.994), "9.99 W"), (fmt::power(0.0), "0.00 W"),
        (fmt::power(31.52), "31.5 W"),
    ]);
}

#[test]
fn totals_add_up_and_network_rates_can_be_written_in_bits() {
    let parts = |a: f64, b: f64| {
        let (t, x, y) = fmt::rate_parts(a, b);
        [t, x, y]
    };
    assert_eq!(parts(2.6 * 1024.0, 5.7 * 1024.0), ["8 KB/s", "2 KB/s", "6 KB/s"]);
    assert_eq!(parts(182.24 * MB, 57.45 * MB), ["239.7 MB/s", "182.2 MB/s", "57.5 MB/s"]);
    assert_eq!(parts(182.16 * MB, 57.44 * MB)[0], fmt::rate(239.6 * MB));
    assert_eq!(parts(1.26 * MB, 300.0 * 1024.0), ["1.6 MB/s", "1.3 MB/s", "0.3 MB/s"]);
    fmt::set_network_bits(true);
    let (total, down, up) = fmt::net_rate_parts(100_000.0, 25_000.0); table(&[ (fmt::net_rate(0.0), "0 Kbps"), (fmt::net_rate(100.0), "<1 Kbps"), (fmt::net_rate(125_000.0), "1.0 Mbps"), (fmt::net_rate(12_500_000.0), "100.0 Mbps"), (fmt::rate(125_000.0), "122 KB/s"), (total, "1.0 Mbps"),
        (down, "0.8 Mbps"),
        (up, "0.2 Mbps"),
    ]);
    fmt::set_network_bits(false);
    assert_eq!(fmt::net_rate(125_000.0), "122 KB/s");
}

#[test]
fn percent_cpu_time_temperature_and_counts_read_naturally() {
    table(&[
        (fmt::percent(f64::NAN), "—"), (fmt::percent(f64::INFINITY), "—"), (fmt::temperature(f64::NAN, false), "—"), (fmt::cpu(f64::INFINITY), "—"),
        (fmt::power(f64::NAN), "—"), (fmt::duration(f64::INFINITY), "—"), (fmt::percent(0.126), "13%"), (fmt::percent(1.0), "100%"), (fmt::cpu(0.01), "0.0%"),
        (fmt::cpu(12.34), "12.3%"), (fmt::cpu(250.4), "250%"), (fmt::duration(45.0), "45s"), (fmt::duration(600.0), "10m"),
        (fmt::duration(3.0 * 3600.0 + 120.0), "3h 2m"), (fmt::duration(2.0 * 86400.0 + 5.0 * 3600.0), "2d 5h"), (fmt::cpu_time(125.5), "2:05.50"),
        (fmt::cpu_time(3723.0), "1:02:03"), (fmt::temperature(40.0, false), "40°C"), (fmt::temperature(100.0, true), "212°F"), (fmt::count(999), "999"),
        (fmt::count(1_234_567), "1,234,567"), (fmt::clock(338.0), "338 MHz"), (fmt::clock(999.6), "1.00 GHz"), (fmt::clock(4608.0), "4.61 GHz"),
        (fmt::clock(0.0), "—"),
    ]);
    assert_eq!(fmt::whole(f64::NAN), 0);
    let now = time::make(time::Civil { year: 2026, month: 12, day: 1, hour: 15, minute: 0, second: 0 });
    assert_eq!(fmt::when(time::make(time::Civil { year: 2026, month: 12, day: 1, hour: 9, minute: 5, second: 7 }), now), "09:05:07");
    assert_eq!(fmt::when(time::make(time::Civil { year: 2026, month: 11, day: 30, hour: 23, minute: 10, second: 5 }), now), "2026-11-30 23:10:05");
    assert_eq!(fmt::when_minute(time::make(time::Civil { year: 2026, month: 11, day: 2, hour: 8, minute: 0, second: 0 }), now), "2026-11-02 08:00");
}

#[test]
fn ring_buffers_and_minute_records() {
    let mut buffer = RingBuffer::new(3);
    assert_eq!(buffer.last(), None);
    buffer.push(7);
    buffer.push(8);
    assert_eq!((buffer.elements(), buffer.last()), (vec![7, 8], Some(&8)));
    let mut buffer = RingBuffer::new(5);
    (1..=8).for_each(|v| buffer.push(v));
    assert_eq!((buffer.elements(), buffer.since(|v| *v >= 6)), (vec![4, 5, 6, 7, 8], vec![6, 7, 8]));
    assert!(buffer.since(|v| *v >= 9).is_empty());
    assert!(RingBuffer::<i32>::new(3).since(|_| true).is_empty());
    let values: Vec<f32> = (0..MinuteRecord::FIELD_COUNT).map(|i| i as f32 * 1.5).collect();
    let reversed: Vec<f32> = values.iter().rev().copied().collect();
    let records = vec![MinuteRecord::new(1_800_000_000.0, &values), MinuteRecord::new(1_800_000_060.0, &reversed)];
    let mut data: Vec<u8> = records.iter().flat_map(|r| r.encoded()).collect();
    assert_eq!(data.len(), MinuteRecord::BYTE_SIZE * 2);
    assert_eq!(MinuteRecord::decode(&data, MinuteRecord::FIELD_COUNT), records);
    data.truncate(MinuteRecord::BYTE_SIZE + 3);
    assert_eq!(MinuteRecord::decode(&data, MinuteRecord::FIELD_COUNT), records[..1]);
}

fn values(pairs: &[(MetricKey, f64)]) -> HashMap<MetricKey, f64> {
    pairs.iter().copied().collect()
}

#[test]
fn the_store_averages_each_minute_persists_and_leaves_gaps_for_missing_readings() {
    let path = std::env::temp_dir().join(format!("loop-test-{}-history.loop", sys::new_uuid()));
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    {
        let store = HistoryStore::new(Some(path.clone()), 30, false);
        assert!(store.add(start + 1.0, &values(&[(MetricKey::Cpu, 0.2), (MetricKey::Power, 12.0)])).is_none());
        assert!(store.add(start + 30.0, &values(&[(MetricKey::Cpu, 0.4)])).is_none());
        let done = store.add(start + 61.0, &values(&[(MetricKey::Cpu, 0.9)])).unwrap();
        assert!((done.value(MetricKey::Cpu) - 0.3).abs() < 1e-4);
        assert!((done.value(MetricKey::Power) - 12.0).abs() < 1e-3);
        assert!(done.value(MetricKey::Gpu).is_nan());
        assert!(history::series(&store.snapshot(), MetricKey::Gpu, start - 60.0, 400, Keep::Highest).is_empty());
        store.flush();
    }
    let reopened = HistoryStore::new(Some(path.clone()), 30, false);
    assert_eq!(reopened.snapshot().len(), 2);
    assert!((reopened.snapshot()[1].value(MetricKey::Cpu) - 0.9).abs() < 1e-4);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}.lock", path.display()));
}

fn subject() -> QuerySubject {
    QuerySubject {
        name: "Google Chrome".into(), path: "/Applications/Google Chrome.app".into(), cpu: 42.0, memory: 2 << 30, power: 1.5, network: 4096.0,
        pids: vec![100, 101], users: vec!["saud".into()], ..Default::default()
    }
}

fn q(text: &str) -> ProcessQuery {
    ProcessQuery::new(text)
}

fn m(text: &str, s: &QuerySubject) -> bool {
    q(text).matches(s, Scope::All)
}

#[test]
fn filters_compare_figures_and_skip_the_unknown() {
    let chrome = subject();
    for (text, want) in [
        ("cpu>10", true), ("cpu>50", false), ("cpu<50", true), ("mem>1GB", true), ("memory>4gb", false), ("power>1", true), ("power>2w", false),
        ("power>500mw", true), ("net>1k", true), ("chrome cpu>10 mem>1GB", true), ("chrome cpu>90", false), ("chrome", true), ("safari", false),
        ("applications", false), ("/applications", true), ("name:chrome", true), ("\"google chrome\"", true), ("\"google chr", true), ("   ", true),
        ("cpu > 10 mem >= 1 GB", true), ("cpu>=42", true), ("cpu≥42", true), ("cpu ≤ 41", false),
    ] {
        assert_eq!(m(text, &chrome), want, "{text}");
    }
    let mut restricted = subject();
    restricted.is_restricted = true;
    restricted.power = 0.0;
    assert!(!m("power<1", &restricted) && !m("disk<1", &restricted) && m("cpu<50", &restricted));
    assert!(q("chrome cpu>999").matches(&chrome, Scope::Identity) && !q("cpu>999").has_identity_terms());
    assert!(q("").is_empty() && q("mem>1gig").is_empty() && !q("chrome mem>1gig").is_empty());
}

#[test]
fn keyed_terms_and_states() {
    let mut with_ports = subject();
    with_ports.ports = vec![3000, 8080];
    let mut suspended = subject();
    suspended.is_suspended = true;
    let plain = subject();
    for (text, on, want) in [
        ("pid:101", &plain, true), ("pid:7", &plain, false), ("user:SAUD", &plain, true), ("user:root", &plain, false), ("port:3000", &with_ports, true),
        ("port:3000", &plain, false), ("is:suspended", &suspended, true), ("is:susp", &suspended, true), ("is:susp", &plain, false),
        ("not:suspended", &plain, true), ("not:suspended", &suspended, false),
    ] {
        assert_eq!(m(text, on), want, "{text}");
    }
    assert!(q("pid:42").targets_members() && q("port:3000 chrome").targets_members() && !q("chrome cpu>1").targets_members());
    for (text, bad) in [
        ("is:background", vec!["is:background"]), ("chrome mem>1gig", vec!["mem>1gig"]), ("cpu>abc", vec!["cpu>abc"]), ("is:x", vec!["is:x"]),
        ("pid:abc port:x", vec!["pid:abc", "port:x"]), ("type:app cpu=10", vec!["type:app", "cpu=10"]), ("chrome cpu>10 is:suspended", vec![]),
        ("is:s", vec![]), ("is: suspended", vec![]), ("cpu>10 thing", vec![]), ("net > 1 MB/s", vec![]), ("disk>20 KB/s", vec![]), ("cpu≥10", vec![]),
    ] {
        assert_eq!(q(text).unrecognised, bad, "{text}");
    }
    assert_eq!(query::words("net > 1 MB/s").len(), 1);
}

#[test]
fn query_text_is_tokenised_normalised_and_sized() {
    assert_eq!(query::tokenize("chrome /opt/bin \"c d\" cpu>1"), vec!["chrome", "/opt/bin", "\"c d\"", "cpu>1"]);
    for (from, to) in [
        ("cpu >10  (mem < 2 gb port: 3000", "cpu>10 (mem<2gb port:3000"), ("Memory >= 1.5 GB/s chrome", "Memory>=1.5GB/s chrome"), ("xcpu > 10", "xcpu > 10"),
        ("cpu = 10", "cpu = 10"), ("cpu>10 gigs", "cpu>10 gigs"),
    ] {
        assert_eq!(query::normalise(from), to);
    }
    for (text, want) in [("1GB", Some(GB as f64)), ("500mb", Some(500.0 * MB)), ("1.5g", Some(1.5 * GB as f64)), ("200", Some(200.0 * MB)), ("64k", Some(65536.0)), ("abc", None), ("5parsecs", None)] {
        assert_eq!(query::parse_size(text), want, "{text}");
    }
    let thing = |cpu: f64, memory: u64| QuerySubject { name: "Thing".into(), path: "/bin/thing".into(), cpu, memory, pids: vec![1], ..Default::default() };
    let both = q("cpu > 10 mem >= 1 GB");
    assert!(both.matches(&thing(20.0, 2 << 30), Scope::All) && !both.matches(&thing(20.0, 1 << 20), Scope::All) && !both.matches(&thing(5.0, 2 << 30), Scope::All));
}

#[test]
fn ps_and_nettop_rows_are_parsed() {
    for (text, want) in [("0:02.11", Some(2.11)), ("45:39.70", Some(2739.7)), ("1:02:03.00", Some(3723.0)), ("2-01:00:00.00", Some(176_400.0)), ("garbage", None)] {
        assert_eq!(processes::parse_cpu_time(text), want, "{text}");
    }
    let (pid, cpu_time, memory) = processes::parse_ps("  341     27:22.72  64336").unwrap();
    assert_eq!((pid, memory), (341, 64336 * 1024));
    assert!((cpu_time - 1642.72).abs() < 1e-3);
    assert!(processes::parse_ps("not a row").is_none());
    assert_eq!(parse_nettop_line("mDNSResponder.487,88799705,45556453,"), Some((487, 88_799_705.0, 45_556_453.0)));
    assert_eq!((parse_nettop_line("Google Chrome H.1234,10,20,").unwrap().0, parse_nettop_line("com.apple.WebKit.555,1,2,").unwrap().0), (1234, 555));
    assert!(parse_nettop_line(",bytes_in,bytes_out,").is_none());
}

#[test]
fn speed_tables_are_decoded_and_matched_to_clusters() {
    let words = |pairs: &[(u32, u32)]| pairs.iter().flat_map(|(f, v)| f.to_le_bytes().into_iter().chain(v.to_le_bytes())).collect::<Vec<u8>>();
    assert_eq!(decode_table("voltage-states5-sram", &words(&[(1_308_000, 760), (4_608_000, 1000)])), vec![1308.0, 4608.0]);
    assert_eq!(decode_table("voltage-states9", &words(&[(0, 125), (338_000_000, 585)])), vec![338.0]);
    let tables: HashMap<String, Vec<f64>> = [
        ("voltage-states5-sram", (0..20).map(|i| 1300.0 + f64::from(i) * 160.0).collect()),
        ("voltage-states22-sram", (0..15).map(|i| 1344.0 + f64::from(i) * 200.0).collect()),
        ("voltage-states9", vec![338.0, 1620.0]),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    assert_eq!((choose_table(&tables, "PCPU", 20, true).unwrap().len(), choose_table(&tables, "MCPU", 15, true).unwrap()[0]), (20, 1344.0));
    assert!(choose_table(&tables, "MCPU", 7, true).is_none());
    assert_eq!(choose_table(&tables, "GPU", 15, false).unwrap(), vec![338.0, 1620.0]);
}

#[test]
fn addresses_paths_and_names_are_read_as_the_system_writes_them() {
    let v6 = |tail: &[u8]| {
        let mut a = [0u8; 16];
        a[16 - tail.len()..].copy_from_slice(tail);
        a
    };
    let mut mapped = v6(&[127, 0, 0, 1]);
    mapped[10] = 0xff;
    mapped[11] = 0xff;
    assert_eq!([processes::address_v4(&[127, 0, 0, 1]), processes::address_v4(&[192, 168, 1, 20]), processes::address_v4(&[0; 4])], ["127.0.0.1", "192.168.1.20", "*"]);
    assert_eq!([processes::address_v6(&v6(&[1])), processes::address_v6(&[0; 16]), processes::address_v6(&mapped)], ["[::1]", "*", "127.0.0.1"]);
    assert!(is_loopback_v4(0x0100_007f) && is_loopback_v4(0x0706_057f) && !is_loopback_v4(0) && !is_loopback_v4(0x1401_a8c0));
    assert!(is_loopback_v6(&v6(&[1])) && is_loopback_v6(&mapped) && !is_loopback_v6(&[0; 16]) && !is_loopback_v6(&[1, 2, 3]));
    for (path, name) in [
        ("/Users/me/.local/share/claude/versions/2.1.332", "claude"), ("/opt/tool/releases/3.2/bin/1.0", "tool"), ("/usr/bin/ssh", "ssh"),
        ("/Applications/Safari.app/Contents/MacOS/Safari", "Safari"), ("/7", "7"),
        ("/System/Library/Frameworks/QuickLook.framework/com.apple.quicklook.ThumbnailsAgent", "ThumbnailsAgent"), ("/usr/bin/a.b.c", "a.b.c"),
    ] {
        assert_eq!(display_name(path), name, "{path}");
    }
    assert_eq!(bundle_path("/Applications/A.app/Contents/Frameworks/B.app/Contents/MacOS/B").as_deref(), Some("/Applications/A.app"));
    assert_eq!(bundle_path("/usr/bin/ssh"), None);
    assert!(is_system_path("/usr/libexec/logd") && is_system_path("/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock"));
    assert!(!is_system_path("/System/Applications/Mail.app/Contents/MacOS/Mail") && !is_system_path("/opt/homebrew/bin/node"));
}

pub fn process(pid: Pid, responsible: Option<Pid>, name: &str, path: &str, (cpu, memory): (f64, u64)) -> ProcessSample {
    let mut p = ProcessSample::blank(pid, name, path);
    p.responsible_pid = responsible.unwrap_or(pid);
    p.user = "saud".into();
    p.start_time = 1_800_000_000.0;
    p.cpu = cpu;
    p.memory = memory;
    p.is_system = is_system_path(path);
    p
}

#[test]
fn processes_group_by_responsible_app_and_daemon_copies_share_a_row() {
    let web = "/System/Library/Frameworks/WebKit.framework";
    let groups = processes::group(&[
        process(10, None, "Safari", "/Applications/Safari.app/Contents/MacOS/Safari", (5.0, 100)),
        process(11, Some(10), "com.apple.WebKit.WebContent", &format!("{web}/WebContent"), (20.0, 300)),
        process(12, Some(10), "com.apple.WebKit.Networking", &format!("{web}/Networking"), (1.0, 50)),
        process(20, None, "logd", "/usr/libexec/logd", (2.0, 10)),
        process(30, None, "mdworker_shared", "/System/Library/mdworker_shared", (1.0, 0)),
        process(31, None, "mdworker_shared", "/System/Library/mdworker_shared", (2.0, 0)),
        process(60, None, "worker", "/usr/local/bin/worker", (0.0, 0)),
        ProcessSample { is_suspended: true, ..process(61, None, "worker", "/usr/local/bin/worker", (0.0, 0)) },
    ]);
    assert_eq!(groups.len(), 4);
    let find = |n: &str| groups.iter().find(|g| g.name == n).unwrap();
    let safari = find("Safari");
    let mut pids = safari.pids.clone();
    pids.sort();
    assert_eq!((pids, safari.cpu, safari.memory, safari.is_system), (vec![10, 11, 12], 26.0, 450, false));
    assert_eq!(safari.bundle_path.as_deref(), Some("/Applications/Safari.app"));
    assert!(find("logd").is_system && find("worker").is_suspended);
    assert_eq!((find("mdworker_shared").process_count(), find("mdworker_shared").cpu), (2, 3.0));
}

fn snapshot(at: f64, apps: Vec<ProcessSample>, pressure: MemoryPressure) -> Snapshot {
    let mut s = Snapshot { date: at, ..Default::default() };
    s.cpu.user = 0.1;
    s.memory.total = 16 << 30;
    s.memory.app = 6 << 30;
    s.memory.pressure = pressure;
    s.cpu.cores = vec![CoreLoad { kind: CoreKind::Performance, cluster: 0, user: 0.0, system: 0.0, residency: None }; 8];
    s.processes = Arc::new(ProcessSnapshot { apps: processes::group(&apps), processes: apps, ..Default::default() });
    s
}

fn with_apps(at: f64, apps: Vec<ProcessSample>) -> Snapshot {
    snapshot(at, apps, MemoryPressure::Normal)
}

fn hog(cpu: f64) -> Vec<ProcessSample> {
    vec![process(40, None, "Renderer", "/Applications/Render.app/Contents/MacOS/Render", (cpu, 1 << 30))]
}

fn hot_chip(at: f64, celsius: f64) -> Snapshot {
    let mut s = with_apps(at, vec![]);
    s.sensors.temperatures = vec![TemperatureReading::new("Chip die 1", SensorGroup::Cpu, celsius)];
    s
}

#[test]
fn a_quiet_mac_is_healthy_and_pressure_and_low_disk_are_reported() {
    let (health, insights) = InsightEngine::new().evaluate(&with_apps(sys::now(), vec![]));
    assert!(insights.is_empty() && health.score == 100 && health.severity == Severity::Good);
    let (health, insights) = InsightEngine::new().evaluate(&snapshot(sys::now(), vec![], MemoryPressure::Critical));
    assert_eq!((insights[0].id.as_str(), insights[0].severity), ("memory.pressure", Severity::Critical));
    assert!(health.score <= 60 && health.severity == Severity::Critical);
    let mut low = with_apps(sys::now(), vec![]);
    low.disk.volumes = vec![VolumeInfo { name: "Macintosh HD".into(), total: 500_000_000_000, available: 20_000_000_000, is_boot: true, file_system: "APFS".into(), ..Default::default() }];
    let insights = InsightEngine::new().evaluate(&low).1;
    assert_eq!((insights[0].id.as_str(), insights[0].severity), ("disk.low", Severity::Serious));
}

#[test]
fn a_busy_app_is_only_flagged_once_it_persists_and_its_text_does_not_go_stale() {
    let mut engine = InsightEngine::new();
    let start = sys::now();
    assert!(engine.evaluate(&with_apps(start, hog(180.0))).1.is_empty());
    assert!(engine.evaluate(&with_apps(start + 60.0, hog(180.0))).1.is_empty());
    let later = engine.evaluate(&with_apps(start + 125.0, hog(180.0))).1;
    assert_eq!(((later.len(), later[0].title.as_str()), engine.evaluate(&with_apps(start + 130.0, hog(3.0))).1.len()), ((1, "Render: CPU above 10% for 2m"), 1));
    assert!(engine.evaluate(&with_apps(start + 141.0, hog(3.0))).1.is_empty());
    assert!(engine.evaluate(&with_apps(start + 145.0, hog(180.0))).1.is_empty());
    let mut engine = InsightEngine::new();
    engine.evaluate(&with_apps(start, hog(180.0)));
    assert_eq!(engine.evaluate(&with_apps(start + 3600.0, hog(180.0))).1[0].detail, "Using 22.50% of the Mac's CPU.");
}

#[test]
fn fast_memory_growth_is_flagged_and_clears() {
    let mut engine = InsightEngine::new();
    let start = sys::now();
    let app = |memory: u64| vec![process(50, None, "Leaky", "/Applications/Leaky.app/Contents/MacOS/Leaky", (1.0, memory))];
    engine.evaluate(&with_apps(start, app(GB)));
    engine.evaluate(&with_apps(start + 61.0, app((1.2 * GB as f64) as u64)));
    assert!(engine.evaluate(&with_apps(start + 300.0, app(3 * GB))).1.is_empty());
    assert!(engine.evaluate(&with_apps(start + 361.0, app(3 * GB))).1.iter().any(|i| i.id.starts_with("growth.")));
    assert!(engine.evaluate(&with_apps(start + 370.0, app(GB))).1.is_empty());
}

#[test]
fn heat_has_to_last_and_clear_properly_and_alerts_use_the_chosen_unit() {
    let mut engine = InsightEngine::new();
    let start = sys::now();
    let mut hot = |celsius: f64, after: f64| -> Vec<Insight> { engine.evaluate(&hot_chip(start + after, celsius)).1 };
    assert!(hot(107.0, 0.0).is_empty() && hot(107.0, 10.0).is_empty());
    assert_eq!(hot(107.0, 31.0)[0].id, "thermal");
    assert_eq!(hot(103.0, 35.0)[0].id, "thermal");
    assert_eq!(hot(106.0, 40.0)[0].id, "thermal");
    assert!(hot(80.0, 45.0).is_empty() && hot(107.0, 50.0).is_empty());
    let mut engine = InsightEngine::new();
    engine.thresholds.hot_seconds = 0.0;
    engine.thresholds.fahrenheit = true;
    assert!(engine.evaluate(&hot_chip(sys::now(), 110.0)).1[0].detail.contains("230°F"));
}

#[test]
fn insights_round_trip_as_swift_wrote_them() {
    let swift = r#"{"id":"thermal","severity":3,"title":"Hot","detail":"d","symbol":"thermometer.high","since":786000000,"appID":"x"}"#;
    let i: Insight = serde_json::from_str(swift).unwrap();
    assert_eq!((i.severity, i.since, i.app_id.as_deref()), (Severity::Serious, 786_000_000.0 + 978_307_200.0, Some("x")));
    assert_eq!(serde_json::to_value(&i).unwrap()["since"], serde_json::json!(786000000.0));
}
