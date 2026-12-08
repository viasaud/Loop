//! Everything set to open at login or run in the background: what System Settings lists under
//! Login Items & Extensions, plus any launch agent or daemon in the usual folders.

use crate::cf::{self, Dict, DictExt, Value};
use crate::inspector::{self, Signer, SigningInfo};
use crate::processes as proc_kit;
use crate::sys::{self, Date};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    /// An app that opens when you log in.
    LoginItem,
    /// Runs in the background for you.
    Agent,
    /// Runs in the background for every user, as root.
    Daemon,
    /// Work an app has macOS run for it in the background.
    BackgroundTask,
}

impl ItemKind {
    pub fn raw(self) -> &'static str {
        match self {
            ItemKind::LoginItem => "loginItem",
            ItemKind::Agent => "agent",
            ItemKind::Daemon => "daemon",
            ItemKind::BackgroundTask => "backgroundTask",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    /// Registered and allowed: it runs.
    On,
    /// Registered, but switched off in System Settings.
    OffInSettings,
    /// Installed but not registered to run.
    NotInUse,
    /// Switched off with launchd (as Loop's switch does), or a login item Loop took out.
    Disabled,
}

impl ItemState {
    pub fn label(self) -> &'static str {
        match self {
            ItemState::On => "On",
            ItemState::OffInSettings => "Turned off in System Settings",
            ItemState::NotInUse => "Not set to run",
            ItemState::Disabled => "Turned off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundItem {
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
    pub state: ItemState,
    #[serde(default)]
    pub developer: Option<String>,
    #[serde(rename = "teamID", default)]
    pub team_id: Option<String>,
    /// An app's bundle, or a launch item's property list.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub executable_path: Option<String>,
    #[serde(rename = "bundleID", default)]
    pub bundle_id: Option<String>,
    /// The app it came with.
    #[serde(default)]
    pub parent_name: Option<String>,
    #[serde(default)]
    pub parent_path: Option<String>,
    #[serde(default, with = "crate::time::swift_date::option")]
    pub last_used: Option<Date>,
    /// True for a property list dropped in a `LaunchAgents` or `LaunchDaemons` folder, the old way.
    #[serde(default)]
    pub is_legacy: bool,
    /// True when its program carries no signature at all, so nobody vouches for who made it.
    #[serde(default)]
    pub is_unsigned: bool,
    /// The launchd job's label, for an agent or daemon: what `launchctl` switches.
    #[serde(default)]
    pub label: Option<String>,
}

impl BackgroundItem {
    pub fn new(id: &str, name: &str, kind: ItemKind, state: ItemState) -> BackgroundItem {
        BackgroundItem {
            id: id.into(),
            name: name.into(),
            kind,
            state,
            developer: None,
            team_id: None,
            url: None,
            executable_path: None,
            bundle_id: None,
            parent_name: None,
            parent_path: None,
            last_used: None,
            is_legacy: false,
            is_unsigned: false,
            label: None,
        }
    }

    /// Its name as a person would say it: "`SetIcon`", not "com.Replacicon.Replacicon.SetIcon".
    pub fn display_name(&self) -> String {
        let parts: Vec<&str> = self.name.split('.').filter(|p| !p.is_empty()).collect();
        if parts.len() >= 3 && ["com", "org", "net", "io", "app", "dev", "de", "co"].contains(&parts[0].to_lowercase().as_str()) {
            return parts[parts.len() - 1].to_string();
        }
        self.name.clone()
    }

    /// Where its running processes would come from: the program, or the app.
    pub fn process_path(&self) -> Option<String> {
        self.executable_path.clone().or_else(|| if self.kind == ItemKind::LoginItem { self.url.clone() } else { None })
    }

    /// The id its processes are grouped under in Apps, and saved under in history.
    pub fn app_id(&self) -> Option<String> {
        let path = self.process_path()?;
        Some(proc_kit::bundle_path(&format!("{path}/")).unwrap_or(path))
    }

    /// True when it is made by Apple.
    pub fn is_apple(&self) -> bool {
        self.team_id.is_none()
            && (self.bundle_id.as_deref().is_some_and(|b| b.starts_with("com.apple."))
                || self.executable_path.as_deref().is_some_and(|e| e.starts_with("/System/")))
    }
}

/// The folders launch items are dropped in, the old way, and the kind each holds.
fn launch_folders() -> [(String, ItemKind); 3] {
    [
        (format!("{}/Library/LaunchAgents", sys::home_dir()), ItemKind::Agent),
        ("/Library/LaunchAgents".into(), ItemKind::Agent),
        ("/Library/LaunchDaemons".into(), ItemKind::Daemon),
    ]
}

/// Where macOS keeps its list, and the folders launch items are dropped in. Any change to what
/// runs in the background changes one of these.
pub fn watched() -> Vec<String> {
    std::iter::once(BTM_STORES.to_string()).chain(launch_folders().into_iter().map(|(f, _)| f)).collect()
}

/// Where macOS keeps its list of everything that runs in the background: one store per user, as
/// keyed archives. `sfltool dumpbtm` prints these same files but asks for an administrator
/// password every time; reading them takes Full Disk Access once, and never a password.
const BTM_STORES: &str = "/private/var/db/com.apple.backgroundtaskmanagement";

/// Whether Loop may read macOS's own list: without Full Disk Access, macOS refuses.
pub fn can_read_store() -> bool {
    std::fs::read_dir(BTM_STORES).is_ok()
}

/// Sizes and times of everything watched: a few `stat` calls, so it can be checked as often as
/// anyone likes.
pub fn fingerprint(folders: &[String]) -> String {
    let mut parts = Vec::new();
    for folder in folders {
        let Ok(rd) = std::fs::read_dir(folder) else {
            parts.push(format!("{folder}:-"));
            continue;
        };
        let mut names: Vec<String> = rd.filter_map(std::result::Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            let meta = std::fs::symlink_metadata(format!("{folder}/{name}")).ok();
            let size = meta.as_ref().map_or(-1, |m| m.len() as i64);
            let modified = meta
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0.0, |d| d.as_secs_f64());
            parts.push(format!("{folder}/{name}:{size}:{modified}"));
        }
    }
    parts.join("|")
}

/// Bumped whenever what an item holds changes, so an old cache is never misread.
const CACHE_VERSION: i64 = 2;

#[derive(Serialize, Deserialize)]
struct Cache {
    version: i64,
    fingerprint: String,
    items: Vec<BackgroundItem>,
}

fn cache_path() -> Option<PathBuf> {
    crate::apphistory::default_directory().map(|d| d.join("background-items.json"))
}

fn load_cache() -> Option<Cache> {
    let data = std::fs::read(cache_path()?).ok()?;
    let c: Cache = serde_json::from_slice(&data).ok()?;
    if c.version == CACHE_VERSION { Some(c) } else { None }
}

/// The last answer and the fingerprint it was found at. While nothing watched has changed it
/// stands: working it out again checks the signature of every launch item, and the Background
/// page asks every few seconds.
static LAST: std::sync::Mutex<Option<(String, Vec<BackgroundItem>)>> = std::sync::Mutex::new(None);

/// What was found last time, at once, however old: for showing while checking.
pub fn cached() -> Option<Vec<BackgroundItem>> {
    load_cache().map(|c| c.items)
}

/// Everything that opens at login or runs in the background: macOS's own list, read straight
/// from its store, plus any property list in the `LaunchAgents` and `LaunchDaemons` folders it leaves
/// out. Needs no permission and never prompts, so it runs whenever anything watched changes.
pub fn read() -> Vec<BackgroundItem> {
    let me = sys::user_id();
    // launchd's switches live behind its own command rather than in a folder to watch: they are
    // part of the fingerprint, so a job switched off anywhere shows at once.
    let overrides = read_overrides(me);
    let print = format!("{}|{}", fingerprint(&watched()), overrides.digest());
    if let Some((p, items)) = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() && *p == print {
        return items.clone();
    }
    let items = read_uncached(&print, me, &overrides);
    *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((print, items.clone()));
    items
}

/// Forgets the last answer, so the next `read` looks again: for after a change Loop made itself.
pub fn invalidate() {
    *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

fn read_uncached(print: &str, me: u32, overrides: &Overrides) -> Vec<BackgroundItem> {
    let cache = load_cache();
    if let Some(c) = cache.as_ref().filter(|c| c.fingerprint == print) {
        return c.items.clone();
    }
    let records = read_stores(me);
    let complete = records.is_some();
    let mut listed: Vec<BackgroundItem> = match records {
        Some(records) => parse_records(&records, me).into_iter().filter(|i| !is_deleted_login_item(i)).map(resolve).collect(),
        // macOS won't show its list (no Full Disk Access), or keeps it in a shape this doesn't
        // know: what the last complete read found that only it knows, less property lists since
        // removed, already resolved when it was read. Never a prompt.
        None => cache
            .map(|c| c.items)
            .unwrap_or_default()
            .into_iter()
            .filter(|i| !i.is_legacy && !i.url.as_deref().is_some_and(|u| u.ends_with(".plist") && !std::path::Path::new(u).exists()))
            .collect(),
    };
    let known: HashSet<String> = listed.iter().filter_map(|i| i.url.clone()).collect();
    listed.extend(scan_folders(&known).into_iter().map(resolve));
    let mut items = apply_overrides(listed, overrides);
    sort_items(&mut items);
    if complete
        && let Some(p) = cache_path()
        && let Ok(data) = serde_json::to_vec(&Cache { version: CACHE_VERSION, fingerprint: print.to_string(), items: items.clone() })
    {
        crate::sys::write_atomic(&p, &data);
    }
    items
}

fn sort_items(items: &mut [BackgroundItem]) {
    items.sort_by(|a, b| (a.kind.raw(), a.name.to_lowercase()).cmp(&(b.kind.raw(), b.name.to_lowercase())));
}

// MARK: The store

/// A keyed archive's objects, and a way to follow its references between them.
struct Archive {
    objects: Vec<Value>,
}

impl Archive {
    fn class_of(&self, d: &Dict) -> Option<&str> {
        let Value::Uid(i) = d.get("$class")? else { return None };
        self.objects.get(*i as usize).and_then(Value::as_dict).and_then(|c| c.str("$classname"))
    }

    /// A value with every reference followed and Foundation's own classes turned back into
    /// plain values: dictionaries, arrays, dates, strings and URLs (as their text).
    fn resolve(&self, v: &Value, depth: u8) -> Value {
        if depth > 24 {
            return Value::Other;
        }
        match v {
            Value::Uid(i) => match self.objects.get(*i as usize) {
                Some(Value::Str(s)) if s == "$null" => Value::Other,
                Some(o) => self.resolve(o, depth + 1),
                None => Value::Other,
            },
            Value::Array(a) => Value::Array(a.iter().map(|x| self.resolve(x, depth + 1)).collect()),
            Value::Dict(d) => {
                let all = |key: &str| d.array(key).map(|a| a.iter().map(|x| self.resolve(x, depth + 1)).collect::<Vec<_>>()).unwrap_or_default();
                match self.class_of(d) {
                    Some("NSDictionary" | "NSMutableDictionary") => {
                        let keys = all("NS.keys");
                        let values = all("NS.objects");
                        Value::Dict(keys.into_iter().zip(values).filter_map(|(k, v)| Some((k.as_str()?.to_string(), v))).collect())
                    }
                    Some("NSArray" | "NSMutableArray" | "NSSet" | "NSMutableSet" | "NSOrderedSet") => Value::Array(all("NS.objects")),
                    Some("NSDate") => d.f64("NS.time").map_or(Value::Other, |t| Value::Date(t + cf::CF_EPOCH_OFFSET)),
                    Some("NSURL" | "NSMutableURL") => d.get("NS.relative").map_or(Value::Other, |r| self.resolve(r, depth + 1)),
                    Some("NSString" | "NSMutableString") => d.get("NS.string").cloned().unwrap_or(Value::Other),
                    _ => Value::Dict(d.iter().filter(|(k, _)| k.as_str() != "$class").map(|(k, v)| (k.clone(), self.resolve(v, depth + 1))).collect()),
                }
            }
            Value::Str(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Data(_) | Value::Date(_) | Value::Other => v.clone(),
        }
    }
}

/// The text of a person's generated UID, the name their store is kept under.
fn user_uuid(uid: u32) -> Option<String> {
    unsafe extern "C" {
        fn mbr_uid_to_uuid(uid: libc::uid_t, uu: *mut u8) -> libc::c_int;
    }
    let mut uu = [0u8; 16];
    if unsafe { mbr_uid_to_uuid(uid, uu.as_mut_ptr()) } != 0 {
        return None;
    }
    Some(sys::uuid_text(&uu))
}

/// The user a store belongs to: the shared stores are named for root (0) and nobody (-2).
fn store_uid(identifier: &str, me: u32, my_uuid: Option<&str>) -> Option<i64> {
    if let Some(hex) = identifier.strip_prefix("FFFFEEEE-DDDD-CCCC-BBBB-AAAA") {
        return u32::from_str_radix(hex, 16).ok().map(|n| i64::from(n as i32));
    }
    (Some(identifier) == my_uuid).then_some(i64::from(me))
}

/// Every record in macOS's stores that matters to this person: theirs, root's and nobody's,
/// from the newest version of the store there is. None when there is no store, or none in a
/// shape this knows.
pub fn read_stores(me: u32) -> Option<Vec<Record>> {
    let names: Vec<String> = std::fs::read_dir(BTM_STORES).ok()?.filter_map(std::result::Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    // "BackgroundItems-v18-<UUID>.btm": the version, then whose it is.
    let parsed: Vec<(u32, &str)> = names
        .iter()
        .filter_map(|n| {
            let rest = n.strip_prefix("BackgroundItems-v")?.strip_suffix(".btm")?;
            let (v, _) = rest.split_once('-')?;
            Some((v.parse().ok()?, n.as_str()))
        })
        .collect();
    let newest = parsed.iter().map(|p| p.0).max()?;
    let my_uuid = user_uuid(me);
    let mut records = Vec::new();
    let mut read_any = false;
    for (_, name) in parsed.iter().filter(|p| p.0 == newest) {
        let Some(found) = read_store(&format!("{BTM_STORES}/{name}"), me, my_uuid.as_deref()) else { continue };
        read_any = true;
        records.extend(found);
    }
    read_any.then_some(records)
}

/// One store's records, or None when it can't be read; a store of another person's is empty.
fn read_store(path: &str, me: u32, my_uuid: Option<&str>) -> Option<Vec<Record>> {
    let Value::Dict(root) = cf::plist_from_bytes(&std::fs::read(path).ok()?)? else { return None };
    let archive = Archive { objects: root.array("$objects")?.to_vec() };
    let top = root.dict("$top")?;
    let store = archive.resolve(top.get("userStore")?, 0);
    let store = store.as_dict()?;
    let Some(uid) = store_uid(store.str("userIdentifier")?, me, my_uuid) else { return Some(Vec::new()) };
    let mut records = Vec::new();
    for item in store.array("records")? {
        collect_records(item, uid, None, &mut records);
    }
    Some(records)
}

/// An archived item's record, then the records of the items inside it.
fn collect_records(item: &Value, uid: i64, parent: Option<&str>, out: &mut Vec<Record>) {
    let Some(d) = item.as_dict() else { return };
    let text = |key: &str| d.str(key).filter(|v| !v.is_empty()).map(str::to_owned);
    let record = Record {
        uid,
        kind: RecordKind::from_bits(d.i64("type").unwrap_or(0)),
        disposition: Disposition::from_bits(d.i64("disposition").unwrap_or(0)),
        identifier: text("identifier"),
        name: text("name"),
        developer: text("developerName"),
        team_id: text("teamIdentifier"),
        executable_path: text("executablePath"),
        bundle_id: text("bundleIdentifier"),
        parent: text("container").or(parent.map(str::to_owned)),
        url: text("url").map(|u| clean_url(&u)),
        last_use: match d.get("lastUseDate") {
            Some(Value::Date(t)) => Some(*t),
            _ => None,
        },
    };
    let identifier = record.identifier.clone();
    out.push(record);
    for inner in d.array("items").unwrap_or_default() {
        collect_records(inner, uid, identifier.as_deref(), out);
    }
}

/// "<file:///Applications/Mullvad%20VPN.app>/" → "/Applications/Mullvad VPN.app"; a place
/// inside an app ("Contents/Library/…") stays relative.
fn clean_url(url: &str) -> String {
    let path = crate::link::percent_decode(url.strip_prefix("file://").unwrap_or(url));
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() { path } else { trimmed.to_string() }
}

// MARK: launchd's switches

/// What launchd has switched a job to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Off,
    On,
}

/// The jobs switched on or off with `launchctl`: the system domain's, then this person's.
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub system: HashMap<String, Switch>,
    pub user: HashMap<String, Switch>,
}

impl Overrides {
    /// The switches in a fixed order, for telling one set from another.
    pub fn digest(&self) -> String {
        let mut all: Vec<String> =
            [("s", &self.system), ("u", &self.user)].into_iter().flat_map(|(d, m)| m.iter().map(move |(k, v)| format!("{d}:{k}={v:?}"))).collect();
        all.sort();
        all.join(",")
    }
}

/// `launchctl print-disabled`'s list: `"label" => disabled` (or `true`) for a job switched off.
pub fn parse_overrides(text: &str) -> HashMap<String, Switch> {
    text.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix('"')?;
            let (label, state) = rest.split_once('"')?;
            let switch = match state.trim().strip_prefix("=>")?.trim() {
                "disabled" | "true" => Switch::Off,
                "enabled" | "false" => Switch::On,
                _ => return None,
            };
            Some((label.to_string(), switch))
        })
        .collect()
}

/// launchd's switches, asked of launchd itself: no permission needed.
pub fn read_overrides(me: u32) -> Overrides {
    let ask = |domain: &str| {
        sys::run_tool("/bin/launchctl", &["print-disabled", domain], std::time::Duration::from_secs(5)).map(|o| parse_overrides(&String::from_utf8_lossy(&o))).unwrap_or_default()
    };
    Overrides { system: ask("system"), user: ask(&format!("gui/{me}")) }
}

/// An item switched off with launchd reads as turned off; one switched on reads as on, whatever
/// its property list's own `Disabled` says.
pub fn apply_overrides(items: Vec<BackgroundItem>, o: &Overrides) -> Vec<BackgroundItem> {
    items
        .into_iter()
        .map(|mut i| {
            let Some(label) = i.label.as_deref() else { return i };
            let map = if i.kind == ItemKind::Daemon { &o.system } else { &o.user };
            match map.get(label) {
                Some(Switch::Off) if i.state != ItemState::OffInSettings => i.state = ItemState::Disabled,
                Some(Switch::On) if i.state == ItemState::NotInUse && i.is_legacy => i.state = ItemState::On,
                _ => {}
            }
            i
        })
        .collect()
}

// MARK: Changing what runs

/// The launchd domain an item's job runs in: the system's for a daemon, this person's for the
/// rest.
pub fn domain(item: &BackgroundItem, uid: u32) -> Option<String> {
    item.label.as_ref()?;
    match item.kind {
        ItemKind::Daemon => Some("system".into()),
        ItemKind::Agent => Some(format!("gui/{uid}")),
        ItemKind::LoginItem | ItemKind::BackgroundTask => None,
    }
}

/// A property list of its own in a `LaunchAgents` or `LaunchDaemons` folder, rather than one shipped
/// inside an app: what removing an item takes away.
pub fn standalone_plist(item: &BackgroundItem) -> Option<String> {
    let url = item.url.as_deref()?;
    let in_folder = launch_folders().iter().any(|(f, _)| url.strip_prefix(f.as_str()).is_some_and(|rest| rest.starts_with('/')));
    (url.ends_with(".plist") && in_folder).then(|| url.to_string())
}

/// The `launchctl` commands that switch an item off or on, the one that matters first. Turning
/// on also starts it again: a property list of its own is loaded, one inside an app is started.
pub fn switch_commands(item: &BackgroundItem, on: bool, uid: u32) -> Option<Vec<Vec<String>>> {
    let domain = domain(item, uid)?;
    let label = item.label.clone()?;
    let target = format!("{domain}/{label}");
    let lc = |args: &[&str]| std::iter::once("/bin/launchctl").chain(args.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
    Some(if on {
        let start = standalone_plist(item).map_or_else(|| lc(&["kickstart", &target]), |p| lc(&["bootstrap", &domain, &p]));
        vec![lc(&["enable", &target]), start]
    } else {
        vec![lc(&["disable", &target]), lc(&["bootout", &target])]
    })
}

/// The `launchctl` command that stops an item before its property list goes.
pub fn stop_command(item: &BackgroundItem, uid: u32) -> Option<Vec<String>> {
    let target = format!("{}/{}", domain(item, uid)?, item.label.as_ref()?);
    Some(vec!["/bin/launchctl".into(), "bootout".into(), target])
}

/// Whether changing the item takes an administrator: a daemon's switch lives in the system
/// domain, and a property list in a folder this person can't write needs one to move.
pub fn needs_admin(item: &BackgroundItem, removing: bool) -> bool {
    if !removing {
        return item.kind == ItemKind::Daemon;
    }
    let Some(p) = standalone_plist(item) else { return false };
    let dir = std::path::Path::new(&p).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    item.kind == ItemKind::Daemon || unsafe { libc::access(cf::cstr(&dir).as_ptr(), libc::W_OK) } != 0
}

/// A word for a shell, quoted so nothing in it is read as anything else.
pub fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// What a record is, decoded once from the store's `type` bits: 0x2 an app, 0x4 a login item,
/// 0x8 an agent, 0x10 a daemon, 0x2000 background tasks, 0x10000 one dropped in a launch folder
/// the old way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordKind {
    /// Bit 0x2 is set, so the record can be the parent of other items.
    pub is_app: bool,
    pub class: RecordClass,
    pub is_legacy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecordClass {
    /// Exactly 0x2 and nothing else: a login item only in the person's own list.
    AppOnly,
    Item(ItemKind),
    /// Dock tiles, Quick Look and Spotlight plug-ins and the like.
    #[default]
    Other,
}

impl RecordKind {
    pub fn from_bits(bits: i64) -> RecordKind {
        let class = if bits == 0x2 {
            RecordClass::AppOnly
        } else if bits & 0x4 != 0 {
            RecordClass::Item(ItemKind::LoginItem)
        } else if bits & 0x8 != 0 {
            RecordClass::Item(ItemKind::Agent)
        } else if bits & 0x10 != 0 {
            RecordClass::Item(ItemKind::Daemon)
        } else if bits & 0x2000 != 0 {
            RecordClass::Item(ItemKind::BackgroundTask)
        } else {
            RecordClass::Other
        };
        RecordKind { is_app: bits & 0x2 != 0, class, is_legacy: bits & 0x10000 != 0 }
    }
}

/// Whether a record is switched on (bit 0x1) and allowed (bit 0x2), decoded once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Disposition {
    pub switched_on: bool,
    pub allowed: bool,
}

impl Disposition {
    pub fn from_bits(bits: i64) -> Disposition {
        Disposition { switched_on: bits & 0x1 != 0, allowed: bits & 0x2 != 0 }
    }

    fn state(self) -> ItemState {
        match (self.switched_on, self.allowed) {
            (false, _) => ItemState::NotInUse,
            (true, true) => ItemState::On,
            (true, false) => ItemState::OffInSettings,
        }
    }
}

/// One item in macOS's store.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub uid: i64,
    pub kind: RecordKind,
    pub disposition: Disposition,
    pub identifier: Option<String>,
    pub name: Option<String>,
    pub developer: Option<String>,
    pub team_id: Option<String>,
    pub executable_path: Option<String>,
    pub bundle_id: Option<String>,
    /// The identifier of the app it came with.
    pub parent: Option<String>,
    pub url: Option<String>,
    pub last_use: Option<Date>,
}

fn join(base: &str, relative: &str) -> String {
    if base.ends_with('/') { format!("{base}{relative}") } else { format!("{base}/{relative}") }
}

/// The records that matter to the person `uid`: their login items, and every agent, daemon and
/// background task, each once.
/// macOS keeps a login item's record after its app is deleted; it can no longer open, so it isn't
/// shown. An app on a disk that isn't connected stays.
fn is_deleted_login_item(item: &BackgroundItem) -> bool {
    item.kind == ItemKind::LoginItem
        && item.url.as_deref().is_some_and(|u| u.starts_with('/') && !u.starts_with("/Volumes/") && !std::path::Path::new(u).exists())
}

pub fn parse_records(all: &[Record], uid: u32) -> Vec<BackgroundItem> {
    let me = i64::from(uid);
    // Parents, so an item can say which app it came with.
    let mut parents: HashMap<&str, &Record> = HashMap::new();
    for r in all.iter().filter(|r| r.kind.is_app) {
        if let Some(id) = r.identifier.as_deref() && (!parents.contains_key(id) || r.uid == me) {
            parents.insert(id, r);
        }
    }
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    // The person's own records win over the shared copies.
    let ordered: Vec<&Record> =
        all.iter().filter(|r| r.uid == me).chain(all.iter().filter(|r| r.uid != me && (r.uid == -2 || r.uid == 0))).collect();
    for record in ordered {
        let kind = match record.kind.class {
            RecordClass::AppOnly => {
                // An app record is a login item only in the person's own list, and only once its
                // developer has registered it; in the shared lists it is just a parent.
                if record.uid != me {
                    continue;
                }
                ItemKind::LoginItem
            }
            RecordClass::Item(kind) => kind,
            RecordClass::Other => continue,
        };
        let identifier = record.identifier.clone().unwrap_or_else(sys::new_uuid);
        if !seen.insert(identifier.clone()) {
            continue;
        }
        let state = record.disposition.state();
        // A login item that was never turned on is not a login item.
        if kind == ItemKind::LoginItem && state == ItemState::NotInUse {
            continue;
        }
        let parent = record.parent.as_deref().and_then(|p| parents.get(p));
        let parent_path = parent.and_then(|p| p.url.clone());
        let mut url = record.url.clone();
        // Items inside an app give their place relative to it.
        if let (Some(rel), Some(pp)) = (&url, &parent_path) && !rel.starts_with('/') {
            url = Some(join(pp, rel));
        }
        let mut name = record.name.clone().unwrap_or_else(|| identifier.clone());
        if kind == ItemKind::BackgroundTask
            && let Some(pn) = parent.and_then(|p| p.name.clone()).or_else(|| name.split(" - ").next().map(str::to_owned))
        {
            name = pn;
        }
        let mut item = BackgroundItem::new(&identifier, &name, kind, state);
        item.developer = record.developer.clone().or_else(|| parent.and_then(|p| p.developer.clone()));
        item.team_id = record.team_id.clone();
        item.url = url;
        item.executable_path = record.executable_path.clone();
        item.bundle_id = record.bundle_id.clone();
        item.parent_name = parent.and_then(|p| p.name.clone());
        item.parent_path = parent_path;
        item.last_used = record.last_use;
        item.is_legacy = record.kind.is_legacy;
        items.push(item);
    }
    items
}

/// Property lists in the `LaunchAgents` and `LaunchDaemons` folders that macOS's list leaves out.
pub fn scan_folders(known: &HashSet<String>) -> Vec<BackgroundItem> {
    let mut items = Vec::new();
    for (folder, kind) in launch_folders() {
        let Ok(rd) = std::fs::read_dir(&folder) else { continue };
        let mut names: Vec<String> = rd.filter_map(std::result::Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names.iter().filter(|n| n.ends_with(".plist")) {
            let path = format!("{folder}/{name}");
            if known.contains(&path) {
                continue;
            }
            let Some(plist) = cf::read_plist_dict(&path) else { continue };
            let label = plist.str("Label").map_or_else(|| name[..name.len() - 6].to_string(), str::to_owned);
            let disabled = plist.bool("Disabled").unwrap_or(false);
            let mut item = BackgroundItem::new(&path, &label, kind, if disabled { ItemState::NotInUse } else { ItemState::On });
            item.executable_path = program(&plist, None);
            item.url = Some(path);
            item.label = Some(label);
            item.is_legacy = true;
            items.push(item);
        }
    }
    items
}

pub fn program(plist: &Dict, relative_to: Option<&str>) -> Option<String> {
    if let Some(p) = plist.str("Program") {
        return Some(p.to_string());
    }
    if let Some(first) = plist.array("ProgramArguments").and_then(|a| a.first()).and_then(Value::as_str) {
        return Some(first.to_string());
    }
    if let (Some(rel), Some(bundle)) = (plist.str("BundleProgram"), relative_to) {
        return Some(join(bundle, rel));
    }
    None
}

/// Fills in what the list leaves out: the program a property list runs, and who signed it.
pub fn resolve(item: BackgroundItem) -> BackgroundItem {
    let mut executable = item.executable_path.clone();
    let mut label = item.label.clone();
    if let Some(url) = item.url.as_deref().filter(|u| u.ends_with(".plist") && u.starts_with('/'))
        && let Some(plist) = cf::read_plist_dict(url)
    {
        if executable.is_none() {
            executable = program(&plist, item.parent_path.as_deref());
        }
        label = label.or_else(|| plist.str("Label").map(str::to_owned));
    }
    // macOS names a job "16.net.mullvad.daemon": its type, then its label.
    if label.is_none() && matches!(item.kind, ItemKind::Agent | ItemKind::Daemon) {
        label = item.id.split_once('.').filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit())).map(|(_, l)| l.to_string());
    }
    // A program named relative to the app it ships in.
    if let (Some(rel), Some(parent)) = (&executable, &item.parent_path) && !rel.starts_with('/') {
        executable = Some(join(parent, rel));
    }
    let mut developer = item.developer.clone();
    let mut team = item.team_id.clone();
    let mut unsigned = false;
    if developer.is_none() || team.is_none() {
        let path = executable.clone().or_else(|| if item.kind == ItemKind::LoginItem { item.url.clone() } else { None });
        if let Some(SigningInfo { team_id, signer }) = path.as_deref().and_then(inspector::signing_for_path) {
            unsigned = signer == Signer::Unsigned;
            match signer {
                Signer::Apple => developer = developer.or(Some("Apple".into())),
                Signer::Developer(name) => developer = developer.or(Some(name)),
                Signer::Unnamed | Signer::Unsigned => {}
            }
            team = team.or(team_id);
        }
    }
    BackgroundItem { developer, team_id: team, executable_path: executable, is_unsigned: unsigned, label, ..item }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_an_app_is_its_own_class_but_an_app_bit_alone_is_not_enough() {
        let app = RecordKind::from_bits(0x2);
        assert_eq!((app.is_app, app.class), (true, RecordClass::AppOnly));
        // Bit 0x2 beside another bit is an app that is also something else.
        let both = RecordKind::from_bits(0x2 | 0x8);
        assert_eq!((both.is_app, both.class), (true, RecordClass::Item(ItemKind::Agent)));
    }

    #[test]
    fn classes_are_taken_in_order() {
        let class = |bits| RecordKind::from_bits(bits).class;
        assert_eq!(class(0x4 | 0x8), RecordClass::Item(ItemKind::LoginItem));
        assert_eq!(class(0x8 | 0x10), RecordClass::Item(ItemKind::Agent));
        assert_eq!(class(0x10), RecordClass::Item(ItemKind::Daemon));
        assert_eq!(class(0x2000), RecordClass::Item(ItemKind::BackgroundTask));
        assert_eq!(class(0), RecordClass::Other);
        assert_eq!(class(0x10000), RecordClass::Other);
        assert!(RecordKind::from_bits(0x10000 | 0x8).is_legacy);
    }

    #[test]
    fn disposition_gives_the_state() {
        assert_eq!(Disposition::from_bits(0).state(), ItemState::NotInUse);
        assert_eq!(Disposition::from_bits(0x2).state(), ItemState::NotInUse);
        assert_eq!(Disposition::from_bits(0x1).state(), ItemState::OffInSettings);
        assert_eq!(Disposition::from_bits(0x3).state(), ItemState::On);
    }
}
