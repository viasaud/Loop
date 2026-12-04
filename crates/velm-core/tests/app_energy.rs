//! The week's energy per app: exact sums, the file it is kept in, and the kernel's counter it is
//! summed from.

use std::path::{Path, PathBuf};
use velm_core::appenergy::{AppEnergyStore, CHUNK, WINDOW};
use velm_core::models::ProcessSample;
use velm_core::{processes, sys};

const T0: f64 = 1_800_000_000.0 - 1_800_000_000.0 % CHUNK;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("velm-energy-{}-{}", name, sys::new_uuid()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn file(dir: &Path) -> PathBuf {
    dir.join("apps-energy.txt")
}

fn store(dir: &Path, now: f64) -> AppEnergyStore {
    AppEnergyStore::new_at(Some(dir.to_path_buf()), false, now)
}

fn feed(s: &AppEnergyStore, at: f64, apps: &[(&str, &str, u64)]) {
    s.add_amounts(at, 1.0, apps.iter().copied());
}

fn energy_of(s: &AppEnergyStore, now: f64, id: &str) -> u64 {
    s.week(now).apps.iter().find(|a| a.id == id).map_or(0, |a| a.nanojoules)
}

#[test]
fn sums_are_exact_across_many_reads_and_chunks() {
    let dir = temp_dir("sums");
    let s = store(&dir, T0);
    let (mut a, mut b) = (0u64, 0u64);
    // 3,000 readings at 1 s, over five chunks, with awkward numbers a float would round.
    for n in 1..=3000u64 {
        let (x, y) = (n * 1_000_000_007 + 1, n * 3 + 1);
        feed(&s, T0 + n as f64, &[("A", "A", x), ("B", "B", y)]);
        a += x;
        b += y;
    }
    let now = T0 + 3001.0;
    let week = s.week(now);
    assert_eq!(energy_of(&s, now, "A"), a);
    assert_eq!(energy_of(&s, now, "B"), b);
    assert_eq!(week.total_nj, a + b);
    assert_eq!(week.apps[0].id, "A");
    assert_eq!(week.covered, 3000.0);
    assert_eq!(week.since, T0);
}

#[test]
fn a_carried_copy_or_a_clock_set_back_is_not_counted_twice() {
    let dir = temp_dir("carried");
    let s = store(&dir, T0);
    feed(&s, T0 + 10.0, &[("A", "A", 100)]);
    feed(&s, T0 + 10.0, &[("A", "A", 100)]);
    feed(&s, T0 + 5.0, &[("A", "A", 100)]);
    feed(&s, T0 + 11.0, &[("A", "A", 7)]);
    assert_eq!(energy_of(&s, T0 + 20.0, "A"), 107);
    // A clock set back across a chunk is ignored too, in memory and on disk.
    feed(&s, T0 + 2.0 * CHUNK, &[("A", "A", 1)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 1000)]);
    s.flush();
    assert_eq!(energy_of(&s, T0 + 3.0 * CHUNK, "A"), 108);
    drop(s);
    assert_eq!(energy_of(&store(&dir, T0 + 3.0 * CHUNK), T0 + 3.0 * CHUNK, "A"), 108);
}

#[test]
fn the_window_takes_a_chunk_that_began_exactly_seven_days_ago() {
    let dir = temp_dir("window");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("A", "A", 5)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 9)]);
    feed(&s, T0 + 2.0 * CHUNK + 1.0, &[("A", "A", 11)]);
    // The first chunk began exactly a window before `now`: in. A moment later: out.
    assert_eq!(energy_of(&s, T0 + WINDOW, "A"), 25);
    assert_eq!(energy_of(&s, T0 + WINDOW + 0.5, "A"), 20);
    assert_eq!(energy_of(&s, T0 + WINDOW + CHUNK, "A"), 20);
    assert_eq!(energy_of(&s, T0 + WINDOW + CHUNK + 0.5, "A"), 11);
    // Asking again for an earlier time brings the older chunk back.
    assert_eq!(energy_of(&s, T0 + WINDOW, "A"), 25);
}

#[test]
fn reopening_gives_the_same_totals() {
    let dir = temp_dir("reopen");
    let s = store(&dir, T0);
    for n in 1..=1500u64 {
        feed(&s, T0 + n as f64 * 2.0, &[("A", "Alpha", n * 77), ("B", "Beta", n)]);
    }
    let now = T0 + 4000.0;
    let before = s.week(now);
    s.flush();
    drop(s);
    let again = store(&dir, now).week(now);
    assert_eq!(again.apps, before.apps);
    assert_eq!(again.total_nj, before.total_nj);
    assert_eq!(again.covered, before.covered);
    assert_eq!(again.since, before.since);
}

#[test]
fn a_flush_part_way_and_more_reads_after_it_merge() {
    let dir = temp_dir("merge");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("A", "A", 10)]);
    s.flush();
    feed(&s, T0 + 2.0, &[("A", "A", 20)]);
    s.flush();
    drop(s);
    // Reopened in the same chunk, more reads, then closed by a read in the next.
    let s = store(&dir, T0 + 3.0);
    assert_eq!(energy_of(&s, T0 + 3.0, "A"), 30);
    feed(&s, T0 + 3.0, &[("A", "A", 40)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 50)]);
    s.flush();
    let now = T0 + CHUNK + 2.0;
    assert_eq!(energy_of(&s, now, "A"), 120);
    drop(s);
    let again = store(&dir, now).week(now);
    assert_eq!(again.total_nj, 120);
    assert_eq!(again.covered, 4.0);
    // One chunk's lines were written as three pieces, and read back as one.
    assert_eq!(std::fs::read_to_string(file(&dir)).unwrap().matches("\nc ").count(), 4);
}

#[test]
fn a_cut_short_last_line_is_ignored_and_the_file_made_whole() {
    let dir = temp_dir("truncated");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("A", "A", 1_000), ("B", "B", 2_000)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 3_000), ("B", "B", 123_456)]);
    s.flush();
    drop(s);
    let text = std::fs::read_to_string(file(&dir)).unwrap();
    // Cut "1 123456\n" to "1 1234": a wrong number if it were read.
    let cut = &text[..text.len() - 4];
    assert!(!cut.ends_with('\n'));
    std::fs::write(file(&dir), cut).unwrap();
    let s = store(&dir, T0 + 2.0 * CHUNK);
    let week = s.week(T0 + 2.0 * CHUNK);
    assert_eq!(week.apps.iter().find(|a| a.id == "B").unwrap().nanojoules, 2_000);
    assert_eq!(week.apps.iter().find(|a| a.id == "A").unwrap().nanojoules, 4_000);
    // Rewritten whole, so a later append doesn't glue onto half a line.
    assert!(std::fs::read_to_string(file(&dir)).unwrap().ends_with('\n'));
    feed(&s, T0 + 2.0 * CHUNK + 1.0, &[("B", "B", 5)]);
    s.flush();
    drop(s);
    assert_eq!(energy_of(&store(&dir, T0 + 3.0 * CHUNK), T0 + 3.0 * CHUNK, "B"), 2_005);
    // Garbage in the middle is skipped, and a foreign header means an empty store.
    std::fs::write(file(&dir), "velm-energy 1\nn 0\tA\tA\nc 600 1\nzzz\n0 5\n").unwrap();
    assert_eq!(energy_of(&store(&dir, 700.0), 700.0, "A"), 5);
    std::fs::write(file(&dir), "something else 9\nn 0\tA\tA\nc 600 1\n0 5\n").unwrap();
    assert_eq!(store(&dir, 700.0).week(700.0).total_nj, 0);
    assert!(std::fs::read_to_string(file(&dir)).unwrap().starts_with("velm-energy 1\n"));
}

#[test]
fn pruning_drops_old_chunks_and_unused_names_and_keeps_the_window() {
    let dir = temp_dir("prune");
    let old = T0 - 20.0 * 86400.0;
    let s = store(&dir, old);
    feed(&s, old + 1.0, &[("Gone", "Gone", 999), ("Kept", "Kept", 1)]);
    feed(&s, T0 - 3.0 * 86400.0 + 1.0, &[("Kept", "Kept", 40), ("Recent", "Recent", 2)]);
    feed(&s, T0 + 1.0, &[("Recent", "Recent", 3)]);
    s.flush();
    drop(s);
    let now = T0 + 5.0;
    let s = store(&dir, now);
    let week = s.week(now);
    assert_eq!(week.total_nj, 40 + 2 + 3);
    assert!(week.apps.iter().all(|a| a.id != "Gone"));
    let text = std::fs::read_to_string(file(&dir)).unwrap();
    assert!(!text.contains("Gone") && text.contains("Kept") && text.contains("Recent"));
    assert!(!text.contains(&format!("c {} ", old as i64)));
    drop(s);
    assert_eq!(store(&dir, now).week(now).total_nj, 45);
    // Names are numbered again from 0.
    assert!(std::fs::read_to_string(file(&dir)).unwrap().contains("n 0\t"));
}

#[test]
fn a_copy_that_may_not_write_never_makes_or_changes_the_file() {
    let dir = temp_dir("readonly");
    let s = AppEnergyStore::new_at(Some(dir.clone()), true, T0);
    assert!(!s.is_writable);
    feed(&s, T0 + 1.0, &[("A", "A", 10)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 20)]);
    s.flush();
    assert_eq!(energy_of(&s, T0 + CHUNK + 2.0, "A"), 30);
    s.clear();
    assert!(!file(&dir).exists());
    // With a file there already, it is read and left byte for byte as it was.
    let writer = store(&dir, T0);
    feed(&writer, T0 + 1.0, &[("A", "A", 77)]);
    writer.flush();
    let bytes = std::fs::read(file(&dir)).unwrap();
    let r = AppEnergyStore::new_at(Some(dir.clone()), true, T0);
    feed(&r, T0 + CHUNK + 1.0, &[("A", "A", 3)]);
    r.flush();
    assert_eq!(energy_of(&r, T0 + CHUNK + 2.0, "A"), 80);
    assert_eq!(std::fs::read(file(&dir)).unwrap(), bytes);
    // A second copy holding the lock can't write either.
    let second = store(&dir, T0);
    assert!(!second.is_writable);
}

#[test]
fn a_copy_that_does_not_write_picks_up_the_writers_chunks() {
    let dir = temp_dir("follow");
    let writer = store(&dir, T0);
    let reader = AppEnergyStore::new_at(Some(dir.clone()), true, T0);
    for s in [&writer, &reader] {
        feed(s, T0 + 1.0, &[("A", "A", 10)]);
        feed(s, T0 + CHUNK + 1.0, &[("A", "A", 20)]);
    }
    let now = T0 + CHUNK + 2.0;
    // Its own readings alone, until the file has changed and 30 s have passed.
    assert_eq!(energy_of(&reader, now, "A"), 30);
    assert_eq!(energy_of(&reader, now + 31.0, "A"), 30);
    feed(&writer, T0 + 2.0 * CHUNK + 1.0, &[("A", "A", 1)]);
    // The writer now holds both chunks in its file; the reader doesn't count them twice.
    assert_eq!(energy_of(&reader, now + 62.0, "A"), 30);
}

#[test]
fn clearing_forgets_everything_here_and_in_the_file() {
    let dir = temp_dir("clear");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("A", "A", 10)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 20)]);
    s.flush();
    s.clear();
    assert_eq!(s.week(T0 + 2.0 * CHUNK).total_nj, 0);
    assert_eq!(std::fs::read_to_string(file(&dir)).unwrap(), "velm-energy 1\n");
    feed(&s, T0 + 2.0 * CHUNK + 1.0, &[("B", "B", 4)]);
    s.flush();
    drop(s);
    let again = store(&dir, T0 + 3.0 * CHUNK).week(T0 + 3.0 * CHUNK);
    assert_eq!((again.total_nj, again.apps.len()), (4, 1));
}

#[test]
fn a_renamed_app_keeps_its_total_under_the_newest_name() {
    let dir = temp_dir("rename");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("/Applications/X.app", "X", 10)]);
    s.flush();
    feed(&s, T0 + CHUNK + 1.0, &[("/Applications/X.app", "X Pro", 20)]);
    s.flush();
    let now = T0 + CHUNK + 2.0;
    let week = s.week(now);
    assert_eq!(week.apps.len(), 1);
    assert_eq!((week.apps[0].name.as_str(), week.apps[0].nanojoules), ("X Pro", 30));
    drop(s);
    let again = store(&dir, now).week(now);
    assert_eq!((again.apps[0].name.as_str(), again.apps[0].nanojoules), ("X Pro", 30));
}

#[test]
fn apps_are_sorted_by_energy_then_name() {
    let dir = temp_dir("order");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("b", "Beta", 5), ("a", "Alpha", 5), ("c", "Gamma", 9), ("z", "Zero", 0)]);
    let names: Vec<String> = s.week(T0 + 2.0).apps.into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["Gamma", "Alpha", "Beta"]);
}

#[test]
fn grouping_sums_the_energy_of_measured_processes_and_apps_equal_processes() {
    let mut list = Vec::new();
    for (pid, responsible, path, nj) in [
        (10, 10, "/Applications/Safari.app/Contents/MacOS/Safari", 1_000_000_007u64),
        (11, 10, "/System/Library/WebContent", 2_000_000_011),
        (12, 10, "/System/Library/Networking", 5),
        (20, 20, "/usr/libexec/logd", 77),
        (30, 30, "/Applications/Other.app/Contents/MacOS/Other", 9),
    ] {
        let mut p = ProcessSample::blank(pid, "p", path);
        p.responsible_pid = responsible;
        p.energy_nj = nj;
        list.push(p);
    }
    // A process macOS won't measure carries no energy, whatever it holds.
    list[2].is_restricted = true;
    let apps = processes::group(&list);
    let safari = apps.iter().find(|a| a.name == "Safari").unwrap();
    assert_eq!(safari.energy_nj, 3_000_000_018);
    let measured: u64 = list.iter().filter(|p| !p.is_restricted).map(|p| p.energy_nj).sum();
    assert_eq!(apps.iter().map(|a| a.energy_nj).sum::<u64>(), measured);
    // Fed through `add`, the store gives the app the same figure.
    let dir = temp_dir("group");
    let s = store(&dir, T0);
    s.add(T0 + 1.0, 1.0, &apps);
    assert_eq!(energy_of(&s, T0 + 2.0, &safari.id), 3_000_000_018);
}

#[test]
fn nothing_is_slow_enough_to_matter() {
    // 250 apps' readings every second for an hour, then a full week of ten-minute chunks of
    // them, and the week's figures asked for many times.
    let dir = temp_dir("cost");
    let s = store(&dir, T0);
    let ids: Vec<String> = (0..250).map(|n| format!("/Applications/App{n}.app")).collect();
    let started = std::time::Instant::now();
    for n in 1..=3600u64 {
        s.add_amounts(T0 + n as f64, 1.0, ids.iter().map(|id| (id.as_str(), id.as_str(), n % 97 + 1)));
    }
    let add = started.elapsed() / 3600;
    for n in 1..1008u64 {
        let at = T0 + 3600.0 + n as f64 * CHUNK;
        s.add_amounts(at, 1.0, ids.iter().map(|id| (id.as_str(), id.as_str(), n % 97 + 1)));
    }
    let now = T0 + 3600.0 + 1008.0 * CHUNK;
    let first = std::time::Instant::now();
    std::hint::black_box(s.week(now));
    let cold = first.elapsed();
    let started = std::time::Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(s.week(now));
    }
    let week = started.elapsed() / 1000;
    eprintln!("add of 250 apps: {add:?} each; week: {cold:?} when summed, {week:?} after");
    assert!(add.as_millis() < 5 && week.as_millis() < 5);
}

#[test]
fn energy_is_written_in_watt_hours_to_the_precision_its_size_has() {
    use velm_core::format::energy_nj;
    let wh = 3_600_000_000_000u64;
    assert_eq!(energy_nj(0), "0 Wh");
    assert_eq!(energy_nj(1), "<1 mWh");
    assert_eq!(energy_nj(wh / 1000), "0.001 Wh");
    assert_eq!(energy_nj(wh / 4), "0.250 Wh");
    assert_eq!(energy_nj(wh * 5 / 2), "2.50 Wh");
    assert_eq!(energy_nj(wh * 99), "99.00 Wh");
    assert_eq!(energy_nj(wh * 1234 + wh * 26 / 100), "1234.3 Wh");
}
