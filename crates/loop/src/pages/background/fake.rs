//! Development aid, debug builds only: the page drawn from a made-up list, so states this Mac is
//! rarely in can be checked without touching a real item. Its switches and Remove do nothing.
//! `--snapshot <folder> --only background --background-case
//! <many|open|open-agent|locked|empty|bare|loading>`.

use super::item::Running;
use super::{Change, View};
use crate::app::App;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use loop_core::background::{BackgroundItem, ItemKind, ItemState};
use loop_core::models::ProcessSample;

static CASE: Mutex<Option<String>> = Mutex::new(None);
static OPENED: AtomicBool = AtomicBool::new(false);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

fn case() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    loop_core::sys::lock(&CASE).clone()
}

/// Whether the page is showing a made-up list.
pub fn active() -> bool {
    case().is_some()
}

/// Opens the row the case asks for, once. Returns whether a made-up list is on show.
pub fn apply(app: &mut App) -> bool {
    let Some(case) = case() else { return false };
    if !OPENED.swap(true, Ordering::Relaxed) {
        app.store.background.open = match case.as_str() {
            "open" => Some("fake.tinycast".into()),
            "open-agent" => Some("fake.sync".into()),
            _ => None,
        };
    }
    true
}

/// The made-up list the case asks for.
pub fn view() -> Option<View> {
    let case = case()?;
    let empty = |complete| View { items: Some(Vec::new()), complete, busy: HashMap::new(), running: Running::default() };
    Some(match case.as_str() {
        "loading" => View { items: None, complete: true, busy: HashMap::new(), running: Running::default() },
        "empty" => empty(true),
        "bare" => empty(false),
        "locked" => {
            let mut v = many();
            if let Some(items) = v.items.as_mut() {
                items.truncate(4);
            }
            v.complete = false;
            v
        }
        _ => many(),
    })
}

fn login(id: &str, name: &str, app: &str, developer: &str, state: ItemState) -> BackgroundItem {
    let mut i = BackgroundItem::new(&format!("fake.{id}"), name, ItemKind::LoginItem, state);
    i.url = Some(app.into());
    i.developer = Some(developer.into());
    i.team_id = Some("ABCDE12345".into());
    i
}

fn job(id: &str, label: &str, kind: ItemKind, parent: Option<(&str, &str)>, program: &str, state: ItemState) -> BackgroundItem {
    let mut i = BackgroundItem::new(&format!("fake.{id}"), label, kind, state);
    i.label = Some(label.into());
    i.executable_path = Some(program.into());
    if let Some((name, path)) = parent {
        i.parent_name = Some(name.into());
        i.parent_path = Some(path.into());
    }
    i.team_id = Some("ABCDE12345".into());
    i
}

fn process(pid: i32, name: &str, cpu: f64, memory: u64) -> ProcessSample {
    let mut p = ProcessSample::blank(pid, name, "");
    p.cpu = cpu;
    p.memory = memory;
    p
}

/// A long list: running and idle items, off ones, one off in System Settings, two being
/// switched and one being removed, two nobody vouches for, and long names and paths.
fn many() -> View {
    let now = loop_core::sys::now();
    let mb = 1024 * 1024;
    let mut items = vec![
        login("tinycast", "Tinycast", "/System/Applications/Podcasts.app", "Harbour Audio Ltd", ItemState::On),
        login("calendar", "Calendar Bar", "/System/Applications/Calendar.app", "Northwind Labs", ItemState::On),
        login("notes", "Quick Notes", "/System/Applications/Notes.app", "Kestrel Software", ItemState::Disabled),
        login("music", "Menu Music", "/System/Applications/Music.app", "Paper Lantern GmbH", ItemState::On),
        login("photos", "Photo Inbox", "/System/Applications/Photos.app", "Lumen & Grain", ItemState::OffInSettings),
        login("mail", "An Unusually Long Name For A Mail Helper That Opens At Login", "/System/Applications/Mail.app", "The Extraordinarily Long Developer Name Company, Incorporated", ItemState::On),
    ];
    let mut sync = job("sync", "com.northwind.sync.agent", ItemKind::Agent, Some(("Northwind Sync", "/System/Applications/Utilities/Activity Monitor.app")), "/Applications/Northwind Sync.app/Contents/Library/LaunchAgents/Very Long Folder Name For Testing Paths/northwind-sync-agent", ItemState::On);
    sync.last_used = Some(now - 3600.0 * 5.0);
    let mut updater = job("updater", "com.kestrel.updater", ItemKind::Agent, Some(("Kestrel", "/System/Applications/Notes.app")), "/Library/Application Support/Kestrel/updater", ItemState::On);
    updater.last_used = Some(now - 86400.0 * 3.0);
    let mut daemon = job("helper", "com.paperlantern.helper", ItemKind::Daemon, Some(("Menu Music", "/System/Applications/Music.app")), "/Library/PrivilegedHelperTools/com.paperlantern.helper", ItemState::On);
    daemon.last_used = Some(now - 600.0);
    let mut unsigned = job("wake", "local.wake", ItemKind::Agent, None, "/usr/local/bin/wake", ItemState::On);
    unsigned.is_unsigned = true;
    unsigned.team_id = None;
    let mut unnamed = job("aside", "com.aside.updater", ItemKind::Agent, None, "/Users/Shared/Aside/AsideUpdater", ItemState::On);
    unnamed.team_id = None;
    let task = job("task", "com.lumen.refresh", ItemKind::BackgroundTask, Some(("Photo Inbox", "/System/Applications/Photos.app")), "/Applications/Photo Inbox.app/Contents/MacOS/refresh", ItemState::Disabled);
    let off = job("legacy", "com.northwind.legacy", ItemKind::Daemon, None, "/Library/Northwind/legacyd", ItemState::Disabled);
    items.extend([sync, updater, daemon, unsigned, unnamed, task, off]);

    let busy = HashMap::from([("fake.music".to_string(), Change::TurningOff), ("fake.legacy".to_string(), Change::TurningOn), ("fake.calendar".to_string(), Change::Removing)]);
    let running = Running {
        by_id: HashMap::from([
            ("fake.tinycast".to_string(), vec![process(812, "Tinycast", 0.4, 61 * mb)]),
            ("fake.mail".to_string(), vec![process(840, "Mail Helper", 0.0, 22 * mb)]),
            ("fake.sync".to_string(), vec![process(901, "northwind-sync-agent", 12.6, 410 * mb), process(902, "sync-worker", 3.1, 96 * mb), process(903, "sync-worker", 0.2, 40 * mb), process(904, "sync-worker", 0.1, 38 * mb)]),
            ("fake.helper".to_string(), vec![process(77, "com.paperlantern.helper", 0.0, 9 * mb)]),
            ("fake.aside".to_string(), vec![process(1210, "AsideUpdater", 0.0, 14 * mb)]),
        ]),
    };
    View { items: Some(items), complete: true, busy, running }
}
