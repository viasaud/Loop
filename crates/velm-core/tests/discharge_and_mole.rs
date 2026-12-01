//! Where the charge went since unplugging, the battery's capacity, and Mole's output.

use velm_core::apphistory::AppUsage;
use velm_core::battery;
use velm_core::cf::{Dict, Value};
use velm_core::discharge::{self, DischargeSession, DrainBreakdown, Origin};
use velm_core::history::{MetricKey, MinuteRecord};
use velm_core::models::BatterySnapshot;
use velm_core::mole;
use velm_core::sleep::{PowerEvent, PowerEventKind};

const T0: f64 = 1_800_000_000.0;

fn battery(percent: i64, on_ac: bool) -> BatterySnapshot {
    BatterySnapshot { present: true, percent, on_ac, ..Default::default() }
}

fn event(offset: f64, kind: PowerEventKind, charge: i64, on_battery: bool) -> PowerEvent {
    let mut e = PowerEvent::new(T0 + offset, kind, if kind == PowerEventKind::Sleep { "Clamshell Sleep" } else { "lid" });
    e.charge = Some(charge);
    e.on_battery = Some(on_battery);
    e
}

fn session(start: f64, start_percent: i64, last_seen: f64, last_percent: i64) -> DischargeSession {
    DischargeSession { last_seen, last_percent, ..DischargeSession::new(start, start_percent, Origin::Seen) }
}

#[test]
fn an_unplugging_seen_starts_a_stretch_that_ends_when_plugged_in() {
    let mut s = discharge::update(None, &battery(90, false), T0, true, &[], None, None);
    assert_eq!(s.as_ref().unwrap().origin, Origin::Seen);
    assert_eq!(s.as_ref().unwrap().start_percent, 90);
    s = discharge::update(s, &battery(80, false), T0 + 3600.0, false, &[], None, None);
    assert_eq!(s.as_ref().unwrap().used(), 10);
    assert_eq!(s.as_ref().unwrap().duration(), 3600.0);
    // Plugged in: the stretch ends at its last reading on battery.
    s = discharge::update(s, &battery(80, true), T0 + 3700.0, false, &[], None, None);
    let ended = s.unwrap();
    assert!(ended.ended);
    assert_eq!(ended.last_seen, T0 + 3600.0);
    // Unplugged again: a new stretch.
    let next = discharge::update(Some(ended), &battery(81, false), T0 + 4000.0, true, &[], None, None).unwrap();
    assert_eq!(next.start, T0 + 4000.0);
    assert!(!next.ended);
}

#[test]
fn a_saved_stretch_carries_on_after_a_relaunch() {
    let saved = session(T0, 95, T0 + 600.0, 90);
    let s = discharge::update(Some(saved), &battery(89, false), T0 + 900.0, false, &[], None, None).unwrap();
    assert_eq!(s.start, T0);
    assert_eq!(s.last_percent, 89);
}

#[test]
fn a_charge_that_went_up_means_it_was_plugged_in_meanwhile() {
    let saved = session(T0, 95, T0 + 600.0, 60);
    let s = discharge::update(Some(saved), &battery(75, false), T0 + 7200.0, false, &[], None, None).unwrap();
    assert_eq!(s.start, T0 + 7200.0);
    assert_eq!(s.origin, Origin::Launch);
}

#[test]
fn a_gap_is_checked_against_the_power_log_once_it_is_read() {
    let saved = session(T0, 95, T0 + 600.0, 80);
    // Velm opens before the log has been read: the stretch carries on, marked unchecked.
    let s = discharge::update(Some(saved), &battery(80, false), T0 + 7200.0, false, &[], None, None).unwrap();
    assert_eq!(s.start, T0);
    assert!(s.unchecked.is_some());
    // The log then shows it slept on power during the gap and woke on battery.
    let events = [event(1200.0, PowerEventKind::Sleep, 80, false), event(3600.0, PowerEventKind::Wake, 80, true)];
    let s = discharge::update(Some(s), &battery(80, false), T0 + 7260.0, false, &events, Some(T0 + 7250.0), None).unwrap();
    assert_eq!(s.start, T0 + 3600.0);
    assert_eq!(s.origin, Origin::Estimated);
}

#[test]
fn the_log_places_a_start_velm_did_not_see() {
    let events = [
        event(0.0, PowerEventKind::Sleep, 100, false),
        event(1800.0, PowerEventKind::Wake, 100, false),
        event(5400.0, PowerEventKind::Sleep, 92, true),
        event(9000.0, PowerEventKind::Wake, 90, true),
    ];
    let s = discharge::update(None, &battery(85, false), T0 + 10_000.0, false, &events, Some(T0 + 10_000.0), None).unwrap();
    assert_eq!(s.origin, Origin::Estimated);
    assert_eq!(s.start, T0 + 5400.0);
    assert_eq!(s.start_percent, 92);
    // Without the log, it counts from now.
    let blind = discharge::update(None, &battery(85, false), T0 + 10_000.0, false, &events, None, None).unwrap();
    assert_eq!(blind.origin, Origin::Launch);
}

/// One saved minute a minute from `start`, with these charges.
fn minutes(start: f64, charges: &[f64], gap: f64) -> Vec<MinuteRecord> {
    charges
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut values = vec![f32::NAN; MinuteRecord::FIELD_COUNT];
            values[MetricKey::Battery.index()] = (c / 100.0) as f32;
            MinuteRecord::new(T0 + start + i as f64 * gap, &values)
        })
        .collect()
}

#[test]
fn a_charge_that_went_up_places_the_start_at_its_peak() {
    // Charging from 70 to 90, then on battery for 100 minutes, a point every ten.
    let mut charges: Vec<f64> = (0..20).map(|i| 70.0 + i as f64).collect();
    charges.extend((0..100).map(|i| 90.0 - (i / 10) as f64));
    let records = minutes(0.0, &charges, 60.0);
    let found = discharge::from_history(Some(&records), T0 + 120.0 * 60.0).unwrap();
    // The last minute at 90: minutes held at the peak could as well have been on the adapter.
    assert_eq!(found.start, T0 + 29.0 * 60.0);
    assert_eq!(found.start_percent, 90);
}

#[test]
fn an_hour_held_at_one_charge_was_on_power() {
    // Held at 100 on the adapter for 65 awake minutes, then on battery.
    let mut charges = vec![100.0; 65];
    charges.extend((0..30).map(|i| 99.0 - (i / 10) as f64));
    let records = minutes(0.0, &charges, 60.0);
    let found = discharge::from_history(Some(&records), T0 + 95.0 * 60.0).unwrap();
    assert_eq!(found.start, T0 + 64.0 * 60.0);
    // The same charge across minutes far apart is a Mac asleep, which loses next to nothing.
    let asleep = minutes(0.0, &[100.0; 65], 600.0);
    assert!(discharge::from_history(Some(&asleep), T0 + 700.0 * 60.0).is_none());
}

#[test]
fn a_charge_held_asleep_reaches_back_to_the_unplugging() {
    // Charged to 68 awake, unplugged, asleep ten hours with a dark wake (and a saved minute)
    // every ten minutes, then used down to 48 over 90 minutes.
    let mut records = minutes(0.0, &(60..=68).map(f64::from).collect::<Vec<_>>(), 60.0);
    records.extend(minutes(15.0 * 60.0, &[68.0; 61], 600.0));
    records.extend(minutes(616.0 * 60.0, &(0..90).map(|i| 68.0 - i as f64 / 4.5).collect::<Vec<_>>(), 60.0));
    let found = discharge::from_history(Some(&records), T0 + 706.0 * 60.0).unwrap();
    // The last minute charging, not the first after waking.
    assert_eq!(found.start, T0 + 8.0 * 60.0);
    assert_eq!(found.start_percent, 68);
}

#[test]
fn a_charge_that_rose_between_log_entries_was_on_power() {
    use PowerEventKind::*;
    // Asleep on battery at 55, then charged while awake (nothing logged), then asleep at 68.
    let events = [
        event(0.0, Sleep, 55, true),
        event(3600.0, Wake, 55, true),
        event(36_000.0, Sleep, 68, true),
        event(36_600.0, DarkWake, 68, true),
        event(37_200.0, Sleep, 68, true),
        event(72_000.0, Wake, 68, true),
    ];
    let found = discharge::from_log(Some(&events), 60, T0 + 75_000.0).unwrap();
    assert_eq!(found.start, T0 + 36_000.0);
    assert_eq!(found.start_percent, 68);
}

#[test]
fn the_later_of_the_log_and_the_minutes_wins() {
    // The log saw it sleep on power, then wake on battery; the minutes then show it charging
    // while awake, which the log can't see.
    let events = [event(0.0, PowerEventKind::Sleep, 60, false), event(600.0, PowerEventKind::Wake, 60, true)];
    let mut charges: Vec<f64> = (0..30).map(|i| 60.0 + i as f64).collect();
    charges.extend((0..30).map(|i| 89.0 - (i / 10) as f64));
    let records = minutes(600.0, &charges, 60.0);
    let s = discharge::update(None, &battery(87, false), T0 + 600.0 + 3600.0, false, &events, Some(T0 + 4000.0), Some(&records))
        .unwrap();
    assert_eq!(s.origin, Origin::Estimated);
    assert_eq!(s.start, T0 + 600.0 + 39.0 * 60.0);
    assert_eq!(s.start_percent, 89);
}

#[test]
fn no_battery_no_stretch() {
    assert!(discharge::update(None, &BatterySnapshot::default(), T0, true, &[], None, None).is_none());
}

fn usage(id: &str, name: &str, energy: Option<f64>) -> AppUsage {
    let mut u = AppUsage::new(id, name);
    if let Some(e) = energy {
        u.energy = e;
        u.has_energy = true;
    }
    u
}

fn power(minutes: usize, watts: f64) -> Vec<(f64, f64)> {
    (0..minutes).map(|i| (T0 + i as f64 * 60.0, watts)).collect()
}

#[test]
fn the_charge_is_shared_out_by_energy() {
    // 20 points over two hours: one asleep losing 2, one awake at 10 W losing 18.
    let s = session(T0, 90, T0 + 7200.0, 70);
    let apps = [
        usage("/Applications/Editor.app", "Editor", Some(6_000.0)),
        usage("/usr/bin/quiet", "quiet", None),
        usage("/Applications/Browser.app", "Browser", Some(18_000.0)),
    ];
    let events = [event(3600.0, PowerEventKind::Sleep, 72, true), event(7200.0, PowerEventKind::Wake, 70, true)];
    let b = DrainBreakdown::new(&s, &power(60, 10.0), &apps, None, &events);
    assert_eq!(b.used, 20);
    assert_eq!(b.asleep_points, 2);
    assert_eq!(b.awake_points(), 18);
    assert_eq!(b.awake_energy, 36_000.0);
    assert_eq!(b.average_power(), Some(10.0));
    assert_eq!(b.apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["Browser", "Editor"]);
    assert!((b.apps[0].points - 9.0).abs() < 1e-9);
    assert!((b.rest_points - 6.0).abs() < 1e-9);
}

#[test]
fn a_dark_wake_minute_counts_only_its_awake_seconds() {
    use PowerEventKind::*;
    // Asleep from the first minute on, but for a 6-second dark wake at 30 s into the third
    // minute, which saves that minute at 2 W. Awake at 10 W for the first minute.
    let s = session(T0, 80, T0 + 600.0, 80);
    let events = [
        event(60.0, Sleep, 80, true),
        event(150.0, DarkWake, 80, true),
        event(156.0, Sleep, 80, true),
        event(600.0, Wake, 80, true),
    ];
    let b = DrainBreakdown::new(&s, &[(T0, 10.0), (T0 + 120.0, 2.0)], &[], None, &events);
    assert_eq!(b.measured, 66.0);
    assert_eq!(b.awake_energy, 600.0 + 12.0);
    assert_eq!(b.asleep, 90.0 + 444.0);
}

#[test]
fn a_sleep_going_on_at_the_start_counts_from_then() {
    use PowerEventKind::*;
    let events = [event(0.0, Sleep, 80, true), event(600.0, DarkWake, 80, true), event(605.0, Sleep, 80, true), event(900.0, Wake, 79, true)];
    let s = velm_core::sleep::SleepSummary::new(&events, T0 + 300.0);
    // The sleep begun before the window ends inside it: counted, with its last 300 s.
    assert_eq!(s.sleeps, 2);
    assert_eq!(s.wakes_by_person + s.wakes_on_its_own, 2);
    assert_eq!(s.asleep, 300.0 + 295.0);
    // Its charge is not split: only the sleep wholly inside counts.
    assert_eq!(s.drained, 1);
}

#[test]
fn time_before_the_app_history_is_set_apart() {
    // An hour at 10 W, the app history only for its second half.
    let s = session(T0, 60, T0 + 3600.0, 50);
    let b = DrainBreakdown::new(&s, &power(60, 10.0), &[usage("a", "A", Some(9_000.0))], Some(T0 + 1800.0), &[]);
    assert_eq!(b.untracked_energy, 18_000.0);
    assert_eq!(b.untracked_points, 5.0);
    assert_eq!(b.apps[0].points, 2.5);
    assert_eq!(b.rest_points, 2.5);
}

#[test]
fn apps_that_add_up_to_more_than_the_whole_are_scaled_down() {
    let s = session(T0, 50, T0 + 600.0, 40);
    let b = DrainBreakdown::new(&s, &power(10, 5.0), &[usage("a", "A", Some(6_000.0))], None, &[]);
    assert_eq!(b.apps[0].energy, 3_000.0);
    assert_eq!(b.apps[0].points, 10.0);
    assert_eq!(b.rest_energy, 0.0);
}

fn dict(pairs: &[(&str, Value)]) -> Dict {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[test]
fn maximum_capacity_matches_system_settings() {
    // Current macOS: in BatteryData, and from the nominal capacity.
    let nested = dict(&[(
        "BatteryData",
        Value::Dict(dict(&[
            ("DesignCapacity", Value::Int(6249)),
            ("NominalChargeCapacity", Value::Int(6113)),
            ("AppleRawMaxCapacity", Value::Int(5961)),
        ])),
    )]);
    assert_eq!(battery::health(&nested), Some(98));
    // Older releases: at the top level, raw only.
    assert_eq!(battery::health(&dict(&[("DesignCapacity", Value::Int(5000)), ("AppleRawMaxCapacity", Value::Int(4500))])), Some(90));
    assert_eq!(battery::health(&Dict::new()), None);
    let zero = dict(&[("BatteryData", Value::Dict(dict(&[("DesignCapacity", Value::Int(0)), ("NominalChargeCapacity", Value::Int(10))])))]);
    assert_eq!(battery::health(&zero), None);
}

#[test]
fn a_discharge_session_reads_as_swift_saved_it() {
    let swift = r#"{"start":786000000,"startPercent":90,"origin":"seen","lastSeen":786003600,"lastPercent":80,"ended":false,"unchecked":{"start":786000600,"duration":120}}"#;
    let s: DischargeSession = serde_json::from_str(swift).unwrap();
    assert_eq!(s.start, 786_000_000.0 + 978_307_200.0);
    assert_eq!(s.used(), 10);
    assert_eq!(s.unchecked.unwrap().end(), 786_000_720.0 + 978_307_200.0);
}

// MARK: - Mole

#[test]
fn reads_the_version() {
    assert_eq!(mole::parse_version("\nMole version 1.75.0\nmacOS: 27.2.1\n").as_deref(), Some("1.75.0"));
    assert_eq!(mole::parse_version("no version here"), None);
}

#[test]
fn reads_sizes_in_thousands() {
    assert_eq!(mole::bytes("16.77GB"), Some(16_770_000_000));
    assert_eq!(mole::bytes("4.5MB"), Some(4_500_000));
    assert_eq!(mole::bytes("0B"), Some(0));
    assert_eq!(mole::bytes("74KB"), Some(74_000));
    assert_eq!(mole::bytes("lots"), None);
}

#[test]
fn reads_the_cleanup_log() {
    let json = r#"
    {
      "logs": {"operations": "/x", "deletions": "/y"},
      "limit": 20,
      "sessions": [
        {"command": "clean", "run_id": "a", "attribution": "run", "started_at": "2026-11-29 23:50:06",
         "ended_at": "2026-11-29 23:50:59", "items": 140, "size": "16.77GB", "operation_count": 307,
         "failed_tasks": 0, "actions": {"removed": 158}},
        {"command": "optimize", "run_id": "b", "started_at": "2026-11-29 23:49:49", "items": 2, "size": "0B"},
        {"command": "clean-dry-run", "run_id": "c", "started_at": "2026-11-29 23:58:00", "items": 9, "size": "1GB"},
        {"command": "uninstall", "run_id": "d", "started_at": "2026-11-29 19:46:00", "items": 0, "size": "0B"}
      ]
    }"#;
    let sessions = mole::parse_history(json).unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].bytes(), 16_770_000_000);
    assert!(sessions[0].date().is_some());
    assert_eq!(sessions[1].failed_tasks, None);
}

#[test]
fn reads_a_disk_scan() {
    let json = r#"
    {"scan_status": "partial", "path": "/Users/me", "overview": false,
     "entries": [{"scan_status": "complete", "name": "Library", "path": "/Users/me/Library", "size": 4983, "is_dir": true},
                 {"name": "a.dmg", "path": "/Users/me/a.dmg", "size": 21, "is_dir": false, "last_access": "2026-11-29T17:11:27Z"}],
     "large_files": [{"name": "a.dmg", "path": "/Users/me/a.dmg", "size": 21}],
     "total_size": 5004, "total_files": 2}"#;
    let usage = mole::parse_usage(json).unwrap();
    assert_eq!(usage.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["Library", "a.dmg"]);
    assert!(usage.entries[0].is_folder());
    assert!(!usage.large_files.as_ref().unwrap()[0].is_folder());
    assert_eq!(usage.total_size, Some(5004));
    assert!(!usage.complete());
}

#[test]
fn plain_output_drops_colour_and_redraws() {
    let raw = "\u{1B}[1;32mClean\u{1B}[0m   \n\n\n⠋ Scanning\r⠙ Scanning\r  ✓ Done\n\n";
    assert_eq!(mole::plain(raw), "Clean\n\n  ✓ Done");
}

#[test]
fn plain_output_drops_window_titles_and_keeps_stray_escapes() {
    assert_eq!(mole::plain("\u{1B}]0;Mole\u{07}\u{1B}[?25lReady\u{1B}[0m"), "Ready");
    assert_eq!(mole::plain("50\u{1B}% done"), "50\u{1B}% done");
}

#[test]
fn quotes_for_the_shell() {
    assert_eq!(mole::shell_quote("it's"), "'it'\\''s'");
}

#[test]
fn reads_the_app_list() {
    let json = r#"
    [
      {"name": "IINA", "bundle_id": "com.colliderli.iina", "source": "App", "uninstall_name": "IINA", "path": "/Applications/IINA.app", "size": "205.8MB"},
      {"name": "T3 Code (Beta)", "bundle_id": "com.t3tools.t3code", "source": "App", "uninstall_name": "T3 Code (Beta)", "path": "/Applications/T3 Code (Beta).app", "size": "585.8MB"}
    ]"#;
    let apps = mole::parse_apps(json).unwrap();
    assert_eq!(apps.iter().map(|a| a.uninstall_name.as_str()).collect::<Vec<_>>(), vec!["IINA", "T3 Code (Beta)"]);
    assert_eq!(apps[1].bytes(), 585_800_000);
}

#[test]
fn reads_what_an_uninstall_would_remove() {
    let home = velm_core::sys::home_dir();
    let text = "○ DRY RUN MODE, No app files or settings will be modified

◎ Matched 1 app(s):
1. Replacicon  8.9MB  |  Last: 1w ago

Files to be removed:
◎ Replacicon · 17.6MB
  ✓ /Applications/Replacicon.app · 8.9MB
  ✓ ~/Library/Caches/com.Replacicon.Replacicon · 8.4MB

Personal data to remove:
  ✓ ~/Library/Preferences/com.Replacicon.Replacicon.plist · 4KB
  ○ ~/Library/Application Support/Firefox · 2GB

Dry run complete; the list above is the plan and no apps were removed.";
    let plan = mole::parse_plan(text).unwrap();
    assert_eq!(
        plan.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
        vec!["/Applications/Replacicon.app".to_string(), format!("{home}/Library/Caches/com.Replacicon.Replacicon")]
    );
    assert_eq!(plan.files[0].size.as_deref(), Some("8.9MB"));
    assert_eq!(plan.personal_data.len(), 2);
    assert!(!plan.personal_data[1].selected);
    assert_eq!(plan.removed().len(), 3);
    assert_eq!(plan.bytes(), 8_900_000 + 8_400_000 + 4_000);
    assert!(mole::parse_plan("No matching apps").is_none());
}

#[test]
fn reads_dry_run_reports() {
    let clean = "Clean Your Mac
○ DRY RUN MODE, No files will be removed
➤ System
  ○ Maps geo tile cache · 4 items, 52.8MB dry
  ○ Handoff clipboard cache · 4KB dry
➤ Browsers
  ✓ Nothing to clean
➤ Developer tools
  ○ bun cache · would clean
  ○ Clang module cache · 132.7MB dry
======================================================================
Dry run complete - no changes made
Potential space: 444.6MB · 125 items
Detailed file list: /Users/me/.config/mole/clean-list.txt
Skipped in this preview · T3 Code
======================================================================";
    let r = mole::parse_report(clean);
    assert_eq!(r.summary, "444.6MB · 125 items");
    assert_eq!(r.bytes, 444_600_000);
    assert_eq!(r.list_file.as_deref(), Some("/Users/me/.config/mole/clean-list.txt"));
    assert_eq!(r.findings.len(), 4);
    assert_eq!(r.findings[0].group, "System");
    assert_eq!(r.findings[0].detail, "4 items, 52.8MB");
    assert_eq!(r.findings[0].bytes, 52_800_000);
    assert_eq!(r.findings[2].name, "bun cache");
    assert_eq!(r.findings[2].detail, "");

    let optimize = "Optimize
○ DRY RUN MODE, No files will be modified
⚙ System  14/24 GB RAM | 137/926 GB Disk | Uptime 14d
Performance diagnosis
  ✓ No sustained high-CPU bottleneck detected
➤ Finder Cache Refresh
  ○ QuickLook thumbnails refreshed
➤ Broken Config Repair
  ○ All preference files valid
➤ Notifications
  ○ Notification Center database is healthy (418KB)
Dry Run Complete, No Changes Made
Would apply 2 optimizations
14 unchanged | 2 skipped | 1 unavailable";
    let r = mole::parse_report(optimize);
    assert_eq!(r.changes, 2);
    assert_eq!(r.bytes, 0);
    assert_eq!(r.findings.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["QuickLook thumbnails refreshed"]);

    let slim = "○ DRY RUN MODE, No apps will be changed
  IINA                  74.3MB
  Loop                   4.5MB
7 apps, 87.2MB of Intel code";
    let r = mole::parse_report(slim);
    assert_eq!(r.bytes, 87_200_000);
    assert_eq!(r.findings.len(), 2);
    assert_eq!((r.findings[1].name.as_str(), r.findings[1].bytes), ("Loop", 4_500_000));

    let purge = "○ DRY RUN MODE, No project artifacts will be removed
Purge Project Artifacts
✓ No old project artifacts to clean";
    let r = mole::parse_report(purge);
    assert_eq!(r.summary, "Nothing to clean");
    assert!(r.findings.is_empty());
}

#[test]
fn reads_the_installer_picker() {
    let text = "○ DRY RUN MODE, No installer files will be removed
Select Installers to Remove · 0B, 0 selected
➤ ○ Aside-1.0.1125.1-arm64.dmg                210.7MB | Downloads
  ○ Tool.pkg                                    12MB | Desktop
↑↓  |  Space Select  |  Enter Confirm  |  A All  |  I Invert  |  Q Quit";
    let r = mole::parse_report(text);
    assert_eq!(r.findings.len(), 2);
    assert_eq!(r.findings[0].name, "Aside-1.0.1125.1-arm64.dmg");
    assert_eq!(r.findings[0].group, "Downloads");
    assert_eq!(r.findings[0].bytes, 210_700_000);
    assert_eq!(r.bytes, 222_700_000);
}

#[test]
fn jobs_answer_only_what_was_approved() {
    let j = mole::Job::task(mole::Task::Installer, "/usr/local/bin/mole", 2);
    assert_eq!(j.args, ["installer"]);
    assert_eq!(j.steps[1].reply, mole::Reply::ConfirmIf("Delete 2 installer".into()));
    let j = mole::Job::task(mole::Task::Clean, "/usr/local/bin/mole", 0);
    assert!(j.always.iter().any(|r| r.prompt == "System caches need sudo" && r.reply == mole::Reply::key(" ")));
    assert_eq!(mole::last_lines("a\n====\nPassword:\nFreed 2GB\n\n", 2), "a\nFreed 2GB");
}

#[test]
fn last_lines_drop_spinners_and_terminal_titles() {
    assert_eq!(mole::plain("done\u{1b}]7501;state=done:app=mole\u{1b}\\\n"), "done");
    assert_eq!(mole::last_lines("⠴ Preparing summary...\n", 1), "Preparing summary");
}

#[test]
fn update_notices_offer_only_newer_versions() {
    let n = "Update 1.76.0 available, run mo update";
    assert_eq!(mole::offered_update(n, Some("1.75.0")).as_deref(), Some("1.76.0"));
    assert_eq!(mole::offered_update(n, Some("1.76.0")), None);
    assert_eq!(mole::offered_update(n, Some("1.100.0")), None);
    assert_eq!(mole::offered_update("", Some("1.75.0")), None);
}
