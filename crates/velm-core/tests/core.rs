//! Formatting, history, filters, parsers, grouping, insights and a live sample.

use velm_core::battery::parse_profiler;
use velm_core::format as fmt;
use velm_core::history::{self, HistoryStore, MetricKey, MinuteRecord, RingBuffer};
use velm_core::insights::{Insight, InsightEngine, Severity};
use velm_core::models::*;
use velm_core::network::parse_nettop_line;
use velm_core::processes::{self, bundle_path, display_name, is_loopback_v4, is_loopback_v6, is_system_path};
use velm_core::query::{self, ProcessQuery, QuerySubject};
use velm_core::sampler::{Sampler, SamplerOptions};
use velm_core::sensors::{describe, plain};
use velm_core::sys;
use std::collections::HashMap;

// MARK: - Formatting

#[test]
fn memory_sizes_keep_one_precision_per_unit() {
    assert_eq!(fmt::bytes(0), "0 B");
    assert_eq!(fmt::bytes(999), "999 B");
    assert_eq!(fmt::bytes(1024), "1 KB");
    assert_eq!(fmt::bytes(250 * 1024 * 1024), "250.0 MB");
    assert_eq!(fmt::bytes(1536 * 1024 * 1024), "1.50 GB");
    assert_eq!(fmt::bytes(24 * 1024 * 1024 * 1024), "24.00 GB");
    // Never four digits: the next unit takes over.
    assert_eq!(fmt::bytes(1010 * 1024 * 1024), "0.99 GB");
}

#[test]
fn capacities_are_shown_round() {
    assert_eq!(fmt::capacity(24 * 1024 * 1024 * 1024), "24 GB");
    assert_eq!(fmt::capacity(2 * 1024 * 1024 * 1024), "2 GB");
    assert_eq!(fmt::capacity(1536 * 1024 * 1024), "1.5 GB");
}

#[test]
fn storage_sizes_use_decimal_units() {
    assert_eq!(fmt::storage(995_000_000_000), "995 GB");
    assert_eq!(fmt::storage(1_500_000), "2 MB");
    assert_eq!(fmt::storage(2_000_000_000_000), "2.00 TB");
}

#[test]
fn rates_never_go_negative() {
    assert_eq!(fmt::rate(-50.0), "0 KB/s");
    assert_eq!(fmt::rate(0.0), "0 KB/s");
    assert_eq!(fmt::rate(500.0), "<1 KB/s");
    assert_eq!(fmt::rate(2048.0), "2 KB/s");
    assert_eq!(fmt::rate(1024.0 * 1024.0 * 3.44), "3.4 MB/s");
}

#[test]
fn a_figure_is_never_printed_with_four_digits() {
    // 999.96 MB rounds to 1000.0 at one decimal, so the next unit takes over first.
    assert_eq!(fmt::bytes_f(999.96 * 1024.0 * 1024.0), "0.98 GB");
    assert_eq!(fmt::bytes_f(999.94 * 1024.0 * 1024.0), "999.9 MB");
    assert_eq!(fmt::rate(999.6 * 1024.0), "1.0 MB/s");
    assert_eq!(fmt::power(9.996), "10.0 W");
    assert_eq!(fmt::power(9.994), "9.99 W");
}

#[test]
fn a_total_is_the_sum_of_the_parts_shown_beside_it() {
    // 2.6 and 5.6 KB/s each round up; their total must read 9, not 8.
    let (total, first, second) = fmt::rate_parts(2.6 * 1024.0, 5.6 * 1024.0);
    assert_eq!(first, "3 KB/s");
    assert_eq!(second, "6 KB/s");
    assert_eq!(total, "9 KB/s");
    // All three share the total's unit.
    let (total, first, second) = fmt::rate_parts(1.26 * 1024.0 * 1024.0, 300.0 * 1024.0);
    assert_eq!(total, "1.6 MB/s");
    assert_eq!(first, "1.3 MB/s");
    assert_eq!(second, "0.3 MB/s");
}

#[test]
fn network_rates_can_be_written_in_bits() {
    // The choice only reaches the network's own figures; disk rates stay in bytes.
    fmt::set_network_bits(true);
    assert_eq!(fmt::net_rate(0.0), "0 Kbps");
    assert_eq!(fmt::net_rate(100.0), "<1 Kbps");
    assert_eq!(fmt::net_rate(125_000.0), "1.0 Mbps");
    assert_eq!(fmt::net_rate(12_500_000.0), "100.0 Mbps");
    assert_eq!(fmt::rate(125_000.0), "122 KB/s");
    let (total, down, up) = fmt::net_rate_parts(100_000.0, 25_000.0);
    assert_eq!((total.as_str(), down.as_str(), up.as_str()), ("1.0 Mbps", "0.8 Mbps", "0.2 Mbps"));
    fmt::set_network_bits(false);
    assert_eq!(fmt::net_rate(125_000.0), "122 KB/s");
}

#[test]
fn readings_that_are_not_numbers_do_not_crash() {
    assert_eq!(fmt::percent(f64::NAN), "—");
    assert_eq!(fmt::percent(f64::INFINITY), "—");
    assert_eq!(fmt::temperature(f64::NAN, false), "—");
    assert_eq!(fmt::cpu(f64::INFINITY), "—");
    assert_eq!(fmt::power(f64::NAN), "—");
    assert_eq!(fmt::duration(f64::INFINITY), "—");
    assert_eq!(fmt::whole(f64::NAN), 0);
    assert_eq!(fmt::bytes_f(f64::NAN), "0 B");
}

#[test]
fn percent_and_cpu() {
    assert_eq!(fmt::percent(0.126), "13%");
    assert_eq!(fmt::percent(1.0), "100%");
    assert_eq!(fmt::cpu(0.01), "0.0%");
    assert_eq!(fmt::cpu(12.34), "12.3%");
    assert_eq!(fmt::cpu(250.4), "250%");
}

#[test]
fn durations() {
    assert_eq!(fmt::duration(45.0), "45s");
    assert_eq!(fmt::duration(600.0), "10m");
    assert_eq!(fmt::duration(3.0 * 3600.0 + 120.0), "3h 2m");
    assert_eq!(fmt::duration(2.0 * 86400.0 + 5.0 * 3600.0), "2d 5h");
    assert_eq!(fmt::cpu_time(125.5), "2:05.50");
    assert_eq!(fmt::cpu_time(3723.0), "1:02:03");
}

#[test]
fn temperature_and_power() {
    assert_eq!(fmt::temperature(40.0, false), "40°C");
    assert_eq!(fmt::temperature(100.0, true), "212°F");
    assert_eq!(fmt::power(0.0), "0.00 W");
    assert_eq!(fmt::power(0.25), "0.25 W");
    assert_eq!(fmt::power(5.5), "5.50 W");
    assert_eq!(fmt::power(31.52), "31.5 W");
}

#[test]
fn counts_are_grouped() {
    assert_eq!(fmt::count(0), "0");
    assert_eq!(fmt::count(999), "999");
    assert_eq!(fmt::count(1234), "1,234");
    assert_eq!(fmt::count(1234567), "1,234,567");
}

// MARK: - History

#[test]
fn ring_buffer_keeps_newest_in_order() {
    let mut buffer = RingBuffer::new(3);
    assert_eq!(buffer.last(), None);
    for v in 1..=5 {
        buffer.push(v);
    }
    assert_eq!(buffer.elements(), vec![3, 4, 5]);
    assert_eq!(buffer.last(), Some(&5));
    assert_eq!(buffer.suffix(2), vec![4, 5]);
    assert_eq!(buffer.suffix(10), vec![3, 4, 5]);
}

#[test]
fn ring_buffer_reads_from_a_cutoff_in_place() {
    let mut buffer = RingBuffer::new(5);
    for v in 1..=8 {
        buffer.push(v);
    }
    assert_eq!(buffer.since(|v| *v >= 6), vec![6, 7, 8]);
    assert_eq!(buffer.since(|v| *v >= 1), vec![4, 5, 6, 7, 8]);
    assert!(buffer.since(|v| *v >= 9).is_empty());
    assert!(RingBuffer::<i32>::new(3).since(|_| true).is_empty());
}

#[test]
fn ring_buffer_before_it_wraps() {
    let mut buffer = RingBuffer::new(4);
    buffer.push(7);
    buffer.push(8);
    assert_eq!(buffer.elements(), vec![7, 8]);
    assert_eq!(buffer.last(), Some(&8));
}

#[test]
fn minute_records_round_trip() {
    let values: Vec<f32> = (0..MinuteRecord::FIELD_COUNT).map(|i| i as f32 * 1.5).collect();
    let reversed: Vec<f32> = values.iter().rev().copied().collect();
    let records = vec![MinuteRecord::new(1_800_000_000.0, &values), MinuteRecord::new(1_800_000_060.0, &reversed)];
    let mut data = Vec::new();
    for r in &records {
        data.extend(r.encoded());
    }
    assert_eq!(data.len(), MinuteRecord::BYTE_SIZE * 2);
    assert_eq!(MinuteRecord::decode(&data, MinuteRecord::FIELD_COUNT), records);
}

#[test]
fn decoding_ignores_a_truncated_tail() {
    let record = MinuteRecord::new(1_800_000_000.0, &[1.0; MinuteRecord::FIELD_COUNT]);
    let mut data = record.encoded();
    data.extend([1, 2, 3]);
    assert_eq!(MinuteRecord::decode(&data, MinuteRecord::FIELD_COUNT), vec![record]);
}

pub fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("velm-test-{}-{}", sys::new_uuid(), name))
}

fn values(pairs: &[(MetricKey, f64)]) -> HashMap<MetricKey, f64> {
    pairs.iter().copied().collect()
}

#[test]
fn store_averages_each_minute_and_persists() {
    let path = temp_path("history.velm");
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    {
        let store = HistoryStore::new(Some(path.clone()), 30, false);
        assert!(store.add(start + 1.0, &values(&[(MetricKey::Cpu, 0.2)])).is_none());
        assert!(store.add(start + 30.0, &values(&[(MetricKey::Cpu, 0.4)])).is_none());
        let finished = store.add(start + 61.0, &values(&[(MetricKey::Cpu, 0.9)]));
        assert!(finished.is_some());
        assert!((finished.unwrap().value(MetricKey::Cpu) - 0.3).abs() < 0.0001);
        store.flush();
        assert_eq!(store.snapshot().len(), 2);
    }
    // A fresh store reads back what the first one wrote.
    let reopened = HistoryStore::new(Some(path.clone()), 30, false);
    assert_eq!(reopened.snapshot().len(), 2);
    assert!((reopened.snapshot()[1].value(MetricKey::Cpu) - 0.9).abs() < 0.0001);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}.lock", path.display()));
}

#[test]
fn a_reading_that_was_missing_stays_missing() {
    let store = HistoryStore::new(None, 30, false);
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    // Power is reported in only one of the two samples, and GPU in neither.
    store.add(start + 1.0, &values(&[(MetricKey::Cpu, 0.2), (MetricKey::Power, 12.0)]));
    store.add(start + 30.0, &values(&[(MetricKey::Cpu, 0.4)]));
    let record = store.add(start + 61.0, &values(&[(MetricKey::Cpu, 0.9)])).unwrap();
    assert!((record.value(MetricKey::Power) - 12.0).abs() < 0.001);
    assert!(record.value(MetricKey::Gpu).is_nan());
    // A missing minute leaves a gap in the series instead of a zero.
    assert!(history::series(&store.snapshot(), MetricKey::Gpu, start - 60.0, 400, false).is_empty());
}

// MARK: - Filters

fn subject() -> QuerySubject {
    QuerySubject {
        name: "Google Chrome".into(),
        path: "/Applications/Google Chrome.app".into(),
        cpu: 42.0,
        memory: 2 << 30,
        power: 1.5,
        network: 4096.0,
        disk: 0.0,
        pids: vec![100, 101],
        users: vec!["saud".into()],
        is_suspended: false,
        ports: vec![],
        is_restricted: false,
    }
}

fn q(text: &str) -> ProcessQuery {
    ProcessQuery::new(text)
}

fn m(text: &str, s: &QuerySubject) -> bool {
    q(text).matches(s, false, false)
}

#[test]
fn comparisons_can_include_their_limit_and_skip_unknown_figures() {
    let mut s = subject();
    s.cpu = 10.0;
    assert!(!m("cpu>10", &s));
    assert!(m("cpu>=10", &s));
    assert!(m("cpu<=10", &s));
    // The typeface draws >= and <= as ligatures; the symbols they look like work too.
    assert!(m("cpu≥10", &s));
    assert!(m("cpu ≤ 10", &s));
    assert!(q("cpu≥10").unrecognised.is_empty());
    // A figure macOS keeps to itself is not "low".
    s.is_restricted = true;
    s.power = 0.0;
    assert!(!m("power<1", &s));
    assert!(!m("disk<1", &s));
    assert!(m("cpu<50", &s));
    // A phrase still being typed is the phrase so far.
    assert!(m("\"google chr", &subject()));
}

#[test]
fn a_filter_can_name_one_process_or_a_section() {
    assert!(q("pid:42").targets_members());
    assert!(q("port:3000 chrome").targets_members());
    assert!(!q("chrome cpu>1").targets_members());
    // Sections are shown by the table itself, not filtered for.
    assert_eq!(q("is:background").unrecognised, vec!["is:background"]);
}

#[test]
fn words_that_cannot_be_read_are_reported() {
    assert_eq!(q("chrome mem>1gig").unrecognised, vec!["mem>1gig"]);
    assert_eq!(q("cpu>abc").unrecognised, vec!["cpu>abc"]);
    assert_eq!(q("is:asleep").unrecognised, vec!["is:asleep"]);
    assert_eq!(q("pid:abc port:x").unrecognised, vec!["pid:abc", "port:x"]);
    assert!(q("chrome cpu>10 is:suspended").unrecognised.is_empty());
    // What could be read still filters.
    assert!(!q("chrome mem>1gig").is_empty());
    assert!(q("mem>1gig").is_empty());
}

#[test]
fn empty_query_matches_everything() {
    assert!(q("").is_empty());
    assert!(m("   ", &subject()));
}

#[test]
fn text_matches_name_or_path_ignoring_case() {
    assert!(m("chrome", &subject()));
    // A plain word is not looked for in the folders above the file; a path is.
    assert!(!m("applications", &subject()));
    assert!(m("/applications", &subject()));
    assert!(m("name:chrome", &subject()));
    assert_eq!(q("type:app cpu=10").unrecognised, vec!["type:app", "cpu=10"]);
    // Figures and states are skipped when asking which process a filter is about.
    assert!(q("chrome cpu>999").matches(&subject(), true, false));
    assert!(!q("cpu>999").has_identity_terms());
    assert!(!m("safari", &subject()));
    assert!(m("\"google chrome\"", &subject()));
}

#[test]
fn comparisons() {
    let s = subject();
    assert!(m("cpu>10", &s));
    assert!(!m("cpu>50", &s));
    assert!(m("cpu<50", &s));
    assert!(m("mem>1GB", &s));
    assert!(!m("memory>4gb", &s));
    assert!(m("power>1", &s));
    assert!(!m("power>2w", &s));
    assert!(m("power>500mw", &s));
    assert!(m("net>1k", &s));
}

#[test]
fn terms_combine_with_and() {
    assert!(m("chrome cpu>10 mem>1GB", &subject()));
    assert!(!m("chrome cpu>90", &subject()));
}

#[test]
fn keyed_terms() {
    let mut with_ports = subject();
    with_ports.ports = vec![3000, 8080];
    let mut suspended = subject();
    suspended.is_suspended = true;
    assert!(m("pid:101", &subject()));
    assert!(!m("pid:7", &subject()));
    assert!(m("user:SAUD", &subject()));
    assert!(!m("user:root", &subject()));
    assert!(m("port:3000", &with_ports));
    assert!(!m("port:3000", &subject()));
    assert!(m("is:suspended", &suspended));
    assert!(!m("is:suspended", &subject()));
    assert!(m("not:suspended", &subject()));
    assert!(!m("not:suspended", &suspended));
}

#[test]
fn size_parsing() {
    assert_eq!(query::parse_size("1GB"), Some((1024 * 1024 * 1024) as f64));
    assert_eq!(query::parse_size("500mb"), Some((500 * 1024 * 1024) as f64));
    assert_eq!(query::parse_size("1.5g"), Some(1.5 * 1024.0 * 1024.0 * 1024.0));
    assert_eq!(query::parse_size("200"), Some((200 * 1024 * 1024) as f64));
    assert_eq!(query::parse_size("64k"), Some((64 * 1024) as f64));
    assert_eq!(query::parse_size("abc"), None);
    assert_eq!(query::parse_size("5parsecs"), None);
}

#[test]
fn tokenizer_keeps_quotes_whole() {
    assert_eq!(query::tokenize("chrome /opt/bin \"c d\" cpu>1"), vec!["chrome", "/opt/bin", "\"c d\"", "cpu>1"]);
}

fn thing(cpu: f64, memory: u64, suspended: bool) -> QuerySubject {
    QuerySubject {
        name: "Thing".into(),
        path: "/bin/thing".into(),
        cpu,
        memory,
        pids: vec![1],
        users: vec!["me".into()],
        is_suspended: suspended,
        ..Default::default()
    }
}

#[test]
fn spaces_around_a_comparison_are_ignored() {
    let query = q("cpu > 10 mem >= 1 GB");
    assert!(query.unrecognised.is_empty());
    assert!(query.matches(&thing(20.0, 2 << 30, false), false, false));
    assert!(!query.matches(&thing(20.0, 1 << 20, false), false, false));
    assert!(!query.matches(&thing(5.0, 2 << 30, false), false, false));
}

#[test]
fn a_name_after_a_figure_is_still_a_name() {
    let query = q("cpu>10 thing");
    assert!(query.unrecognised.is_empty());
    assert!(query.matches(&thing(20.0, 0, false), false, false));
}

#[test]
fn the_start_of_a_state_is_enough() {
    assert!(m("is:susp", &thing(0.0, 0, true)));
    assert!(!m("is:susp", &thing(0.0, 0, false)));
    assert!(q("is:s").unrecognised.is_empty());
    assert_eq!(q("is:x").unrecognised, vec!["is:x"]);
    assert!(q("is: suspended").unrecognised.is_empty());
}

#[test]
fn rates_may_be_written_as_the_table_shows_them() {
    for text in ["net > 1 MB/s", "disk>20 KB/s", "net>100KB/s"] {
        assert!(q(text).unrecognised.is_empty(), "{text}");
        assert_eq!(query::words(text).len(), 1, "{text}");
    }
}

#[test]
fn spaces_are_dropped_only_where_they_split_one_term() {
    assert_eq!(query::normalise("cpu >10  (mem < 2 gb port: 3000"), "cpu>10 (mem<2gb port:3000");
    assert_eq!(query::normalise("Memory >= 1.5 GB/s chrome"), "Memory>=1.5GB/s chrome");
    // Not a field, not an operator the filter has, not a unit: left as they are.
    assert_eq!(query::normalise("xcpu > 10"), "xcpu > 10");
    assert_eq!(query::normalise("cpu = 10"), "cpu = 10");
    assert_eq!(query::normalise("cpu>10 gigs"), "cpu>10 gigs");
}

// MARK: - Parsers

#[test]
fn ps_cpu_time_formats() {
    assert_eq!(processes::parse_cpu_time("0:02.11"), Some(2.11));
    assert_eq!(processes::parse_cpu_time("45:39.70"), Some((45 * 60) as f64 + 39.70));
    assert_eq!(processes::parse_cpu_time("1:02:03.00"), Some(3723.0));
    assert_eq!(processes::parse_cpu_time("2-01:00:00.00"), Some((2 * 86400 + 3600) as f64));
    assert_eq!(processes::parse_cpu_time("garbage"), None);
}

#[test]
fn ps_rows() {
    let (pid, cpu_time, memory) = processes::parse_ps("  341     27:22.72  64336").unwrap();
    assert_eq!(pid, 341);
    assert_eq!(memory, 64336 * 1024);
    assert!((cpu_time - 1642.72).abs() < 0.001);
    assert!(processes::parse_ps("not a row").is_none());
}

#[test]
fn nettop_rows() {
    let (pid, bin, bout) = parse_nettop_line("mDNSResponder.487,88799705,45556453,").unwrap();
    assert_eq!(pid, 487);
    assert_eq!(bin, 88_799_705.0);
    assert_eq!(bout, 45_556_453.0);
    // Process names can contain dots and spaces; the pid is always after the last dot.
    assert_eq!(parse_nettop_line("Google Chrome H.1234,10,20,").unwrap().0, 1234);
    assert_eq!(parse_nettop_line("com.apple.WebKit.555,1,2,").unwrap().0, 555);
    assert!(parse_nettop_line(",bytes_in,bytes_out,").is_none());
}

#[test]
fn battery_health_from_profiler() {
    let json = r#"{"SPPowerDataType":[{"_name":"spbattery_information","sppower_battery_health_info":{"sppower_battery_cycle_count":54,"sppower_battery_health":"Good","sppower_battery_health_maximum_capacity":"98%"}}]}"#;
    let (health, condition) = parse_profiler(json.as_bytes());
    assert_eq!(health, Some(98));
    assert_eq!(condition.as_deref(), Some("Good"));
    assert_eq!(parse_profiler(b"{}").0, None);
    assert_eq!(parse_profiler(b"").0, None);
    assert_eq!(parse_profiler(b"[1,2,3]").1, None);
}

#[test]
fn smc_temperature_keys() {
    use velm_core::sensors::describe_smc;
    assert_eq!(describe_smc("Tg1Y").unwrap(), ("GPU sensor Tg1Y".to_string(), SensorGroup::Gpu));
    assert_eq!(describe_smc("Tp0C").unwrap().1, SensorGroup::Cpu);
    assert_eq!(describe_smc("Tm2n").unwrap().1, SensorGroup::Cpu);
    assert_eq!(describe_smc("Ts0a").unwrap().1, SensorGroup::Cpu);
    assert_eq!(describe_smc("Ts1P").unwrap(), ("Palm rest 2".to_string(), SensorGroup::Enclosure));
    assert_eq!(describe_smc("TB0T").unwrap(), ("Battery cell 1".to_string(), SensorGroup::Battery));
    assert_eq!(describe_smc("TN03").unwrap(), ("SSD flash 4".to_string(), SensorGroup::Storage));
    assert_eq!(describe_smc("TW0P").unwrap().1, SensorGroup::Wireless);
    assert_eq!(describe_smc("TCHP").unwrap().1, SensorGroup::Charger);
    // Copies of the HID dies, limits and keys of unknown meaning are left out.
    for key in ["TPD0", "TRDX", "TUD4", "TVMX", "TR0Z", "TaLP", "TD00", "PSTR", "Tg"] {
        assert!(describe_smc(key).is_none(), "{key}");
    }
}

#[test]
fn clock_speeds_read_naturally() {
    assert_eq!(velm_core::format::clock(338.0), "338 MHz");
    assert_eq!(velm_core::format::clock(999.6), "1.00 GHz");
    assert_eq!(velm_core::format::clock(4608.0), "4.61 GHz");
    assert_eq!(velm_core::format::clock(0.0), "—");
}

#[test]
fn speed_tables_are_matched_to_clusters() {
    use velm_core::ioreport::{choose_table, decode_table};
    let words = |pairs: &[(u32, u32)]| pairs.iter().flat_map(|(f, v)| f.to_le_bytes().into_iter().chain(v.to_le_bytes())).collect::<Vec<u8>>();
    // CPU tables count in kilohertz, the GPU's in hertz with an "off" entry first.
    assert_eq!(decode_table("voltage-states5-sram", &words(&[(1_308_000, 760), (4_608_000, 1000)])), vec![1308.0, 4608.0]);
    assert_eq!(decode_table("voltage-states9", &words(&[(0, 125), (338_000_000, 585)])), vec![338.0]);
    let mut tables = std::collections::HashMap::new();
    tables.insert("voltage-states5-sram".to_string(), (0..20).map(|i| 1300.0 + i as f64 * 160.0).collect::<Vec<f64>>());
    tables.insert("voltage-states22-sram".to_string(), (0..15).map(|i| 1344.0 + i as f64 * 200.0).collect::<Vec<f64>>());
    tables.insert("voltage-states9".to_string(), vec![338.0, 1620.0]);
    // The top tier keeps table 5; a middle tier takes the table with as many speeds as states.
    assert_eq!(choose_table(&tables, "PCPU", 20, true).unwrap().len(), 20);
    assert_eq!(choose_table(&tables, "MCPU", 15, true).unwrap()[0], 1344.0);
    assert!(choose_table(&tables, "MCPU", 7, true).is_none());
    assert_eq!(choose_table(&tables, "GPU", 15, false).unwrap(), vec![338.0, 1620.0]);
}

#[test]
fn the_headline_is_the_chip() {
    let mut s = velm_core::models::SensorSnapshot {
        temperatures: vec![
            TemperatureReading { name: "Chip die 1".into(), group: SensorGroup::Cpu, celsius: 41.0 },
            TemperatureReading { name: "Charger".into(), group: SensorGroup::Charger, celsius: 52.0 },
        ],
        ..Default::default()
    };
    assert_eq!(s.hottest().unwrap().name, "Chip die 1");
    assert_eq!(s.chip_count(), 1);
    s.temperatures.remove(0);
    assert_eq!(s.hottest().unwrap().name, "Charger");
}

#[test]
fn sensor_names() {
    assert_eq!(describe("PMU tdie6").unwrap(), ("Chip die 6".to_string(), SensorGroup::Cpu));
    assert_eq!(describe("NAND CH0 temp").unwrap().1, SensorGroup::Storage);
    assert_eq!(describe("gas gauge battery").unwrap().0, "Battery");
    // Calibration channels are not real temperatures.
    assert!(describe("PMU tcal").is_none());
    // Vendor names become something a person can read, and keep their number.
    assert_eq!(describe("GPU MTR Temp Sensor1").unwrap(), ("Graphics 1".to_string(), SensorGroup::Gpu));
    assert_eq!(describe("SOC MTR Temp Sensor2").unwrap().0, "Chip 2");
    assert_eq!(plain("Ambient MTR Temp Sensor3"), "Ambient 3");
    assert_eq!(plain("AIRFLOW"), "Airflow");
    assert_eq!(plain("sensor"), "Sensor");
}

#[test]
fn bind_addresses_are_written_as_lsof_does() {
    assert_eq!(processes::address_v4(&[127, 0, 0, 1]), "127.0.0.1");
    assert_eq!(processes::address_v4(&[192, 168, 1, 20]), "192.168.1.20");
    assert_eq!(processes::address_v4(&[0, 0, 0, 0]), "*");
    let mut one = [0u8; 16];
    one[15] = 1;
    assert_eq!(processes::address_v6(&one), "[::1]");
    assert_eq!(processes::address_v6(&[0u8; 16]), "*");
    let mut mapped = [0u8; 16];
    mapped[10] = 0xff;
    mapped[11] = 0xff;
    mapped[12..].copy_from_slice(&[127, 0, 0, 1]);
    assert_eq!(processes::address_v6(&mapped), "127.0.0.1");
}

#[test]
fn times_are_dates_not_words() {
    let now = velm_core::time::make(2026, 12, 1, 15, 0, 0);
    assert_eq!(velm_core::format::when(velm_core::time::make(2026, 12, 1, 9, 5, 7), now), "09:05:07");
    assert_eq!(velm_core::format::when(velm_core::time::make(2026, 11, 30, 23, 10, 5), now), "2026-11-30 23:10:05");
    assert_eq!(velm_core::format::when_minute(velm_core::time::make(2026, 11, 2, 8, 0, 0), now), "2026-11-02 08:00");
}

#[test]
fn loopback_addresses() {
    // 127.0.0.1 and 127.5.6.7, in network byte order as the kernel stores them.
    assert!(is_loopback_v4(0x0100_007f));
    assert!(is_loopback_v4(0x0706_057f));
    // 0.0.0.0 (every interface) and 192.168.1.20 can be reached from the network.
    assert!(!is_loopback_v4(0));
    assert!(!is_loopback_v4(0x1401_a8c0));
    let mut one = [0u8; 16];
    one[15] = 1;
    assert!(is_loopback_v6(&one));
    assert!(!is_loopback_v6(&[0u8; 16]));
    let mut mapped = [0u8; 16];
    mapped[10] = 0xff;
    mapped[11] = 0xff;
    mapped[12] = 127;
    mapped[15] = 1;
    assert!(is_loopback_v6(&mapped));
    assert!(!is_loopback_v6(&[1, 2, 3]));
}

#[test]
fn versioned_binaries_are_named_after_the_tool() {
    assert_eq!(display_name("/Users/me/.local/share/claude/versions/2.1.332"), "claude");
    assert_eq!(display_name("/opt/tool/releases/3.2/bin/1.0"), "tool");
    assert_eq!(display_name("/usr/bin/ssh"), "ssh");
    assert_eq!(display_name("/Applications/Safari.app/Contents/MacOS/Safari"), "Safari");
    assert_eq!(display_name("/7"), "7");
    assert_eq!(display_name("/System/Library/Frameworks/QuickLook.framework/com.apple.quicklook.ThumbnailsAgent"), "ThumbnailsAgent");
    assert_eq!(display_name("/usr/bin/a.b.c"), "a.b.c");
}

#[test]
fn bundle_and_system_paths() {
    assert_eq!(bundle_path("/Applications/Safari.app/Contents/MacOS/Safari").as_deref(), Some("/Applications/Safari.app"));
    assert_eq!(bundle_path("/Applications/A.app/Contents/Frameworks/B.app/Contents/MacOS/B").as_deref(), Some("/Applications/A.app"));
    assert_eq!(bundle_path("/usr/bin/ssh"), None);
    assert!(is_system_path("/usr/libexec/logd"));
    assert!(is_system_path("/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock"));
    assert!(!is_system_path("/System/Applications/Mail.app/Contents/MacOS/Mail"));
    assert!(!is_system_path("/Applications/Xcode.app/Contents/MacOS/Xcode"));
    assert!(!is_system_path("/opt/homebrew/bin/node"));
}

// MARK: - Grouping and insights

pub fn process(pid: Pid, responsible: Option<Pid>, name: &str, path: &str, cpu: f64, memory: u64) -> ProcessSample {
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
fn helpers_roll_up_into_the_responsible_app() {
    let groups = processes::group(&[
        process(10, None, "Safari", "/Applications/Safari.app/Contents/MacOS/Safari", 5.0, 100),
        process(11, Some(10), "com.apple.WebKit.WebContent", "/System/Library/Frameworks/WebKit.framework/WebContent", 20.0, 300),
        process(12, Some(10), "com.apple.WebKit.Networking", "/System/Library/Frameworks/WebKit.framework/Networking", 1.0, 50),
        process(20, None, "logd", "/usr/libexec/logd", 2.0, 10),
    ]);
    assert_eq!(groups.len(), 2);
    let safari = groups.iter().find(|g| g.name == "Safari").unwrap();
    let mut pids = safari.pids.clone();
    pids.sort();
    assert_eq!(pids, vec![10, 11, 12]);
    assert_eq!(safari.cpu, 26.0);
    assert_eq!(safari.memory, 450);
    assert_eq!(safari.bundle_path.as_deref(), Some("/Applications/Safari.app"));
    assert!(!safari.is_system);
    assert!(groups.iter().find(|g| g.name == "logd").unwrap().is_system);
}

#[test]
fn copies_of_one_daemon_share_a_row() {
    let groups = processes::group(&[
        process(30, None, "mdworker_shared", "/System/Library/mdworker_shared", 1.0, 0),
        process(31, None, "mdworker_shared", "/System/Library/mdworker_shared", 2.0, 0),
    ]);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].process_count(), 2);
    assert_eq!(groups[0].cpu, 3.0);
}

#[test]
fn a_group_is_suspended_when_any_of_its_processes_is() {
    let mut stopped = process(61, None, "worker", "/usr/local/bin/worker", 0.0, 0);
    stopped.is_suspended = true;
    let groups = processes::group(&[process(60, None, "worker", "/usr/local/bin/worker", 0.0, 0), stopped]);
    assert_eq!(groups.len(), 1);
    assert!(groups[0].is_suspended);
}

fn snapshot(at: f64, apps: Vec<ProcessSample>, pressure: MemoryPressure, cpu: f64) -> Snapshot {
    let mut s = Snapshot { date: at, ..Default::default() };
    s.cpu.user = cpu;
    s.memory.total = 16 << 30;
    s.memory.app = 6 << 30;
    s.memory.pressure = pressure;
    // Eight cores, so a share of the Mac comes out the same on any machine the tests run on.
    s.cpu.cores = vec![CoreLoad { kind: CoreKind::Performance, user: 0.0, system: 0.0 }; 8];
    s.processes = std::sync::Arc::new(ProcessSnapshot { apps: processes::group(&apps), processes: apps });
    s
}

fn quiet(at: f64) -> Snapshot {
    snapshot(at, vec![], MemoryPressure::Normal, 0.1)
}

fn with_apps(at: f64, apps: Vec<ProcessSample>) -> Snapshot {
    snapshot(at, apps, MemoryPressure::Normal, 0.1)
}

#[test]
fn a_quiet_mac_is_healthy() {
    let (health, insights) = InsightEngine::new().evaluate(&quiet(sys::now()));
    assert!(insights.is_empty());
    assert_eq!(health.score, 100);
    assert_eq!(health.severity, Severity::Good);
}

#[test]
fn memory_pressure_is_reported() {
    let (health, insights) = InsightEngine::new().evaluate(&snapshot(sys::now(), vec![], MemoryPressure::Critical, 0.1));
    assert_eq!(insights[0].id, "memory.pressure");
    assert_eq!(insights[0].severity, Severity::Critical);
    assert!(health.score <= 60);
    assert_eq!(health.severity, Severity::Critical);
}

fn hog(cpu: f64) -> Vec<ProcessSample> {
    vec![process(40, None, "Renderer", "/Applications/Render.app/Contents/MacOS/Render", cpu, 1 << 30)]
}

#[test]
fn a_busy_app_is_only_flagged_once_it_persists() {
    let mut engine = InsightEngine::new();
    let start = sys::now();
    assert!(engine.evaluate(&with_apps(start, hog(180.0))).1.is_empty());
    assert!(engine.evaluate(&with_apps(start + 60.0, hog(180.0))).1.is_empty());
    let later = engine.evaluate(&with_apps(start + 125.0, hog(180.0))).1;
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].title, "Render: CPU above 10% for 2m");
    // One quiet reading does not clear it; ten quiet seconds do, and the clock restarts.
    assert_eq!(engine.evaluate(&with_apps(start + 130.0, hog(3.0))).1.len(), 1);
    assert!(engine.evaluate(&with_apps(start + 141.0, hog(3.0))).1.is_empty());
    assert!(engine.evaluate(&with_apps(start + 145.0, hog(180.0))).1.is_empty());
}

#[test]
fn fast_memory_growth_is_flagged() {
    let mut engine = InsightEngine::new();
    let start = sys::now();
    let app = |memory: u64| vec![process(50, None, "Leaky", "/Applications/Leaky.app/Contents/MacOS/Leaky", 1.0, memory)];
    engine.evaluate(&with_apps(start, app(1 << 30)));
    engine.evaluate(&with_apps(start + 61.0, app((1.2 * (1u64 << 30) as f64) as u64)));
    // A moment of it is not an alert; a minute of it is.
    assert!(engine.evaluate(&with_apps(start + 300.0, app(3 << 30))).1.is_empty());
    let result = engine.evaluate(&with_apps(start + 361.0, app(3 << 30))).1;
    assert!(result.iter().any(|i| i.id.starts_with("growth.")));
    // Given back, it clears.
    assert!(engine.evaluate(&with_apps(start + 370.0, app(1 << 30))).1.is_empty());
}

#[test]
fn heat_has_to_last_and_has_to_clear_properly() {
    let mut engine = InsightEngine::new();
    let start = sys::now();
    let mut hot = |celsius: f64, after: f64| -> Vec<Insight> {
        let mut s = quiet(start + after);
        s.sensors.temperatures =
            vec![TemperatureReading { name: "Chip die 1".into(), group: SensorGroup::Cpu, celsius }];
        engine.evaluate(&s).1
    };
    // One hot reading is not an alert; half a minute of them is.
    assert!(hot(107.0, 0.0).is_empty());
    assert!(hot(107.0, 10.0).is_empty());
    assert_eq!(hot(107.0, 31.0)[0].id, "thermal");
    // Dipping just under the limit does not clear it, so it cannot flap.
    assert_eq!(hot(103.0, 35.0)[0].id, "thermal");
    assert_eq!(hot(106.0, 40.0)[0].id, "thermal");
    // Well below, it clears, and has to last again before it returns.
    assert!(hot(80.0, 45.0).is_empty());
    assert!(hot(107.0, 50.0).is_empty());
}

#[test]
fn alerts_use_the_chosen_temperature_unit() {
    let mut engine = InsightEngine::new();
    engine.thresholds.hot_seconds = 0.0;
    engine.thresholds.fahrenheit = true;
    let mut s = quiet(sys::now());
    s.sensors.temperatures =
        vec![TemperatureReading { name: "Chip die 1".into(), group: SensorGroup::Cpu, celsius: 110.0 }];
    assert!(engine.evaluate(&s).1[0].detail.contains("230°F"));
}

#[test]
fn alerts_saved_in_old_wording_are_reworded() {
    use velm_core::insights::{modernize, Insight};
    let old = |id: &str, severity: Severity, title: &str, detail: &str| Insight {
        id: id.into(),
        severity,
        title: title.into(),
        detail: detail.into(),
        symbol: String::new(),
        since: 0.0,
        app_id: None,
    };
    let cases = [
        (old("cpu./x/cloudd", Severity::Warning, "cloudd is working hard", "Using 97.1% of one core."), "cloudd: CPU above the alert limit for 2m", "97.1% of one core when raised."),
        (
            old("cpu.saturated", Severity::Warning, "Every core is busy", "The processor has been above 90%. T3 Code (Beta) leads at 1532% of one core."),
            "Total CPU at or above 90% for 2m",
            "Total CPU at or above 90% for 2m. Top app: T3 Code (Beta) at 1532% of one core.",
        ),
        (old("growth./a/Ardia.app", Severity::Warning, "Ardia is growing fast", "Up 1.52 GB in 3m, now 2.78 GB."), "Ardia: memory up 1 GB or more in 15m", "+1.52 GB in 3m, then 2.78 GB."),
        (
            old("memory.pressure", Severity::Warning, "Memory is under pressure", "76% of memory is in use with 2.09 GB swapped. T3 Code (Beta) is using 1.64 GB."),
            "Memory pressure: warning",
            "76% used, swap 2.09 GB. Largest app: T3 Code (Beta) at 1.64 GB.",
        ),
        (
            old("memory.pressure", Severity::Critical, "Memory is critically low", "macOS is compressing and swapping heavily (4.00 GB of swap in use). Xcode is using 9.00 GB."),
            "Memory pressure: critical",
            "Swap 4.00 GB in use. Largest app: Xcode at 9.00 GB.",
        ),
        (old("thermal", Severity::Warning, "Your Mac is running hot", "Chip die 1 is at 106°C. Xcode is the busiest app."), "Hottest sensor above the alert limit for 30s", "Chip die 1 at 106°C. Top app: Xcode."),
        (old("disk.low", Severity::Warning, "Startup disk is nearly full", "40 GB free of 500 GB."), "Startup disk below 10% free", "40 GB free of 500 GB."),
    ];
    for (mut insight, title, detail) in cases {
        assert!(modernize(&mut insight));
        assert_eq!(insight.title, title);
        assert_eq!(insight.detail, detail);
        // Already current: left alone.
        assert!(!modernize(&mut insight));
    }
}

#[test]
fn alert_text_does_not_go_stale() {
    // The wording carries no running duration, only the clock time it began, so a logged alert
    // never reads "for 2m" an hour on.
    let mut engine = InsightEngine::new();
    let start = sys::now();
    engine.evaluate(&with_apps(start, hog(180.0)));
    let detail = engine.evaluate(&with_apps(start + 3600.0, hog(180.0))).1[0].detail.clone();
    let began = velm_core::time::format(start, "%H:%M:%S");
    assert_eq!(detail, format!("22.50% of the Mac's CPU; at or above 10% since {began}."));
}

#[test]
fn low_disk_space_is_flagged() {
    let mut s = quiet(sys::now());
    s.disk.volumes = vec![VolumeInfo {
        name: "Macintosh HD".into(),
        total: 500_000_000_000,
        available: 20_000_000_000,
        is_boot: true,
        file_system: "APFS".into(),
        ..Default::default()
    }];
    let insights = InsightEngine::new().evaluate(&s).1;
    assert_eq!(insights[0].id, "disk.low");
    assert_eq!(insights[0].severity, Severity::Serious);
}

#[test]
fn insights_round_trip_as_swift_wrote_them() {
    let swift = r#"{"id":"thermal","severity":3,"title":"Hot","detail":"d","symbol":"thermometer.high","since":786000000,"appID":"x"}"#;
    let i: Insight = serde_json::from_str(swift).unwrap();
    assert_eq!(i.severity, Severity::Serious);
    assert_eq!(i.since, 786_000_000.0 + 978_307_200.0);
    assert_eq!(i.app_id.as_deref(), Some("x"));
    let back: serde_json::Value = serde_json::to_value(&i).unwrap();
    assert_eq!(back["since"], serde_json::json!(786000000.0));
}

#[test]
fn a_finished_minute_is_appended_in_place_when_nothing_else_holds_the_history() {
    use std::collections::HashMap;
    use std::sync::Arc;
    let store = HistoryStore::new(None, 30, true);
    let values = HashMap::from([(MetricKey::Cpu, 0.5)]);
    let t = 1_800_000_000.0;
    store.add(t, &values);
    assert!(store.add(t + 60.0, &values).is_some());
    let first = Arc::as_ptr(&store.snapshot());
    // Nobody holds a copy: the next minute goes onto the same list.
    assert!(store.add(t + 120.0, &values).is_some());
    let second = store.snapshot();
    assert_eq!(Arc::as_ptr(&second), first);
    assert_eq!(second.len(), 2);
    // A copy held across a minute makes the next append copy everything, which is why the
    // app asks for the list each time rather than keeping one.
    assert!(store.add(t + 180.0, &values).is_some());
    assert_ne!(Arc::as_ptr(&store.snapshot()), Arc::as_ptr(&second));
    assert_eq!(second.len(), 2);
}

#[test]
fn the_fast_map_is_a_map() {
    use velm_core::fasthash::{map_with_capacity, FastMap};
    let mut m: FastMap<String, usize> = map_with_capacity(4);
    for i in 0..2000 {
        m.insert(format!("/Applications/App {i}.app"), i);
    }
    assert_eq!(m.len(), 2000);
    assert_eq!(m.get("/Applications/App 1234.app"), Some(&1234));
    assert_eq!(m.get("/Applications/App 1234.ap"), None);
    // Keys that differ only in length, or by a trailing zero byte, stay apart.
    let mut short: FastMap<&str, u8> = FastMap::default();
    short.insert("a", 1);
    short.insert("a\0", 2);
    short.insert("", 3);
    assert_eq!((short["a"], short["a\0"], short[""]), (1, 2, 3));
}

#[test]
fn only_the_sensors_page_reads_every_sensor() {
    use velm_core::sensors::SensorScope;
    for g in SensorGroup::ALL {
        assert!(SensorScope::All.reads(g));
    }
    // What the sidebar, menu bar, history and heat alert need: the chip, and the battery for
    // when its gauge reports no temperature.
    assert!(SensorScope::Chip.reads(SensorGroup::Cpu));
    assert!(SensorScope::Chip.reads(SensorGroup::Gpu));
    assert!(SensorScope::Chip.reads(SensorGroup::Battery));
    for g in [SensorGroup::Storage, SensorGroup::Wireless, SensorGroup::Charger, SensorGroup::Enclosure, SensorGroup::Other] {
        assert!(!SensorScope::Chip.reads(g), "{g:?}");
    }
}

// MARK: - Live system

/// These read the real machine, so they check shape and sanity rather than exact values. A
/// sandbox that hides other processes cannot run them; set VELM_SKIP_LIVE_TESTS there.
#[test]
fn a_sample_looks_like_a_mac() {
    if std::env::var("VELM_SKIP_LIVE_TESTS").is_ok() {
        return;
    }
    let mut sampler = Sampler::new();
    sampler.sample(&SamplerOptions::default());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let s = sampler.sample(&SamplerOptions::default());

    assert_eq!(s.cpu.cores.len(), sys::processor_count());
    assert!(s.cpu.total() >= 0.0 && s.cpu.total() <= 1.0001);
    assert!((s.cpu.user + s.cpu.system + s.cpu.idle - 1.0).abs() < 0.01);
    assert_eq!(s.memory.total, sys::physical_memory());
    assert!(s.memory.used() > 0 && s.memory.used() <= s.memory.total);
    assert!(s.disk.boot().unwrap().is_boot);
    assert!(s.disk.boot().unwrap().total > 0);
    assert!(s.processes.processes.len() > 20);
    assert!(s.processes.apps.len() <= s.processes.processes.len());
    // Every process belongs to exactly one group.
    assert_eq!(s.processes.apps.iter().map(|a| a.pids.len()).sum::<usize>(), s.processes.processes.len());
    assert!(s.processes.process(std::process::id() as i32).is_some());
    // The loopback interface (index 1) always exists, and its full 64-bit counters only grow.
    let first = velm_core::network::link_counters(1).expect("lo0's counters");
    let second = velm_core::network::link_counters(1).expect("lo0's counters");
    assert!(second.0 >= first.0 && second.1 >= first.1);
    // Throughput is a rate over the gap between the two samples, never negative.
    assert!(s.network.down_rate.is_finite() && s.network.down_rate >= 0.0);
    assert!(s.network.up_rate.is_finite() && s.network.up_rate >= 0.0);
}
