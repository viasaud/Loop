//! Links, GPU time, and the history file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use palm_core::processes::gputime;
use palm_core::history::{self, HistoryStore, Keep, MetricKey, MinuteRecord};
use palm_core::link::{PageId, PalmLink};
use palm_core::sys;

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("palm-test-{}-{}", sys::new_uuid(), name))
}

fn remove(p: &Path) {
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(format!("{}.lock", p.display()));
}

fn cpu(v: f64) -> HashMap<MetricKey, f64> {
    HashMap::from([(MetricKey::Cpu, v)])
}

fn minute_ago(minutes: f64) -> f64 {
    (sys::now() / 60.0).floor() * 60.0 - minutes * 60.0
}

#[test]
fn links_say_what_to_open_and_gpu_creators_name_a_process() {
    let open = |page, filter: Option<&str>, select_top| PalmLink { page, filter: filter.map(str::to_owned), select_top };
    for (text, want) in [
        ("palm://popover", None), ("palm://open", Some(open(None, None, false))),
        ("palm://open?tab=cpu&filter=chrome&select=top", Some(open(Some(PageId::Cpu), Some("chrome"), true))),
        ("palm://open?filter=cpu%3E10%20chrome", Some(open(None, Some("cpu>10 chrome"), false))), ("palm://open?tab=nowhere", Some(open(None, None, false))),
        ("palm://open?tab=background", Some(open(Some(PageId::Background), None, false))), ("palm://delete", None), ("https://open", None),
        ("palm://open?filter=%aé", Some(open(None, Some("%aé"), false))), ("palm://open?filter=%C3%A9", Some(open(None, Some("é"), false))),
    ] {
        assert_eq!(PalmLink::parse(text), want, "{text}");
    }
    for (text, want) in [("pid 414, WindowServer", Some(414)), ("pid 70414, Palm", Some(70414)), ("WindowServer", None), ("pid , nothing", None), ("", None)] {
        assert_eq!(gputime::pid(text), want, "{text}");
    }
}

#[test]
fn the_store_drops_old_records_and_reads_a_file_from_before_a_metric_was_added() {
    let path = temp("old.palm");
    let values = vec![0.5f32; MinuteRecord::FIELD_COUNT];
    let mut data = history::header(MinuteRecord::FIELD_COUNT);
    data.extend(MinuteRecord::new(sys::now() - 40.0 * 86400.0, &values).encoded());
    data.extend(MinuteRecord::new(sys::now() - 3600.0, &values).encoded());
    std::fs::write(&path, &data).unwrap();
    assert_eq!(HistoryStore::new(Some(path.clone()), 30, false).snapshot().len(), 1);
    assert_eq!(std::fs::read(&path).unwrap().len(), history::HEADER_SIZE + MinuteRecord::BYTE_SIZE);
    remove(&path);

    // Records of three readings each, as an older build tracking fewer metrics wrote them.
    let path = temp("three.palm");
    let timestamp = minute_ago(10.0);
    let mut data = history::header(3);
    data.extend(timestamp.to_bits().to_le_bytes());
    for v in [0.25f32, 0.5, 0.75] {
        data.extend(v.to_bits().to_le_bytes());
    }
    std::fs::write(&path, &data).unwrap();
    let record = HistoryStore::new(Some(path.clone()), 30, false).snapshot()[0];
    assert_eq!(record.timestamp, timestamp);
    assert!((record.value(MetricKey::Cpu) - 0.25).abs() < 1e-4 && (record.value(MetricKey::CpuSystem) - 0.75).abs() < 1e-4);
    assert!(record.value(MetricKey::Fan).is_nan());
    let rewritten = std::fs::read(&path).unwrap();
    assert_eq!(rewritten.len(), history::HEADER_SIZE + MinuteRecord::BYTE_SIZE);
    assert!(history::parse(&rewritten).unwrap().1);
    remove(&path);
}

#[test]
fn only_one_store_writes_a_file_and_a_torn_tail_is_repaired() {
    let path = temp("one.palm");
    let start = minute_ago(10.0);
    let first = HistoryStore::new(Some(path.clone()), 30, false);
    assert!(first.is_writable());
    first.add(start, &cpu(0.5));
    first.flush();
    let second = HistoryStore::new(Some(path.clone()), 30, false);
    assert!(!second.is_writable() && second.snapshot().len() == 1);
    second.add(start + 120.0, &cpu(0.9));
    second.flush();
    assert_eq!((second.snapshot().len(), std::fs::read(&path).unwrap().len()), (2, history::HEADER_SIZE + MinuteRecord::BYTE_SIZE));
    assert!(!HistoryStore::new(None, 30, false).is_writable());
    drop(first);
    remove(&path);

    let path = temp("torn.palm");
    let mut data = history::header(MinuteRecord::FIELD_COUNT);
    data.extend(MinuteRecord::new(start, &[0.5]).encoded());
    data.extend([7u8; 10]);
    std::fs::write(&path, &data).unwrap();
    let store = HistoryStore::new(Some(path.clone()), 30, false);
    assert_eq!(store.snapshot().len(), 1);
    store.add(start + 120.0, &cpu(0.9));
    store.flush();
    let (records, current) = history::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert!(current && records.len() == 2);
    assert!((records.last().unwrap().value(MetricKey::Cpu) - 0.9).abs() < 1e-4);
    remove(&path);
}

#[test]
fn series_thin_without_losing_the_peak_and_a_window_is_found_by_index() {
    let now = (sys::now() / 60.0).floor() * 60.0;
    let mut records: Vec<MinuteRecord> = (0..1000).map(|i| MinuteRecord::new(now - f64::from(1000 - i) * 60.0, &[0.2; MinuteRecord::FIELD_COUNT])).collect();
    records[517] = MinuteRecord::new(records[517].timestamp, &[0.9; MinuteRecord::FIELD_COUNT]);
    let series = history::series(&records, MetricKey::Cpu, now - 1000.0 * 60.0, 100, Keep::Highest);
    assert!((90..=101).contains(&series.len()), "{}", series.len());
    let top = series.iter().copied().max_by(|a, b| a.value.total_cmp(&b.value)).unwrap();
    assert!((top.value - 0.9).abs() < 1e-4 && top.date == records[517].timestamp + 30.0);
    assert!(history::series(&records, MetricKey::Cpu, now + 60.0, 400, Keep::Highest).is_empty());

    let records: Vec<MinuteRecord> = (0..10).map(|i| MinuteRecord::new(f64::from(i) * 60.0 + 600.0, &[])).collect();
    for (at, want) in [(0.0, 0), (600.0, 0), (601.0, 1), (1140.0, 9), (5000.0, 10)] {
        assert_eq!(history::first_index(&records, at), want, "{at}");
    }
    assert_eq!((history::first_index(&[], 5.0), MinuteRecord::new(60.0, &[f32::NAN, 1.0])), (0, MinuteRecord::new(60.0, &[f32::NAN, 1.0])));
    assert_ne!(MinuteRecord::new(60.0, &[0.0, 1.0]), MinuteRecord::new(60.0, &[f32::NAN, 1.0]));
}

#[test]
fn a_history_file_that_is_not_ours_is_kept_aside_and_a_fresh_one_started() {
    let path = temp("junk.palm");
    let junk = b"not a history file at all, but long enough to hold a header and then some".to_vec();
    std::fs::write(&path, &junk).unwrap();
    let store = HistoryStore::new(Some(path.clone()), 30, false);
    assert!(store.snapshot().is_empty());
    let start = minute_ago(5.0);
    store.add(start + 1.0, &cpu(0.5));
    store.add(start + 61.0, &cpu(0.5));
    store.flush();
    drop(store);
    let aside = PathBuf::from(format!("{}.corrupt", path.display()));
    assert_eq!(std::fs::read(&aside).unwrap(), junk);
    assert_eq!(HistoryStore::new(Some(path.clone()), 30, false).snapshot().len(), 2);
    assert!(std::fs::read(&path).unwrap().starts_with(history::MAGIC));
    remove(&path);
    let _ = std::fs::remove_file(aside);
}

#[test]
fn a_history_with_an_earlier_names_magic_still_parses() {
    for magic in [b"LOOP_H2\n", b"VELM_H2\n"] {
        let mut data = history::header(MinuteRecord::FIELD_COUNT);
        data[..8].copy_from_slice(magic);
        assert!(history::parse(&data).is_some());
    }
}
