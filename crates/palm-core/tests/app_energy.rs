//! The week's energy per app: exact sums, the file it is kept in, and how it is grouped and written.

use std::path::{Path, PathBuf};
use palm_core::appenergy::{AppEnergyStore, CHUNK, WINDOW};
use palm_core::models::ProcessSample;
use palm_core::{processes, sys};

const T0: f64 = 1_800_000_000.0 - 1_800_000_000.0 % CHUNK;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("palm-energy-{}-{}", name, sys::new_uuid()));
    // A directory that cannot be made fails the test at its first write.
    let _ = std::fs::create_dir_all(&d);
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
fn sums_are_exact_survive_a_reopen_and_are_sorted_by_energy_then_name() {
    let dir = temp_dir("sums");
    let s = store(&dir, T0);
    let (mut a, mut b) = (0u64, 0u64);
    for n in 1..=3000u64 {
        let (x, y) = (n * 1_000_000_007 + 1, n * 3 + 1);
        feed(&s, T0 + n as f64, &[("A", "A", x), ("B", "B", y)]);
        (a, b) = (a + x, b + y);
    }
    let now = T0 + 3001.0;
    let week = s.week(now);
    assert_eq!((energy_of(&s, now, "A"), energy_of(&s, now, "B"), week.total_nj), (a, b, a + b));
    assert_eq!((week.apps[0].id.as_str(), week.covered, week.since), ("A", 3000.0, T0));
    s.flush();
    drop(s);
    let again = store(&dir, now).week(now);
    assert_eq!((again.apps, again.total_nj, again.covered, again.since), (week.apps, week.total_nj, week.covered, week.since));

    let s = store(&temp_dir("order"), T0);
    feed(&s, T0 + 1.0, &[("b", "Beta", 5), ("a", "Alpha", 5), ("c", "Gamma", 9), ("z", "Zero", 0)]);
    assert_eq!(s.week(T0 + 2.0).apps.into_iter().map(|a| a.name).collect::<Vec<_>>(), ["Gamma", "Alpha", "Beta"]);
}

#[test]
fn a_carried_copy_or_a_clock_set_back_is_not_counted_twice_and_the_window_is_exact() {
    let dir = temp_dir("carried");
    let s = store(&dir, T0);
    for (at, nj) in [(10.0, 100), (10.0, 100), (5.0, 100), (11.0, 7)] {
        feed(&s, T0 + at, &[("A", "A", nj)]);
    }
    assert_eq!(energy_of(&s, T0 + 20.0, "A"), 107);
    feed(&s, T0 + 2.0 * CHUNK, &[("A", "A", 1)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 1000)]);
    s.flush();
    assert_eq!(energy_of(&s, T0 + 3.0 * CHUNK, "A"), 108);
    drop(s);
    assert_eq!(energy_of(&store(&dir, T0 + 3.0 * CHUNK), T0 + 3.0 * CHUNK, "A"), 108);
    let s = store(&temp_dir("window"), T0);
    for (at, nj) in [(1.0, 5), (CHUNK + 1.0, 9), (2.0 * CHUNK + 1.0, 11)] {
        feed(&s, T0 + at, &[("A", "A", nj)]);
    }
    for (at, want) in [(WINDOW, 25), (WINDOW + 0.5, 20), (WINDOW + CHUNK, 20), (WINDOW + CHUNK + 0.5, 11), (WINDOW, 25)] {
        assert_eq!(energy_of(&s, T0 + at, "A"), want, "{at}");
    }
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
    std::fs::write(file(&dir), &text[..text.len() - 4]).unwrap();
    let s = store(&dir, T0 + 2.0 * CHUNK);
    let week = s.week(T0 + 2.0 * CHUNK);
    assert_eq!((week.apps.iter().find(|a| a.id == "B").unwrap().nanojoules, week.apps.iter().find(|a| a.id == "A").unwrap().nanojoules), (2_000, 4_000));
    assert!(std::fs::read_to_string(file(&dir)).unwrap().ends_with('\n'));
    feed(&s, T0 + 2.0 * CHUNK + 1.0, &[("B", "B", 5)]);
    s.flush();
    drop(s);
    assert_eq!(energy_of(&store(&dir, T0 + 3.0 * CHUNK), T0 + 3.0 * CHUNK, "B"), 2_005);
    std::fs::write(file(&dir), "palm-energy 1\nn 0\tA\tA\nc 600 1\nzzz\n0 5\n").unwrap();
    assert_eq!(energy_of(&store(&dir, 700.0), 700.0, "A"), 5);
    std::fs::write(file(&dir), "something else 9\nn 0\tA\tA\nc 600 1\n0 5\n").unwrap();
    assert_eq!(store(&dir, 700.0).week(700.0).total_nj, 0);
    assert!(std::fs::read_to_string(file(&dir)).unwrap().starts_with("palm-energy 1\n"));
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
    assert!(week.total_nj == 45 && week.apps.iter().all(|a| a.id != "Gone"));
    let text = std::fs::read_to_string(file(&dir)).unwrap();
    assert!(!text.contains("Gone") && text.contains("Kept") && text.contains("Recent") && !text.contains(&format!("c {} ", old as i64)));
    drop(s);
    assert_eq!(store(&dir, now).week(now).total_nj, 45);
    assert!(std::fs::read_to_string(file(&dir)).unwrap().contains("n 0\t"));
}

#[test]
fn a_copy_that_may_not_write_never_makes_or_changes_the_file_but_follows_the_writer() {
    let dir = temp_dir("readonly");
    let s = AppEnergyStore::new_at(Some(dir.clone()), true, T0);
    assert!(!s.is_writable);
    feed(&s, T0 + 1.0, &[("A", "A", 10)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 20)]);
    s.flush();
    assert_eq!(energy_of(&s, T0 + CHUNK + 2.0, "A"), 30);
    s.clear();
    assert!(!file(&dir).exists());
    let writer = store(&dir, T0);
    feed(&writer, T0 + 1.0, &[("A", "A", 77)]);
    writer.flush();
    let bytes = std::fs::read(file(&dir)).unwrap();
    let r = AppEnergyStore::new_at(Some(dir.clone()), true, T0);
    feed(&r, T0 + CHUNK + 1.0, &[("A", "A", 3)]);
    r.flush();
    assert_eq!((energy_of(&r, T0 + CHUNK + 2.0, "A"), std::fs::read(file(&dir)).unwrap()), (80, bytes));
    assert!(!store(&dir, T0).is_writable, "a second copy holding the lock can't write either");

    let dir = temp_dir("follow");
    let writer = store(&dir, T0);
    let reader = AppEnergyStore::new_at(Some(dir.clone()), true, T0);
    for s in [&writer, &reader] {
        feed(s, T0 + 1.0, &[("A", "A", 10)]);
        feed(s, T0 + CHUNK + 1.0, &[("A", "A", 20)]);
    }
    let now = T0 + CHUNK + 2.0;
    assert_eq!((energy_of(&reader, now, "A"), energy_of(&reader, now + 31.0, "A")), (30, 30));
    feed(&writer, T0 + 2.0 * CHUNK + 1.0, &[("A", "A", 1)]);
    assert_eq!(energy_of(&reader, now + 62.0, "A"), 30, "the reader doesn't count the writer's chunks twice");
}

#[test]
fn clearing_forgets_everything_and_a_renamed_app_keeps_its_total_under_the_newest_name() {
    let dir = temp_dir("clear");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("A", "A", 10)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 20)]);
    s.flush();
    s.clear();
    assert_eq!(s.week(T0 + 2.0 * CHUNK).total_nj, 0);
    assert_eq!(std::fs::read_to_string(file(&dir)).unwrap(), "palm-energy 1\n");
    feed(&s, T0 + 2.0 * CHUNK + 1.0, &[("B", "B", 4)]);
    s.flush();
    drop(s);
    let again = store(&dir, T0 + 3.0 * CHUNK).week(T0 + 3.0 * CHUNK);
    assert_eq!((again.total_nj, again.apps.len()), (4, 1));

    let dir = temp_dir("rename");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("/Applications/X.app", "X", 10)]);
    s.flush();
    feed(&s, T0 + CHUNK + 1.0, &[("/Applications/X.app", "X Pro", 20)]);
    s.flush();
    let now = T0 + CHUNK + 2.0;
    drop(s);
    let week = store(&dir, now).week(now);
    assert_eq!((week.apps.len(), week.apps[0].name.as_str(), week.apps[0].nanojoules), (1, "X Pro", 30));
}

#[test]
fn grouping_sums_the_energy_of_measured_processes_and_the_store_gives_the_app_the_same_figure() {
    let mut list = Vec::new();
    for (pid, responsible, path, nj) in [
        (10, 10, "/Applications/Safari.app/Contents/MacOS/Safari", 1_000_000_007u64), (11, 10, "/System/Library/WebContent", 2_000_000_011),
        (12, 10, "/System/Library/Networking", 5), (20, 20, "/usr/libexec/logd", 77), (30, 30, "/Applications/Other.app/Contents/MacOS/Other", 9),
    ] {
        let mut p = ProcessSample::blank(pid, "p", path);
        p.responsible_pid = responsible;
        p.energy_nj = nj;
        list.push(p);
    }
    list[2].is_restricted = true;
    let apps = processes::group(&list);
    let safari = apps.iter().find(|a| a.name == "Safari").unwrap();
    assert_eq!(safari.energy_nj, 3_000_000_018);
    assert_eq!(apps.iter().map(|a| a.energy_nj).sum::<u64>(), list.iter().filter(|p| !p.is_restricted).map(|p| p.energy_nj).sum::<u64>());
    let s = store(&temp_dir("group"), T0);
    s.add(T0 + 1.0, 1.0, &apps);
    assert_eq!(energy_of(&s, T0 + 2.0, &safari.id), 3_000_000_018);
}

#[test]
fn energy_is_written_in_watt_hours_to_the_precision_its_size_has() {
    let wh = 3_600_000_000_000u64;
    for (nj, want) in [(0, "0 Wh"), (1, "<1 mWh"), (wh / 1000, "0.001 Wh"), (wh / 4, "0.250 Wh"), (wh * 5 / 2, "2.50 Wh"), (wh * 99, "99.00 Wh"), (wh * 1234 + wh * 26 / 100, "1234.3 Wh")] {
        assert_eq!(palm_core::format::energy_nj(nj), want);
    }
}

#[test]
fn a_file_that_cannot_be_read_is_never_written_over() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("unreadable");
    let s = store(&dir, T0);
    feed(&s, T0 + 1.0, &[("A", "A", 1_000)]);
    feed(&s, T0 + CHUNK + 1.0, &[("A", "A", 2_000)]);
    s.flush();
    drop(s);
    let before = std::fs::read(file(&dir)).unwrap();
    std::fs::set_permissions(file(&dir), std::fs::Permissions::from_mode(0o000)).unwrap();
    let s = store(&dir, T0 + 2.0 * CHUNK);
    feed(&s, T0 + 2.0 * CHUNK + 1.0, &[("A", "A", 5)]);
    feed(&s, T0 + 3.0 * CHUNK + 1.0, &[("A", "A", 6)]);
    s.flush();
    drop(s);
    std::fs::set_permissions(file(&dir), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(std::fs::read(file(&dir)).unwrap(), before);
    assert_eq!(energy_of(&store(&dir, T0 + 4.0 * CHUNK), T0 + 4.0 * CHUNK, "A"), 3_000);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_with_an_earlier_names_header_still_loads() {
    for header in ["loop-energy 1", "velm-energy 1"] {
        let dir = temp_dir("old-header");
        std::fs::write(file(&dir), format!("{header}\nn 0\tA\tA\nc 600 1\n0 5\n")).unwrap();
        assert_eq!(energy_of(&store(&dir, 700.0), 700.0, "A"), 5);
        let _ = std::fs::remove_dir_all(dir);
    }
}
