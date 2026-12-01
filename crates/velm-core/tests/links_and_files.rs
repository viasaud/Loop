//! Links, the menu bar's arithmetic, GPU time, and the history file.

use velm_core::link::{PageId, VelmLink};
use velm_core::gputime;
use velm_core::history::{self, HistoryStore, MetricKey, MinuteRecord};
use velm_core::menubar;
use velm_core::sys;
use std::collections::HashMap;

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("velm-test-{}-{}", sys::new_uuid(), name))
}

fn remove(p: &std::path::Path) {
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(format!("{}.lock", p.display()));
}

// MARK: - Links

#[test]
fn links_say_what_to_open() {
    let open = |page, filter: Option<&str>, select_top| VelmLink::Open { page, filter: filter.map(str::to_owned), select_top };
    assert_eq!(VelmLink::parse("velm://popover"), None);
    assert_eq!(VelmLink::parse("velm://open"), Some(open(None, None, false)));
    assert_eq!(VelmLink::parse("velm://open?tab=cpu&filter=chrome&select=top"), Some(open(Some(PageId::Cpu), Some("chrome"), true)));
    assert_eq!(VelmLink::parse("velm://open?filter=cpu%3E10%20chrome"), Some(open(None, Some("cpu>10 chrome"), false)));
    // A page that does not exist is ignored; the window still opens.
    assert_eq!(VelmLink::parse("velm://open?tab=nowhere"), Some(open(None, None, false)));
    // Anything else is not a Velm link.
    assert_eq!(VelmLink::parse("velm://delete"), None);
    assert_eq!(VelmLink::parse("https://open"), None);
    assert_eq!(
        VelmLink::parse("velm://open?tab=background"),
        Some(open(Some(PageId::Background), None, false))
    );
    // A % that is not followed by two hex digits is kept as it is, even before a character that
    // takes several bytes.
    assert_eq!(VelmLink::parse("velm://open?filter=%aé"), Some(open(None, Some("%aé"), false)));
    assert_eq!(VelmLink::parse("velm://open?filter=%C3%A9"), Some(open(None, Some("é"), false)));
}

// MARK: - GPU time

#[test]
fn reads_the_process_number_from_the_creator() {
    assert_eq!(gputime::pid("pid 414, WindowServer"), Some(414));
    assert_eq!(gputime::pid("pid 70414, Velm"), Some(70414));
    assert_eq!(gputime::pid("WindowServer"), None);
    assert_eq!(gputime::pid("pid , nothing"), None);
    assert_eq!(gputime::pid(""), None);
    assert!(gputime::per_process().keys().all(|&p| p >= 0));
}

// MARK: - Menu bar

#[test]
fn the_graph_shows_an_idle_mac() {
    // Under a straight scale 1% and 12% would be the same stub; here they differ.
    let heights: Vec<f64> = [0.0, 0.01, 0.04, 0.12, 0.25, 0.5, 1.0].iter().map(|&f| menubar::bar_height(f, 13.0)).collect();
    assert_eq!(heights, vec![1.0, 1.0, 3.0, 5.0, 7.0, 9.0, 13.0]);
    assert_eq!(menubar::bar_height(f64::NAN, 13.0), 1.0);
    assert_eq!(menubar::bar_height(7.0, 13.0), 13.0);
}

#[test]
fn bars_are_the_busiest_of_their_readings_newest_last() {
    // Ten readings, three bars of two: the oldest readings fall off the left.
    assert_eq!(menubar::bars(&[9.0, 9.0, 9.0, 9.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3, 2), vec![2.0, 4.0, 6.0]);
    // Too few readings: empty bars on the left, and a short first group still counts.
    assert_eq!(menubar::bars(&[0.5, 0.2, 0.7], 4, 2), vec![0.0, 0.0, 0.5, 0.7]);
    assert_eq!(menubar::bars(&[], 2, 3), vec![0.0, 0.0]);
    // Ten bars always span a minute.
    assert_eq!(menubar::readings_per_bar(1.0, 10), 6);
    assert_eq!(menubar::readings_per_bar(2.0, 10), 3);
    assert_eq!(menubar::readings_per_bar(5.0, 10), 1);
    assert_eq!(menubar::bar_height(0.03, 14.0), 2.0);
    assert_eq!(menubar::bar_height(1.0, 14.0), 14.0);
}

// MARK: - The history file

fn cpu(v: f64) -> HashMap<MetricKey, f64> {
    HashMap::from([(MetricKey::Cpu, v)])
}

#[test]
fn store_drops_records_older_than_retention() {
    let path = temp("old.velm");
    let values = vec![0.5f32; MinuteRecord::FIELD_COUNT];
    let mut data = history::header(MinuteRecord::FIELD_COUNT);
    data.extend(MinuteRecord::new(sys::now() - 40.0 * 86400.0, &values).encoded());
    data.extend(MinuteRecord::new(sys::now() - 3600.0, &values).encoded());
    std::fs::write(&path, &data).unwrap();
    assert_eq!(HistoryStore::new(Some(path.clone()), 30, false).snapshot().len(), 1);
    // The file was rewritten without the old record.
    assert_eq!(std::fs::read(&path).unwrap().len(), history::HEADER_SIZE + MinuteRecord::BYTE_SIZE);
    remove(&path);
}

#[test]
fn series_thins_without_losing_the_peak() {
    let now = (sys::now() / 60.0).floor() * 60.0;
    let mut records: Vec<MinuteRecord> =
        (0..1000).map(|i| MinuteRecord::new(now - (1000 - i) as f64 * 60.0, &[0.2; MinuteRecord::FIELD_COUNT])).collect();
    // One minute far above the rest, in the middle of a long stretch.
    records[517] = MinuteRecord::new(records[517].timestamp, &[0.9; MinuteRecord::FIELD_COUNT]);
    let since = now - 1000.0 * 60.0;
    let series = history::series(&records, MetricKey::Cpu, since, 100, false);
    assert!(series.len() <= 101 && series.len() >= 90, "{}", series.len());
    // The spike survives thinning, at the minute it happened, and is what `peak` reports.
    let top = series.iter().copied().max_by(|a, b| a.value.total_cmp(&b.value)).unwrap();
    assert!((top.value - 0.9).abs() < 0.0001);
    assert_eq!(top.date, records[517].timestamp + 30.0);
    assert_eq!(history::peak(&records, MetricKey::Cpu, since), Some(top));
    assert!(history::series(&records, MetricKey::Cpu, now + 60.0, 400, false).is_empty());
    assert_eq!(history::peak(&records, MetricKey::Cpu, now + 60.0), None);
}

#[test]
fn a_window_is_found_without_reading_the_whole_history() {
    let records: Vec<MinuteRecord> = (0..10).map(|i| MinuteRecord::new(i as f64 * 60.0 + 600.0, &[])).collect();
    assert_eq!(history::first_index(&records, 0.0), 0);
    assert_eq!(history::first_index(&records, 600.0), 0);
    assert_eq!(history::first_index(&records, 601.0), 1);
    assert_eq!(history::first_index(&records, 1140.0), 9);
    assert_eq!(history::first_index(&records, 5000.0), 10);
    assert_eq!(history::first_index(&[], 5.0), 0);
}

#[test]
fn a_file_from_before_a_metric_was_added_still_reads() {
    // A file whose records hold three readings each: what an older build, tracking fewer
    // metrics, would have written.
    let path = temp("three.velm");
    let timestamp = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    let mut data = history::header(3);
    data.extend(timestamp.to_bits().to_le_bytes());
    for v in [0.25f32, 0.5, 0.75] {
        data.extend(v.to_bits().to_le_bytes());
    }
    std::fs::write(&path, &data).unwrap();
    let store = HistoryStore::new(Some(path.clone()), 30, false);
    let record = store.snapshot()[0];
    assert_eq!(record.timestamp, timestamp);
    assert!((record.value(MetricKey::Cpu) - 0.25).abs() < 0.0001);
    assert!((record.value(MetricKey::CpuSystem) - 0.75).abs() < 0.0001);
    // Readings the old file never had are missing, not zero.
    assert!(record.value(MetricKey::Fan).is_nan());
    // The file was brought up to date, so the next record can be appended to it.
    let rewritten = std::fs::read(&path).unwrap();
    assert_eq!(rewritten.len(), history::HEADER_SIZE + MinuteRecord::BYTE_SIZE);
    assert!(history::parse(&rewritten).unwrap().1);
    remove(&path);
}

#[test]
fn the_first_file_format_is_still_read() {
    let timestamp = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    let mut data = history::LEGACY_MAGIC.to_vec();
    data.extend(timestamp.to_bits().to_le_bytes());
    for i in 0..history::LEGACY_FIELD_COUNT {
        data.extend((i as f32).to_bits().to_le_bytes());
    }
    let (records, current) = history::parse(&data).unwrap();
    assert!(!current);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].value(MetricKey::Memory), 3.0);
    assert!(history::parse(b"not a history file").is_none());
}

#[test]
fn only_one_store_writes_a_file() {
    let path = temp("one.velm");
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    let first = HistoryStore::new(Some(path.clone()), 30, false);
    assert!(first.is_writable);
    first.add(start, &cpu(0.5));
    first.flush();
    // A second copy of Velm reads the history but leaves the file to the first.
    let second = HistoryStore::new(Some(path.clone()), 30, false);
    assert!(!second.is_writable);
    assert_eq!(second.snapshot().len(), 1);
    second.add(start + 120.0, &cpu(0.9));
    second.flush();
    assert_eq!(second.snapshot().len(), 2);
    assert_eq!(std::fs::read(&path).unwrap().len(), history::HEADER_SIZE + MinuteRecord::BYTE_SIZE);
    assert!(!HistoryStore::new(None, 30, false).is_writable);
    drop(first);
    remove(&path);
}

#[test]
fn a_torn_tail_is_repaired() {
    let path = temp("torn.velm");
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    let mut data = history::header(MinuteRecord::FIELD_COUNT);
    data.extend(MinuteRecord::new(start, &[0.5]).encoded());
    // Ten stray bytes, as a write cut short would leave.
    data.extend([7u8; 10]);
    std::fs::write(&path, &data).unwrap();
    let store = HistoryStore::new(Some(path.clone()), 30, false);
    assert_eq!(store.snapshot().len(), 1);
    store.add(start + 120.0, &cpu(0.9));
    store.flush();
    // The file is whole records again, and reads back exactly.
    let (records, current) = history::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert!(current);
    assert_eq!(records.len(), 2);
    assert!((records.last().unwrap().value(MetricKey::Cpu) - 0.9).abs() < 0.0001);
    remove(&path);
}

#[test]
fn every_metric_fits_in_a_record() {
    assert!(MetricKey::ALL.len() <= MinuteRecord::CAPACITY);
    // Missing readings compare equal, so two records read from the same file are equal.
    assert_eq!(MinuteRecord::new(60.0, &[f32::NAN, 1.0]), MinuteRecord::new(60.0, &[f32::NAN, 1.0]));
    assert_ne!(MinuteRecord::new(60.0, &[0.0, 1.0]), MinuteRecord::new(60.0, &[f32::NAN, 1.0]));
}
