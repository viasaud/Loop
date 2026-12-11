//! An item as the page shows it: what to call it, who made it and whether that is in doubt, its
//! running processes, the change under way, and what its switch and Remove can do.

use super::changes::{Change, Removal, Switch};
use super::Section;
use std::collections::{HashMap, HashSet};
use palm_core::apphistory::AppUsage;
use palm_core::background::{self as bg, BackgroundItem, ItemKind, ItemState};
use palm_core::models::{ProcessSample, ProcessSnapshot};

/// The running processes of every item, by the item's id, found in one pass over the process
/// list.
#[derive(Default)]
pub struct Running {
    pub by_id: HashMap<String, Vec<ProcessSample>>,
}

impl Running {
    pub fn new(snapshot: &ProcessSnapshot, items: &[BackgroundItem]) -> Running {
        let paths: HashSet<String> = items.iter().filter(|i| i.kind != ItemKind::LoginItem).filter_map(|i| i.executable_path.clone()).collect();
        let apps: HashSet<String> = items.iter().filter(|i| i.kind == ItemKind::LoginItem).filter_map(BackgroundItem::app_id).collect();
        let mut group_of = HashMap::new();
        for a in snapshot.apps.iter().filter(|a| apps.contains(&a.id)) {
            for p in &a.pids {
                group_of.entry(*p).or_insert(a.id.clone());
            }
        }
        let (mut by_path, mut by_app): (HashMap<String, Vec<ProcessSample>>, HashMap<String, Vec<ProcessSample>>) = Default::default();
        for p in &snapshot.processes {
            if paths.contains(&p.path) {
                by_path.entry(p.path.clone()).or_default().push(p.clone());
            }
            // A daemon's program inside an app's bundle is the daemon's, not the app's.
            if let Some(a) = group_of.get(&p.pid).filter(|_| !paths.contains(&p.path)) {
                by_app.entry(a.clone()).or_default().push(p.clone());
            }
        }
        let by_id = items
            .iter()
            .filter_map(|i| {
                let procs = if i.kind == ItemKind::LoginItem { i.app_id().and_then(|a| by_app.get(&a)) } else { i.executable_path.as_ref().and_then(|p| by_path.get(p)) };
                procs.map(|p| (i.id.clone(), p.clone()))
            })
            .collect();
        Running { by_id }
    }
}

/// Who made an item, as its row says it, and whether that is cause for doubt: nothing signed it,
/// or its signature names neither a developer nor a team.
pub fn maker(item: &BackgroundItem) -> (String, bool) {
    if item.is_unsigned {
        ("Unsigned".into(), true)
    } else if let Some(d) = &item.developer {
        (d.clone(), false)
    } else if item.is_apple() {
        ("Apple".into(), false)
    } else if let Some(t) = &item.team_id {
        (format!("Team ID {t}"), false)
    } else {
        ("No developer or Team ID".into(), true)
    }
}

/// The app an item came with: "Mullvad VPN" for a daemon inside Mullvad VPN.app.
fn owner_app(item: &BackgroundItem) -> Option<String> {
    if item.kind == ItemKind::LoginItem {
        return None;
    }
    item.parent_name.clone().or_else(|| {
        let bundle = item.executable_path.as_deref().and_then(palm_core::processes::bundle_path)?;
        let name = std::path::Path::new(&bundle).file_stem()?.to_string_lossy().into_owned();
        (!name.is_empty()).then_some(name)
    })
}

/// What the row calls an item (the app it came with, when it has one, else its own name), and
/// which part of that app it is when the name is the app's: "daemon", "updater".
pub fn names(item: &BackgroundItem) -> (String, Option<String>) {
    let own = item.display_name();
    let title = owner_app(item).unwrap_or_else(|| own.clone());
    let leaf = item.label.as_deref().and_then(|l| l.rsplit('.').next()).map(str::to_owned);
    let helper = [Some(own), leaf].into_iter().flatten().find(|h| !h.is_empty() && h.to_lowercase() != title.to_lowercase());
    (title, helper)
}

/// The bundle whose icon leads an item's row: the app itself, or the app it came with.
fn icon(item: &BackgroundItem) -> Option<String> {
    if item.kind == ItemKind::LoginItem { item.url.clone() } else { item.parent_path.clone().or_else(|| item.executable_path.as_deref().and_then(palm_core::processes::bundle_path)) }
}

/// An item with what the page says about it.
pub struct Entry {
    pub item: BackgroundItem,
    pub procs: Vec<ProcessSample>,
    pub usage: Option<AppUsage>,
    pub maker: String,
    pub doubtful: bool,
    pub title: String,
    pub helper: Option<String>,
    /// The change under way, whose end state the row shows.
    pub busy: Option<Change>,
    /// The bundle whose icon leads its row.
    pub icon: Option<String>,
}

impl Entry {
    pub fn new(item: BackgroundItem, running: &Running, usage: &HashMap<String, AppUsage>, busy: &HashMap<String, Change>) -> Entry {
        let (maker, doubtful) = maker(&item);
        let (title, helper) = names(&item);
        let procs = running.by_id.get(&item.id).cloned().unwrap_or_default();
        let usage = item.app_id().and_then(|a| usage.get(&a).cloned());
        let busy = busy.get(&item.id).copied();
        let icon = icon(&item);
        Entry { item, procs, usage, maker, doubtful, title, helper, busy, icon }
    }
    pub fn section(&self) -> Section {
        if self.item.kind == ItemKind::LoginItem { Section::Login } else { Section::Background }
    }
    /// On, or headed that way.
    pub fn on(&self) -> bool {
        self.busy.map_or(self.item.state == ItemState::On, Change::on)
    }
    pub fn running(&self) -> bool {
        !self.procs.is_empty()
    }
    /// Percent of one core, all its processes together.
    pub fn cpu(&self) -> f64 {
        self.procs.iter().map(|p| p.cpu).sum()
    }
    pub fn memory(&self) -> u64 {
        self.procs.iter().map(|p| p.memory).sum()
    }
    /// What its row says in place of its figures while it isn't running.
    pub fn state_words(&self) -> &'static str {
        match self.busy {
            Some(Change::TurningOn) => "Turning on",
            Some(Change::TurningOff) => "Turning off",
            Some(Change::Removing) => "Removing",
            None => match self.item.state {
                ItemState::On => "Not running",
                ItemState::OffInSettings => "Off in Settings",
                ItemState::NotInUse => "Not set to run",
                ItemState::Disabled => "Off",
            },
        }
    }
    pub fn switch(&self) -> Switch {
        let item = &self.item;
        // Allowed by macOS but switched off in System Settings: only it can switch it back.
        if item.state == ItemState::OffInSettings {
            return Switch::Settings;
        }
        match item.kind {
            ItemKind::LoginItem if item.url.as_deref().is_some_and(|u| u.starts_with('/')) => Switch::LoginItem,
            ItemKind::Agent | ItemKind::Daemon if item.label.is_some() => Switch::Launchd,
            ItemKind::LoginItem | ItemKind::Agent | ItemKind::Daemon | ItemKind::BackgroundTask => Switch::Settings,
        }
    }
    pub fn removal(&self) -> Option<Removal> {
        if self.switch() == Switch::LoginItem {
            return Some(Removal::LoginItem);
        }
        (self.item.label.is_some() && bg::standalone_plist(&self.item).is_some()).then_some(Removal::PropertyList)
    }
    /// The app to move to the Trash: a login item only System Settings can take off the list,
    /// which leaves once the app is gone.
    pub fn trashable_app(&self) -> Option<&str> {
        let url = self.item.url.as_deref()?;
        (self.item.kind == ItemKind::LoginItem && self.switch() == Switch::Settings && url.starts_with('/') && !url.starts_with("/System/") && url.ends_with(".app")).then_some(url)
    }
    /// What its switch says on hover.
    pub fn switch_tip(&self) -> &'static str {
        let on = self.on();
        match self.switch() {
            Switch::Settings if self.item.state == ItemState::OffInSettings => "Turned off in System Settings. Click to open it.",
            Switch::Settings => "Only System Settings can change this. Click to open it.",
            Switch::LoginItem | Switch::Launchd if bg::needs_admin(&self.item, false) && on => "Turn off. macOS will ask for an administrator's password.",
            Switch::LoginItem | Switch::Launchd if bg::needs_admin(&self.item, false) => "Turn on. macOS will ask for an administrator's password.",
            Switch::LoginItem | Switch::Launchd if on => "Turn off",
            Switch::LoginItem | Switch::Launchd => "Turn on",
        }
    }
    /// The file it is, as a person finds it: the app or property list, and the program it runs
    /// when that is somewhere else.
    pub fn location(&self) -> Option<&str> {
        self.item.url.as_deref().or(self.item.executable_path.as_deref()).filter(|p| p.starts_with('/'))
    }
    pub fn program(&self) -> Option<&str> {
        self.item.executable_path.as_deref().filter(|p| p.starts_with('/') && Some(*p) != self.location())
    }
}

/// What kind of item it is, and on hover how it runs.
pub fn kind_words(kind: ItemKind) -> (&'static str, &'static str) {
    match kind {
        ItemKind::LoginItem => ("Login item", "Opens when you log in"),
        ItemKind::Agent => ("Launch agent", "Started by macOS, runs as you"),
        ItemKind::Daemon => ("Launch daemon", "Started by macOS, runs as root for all users"),
        ItemKind::BackgroundTask => ("Background task", "Registered by its app with macOS"),
    }
}

/// The rows in the order the page lists them: anything nobody vouches for first, then by name.
/// The order never depends on whether an item is on or running, so a row stays put while it is
/// switched.
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|e| (std::cmp::Reverse(e.doubtful), e.title.to_lowercase(), e.item.id.clone()));
}
