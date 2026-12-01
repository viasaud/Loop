//! App history, the power log and background items: the readings that answer "why".

use velm_core::apphistory::{self, AppHistoryStore, AppMinute, AppUsage, SLOTS};
use velm_core::background::{self, BackgroundItem, ItemKind, ItemState};
use velm_core::models::AppGroup;
use velm_core::powerlog::{self, PowerLogStore};
use velm_core::sleep::{self, PowerEventKind, SleepSummary, WakeCause};
use velm_core::sys::{self, DISTANT_PAST};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("velm-{}-{}", name, sys::new_uuid()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn app(id: &str, cpu: f64, memory: u64, power: f64, restricted: bool) -> AppGroup {
    AppGroup {
        id: id.into(),
        name: velm_core::processes::last_component(id).to_string(),
        bundle_path: None,
        leader_pid: 1,
        pids: vec![1],
        cpu,
        memory,
        power,
        disk_rate: 0.0,
        net_in_rate: 0.0,
        net_out_rate: 0.0,
        is_system: false,
        is_suspended: false,
        start_time: sys::now(),
        measured_count: if restricted { 0 } else { 1 },
        gpu: 0.0,
    }
}

fn simple(id: &str, cpu: f64) -> AppGroup {
    app(id, cpu, 100_000_000, 0.5, false)
}

#[test]
fn minutes_are_saved_and_read_back_after_a_relaunch() {
    let dir = temp_dir("apps");
    let start = (sys::now() / 60.0).floor() * 60.0 - 3600.0;
    {
        let store = AppHistoryStore::new(Some(dir.clone()), 30, false);
        assert!(store.is_writable);
        for minute in 0..10 {
            for second in (0..60).step_by(20) {
                let date = start + (minute * 60 + second) as f64;
                store.add(date, &[simple("/Applications/Busy.app", 80.0), app("/usr/bin/quiet", 1.0, 2_000_000_000, 0.5, false)]);
            }
        }
        store.flush();
    }
    // A new store reads what the last one wrote.
    let reopened = AppHistoryStore::new(Some(dir.clone()), 30, false);
    let usage = reopened.usage(start - 60.0, f64::INFINITY);
    let busy = usage.iter().find(|u| u.id == "/Applications/Busy.app").unwrap();
    assert_eq!(usage[0].id, "/Applications/Busy.app");
    assert_eq!(busy.minutes, 10);
    // 80% of a core for ten minutes is eight minutes of processor time.
    assert!((busy.cpu_seconds - 480.0).abs() < 1.0);
    assert!((busy.energy - 0.5 * 600.0).abs() < 1.0);
    let quiet = usage.iter().find(|u| u.id == "/usr/bin/quiet").unwrap();
    assert_eq!(quiet.peak_memory, 2_000_000_000.0);
    // Any one minute can be looked up.
    assert_eq!(reopened.apps_at(start + 5.0 * 60.0 + 30.0)[0].name, "Busy.app");
    assert!(reopened.apps_at(start - 86400.0).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_minute_keeps_the_busiest_by_each_measure() {
    let mut minutes: Vec<AppMinute> = (0..20)
        .map(|i| AppMinute { id: format!("app{i}"), name: format!("App {i}"), cpu: i as f64, memory: 1000.0, power: f64::NAN, disk: f64::NAN })
        .collect();
    minutes.push(AppMinute { id: "hog".into(), name: "Hog".into(), cpu: 0.0, memory: 9e9, power: f64::NAN, disk: f64::NAN });
    minutes.push(AppMinute { id: "writer".into(), name: "Writer".into(), cpu: 0.0, memory: 10.0, power: 0.01, disk: 50e6 });
    let chosen = apphistory::select(&minutes);
    assert_eq!(chosen.len(), SLOTS);
    let ids: HashSet<&str> = chosen.iter().map(|c| c.id.as_str()).collect();
    for want in ["app19", "app18", "app17", "hog", "writer"] {
        assert!(ids.contains(want), "{want}");
    }
    // Busiest first.
    assert_eq!(chosen[0].id, "app19");
}

#[test]
fn unmeasured_power_is_unknown_not_zero() {
    let dir = temp_dir("apps");
    let store = AppHistoryStore::new(Some(dir.clone()), 30, false);
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    store.add(start, &[app("root-daemon", 50.0, 100_000_000, 0.5, true)]);
    store.add(start + 60.0, &[]);
    let usage = store.usage(start - 1.0, f64::INFINITY);
    assert!(!usage[0].has_energy);
    assert!(store.apps_at(start + 30.0)[0].power.is_nan());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_app_renamed_keeps_its_new_name_after_a_relaunch() {
    let dir = temp_dir("apps");
    let start = (sys::now() / 60.0).floor() * 60.0 - 600.0;
    {
        let store = AppHistoryStore::new(Some(dir.clone()), 30, false);
        let mut renamed = simple("/Applications/Busy.app", 80.0);
        store.add(start, &[renamed.clone()]);
        renamed.name = "Busy Pro".into();
        store.add(start + 60.0, &[renamed]);
        store.add(start + 120.0, &[]);
        store.flush();
    }
    let reopened = AppHistoryStore::new(Some(dir.clone()), 30, false);
    assert_eq!(reopened.apps_at(start + 30.0)[0].name, "Busy Pro");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn old_minutes_and_their_names_are_dropped() {
    let dir = temp_dir("apps");
    let now = (sys::now() / 60.0).floor() * 60.0;
    {
        let store = AppHistoryStore::new(Some(dir.clone()), 30, false);
        store.add(now - 10.0 * 86400.0, &[simple("old", 10.0)]);
        store.add(now - 600.0, &[simple("new", 10.0)]);
        store.add(now - 540.0, &[]);
        store.set_retention(7);
        assert_eq!(store.usage(DISTANT_PAST, f64::INFINITY).iter().map(|u| u.id.clone()).collect::<Vec<_>>(), vec!["new"]);
    }
    let names = std::fs::read_to_string(dir.join("apps-names.txt")).unwrap();
    assert!(!names.contains("old"));
    let ids: Vec<String> =
        AppHistoryStore::new(Some(dir.clone()), 30, false).usage(DISTANT_PAST, f64::INFINITY).iter().map(|u| u.id.clone()).collect();
    assert_eq!(ids, vec!["new"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_one_copy_writes() {
    let dir = temp_dir("apps");
    let first = AppHistoryStore::new(Some(dir.clone()), 30, false);
    let second = AppHistoryStore::new(Some(dir.clone()), 30, false);
    assert!(first.is_writable);
    assert!(!second.is_writable);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn long_ranges_add_up_the_same_by_the_hour() {
    let dir = temp_dir("hours");
    let now = (sys::now() / 3600.0).floor() * 3600.0;
    let mut data = apphistory::header();
    let apps: Vec<AppMinute> = (0..4)
        .map(|i| AppMinute {
            id: format!("app{i}"),
            name: format!("App {i}"),
            cpu: (i + 1) as f64 * 3.0,
            memory: i as f64 * 1e6,
            power: if i == 2 { f64::NAN } else { 0.25 },
            disk: 2048.0,
        })
        .collect();
    for minute in (0..30 * 60).filter(|m| m % 7 != 0) {
        let picked: Vec<(u32, AppMinute)> = (0..3).map(|j| (((j + minute) % 4) as u32, apps[(j + minute) % 4].clone())).collect();
        data.extend(apphistory::encode(now - 30.0 * 3600.0 + minute as f64 * 60.0, &picked));
    }
    std::fs::write(dir.join("apps.velm"), &data).unwrap();
    let names: String = apps.iter().map(|a| format!("{}\t{}\n", a.id, a.name)).collect();
    std::fs::write(dir.join("apps-names.txt"), names).unwrap();
    let store = AppHistoryStore::new(Some(dir.clone()), 30, true);
    // From part-way through an hour, across many, to part-way through another.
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
        assert_eq!(u.minutes, other.minutes);
        assert!((u.cpu_seconds - other.cpu_seconds).abs() < 0.01);
        assert!((u.energy - other.energy).abs() < 0.01);
        assert_eq!(u.peak_memory, other.peak_memory);
    }
    assert!(!by_hour.iter().find(|u| u.id == "app2").unwrap().has_energy);
    let _ = std::fs::remove_dir_all(dir);
}

// MARK: - The sleep log

const SAMPLE: &str = "2026-11-30 15:19:02 +0300 Sleep               \tEntering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active Using Batt (Charge:90%) 600 secs
2026-11-30 15:19:05 +0300 Wake Requests       \t[*process=dasd request=SleepService deltaSecs=1007 wakeAt=2026-11-30 15:29:05 info=\"com.apple.dasd:501:com.apple.GenerativeFunctions.PeriodicTasks.SystemAppInstall.PostBuddy\"] [process=mDNSResponder request=Maintenance deltaSecs=2165 wakeAt=2026-11-30 18:39:23 info=\"DHCP lease renewal\"]
2026-11-30 15:29:05 +0300 DarkWake            \tDarkWake from Deep Idle [CDNP] : due to NUB.SPMI0Sw3IRQ nub-spmi0.0x02 rtc/SleepService Using BATT (Charge:89%) 2 secs
2026-11-30 15:29:07 +0300 Sleep               \tEntering Sleep state due to 'Sleep Service Back to Sleep':TCPKeepAlive=active Using Batt (Charge:89%) 900 secs
2026-11-30 15:29:07 +0300 Assertions          \tPID 667(nsurlsessiond) Created SystemIsActive \"NSURLSessionTask\" 00:00:00  id:0x0xc00009dbd
2026-11-30 15:44:07 +0300 DarkWake            \tDarkWake from Deep Idle [CDNP] : due to smc.sysState.Wake(0x70070000) wifibt SMC.OutboxNotEmpty centauri-alpha E_TKO_TCP_DATA ARPT Using BATT (Charge:89%) 3 secs
2026-11-30 15:44:10 +0300 Sleep               \tEntering Sleep state due to 'Sleep Service Back to Sleep':TCPKeepAlive=active Using Batt (Charge:89%) 3000 secs
2026-11-30 16:34:10 +0300 Wake                \tWake from Deep Idle [CDNVA] : due to smc.sysState.Wake(0x70070000) lid SMC.OutboxNotEmpty RTP.multi-touch/HID Activity Using BATT (Charge:88%)";

#[test]
fn sleeps_and_wakes_are_read_with_their_causes() {
    use PowerEventKind::*;
    let events = sleep::parse_sleep_log(SAMPLE.as_bytes(), DISTANT_PAST);
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Sleep, DarkWake, Sleep, DarkWake, Sleep, Wake]);
    assert_eq!(events[0].cause(), WakeCause::Sleep("Clamshell Sleep".into()));
    assert_eq!(events[0].charge, Some(90));
    assert_eq!(events[0].on_battery, Some(true));
    // The scheduled wake is put down to the request macOS marked as next.
    assert_eq!(events[1].requested_by.as_deref(), Some("dasd"));
    assert_eq!(events[1].cause(), WakeCause::Scheduled("dasd: com.apple.GenerativeFunctions.PeriodicTasks.SystemAppInstall.PostBuddy".into()));
    assert_eq!(events[3].cause(), WakeCause::Network);
    assert_eq!(events[5].cause(), WakeCause::Lid);
    assert!(events[5].cause().is_person());
}

#[test]
fn a_summary_counts_time_asleep_and_battery_lost() {
    let events = sleep::parse_sleep_log(SAMPLE.as_bytes(), DISTANT_PAST);
    let s = SleepSummary::new(&events, DISTANT_PAST);
    assert_eq!(s.sleeps, 3);
    assert_eq!(s.wakes_by_person, 1);
    assert_eq!(s.wakes_on_its_own, 2);
    // 15:19:02 → 15:29:05, 15:29:07 → 15:44:07, 15:44:10 → 16:34:10.
    assert_eq!(s.asleep, 603.0 + 900.0 + 3000.0);
    assert_eq!(s.drained, 2);
    assert_eq!(s.causes.len(), 2);
}

#[test]
fn entries_before_the_window_are_skipped() {
    use PowerEventKind::*;
    let since = velm_core::time::parse_iso8601("2026-11-30T12:40:00Z").unwrap();
    // 12:40 UTC is 15:40 in the log's +0300: the last dark wake, sleep and wake remain.
    assert_eq!(sleep::parse_sleep_log(SAMPLE.as_bytes(), since).iter().map(|e| e.kind).collect::<Vec<_>>(), vec![DarkWake, Sleep, Wake]);
}

#[test]
fn wake_causes_are_named_from_the_log() {
    assert_eq!(sleep::wake_cause("EC.PwrBtn (User)", None, None), WakeCause::PowerButton);
    assert_eq!(sleep::wake_cause("MTP.DOCK.CHANNELS.AP0.IRQ RTP.multi-touch/HID Activity", None, None), WakeCause::You);
    assert_eq!(sleep::wake_cause("smc.sysState.Wake wifibt centauri-beta/", None, None), WakeCause::Device("Wi-Fi/Bluetooth (wifibt)".into()));
    assert_eq!(
        sleep::wake_cause("rtc/Maintenance", Some("mDNSResponder"), Some("DHCP lease renewal")),
        WakeCause::Scheduled("mDNSResponder: DHCP lease renewal".into())
    );
    assert_eq!(sleep::wake_cause("XHC1 usb", None, None), WakeCause::Device("USB device (XHC)".into()));
    assert_eq!(sleep::sleep_reason("Idle Sleep"), "Idle Sleep");
}

// MARK: - Background items

const BTM: &str = "========================
 Records for UID -2 : FFFFEEEE-DDDD-CCCC-BBBB-AAAAFFFFFFFE
========================

 Items:

 #1:
                 UUID: 614C9A30
                 Name: Mullvad VPN
       Developer Name: (null)
      Team Identifier: CKG9MXH72F
                 Type: app (0x2)
          Disposition: [disabled, allowed, not notified] (0x2)
           Identifier: 2.net.mullvad.vpn
                  URL: /Applications/Mullvad VPN.app
  Embedded Item Identifiers:
    #1: 16.net.mullvad.daemon

 #2:
                 UUID: F779E01F
                 Name: Mullvad VPN
       Developer Name: Mullvad VPN AB
      Team Identifier: CKG9MXH72F
                 Type: legacy daemon (0x10010)
          Disposition: [enabled, allowed, notified] (0xb)
           Identifier: 16.net.mullvad.daemon
                  URL: /Library/LaunchDaemons/net.mullvad.daemon.plist
      Executable Path: /Applications/Mullvad VPN.app/Contents/Resources/mullvad-daemon
             Last Use: 2026-11-30 18:02:12+03:00
    Parent Identifier: 2.net.mullvad.vpn

========================
 Records for UID 501 : 9614368D
========================

 Items:

 #1:
                 UUID: BF69C6CF
                 Name: Antinote
       Developer Name: JOHNSON CI YU FUNG
      Team Identifier: N6V9JYM57B
                 Type: app (0x2)
          Disposition: [enabled, allowed, notified] (0xb)
           Identifier: 2.com.chabomakers.Antinote
                  URL: /Applications/Antinote.app

 #2:
                 UUID: B2C602EB
                 Name: Ardia
                 Type: app (0x2)
          Disposition: [disabled, disallowed, notified] (0x8)
           Identifier: 2.com.ardia.browser
                  URL: /Applications/Ardia.app

 #3:
                 UUID: 83F5C0B8
                 Name: Avec
                 Type: app (0x2)
          Disposition: [enabled, disallowed, notified] (0x9)
           Identifier: 2.inc.net.avec.desktop
                  URL: /Applications/Avec.app

 #4:
                 UUID: 298F7600
                 Name: AvecDockTile.docktileplugin
                 Type: dock tile (0x80)
          Disposition: [enabled, allowed, notified] (0xb)
           Identifier: 128.inc.net.avec.desktop.dock-tile

 #5:
                 UUID: 11111111
                 Name: Claude - background tasks
                 Type: background tasks (0x2000)
          Disposition: [enabled, disallowed, notified] (0x9)
           Identifier: 8192.com.anthropic.claudefordesktop";

#[test]
fn login_items_agents_and_daemons_are_read() {
    let items = background::parse_btm(BTM, 501);
    // Ardia was never turned on; the dock tile is not something that runs; the shared copy of
    // Mullvad's app record is only its daemon's parent.
    let names: HashSet<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, HashSet::from(["Antinote", "Avec", "Mullvad VPN", "Claude"]));
    let antinote = items.iter().find(|i| i.name == "Antinote").unwrap();
    assert_eq!(antinote.kind, ItemKind::LoginItem);
    assert_eq!(antinote.state, ItemState::On);
    assert_eq!(antinote.app_id().as_deref(), Some("/Applications/Antinote.app"));
    assert_eq!(items.iter().find(|i| i.name == "Avec").unwrap().state, ItemState::OffInSettings);
    let daemon = items.iter().find(|i| i.kind == ItemKind::Daemon).unwrap();
    assert!(daemon.is_legacy);
    assert_eq!(daemon.developer.as_deref(), Some("Mullvad VPN AB"));
    assert_eq!(daemon.parent_name.as_deref(), Some("Mullvad VPN"));
    assert_eq!(daemon.app_id().as_deref(), Some("/Applications/Mullvad VPN.app"));
    assert_eq!(daemon.last_used, Some(velm_core::time::parse_iso8601("2026-11-30T15:02:12Z").unwrap()));
    assert_eq!(items.iter().find(|i| i.kind == ItemKind::BackgroundTask).unwrap().name, "Claude");
}

#[test]
fn reverse_domain_names_are_shortened() {
    assert_eq!(BackgroundItem::new("x", "com.Replacicon.Replacicon.SetIcon", ItemKind::Daemon, ItemState::On).display_name(), "SetIcon");
    assert_eq!(BackgroundItem::new("y", "Mullvad VPN", ItemKind::Daemon, ItemState::On).display_name(), "Mullvad VPN");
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

#[test]
fn a_record_from_the_store_reads_as_one_from_sfltool() {
    // The store gives the time it last ran as a date, not as text.
    let mut fields = HashMap::new();
    for (k, v) in [
        ("Type", "(0x10010)"),
        ("Disposition", "[enabled, allowed, notified]"),
        ("Identifier", "16.net.mullvad.daemon"),
        ("Name", "Mullvad VPN"),
        ("URL", "/Library/LaunchDaemons/net.mullvad.daemon.plist"),
    ] {
        fields.insert(k.to_string(), v.to_string());
    }
    let record = background::Record { uid: -2, fields, last_use: Some(1_796_000_000.0) };
    let items = background::parse_records(vec![record], 501);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, ItemKind::Daemon);
    assert_eq!(items[0].state, ItemState::On);
    assert!(items[0].is_legacy);
    assert_eq!(items[0].last_used, Some(1_796_000_000.0));
}

fn job(kind: ItemKind, label: &str, url: &str) -> BackgroundItem {
    let mut i = BackgroundItem::new(url, label, kind, ItemState::On);
    i.label = Some(label.into());
    i.url = Some(url.into());
    i
}

#[test]
fn launchd_switches_turn_jobs_off_and_back_on() {
    let daemon = job(ItemKind::Daemon, "net.mullvad.daemon", "/Library/LaunchDaemons/net.mullvad.daemon.plist");
    let mut agent = job(ItemKind::Agent, "com.example.agent", "/Applications/Example.app/Contents/Library/LaunchAgents/com.example.agent.plist");
    agent.state = ItemState::NotInUse;
    let o = background::Overrides {
        system: HashMap::from([("net.mullvad.daemon".to_string(), true)]),
        user: HashMap::from([("com.example.agent".to_string(), false)]),
    };
    let out = background::apply_overrides(vec![daemon, agent], &o);
    assert_eq!(out[0].state, ItemState::Disabled);
    // Not legacy: launchctl's "on" doesn't override macOS's own list.
    assert_eq!(out[1].state, ItemState::NotInUse);
}

#[test]
fn switching_a_job_names_its_domain_and_how_it_starts_again() {
    let daemon = job(ItemKind::Daemon, "net.mullvad.daemon", "/Library/LaunchDaemons/net.mullvad.daemon.plist");
    let off = background::switch_commands(&daemon, false, 501).unwrap();
    assert_eq!(off[0], ["/bin/launchctl", "disable", "system/net.mullvad.daemon"]);
    assert_eq!(off[1], ["/bin/launchctl", "bootout", "system/net.mullvad.daemon"]);
    let on = background::switch_commands(&daemon, true, 501).unwrap();
    assert_eq!(on[1], ["/bin/launchctl", "bootstrap", "system", "/Library/LaunchDaemons/net.mullvad.daemon.plist"]);
    assert!(background::needs_admin(&daemon, false));

    // An agent shipped inside an app is started, not loaded from its file, and can't be removed.
    let agent = job(ItemKind::Agent, "com.example.agent", "/Applications/Example.app/Contents/Library/LaunchAgents/com.example.agent.plist");
    let on = background::switch_commands(&agent, true, 501).unwrap();
    assert_eq!(on[0], ["/bin/launchctl", "enable", "gui/501/com.example.agent"]);
    assert_eq!(on[1], ["/bin/launchctl", "kickstart", "gui/501/com.example.agent"]);
    assert!(!background::needs_admin(&agent, false));
    assert_eq!(background::standalone_plist(&agent), None);

    // A login item has no launchd job to switch.
    let login = BackgroundItem::new("2.com.example", "Example", ItemKind::LoginItem, ItemState::On);
    assert!(background::switch_commands(&login, false, 501).is_none());
}

#[test]
fn launchds_switches_are_read_from_its_own_list() {
    let text = "\n\tdisabled services = {\n\t\t\"com.apple.Siri.agent\" => disabled\n\t\t\"com.1password.1password-launcher\" => enabled\n\t\t\"com.old.style\" => true\n\t}\n";
    let o = background::parse_overrides(text);
    assert_eq!(o.get("com.apple.Siri.agent"), Some(&true));
    assert_eq!(o.get("com.1password.1password-launcher"), Some(&false));
    assert_eq!(o.get("com.old.style"), Some(&true));
    assert_eq!(o.len(), 3);
}

#[test]
fn shell_words_are_quoted_whole() {
    assert_eq!(background::shell_quote("/Library/My Agent.plist"), "'/Library/My Agent.plist'");
    assert_eq!(background::shell_quote("it's"), "'it'\\''s'");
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
                value |= (*b as u64) << (48 - 8 * i as u64);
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
        payload.extend(((number + 1) as u64).to_be_bytes());
        payload.extend((m.time as u64).to_be_bytes());
        payload.extend(0u32.to_be_bytes());
        payload.extend(5u16.to_be_bytes());
        payload.extend(0u16.to_be_bytes());
        for _ in 0..6 {
            payload.extend(0u32.to_be_bytes());
        }
        payload.extend((refs.len() as u32).to_be_bytes());
        for v in [0, sender, 0, text, 0, 0] {
            payload.extend(v.to_be_bytes());
        }
        for v in &refs {
            payload.extend(v.to_be_bytes());
        }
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
    vec![
        Message { time: BASE, message: Some("[System: PrevIdle]"), fields: vec![("AssertType", "SystemIsActive"), ("com.apple.iokit.domain", "Assertions")] },
        Message {
            time: BASE + 10.0,
            message: Some("Entering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active"),
            fields: vec![("com.apple.iokit.domain", "Sleep"), ("batterypercentage", "90"), ("powersource", "Batt")],
        },
        Message {
            time: BASE + 12.0,
            message: None,
            fields: vec![
                ("com.apple.iokit.domain", "ClientWakeRequests"),
                ("WakeAppName0", "mDNSResponder"),
                ("WakeType0", "Maintenance"),
                ("WakeClientInfo0", "DHCP lease renewal"),
                ("WakeAppName1", "dasd"),
                ("WakeRequestChosen", "1"),
                ("WakeClientInfo1", "com.apple.dasd:501:com.apple.Backup.Hourly"),
            ],
        },
        Message {
            time: BASE + 600.0,
            message: Some("DarkWake from Deep Idle [CDNP] : due to NUB.SPMI0Sw3IRQ nub-spmi0.0x02 rtc/SleepService"),
            fields: vec![("com.apple.iokit.domain", "DarkWake"), ("batterypercentage", "89"), ("powersource", "BATT")],
        },
        Message {
            time: BASE + 900.0,
            message: Some("Wake from Deep Idle [CDNVA] : due to smc.sysState.Wake lid SMC.OutboxNotEmpty RTP.multi-touch/HID Activity"),
            fields: vec![("com.apple.iokit.domain", "Wake"), ("batterypercentage", "88"), ("powersource", "AC")],
        },
    ]
}

#[test]
fn only_sleeps_wakes_and_requests_are_decoded() {
    let mut seen = Vec::new();
    let ok = powerlog::for_each_message(&asl_file(&messages()), powerlog::DOMAINS, |time, domain, _, fields| {
        seen.push(domain.to_string());
        if domain == "Sleep" {
            assert_eq!(fields.get("batterypercentage").map(String::as_str), Some("90"));
        }
        if domain == "Wake" {
            assert_eq!(time, BASE + 900.0);
        }
    });
    assert!(ok);
    assert_eq!(seen, vec!["Sleep", "ClientWakeRequests", "DarkWake", "Wake"]);
    assert!(!powerlog::for_each_message(b"not a store", powerlog::DOMAINS, |_, _, _, _| {}));
}

#[test]
fn a_store_file_becomes_events() {
    use PowerEventKind::*;
    let entry = powerlog::parse(&asl_file(&messages()), None, 0, 0.0).unwrap();
    assert_eq!(entry.events.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Sleep, DarkWake, Wake]);
    assert_eq!(entry.events[0].cause(), WakeCause::Sleep("Clamshell Sleep".into()));
    assert_eq!(entry.events[0].on_battery, Some(true));
    // The wake macOS chose, not the first one listed.
    assert_eq!(entry.events[1].requested_by.as_deref(), Some("dasd"));
    assert_eq!(entry.events[1].cause(), WakeCause::Scheduled("dasd: com.apple.Backup.Hourly".into()));
    assert_eq!(entry.events[2].cause(), WakeCause::Lid);
    assert_eq!(entry.events[2].on_battery, Some(false));
}

#[test]
fn finished_days_are_read_once() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("pm");
    let file = dir.join(format!("{}.asl", powerlog::day_name(BASE)));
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
    let store = AppHistoryStore::new(Some(dir), 30, false);
    // Two minutes of one app at 2 W; the second minute was a 6-second dark wake.
    for minute in 0..3 {
        store.add(start + minute as f64 * 60.0, &[app("/Applications/Busy.app", 50.0, 1, 2.0, false)]);
    }
    store.flush();
    let asleep = [(start + 60.0, start + 90.0), (start + 96.0, start + 600.0)];
    // Every measured app together drew 5 W each minute: 3 W of it in apps not saved.
    let usage = store.usage_awake(start - 1.0, start + 120.0, &asleep, &|_| 5.0);
    let busy = usage.iter().find(|u| u.id == "/Applications/Busy.app").unwrap();
    assert!((busy.energy - (2.0 * 60.0 + 2.0 * 6.0)).abs() < 1e-6);
    let other = usage.iter().find(|u| u.id == apphistory::OTHER_APPS).unwrap();
    assert!((other.energy - (3.0 * 60.0 + 3.0 * 6.0)).abs() < 1e-6);
}
