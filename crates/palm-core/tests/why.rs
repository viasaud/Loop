//! App history, the power log and background items: the readings that answer "why".

use palm_core::apphistory::{self, AppHistoryStore, AppMinute, AppUsage, SLOTS};
use palm_core::background::{self, BackgroundItem, Disposition, ItemKind, ItemState, Record, RecordKind};
use palm_core::models::AppGroup;
use palm_core::sleep::PowerLogStore;
use palm_core::sleep::{self, PowerEventKind, SleepSummary, WakeCause};
use palm_core::sys::{self, DISTANT_PAST};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("palm-{}-{}", name, sys::new_uuid()));
    // A directory that cannot be made fails the test at its first write.
    let _ = std::fs::create_dir_all(&d);
    d
}

fn app(id: &str, cpu: f64, memory: u64, power: f64, restricted: bool) -> AppGroup {
    AppGroup {
        id: id.into(), name: palm_core::processes::last_component(id).to_string(), bundle_path: None, leader_pid: 1, pids: vec![1], cpu, memory, power,
        energy_nj: 0, disk_rate: 0.0, net_in_rate: 0.0, net_out_rate: 0.0, is_system: false, is_suspended: false, start_time: sys::now(),
        measured_count: usize::from(!restricted), gpu: 0.0,
    }
}

fn simple(id: &str, cpu: f64) -> AppGroup {
    app(id, cpu, 100_000_000, 0.5, false)
}

#[test]
fn app_minutes_are_saved_renamed_pruned_and_read_back_after_a_relaunch() {
    let dir = temp_dir("apps");
    let start = (sys::now() / 60.0).floor() * 60.0 - 3600.0;
    {
        let store = AppHistoryStore::new(Some(&dir), 30, false);
        assert!(store.is_writable);
        assert!(!AppHistoryStore::new(Some(&dir), 30, false).is_writable, "only one copy writes");
        for minute in 0..10 {
            for second in (0..60).step_by(20) {
                store.add(start + f64::from(minute * 60 + second), &[simple("/Applications/Busy.app", 80.0), app("/usr/bin/quiet", 1.0, 2_000_000_000, 0.5, false)]);
            }
        }
        let mut renamed = simple("/Applications/Renamed.app", 5.0);
        store.add(start + 700.0, &[renamed.clone()]);
        renamed.name = "Renamed Pro".into();
        store.add(start + 760.0, &[renamed]);
        store.add(start + 820.0, &[app("root-daemon", 50.0, 1, 0.5, true)]);
        store.add(start + 880.0, &[]);
        store.flush();
    }
    let reopened = AppHistoryStore::new(Some(&dir), 30, false);
    let usage = reopened.usage(start - 60.0, f64::INFINITY);
    let busy = usage.iter().find(|u| u.id == "/Applications/Busy.app").unwrap();
    assert_eq!((usage[0].id.as_str(), busy.minutes), ("/Applications/Busy.app", 10));
    assert!((busy.cpu_seconds - 480.0).abs() < 1.0 && (busy.energy - 300.0).abs() < 1.0);
    assert_eq!(usage.iter().find(|u| u.id == "/usr/bin/quiet").unwrap().peak_memory, 2_000_000_000.0);
    assert_eq!(reopened.apps_at(start + 5.0 * 60.0 + 30.0)[0].name, "Busy.app");
    assert!(reopened.apps_at(start - 86400.0).is_empty());
    assert_eq!(reopened.apps_at(start + 730.0)[0].name, "Renamed Pro");
    assert!(!usage.iter().find(|u| u.id == "root-daemon").unwrap().has_energy);
    assert!(reopened.apps_at(start + 850.0)[0].power.is_nan());
    let _ = std::fs::remove_dir_all(dir);

    let dir = temp_dir("apps");
    let now = (sys::now() / 60.0).floor() * 60.0;
    let store = AppHistoryStore::new(Some(&dir), 30, false);
    store.add(now - 10.0 * 86400.0, &[simple("old", 10.0)]);
    store.add(now - 600.0, &[simple("new", 10.0)]);
    store.add(now - 540.0, &[]);
    store.set_retention(7);
    let ids = |s: &AppHistoryStore| s.usage(DISTANT_PAST, f64::INFINITY).iter().map(|u| u.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&store), vec!["new"]);
    assert!(!std::fs::read_to_string(dir.join("apps-names.txt")).unwrap().contains("old"));
    drop(store);
    assert_eq!(ids(&AppHistoryStore::new(Some(&dir), 30, false)), vec!["new"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_minute_keeps_the_busiest_by_each_measure() {
    let minute = |id: String, cpu: f64, memory: f64, power: f64, disk: f64| AppMinute { name: id.clone(), id, cpu, memory, power, disk };
    let mut minutes: Vec<AppMinute> = (0..20).map(|i| minute(format!("app{i}"), f64::from(i), 1000.0, f64::NAN, f64::NAN)).collect();
    minutes.push(minute("hog".into(), 0.0, 9e9, f64::NAN, f64::NAN));
    minutes.push(minute("writer".into(), 0.0, 10.0, 0.01, 50e6));
    let chosen = apphistory::select(&minutes);
    assert_eq!((chosen.len(), chosen[0].id.as_str()), (SLOTS, "app19"));
    let ids: HashSet<&str> = chosen.iter().map(|c| c.id.as_str()).collect();
    assert!(["app19", "app18", "app17", "hog", "writer"].iter().all(|w| ids.contains(w)));
}

#[test]
fn long_ranges_add_up_the_same_by_the_hour() {
    let dir = temp_dir("hours");
    let now = (sys::now() / 3600.0).floor() * 3600.0;
    let mut data = apphistory::header();
    let apps: Vec<AppMinute> = (0..4)
        .map(|i| AppMinute { id: format!("app{i}"), name: format!("App {i}"), cpu: f64::from(i + 1) * 3.0, memory: f64::from(i) * 1e6, power: if i == 2 { f64::NAN } else { 0.25 }, disk: 2048.0 })
        .collect();
    for minute in (0..30 * 60).filter(|m| m % 7 != 0) {
        let picked: Vec<(u32, AppMinute)> = (0..3).map(|j| (((j + minute) % 4) as u32, apps[(j + minute) % 4].clone())).collect();
        data.extend(apphistory::encode(now - 30.0 * 3600.0 + minute as f64 * 60.0, &picked));
    }
    std::fs::write(dir.join("apps.palm"), &data).unwrap();
    std::fs::write(dir.join("apps-names.txt"), apps.iter().map(|a| format!("{}\t{}\n", a.id, a.name)).collect::<String>()).unwrap();
    let store = AppHistoryStore::new(Some(&dir), 30, true);
    let start = now - 29.0 * 3600.0 - 1234.0;
    let by_hour = store.usage(start, f64::INFINITY);
    // The same span in pieces shorter than three hours is added up minute by minute.
    let mut by_minute: HashMap<String, AppUsage> = HashMap::new();
    let mut cursor = start;
    while cursor < now {
        let end = now.min(cursor + 2.0 * 3600.0);
        for u in store.usage(cursor, end) {
            let t = by_minute.entry(u.id.clone()).or_insert_with(|| AppUsage::new(&u.id, &u.name));
            t.cpu_seconds += u.cpu_seconds;
            t.energy += u.energy;
            t.minutes += u.minutes;
            t.peak_memory = t.peak_memory.max(u.peak_memory);
        }
        cursor = end;
    }
    assert_eq!(by_hour.len(), 4);
    for u in &by_hour {
        let other = &by_minute[&u.id];
        assert!(u.minutes == other.minutes && u.peak_memory == other.peak_memory);
        assert!((u.cpu_seconds - other.cpu_seconds).abs() < 0.01 && (u.energy - other.energy).abs() < 0.01);
    }
    assert!(!by_hour.iter().find(|u| u.id == "app2").unwrap().has_energy);
    let _ = std::fs::remove_dir_all(dir);
}

// MARK: - The sleep log

const SAMPLE: &str = include_str!("fixtures/sleep.log");

#[test]
fn sleeps_and_wakes_are_read_with_their_causes_summed_and_windowed() {
    use PowerEventKind::*;
    let kinds = |since: f64| sleep::parse_sleep_log(SAMPLE.as_bytes(), since).iter().map(|e| e.kind).collect::<Vec<_>>();
    let events = sleep::parse_sleep_log(SAMPLE.as_bytes(), DISTANT_PAST);
    assert_eq!((kinds(DISTANT_PAST), events[0].cause()), (vec![Sleep, DarkWake, Sleep, DarkWake, Sleep, Wake], WakeCause::Sleep("Clamshell Sleep".into())));
    assert_eq!(((events[0].charge, events[0].on_battery), events[1].requested_by.as_deref()), ((Some(90), Some(true)), Some("dasd")));
    assert_eq!(events[1].cause(), WakeCause::Scheduled("Background task: com.apple.GenerativeFunctions.PeriodicTasks.SystemAppInstall.PostBuddy".into()));
    assert_eq!((events[3].cause(), events[5].cause()), (WakeCause::Network, WakeCause::Lid));
    assert!(events[5].cause().is_person());
    let s = SleepSummary::new(&events, DISTANT_PAST);
    assert_eq!(((s.sleeps, s.wakes_by_person, s.wakes_on_its_own, s.drained, s.causes.len()), s.asleep), ((3, 1, 2, 2, 2), 603.0 + 900.0 + 3000.0));
    // 12:40 UTC is 15:40 in the log's +0300: the last dark wake, sleep and wake remain.
    assert_eq!(kinds(palm_core::time::make_utc(palm_core::time::Civil { year: 2026, month: 11, day: 30, hour: 12, minute: 40, second: 0 })), vec![DarkWake, Sleep, Wake]);
    let cause = sleep::wake_cause;
    assert_eq!(cause("EC.PwrBtn (User)", None, None), WakeCause::PowerButton);
    assert_eq!(cause("MTP.DOCK.CHANNELS.AP0.IRQ RTP.multi-touch/HID Activity", None, None), WakeCause::You);
    assert_eq!(cause("smc.sysState.Wake wifibt centauri-beta/", None, None), WakeCause::Device("Wi-Fi or Bluetooth".into()));
    assert_eq!(cause("rtc/Maintenance", Some("mDNSResponder"), Some("DHCP lease renewal")), WakeCause::Scheduled("mDNSResponder: DHCP lease renewal".into()));
    assert_eq!(cause("XHC1 usb", None, None), WakeCause::Device("USB device".into()));
    assert_eq!(sleep::sleep_reason("Idle Sleep"), "Idle Sleep");
}

// MARK: - Background items

fn record(uid: i64, kind: i64, disposition: i64, identifier: &str, name: &str) -> Record {
    Record { uid, kind: RecordKind::from_bits(kind), disposition: Disposition::from_bits(disposition), identifier: Some(identifier.into()), name: Some(name.into()), ..Default::default() }
}

/// Two stores' worth: nobody's (-2), holding Mullvad's app and its daemon, and the person's own.
fn records() -> Vec<Record> {
    let mullvad = Record {
        team_id: Some("CKG9MXH72F".into()), url: Some("/Applications/Mullvad VPN.app".into()), ..record(-2, 0x2, 0x2, "2.net.mullvad.vpn", "Mullvad VPN")
    };
    let daemon = Record {
        developer: Some("Mullvad VPN AB".into()), team_id: Some("CKG9MXH72F".into()), url: Some("/Library/LaunchDaemons/net.mullvad.daemon.plist".into()),
        executable_path: Some("/Applications/Mullvad VPN.app/Contents/Resources/mullvad-daemon".into()), parent: Some("2.net.mullvad.vpn".into()),
        last_use: Some(1_796_000_000.0), ..record(-2, 0x10010, 0xb, "16.net.mullvad.daemon", "Mullvad VPN")
    };
    let antinote = Record {
        developer: Some("JOHNSON CI YU FUNG".into()), url: Some("/Applications/Antinote.app".into()),
        ..record(501, 0x2, 0xb, "2.com.chabomakers.Antinote", "Antinote")
    };
    vec![
        mullvad,
        daemon,
        antinote,
        Record { url: Some("/Applications/Ardia.app".into()), ..record(501, 0x2, 0x8, "2.com.ardia.browser", "Ardia") },
        Record { url: Some("/Applications/Avec.app".into()), ..record(501, 0x2, 0x9, "2.inc.net.avec.desktop", "Avec") },
        record(501, 0x80, 0xb, "128.inc.net.avec.desktop.dock-tile", "AvecDockTile.docktileplugin"),
        record(501, 0x2000, 0x9, "8192.com.anthropic.claudefordesktop", "Claude - background tasks"),
    ]
}

#[test]
fn login_items_agents_and_daemons_are_read() {
    let items = background::parse_records(&records(), 501);
    // Ardia was never turned on; the dock tile does not run; Mullvad's app record is only its daemon's parent.
    let names: HashSet<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, HashSet::from(["Antinote", "Avec", "Mullvad VPN", "Claude"]));
    let by = |n: &str| items.iter().find(|i| i.name == n).unwrap();
    assert_eq!((by("Antinote").kind, by("Antinote").state), (ItemKind::LoginItem, ItemState::On));
    assert_eq!((by("Antinote").app_id().as_deref(), by("Avec").state), (Some("/Applications/Antinote.app"), ItemState::OffInSettings));
    let daemon = items.iter().find(|i| i.kind == ItemKind::Daemon).unwrap();
    assert!(daemon.is_legacy && daemon.state == ItemState::On);
    assert_eq!((daemon.developer.as_deref(), daemon.parent_name.as_deref()), (Some("Mullvad VPN AB"), Some("Mullvad VPN")));
    assert_eq!((daemon.app_id().as_deref(), daemon.last_used), (Some("/Applications/Mullvad VPN.app"), Some(1_796_000_000.0)));
    assert_eq!(by("Claude").kind, ItemKind::BackgroundTask);
    assert_eq!(BackgroundItem::new("x", "com.Replacicon.Replacicon.SetIcon", ItemKind::Daemon, ItemState::On).display_name(), "SetIcon");
    assert_eq!(BackgroundItem::new("y", "Mullvad VPN", ItemKind::Daemon, ItemState::On).display_name(), "Mullvad VPN");
    assert_eq!(background::shell_quote("it's"), "'it'\\''s'");
}

#[test]
fn the_fingerprint_moves_when_a_folder_changes() {
    let dir = temp_dir("bg");
    let folders = vec![dir.display().to_string()];
    let before = background::fingerprint(&folders);
    assert_eq!(background::fingerprint(&folders), before);
    std::fs::write(dir.join("com.example.agent.plist"), "<plist/>").unwrap();
    assert_ne!(background::fingerprint(&folders), before);
    let _ = std::fs::remove_dir_all(dir);
}

fn job(kind: ItemKind, label: &str, url: &str) -> BackgroundItem {
    let mut i = BackgroundItem::new(url, label, kind, ItemState::On);
    i.label = Some(label.into());
    i.url = Some(url.into());
    i
}

#[test]
fn launchd_switches_are_read_applied_and_turned_into_commands() {
    let plist = "/Library/LaunchDaemons/net.mullvad.daemon.plist";
    let daemon = job(ItemKind::Daemon, "net.mullvad.daemon", plist);
    let mut agent = job(ItemKind::Agent, "com.example.agent", "/Applications/Example.app/Contents/Library/LaunchAgents/com.example.agent.plist");
    agent.state = ItemState::NotInUse;
    let o = background::Overrides { system: HashMap::from([("net.mullvad.daemon".to_string(), background::Switch::Off)]), user: HashMap::from([("com.example.agent".to_string(), background::Switch::On)]) };
    let out = background::apply_overrides(vec![daemon.clone(), agent.clone()], &o);
    assert_eq!((out[0].state, out[1].state), (ItemState::Disabled, ItemState::NotInUse));

    let off = background::switch_commands(&daemon, false, 501).unwrap();
    assert_eq!(off[0], ["/bin/launchctl", "disable", "system/net.mullvad.daemon"]);
    assert_eq!(off[1], ["/bin/launchctl", "bootout", "system/net.mullvad.daemon"]);
    assert_eq!(background::switch_commands(&daemon, true, 501).unwrap()[1], ["/bin/launchctl", "bootstrap", "system", plist]);
    assert!(background::needs_admin(&daemon, false) && !background::needs_admin(&agent, false));
    let on = background::switch_commands(&agent, true, 501).unwrap();
    assert_eq!(on[0], ["/bin/launchctl", "enable", "gui/501/com.example.agent"]);
    assert_eq!(on[1], ["/bin/launchctl", "kickstart", "gui/501/com.example.agent"]);
    assert_eq!(background::standalone_plist(&agent), None);
    let login = BackgroundItem::new("2.com.example", "Example", ItemKind::LoginItem, ItemState::On);
    assert!(background::switch_commands(&login, false, 501).is_none());

    let text = "\n\tdisabled services = {\n\t\t\"com.apple.Siri.agent\" => disabled\n\t\t\"com.1password.1password-launcher\" => enabled\n\t\t\"com.old.style\" => true\n\t}\n";
    let o = background::parse_overrides(text);
    assert_eq!((o.get("com.apple.Siri.agent"), o.get("com.1password.1password-launcher"), o.get("com.old.style"), o.len()), (Some(&background::Switch::Off), Some(&background::Switch::On), Some(&background::Switch::Off), 3));
}

// MARK: - The power log store

/// A store file built byte by byte, the way macOS writes them.
struct Message {
    time: f64,
    message: Option<&'static str>,
    fields: Vec<(&'static str, &'static str)>,
}

fn asl_file(messages: &[Message]) -> Vec<u8> {
    let mut data = b"ASL DB".to_vec();
    data.extend([0u8; 6]);
    data.extend(2u32.to_be_bytes());
    data.resize(80, 0);
    fn reference(data: &mut Vec<u8>, text: &str) -> u64 {
        let bytes = text.as_bytes();
        if bytes.len() <= 7 {
            let mut value = ((0x80 | bytes.len()) as u64) << 56;
            for (i, b) in bytes.iter().enumerate() {
                value |= u64::from(*b) << (48 - 8 * i as u64);
            }
            return value;
        }
        let offset = data.len() as u64;
        data.extend(1u16.to_be_bytes());
        data.extend(((bytes.len() + 1) as u32).to_be_bytes());
        data.extend(bytes);
        data.push(0);
        offset
    }
    let mut records = Vec::new();
    for (number, m) in messages.iter().enumerate() {
        let refs: Vec<u64> = m.fields.iter().flat_map(|(k, v)| [reference(&mut data, k), reference(&mut data, v)]).collect();
        let text = m.message.map_or(0, |t| reference(&mut data, t));
        let sender = reference(&mut data, "powerd");
        records.push(data.len());
        let mut payload = Vec::new();
        payload.extend(0u64.to_be_bytes()); // next, patched below
        payload.extend([(number + 1) as u64, m.time as u64].iter().flat_map(|v| v.to_be_bytes()));
        payload.extend([0u8; 4]);
        payload.extend(5u16.to_be_bytes());
        payload.extend([0u8; 2 + 24]);
        payload.extend((refs.len() as u32).to_be_bytes());
        payload.extend([0, sender, 0, text, 0, 0].iter().chain(&refs).flat_map(|v| v.to_be_bytes()));
        payload.extend(0u64.to_be_bytes()); // prev
        data.extend(2u16.to_be_bytes());
        data.extend((payload.len() as u32).to_be_bytes());
        data.extend(payload);
    }
    for (i, &offset) in records.iter().enumerate() {
        let next = records.get(i + 1).map_or(0u64, |&n| n as u64);
        data[offset + 6..offset + 14].copy_from_slice(&next.to_be_bytes());
    }
    let first = records.first().map_or(0u64, |&f| f as u64);
    data[16..24].copy_from_slice(&first.to_be_bytes());
    data
}

const BASE: f64 = 1_796_000_000.0;

fn messages() -> Vec<Message> {
    const DOMAIN: &str = "com.apple.iokit.domain";
    let at = |time: f64, message: Option<&'static str>, fields: Vec<(&'static str, &'static str)>| Message { time: BASE + time, message, fields };
    vec![
        at(0.0, Some("[System: PrevIdle]"), vec![("AssertType", "SystemIsActive"), (DOMAIN, "Assertions")]),
        at(10.0, Some("Entering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active"), vec![(DOMAIN, "Sleep"), ("batterypercentage", "90"), ("powersource", "Batt")]),
        at(12.0, None, vec![(DOMAIN, "ClientWakeRequests"), ("WakeAppName0", "mDNSResponder"), ("WakeType0", "Maintenance"), ("WakeClientInfo0", "DHCP lease renewal"), ("WakeAppName1", "dasd"), ("WakeRequestChosen", "1"), ("WakeClientInfo1", "com.apple.dasd:501:com.apple.Backup.Hourly")]),
        at(600.0, Some("DarkWake from Deep Idle [CDNP] : due to NUB.SPMI0Sw3IRQ nub-spmi0.0x02 rtc/SleepService"), vec![(DOMAIN, "DarkWake"), ("batterypercentage", "89"), ("powersource", "BATT")]),
        at(900.0, Some("Wake from Deep Idle [CDNVA] : due to smc.sysState.Wake lid SMC.OutboxNotEmpty RTP.multi-touch/HID Activity"), vec![(DOMAIN, "Wake"), ("batterypercentage", "88"), ("powersource", "AC")]),
    ]
}

#[test]
fn only_sleeps_wakes_and_requests_are_decoded_and_a_store_file_becomes_events() {
    use PowerEventKind::*;
    let mut seen = Vec::new();
    let ok = sleep::for_each_message(&asl_file(&messages()), sleep::DOMAINS, |time, domain, _, fields| {
        seen.push(domain.to_string());
        assert!(domain != "Sleep" || fields.get("batterypercentage").map(String::as_str) == Some("90"));
        assert!(domain != "Wake" || time == BASE + 900.0);
    });
    assert!(ok && !sleep::for_each_message(b"not a store", sleep::DOMAINS, |_, _, _, _| {}));
    assert_eq!(seen, vec!["Sleep", "ClientWakeRequests", "DarkWake", "Wake"]);
    let events = sleep::parse(&asl_file(&messages()), None, 0, 0.0).unwrap().events;
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Sleep, DarkWake, Wake]);
    assert_eq!((events[0].cause(), events[0].on_battery), (WakeCause::Sleep("Clamshell Sleep".into()), Some(true)));
    assert_eq!(events[1].requested_by.as_deref(), Some("dasd"), "the wake macOS chose, not the first listed");
    assert_eq!(events[1].cause(), WakeCause::Scheduled("Background task: com.apple.Backup.Hourly".into()));
    assert_eq!((events[2].cause(), events[2].on_battery), (WakeCause::Lid, Some(false)));
}

#[test]
fn finished_days_are_read_once() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("pm");
    let file = dir.join(format!("{}.asl", sleep::day_name(BASE)));
    std::fs::write(&file, asl_file(&messages())).unwrap();
    let cache = dir.join("cache.json");
    let since = BASE - 3600.0;
    let d = dir.display().to_string();
    let first = PowerLogStore::new(Some(cache.clone())).events(since, &d).unwrap();
    assert_eq!(first.len(), 3);
    // A new store answers from the cache without the file being readable.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let again = PowerLogStore::new(Some(cache)).events(since, &d).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(again, first);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn awake_usage_weighs_dark_wakes_and_adds_the_unsaved_apps() {
    let dir = temp_dir("awake");
    let start = (sys::now() / 60.0).floor() * 60.0 - 3600.0;
    let store = AppHistoryStore::new(Some(&dir), 30, false);
    // Two minutes of one app at 2 W; the second minute was a 6-second dark wake.
    for minute in 0..3 {
        store.add(start + f64::from(minute) * 60.0, &[app("/Applications/Busy.app", 50.0, 1, 2.0, false)]);
    }
    store.flush();
    let asleep = [(start + 60.0, start + 90.0), (start + 96.0, start + 600.0)];
    // Every measured app together drew 5 W each minute: 3 W of it in apps not saved.
    let usage = store.usage_awake(start - 1.0, start + 120.0, &asleep, &|_| 5.0);
    let busy = usage.iter().find(|u| u.id == "/Applications/Busy.app").unwrap();
    assert!((busy.energy - (2.0 * 60.0 + 2.0 * 6.0)).abs() < 1e-6);
    let other = usage.iter().find(|u| u.id == apphistory::OTHER_APPS).unwrap();
    assert!((other.energy - (3.0 * 60.0 + 3.0 * 6.0)).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_app_history_that_cannot_be_read_is_never_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("unreadable-apps");
    let records = dir.join("apps.palm");
    let start = (sys::now() / 60.0).floor() * 60.0 - 3600.0;
    {
        let store = AppHistoryStore::new(Some(&dir), 30, false);
        for minute in 0..4 {
            store.add(start + f64::from(minute * 60), &[simple("kept", 50.0)]);
        }
        store.flush();
    }
    let before = std::fs::read(&records).unwrap();
    std::fs::set_permissions(&records, std::fs::Permissions::from_mode(0o000)).unwrap();
    {
        let store = AppHistoryStore::new(Some(&dir), 30, false);
        for minute in 10..13 {
            store.add(start + f64::from(minute * 60), &[simple("new", 50.0)]);
        }
        store.flush();
    }
    std::fs::set_permissions(&records, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(std::fs::read(&records).unwrap(), before);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pruning_keeps_the_names_and_records_in_step_when_a_write_fails() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("prune-fails");
    let now = (sys::now() / 60.0).floor() * 60.0;
    let store = AppHistoryStore::new(Some(&dir), 30, false);
    store.add(now - 10.0 * 86400.0, &[simple("old", 10.0)]);
    store.add(now - 600.0, &[simple("new", 10.0)]);
    store.add(now - 540.0, &[]);
    store.flush();
    // A directory that takes no new files: the temporary files can't be made.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    store.set_retention(7);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ids: Vec<String> = store.usage(DISTANT_PAST, f64::INFINITY).iter().map(|u| u.id.clone()).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    drop(store);
    let again = AppHistoryStore::new(Some(&dir), 30, false);
    let ids: Vec<String> = again.usage(DISTANT_PAST, f64::INFINITY).iter().map(|u| u.id.clone()).collect();
    assert!(ids.contains(&"old".to_string()) || ids == vec!["new"], "{ids:?}");
    let _ = std::fs::remove_dir_all(dir);
}
