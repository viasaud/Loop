//! Where the charge went since unplugging, the battery's capacity.

use loop_core::apphistory::AppUsage;
use loop_core::battery;
use loop_core::cf::{Dict, Value};
use loop_core::discharge::{self, DischargeSession, Evidence, DrainBreakdown, Origin};
use loop_core::history::{MetricKey, MinuteRecord};
use loop_core::models::BatterySnapshot;
use loop_core::sleep::{PowerEvent, PowerEventKind, PowerEventKind::*, SleepSummary};

const T0: f64 = 1_800_000_000.0;

fn battery(percent: i64, on_ac: bool) -> BatterySnapshot {
    BatterySnapshot { present: true, percent, on_ac, ..Default::default() }
}

fn event(offset: f64, kind: PowerEventKind, charge: i64, on_battery: bool) -> PowerEvent {
    let mut e = PowerEvent::new(T0 + offset, kind, if kind == Sleep { "Clamshell Sleep" } else { "lid" });
    e.charge = Some(charge);
    e.on_battery = Some(on_battery);
    e
}

fn session(start: f64, start_percent: i64, last_seen: f64, last_percent: i64) -> DischargeSession {
    DischargeSession { last_seen, last_percent, ..DischargeSession::new(start, start_percent, Origin::Seen) }
}

fn update(s: Option<DischargeSession>, b: &BatterySnapshot, at: f64, launch: bool) -> Option<DischargeSession> {
    discharge::update(s, b, T0 + at, launch, Evidence::default())
}

#[test]
fn a_stretch_starts_on_unplugging_ends_on_plugging_in_and_carries_on_after_a_relaunch() {
    let mut s = update(None, &battery(90, false), 0.0, true);
    assert_eq!((s.as_ref().unwrap().origin, s.as_ref().unwrap().start_percent), (Origin::Seen, 90));
    s = update(s, &battery(80, false), 3600.0, false);
    assert_eq!((s.as_ref().unwrap().used(), s.as_ref().unwrap().duration()), (10, 3600.0));
    let ended = update(s, &battery(80, true), 3700.0, false).unwrap();
    assert!(ended.ended() && ended.last_seen == T0 + 3600.0);
    let next = update(Some(ended), &battery(81, false), 4000.0, true).unwrap();
    assert!(next.start == T0 + 4000.0 && !next.ended());
    // A saved stretch carries on; a charge that went up means it was plugged in meanwhile.
    let carried = update(Some(session(T0, 95, T0 + 600.0, 90)), &battery(89, false), 900.0, false).unwrap();
    assert_eq!((carried.start, carried.last_percent), (T0, 89));
    let replugged = update(Some(session(T0, 95, T0 + 600.0, 60)), &battery(75, false), 7200.0, false).unwrap();
    assert_eq!((replugged.start, replugged.origin), (T0 + 7200.0, Origin::Launch));
    assert!(update(None, &BatterySnapshot::default(), 0.0, true).is_none());
}

#[test]
fn the_power_log_checks_a_gap_and_places_a_start_loop_did_not_see() {
    let saved = session(T0, 95, T0 + 600.0, 80);
    let s = update(Some(saved), &battery(80, false), 7200.0, false).unwrap();
    assert!(s.start == T0 && s.unchecked().is_some(), "before the log is read the stretch carries on, unchecked");
    let events = [event(1200.0, Sleep, 80, false), event(3600.0, Wake, 80, true)];
    let s = discharge::update(Some(s), &battery(80, false), T0 + 7260.0, false, Evidence { events: &events, log_read: Some(T0 + 7250.0), records: None }).unwrap();
    assert_eq!((s.start, s.origin), (T0 + 3600.0, Origin::Estimated));

    let events = [event(0.0, Sleep, 100, false), event(1800.0, Wake, 100, false), event(5400.0, Sleep, 92, true), event(9000.0, Wake, 90, true)];
    let s = discharge::update(None, &battery(85, false), T0 + 10_000.0, false, Evidence { events: &events, log_read: Some(T0 + 10_000.0), records: None }).unwrap();
    assert_eq!((s.origin, s.start, s.start_percent), (Origin::Estimated, T0 + 5400.0, 92));
    let blind = discharge::update(None, &battery(85, false), T0 + 10_000.0, false, Evidence { events: &events, log_read: None, records: None }).unwrap();
    assert_eq!(blind.origin, Origin::Launch);
}

/// One saved minute from `start`, `gap` seconds apart, with these charges.
fn minutes(start: f64, charges: &[f64], gap: f64) -> Vec<MinuteRecord> {
    let record = |(i, c): (usize, &f64)| {
        let mut values = vec![f32::NAN; MinuteRecord::FIELD_COUNT];
        values[MetricKey::Battery.index()] = (c / 100.0) as f32;
        MinuteRecord::new(T0 + start + i as f64 * gap, &values)
    };
    charges.iter().enumerate().map(record).collect()
}

#[test]
fn saved_minutes_and_the_log_place_the_start_of_a_stretch() {
    // Charging from 70 to 90, then on battery for 100 minutes: the last minute at the peak.
    let mut charges: Vec<f64> = (0..20).map(|i| 70.0 + f64::from(i)).collect();
    charges.extend((0..100).map(|i| 90.0 - f64::from(i / 10)));
    let found = discharge::from_history(Some(&minutes(0.0, &charges, 60.0)), T0 + 120.0 * 60.0).unwrap();
    assert_eq!((found.start, found.start_percent), (T0 + 29.0 * 60.0, 90));
    // An hour held at one charge was on power; the same across minutes far apart is a Mac asleep.
    let mut held = vec![100.0; 65];
    held.extend((0..30).map(|i| 99.0 - f64::from(i / 10)));
    assert_eq!(discharge::from_history(Some(&minutes(0.0, &held, 60.0)), T0 + 95.0 * 60.0).unwrap().start, T0 + 64.0 * 60.0);
    assert!(discharge::from_history(Some(&minutes(0.0, &[100.0; 65], 600.0)), T0 + 700.0 * 60.0).is_none());
    // Charged to 68 awake, asleep ten hours with a dark wake every ten minutes, then used down: the last minute charging.
    let mut records = minutes(0.0, &(60..=68).map(f64::from).collect::<Vec<_>>(), 60.0);
    records.extend(minutes(15.0 * 60.0, &[68.0; 61], 600.0));
    records.extend(minutes(616.0 * 60.0, &(0..90).map(|i| 68.0 - f64::from(i) / 4.5).collect::<Vec<_>>(), 60.0));
    let found = discharge::from_history(Some(&records), T0 + 706.0 * 60.0).unwrap();
    assert_eq!((found.start, found.start_percent), (T0 + 8.0 * 60.0, 68));
    // A charge that rose between log entries was on power.
    let events = [event(0.0, Sleep, 55, true), event(3600.0, Wake, 55, true), event(36_000.0, Sleep, 68, true), event(36_600.0, DarkWake, 68, true), event(37_200.0, Sleep, 68, true), event(72_000.0, Wake, 68, true)];
    let found = discharge::from_log(Some(&events), 60, T0 + 75_000.0).unwrap();
    assert_eq!((found.start, found.start_percent), (T0 + 36_000.0, 68));
    // The later of the log and the minutes wins.
    let events = [event(0.0, Sleep, 60, false), event(600.0, Wake, 60, true)];
    let mut charges: Vec<f64> = (0..30).map(|i| 60.0 + f64::from(i)).collect();
    charges.extend((0..30).map(|i| 89.0 - f64::from(i / 10)));
    let records = minutes(600.0, &charges, 60.0);
    let s = discharge::update(None, &battery(87, false), T0 + 4200.0, false, Evidence { events: &events, log_read: Some(T0 + 4000.0), records: Some(&records) }).unwrap();
    assert_eq!((s.origin, s.start, s.start_percent), (Origin::Estimated, T0 + 600.0 + 39.0 * 60.0, 89));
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
    let apps = [usage("/Applications/Editor.app", "Editor", Some(6_000.0)), usage("/usr/bin/quiet", "quiet", None), usage("/Applications/Browser.app", "Browser", Some(18_000.0))];
    let events = [event(3600.0, Sleep, 72, true), event(7200.0, Wake, 70, true)];
    let b = DrainBreakdown::new(&session(T0, 90, T0 + 7200.0, 70), &power(60, 10.0), &apps, None, &events);
    assert_eq!((b.used, b.asleep_points, b.awake_points(), b.awake_energy), (20, 2, 18, 36_000.0));
    assert_eq!(b.apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["Browser", "Editor"]);
    assert!((b.apps[0].points - 9.0).abs() < 1e-9 && (b.rest_points - 6.0).abs() < 1e-9);
    // Time before the app history is set apart: an hour at 10 W, the history only for its second half.
    let b = DrainBreakdown::new(&session(T0, 60, T0 + 3600.0, 50), &power(60, 10.0), &[usage("a", "A", Some(9_000.0))], Some(T0 + 1800.0), &[]);
    assert_eq!((b.untracked_energy, b.untracked_points, b.apps[0].points, b.rest_points), (18_000.0, 5.0, 2.5, 2.5));
    // Apps adding up to more than the whole are scaled down.
    let b = DrainBreakdown::new(&session(T0, 50, T0 + 600.0, 40), &power(10, 5.0), &[usage("a", "A", Some(6_000.0))], None, &[]);
    assert_eq!((b.apps[0].energy, b.apps[0].points, b.rest_energy), (3_000.0, 10.0, 0.0));
}

#[test]
fn a_dark_wake_minute_counts_only_its_awake_seconds_and_a_sleep_at_the_start_counts_from_then() {
    // Asleep from the first minute, but for a 6-second dark wake at 30 s into the third minute (2 W).
    let events = [event(60.0, Sleep, 80, true), event(150.0, DarkWake, 80, true), event(156.0, Sleep, 80, true), event(600.0, Wake, 80, true)];
    let b = DrainBreakdown::new(&session(T0, 80, T0 + 600.0, 80), &[(T0, 10.0), (T0 + 120.0, 2.0)], &[], None, &events);
    assert_eq!((b.measured, b.awake_energy, b.asleep), (66.0, 600.0 + 12.0, 90.0 + 444.0));
    let events = [event(0.0, Sleep, 80, true), event(600.0, DarkWake, 80, true), event(605.0, Sleep, 80, true), event(900.0, Wake, 79, true)];
    let s = SleepSummary::new(&events, T0 + 300.0);
    assert_eq!((s.sleeps, s.wakes_by_person + s.wakes_on_its_own, s.asleep, s.drained), (2, 2, 300.0 + 295.0, 1));
}

fn dict(pairs: &[(&str, Value)]) -> Dict {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[test]
fn capacity_and_a_saved_session_are_read() {
    let data = |pairs: &[(&str, i64)]| Value::Dict(dict(&pairs.iter().map(|(k, v)| (*k, Value::Int(*v))).collect::<Vec<_>>()));
    let nested = dict(&[("BatteryData", data(&[("DesignCapacity", 6249), ("NominalChargeCapacity", 6113), ("AppleRawMaxCapacity", 5961)]))]);
    assert_eq!(battery::health(&nested), Some(98));
    assert_eq!(battery::health(&dict(&[("DesignCapacity", Value::Int(5000)), ("AppleRawMaxCapacity", Value::Int(4500))])), Some(90));
    assert_eq!(battery::health(&Dict::new()), None);
    assert_eq!(battery::health(&dict(&[("BatteryData", data(&[("DesignCapacity", 0), ("NominalChargeCapacity", 10)]))])), None);
    let swift = r#"{"start":786000000,"startPercent":90,"origin":"seen","lastSeen":786003600,"lastPercent":80,"ended":false,"unchecked":{"start":786000600,"duration":120}}"#;
    let s: DischargeSession = serde_json::from_str(swift).unwrap();
    assert_eq!(((s.start, s.used()), s.unchecked().unwrap().end()), ((786_000_000.0 + 978_307_200.0, 10), 786_000_720.0 + 978_307_200.0));
    let written = serde_json::to_string(&s).unwrap();
    let keys = |json: &str| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json).unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!((keys(&written), serde_json::from_str::<DischargeSession>(&written).unwrap()), (keys(swift), s));
    let ended: DischargeSession = serde_json::from_str(&swift.replace(r#""ended":false"#, r#""ended":true"#)).unwrap();
    assert_eq!(ended.stage, discharge::Stage::Ended);
    assert!(ended.unchecked().is_none() && !serde_json::to_string(&ended).unwrap().contains("unchecked"));
}
