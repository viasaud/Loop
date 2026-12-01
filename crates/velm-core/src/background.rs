//! Everything set to open at login or run in the background: what System Settings lists under
//! Login Items & Extensions, plus any launch agent or daemon in the usual folders.

use crate::cf::{self, Dict, DictExt, Value};
use crate::inspector;
use crate::processes as proc_kit;
use crate::sys::{self, Date};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ItemKind {
    /// An app that opens when you log in.
    #[serde(rename = "loginItem")]
    LoginItem,
    /// Runs in the background for you.
    #[serde(rename = "agent")]
    Agent,
    /// Runs in the background for every user, as root.
    #[serde(rename = "daemon")]
    Daemon,
    /// Work an app has macOS run for it in the background.
    #[serde(rename = "backgroundTask")]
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
pub enum ItemState {
    /// Registered and allowed: it runs.
    #[serde(rename = "on")]
    On,
    /// Registered, but switched off in System Settings.
    #[serde(rename = "offInSettings")]
    OffInSettings,
    /// Installed but not registered to run.
    #[serde(rename = "notInUse")]
    NotInUse,
    /// Switched off with launchd (as Velm's switch does), or a login item Velm took out.
    #[serde(rename = "disabled")]
    Disabled,
}

impl ItemState {
    pub fn label(self) -> &'static str {
        match self {
            ItemState::On => "On",
            ItemState::OffInSettings => "Off in System Settings",
            ItemState::NotInUse => "Not in use",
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
    /// True for a property list dropped in a LaunchAgents or LaunchDaemons folder, the old way.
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

    /// Its name as a person would say it: "SetIcon", not "com.Replacicon.Replacicon.SetIcon".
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

/// Where macOS keeps its list, and the folders launch items are dropped in. Any change to what
/// runs in the background changes one of these.
pub fn watched() -> Vec<String> {
    let home = sys::home_dir();
    vec![
        "/private/var/db/com.apple.backgroundtaskmanagement".into(),
        format!("{home}/Library/LaunchAgents"),
        "/Library/LaunchAgents".into(),
        "/Library/LaunchDaemons".into(),
    ]
}

/// Where macOS keeps its list of everything that runs in the background: one store per user, as
/// keyed archives. `sfltool dumpbtm` prints these same files but asks for an administrator
/// password every time; reading them takes Full Disk Access once, and never a password.
const BTM_STORES: &str = "/private/var/db/com.apple.backgroundtaskmanagement";

/// Whether Velm may read macOS's own list: without Full Disk Access, macOS refuses.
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
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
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
/// from its store, plus any property list in the LaunchAgents and LaunchDaemons folders it leaves
/// out. Needs no permission and never prompts, so it runs whenever anything watched changes.
pub fn read() -> Vec<BackgroundItem> {
    let me = sys::user_id();
    // launchd's switches live behind its own command rather than in a folder to watch: they are
    // part of the fingerprint, so a job switched off anywhere shows at once.
    let overrides = read_overrides(me);
    let print = format!("{}|{}", fingerprint(&watched()), overrides.digest());
    if let Some((p, items)) = LAST.lock().unwrap().as_ref() && *p == print {
        return items.clone();
    }
    let items = read_uncached(&print, me, &overrides);
    *LAST.lock().unwrap() = Some((print, items.clone()));
    items
}

/// Forgets the last answer, so the next `read` looks again: for after a change Velm made itself.
pub fn invalidate() {
    *LAST.lock().unwrap() = None;
}

fn read_uncached(print: &str, me: u32, overrides: &Overrides) -> Vec<BackgroundItem> {
    let cache = load_cache();
    if let Some(c) = cache.as_ref().filter(|c| c.fingerprint == print) {
        return c.items.clone();
    }
    let items = match read_stores(me) {
        Some(records) => {
            let mut items = parse_records(records, me);
            let known: HashSet<String> = items.iter().filter_map(|i| i.url.clone()).collect();
            items.extend(scan_folders(&known));
            let items: Vec<BackgroundItem> = items.into_iter().map(resolve).collect();
            let mut items = apply_overrides(items, overrides);
            sort_items(&mut items);
            if let Some(p) = cache_path() && let Ok(data) = serde_json::to_vec(&Cache { version: CACHE_VERSION, fingerprint: print.to_string(), items: items.clone() }) {
                crate::sys::write_atomic(&p, &data);
            }
            items
        }
        // macOS won't show its list (no Full Disk Access), or keeps it in a shape this doesn't
        // know: what the last complete read found that only it knows, less property lists since
        // removed, and the folders read afresh. Never a prompt.
        None => {
            let listed: Vec<BackgroundItem> = cache
                .map(|c| c.items)
                .unwrap_or_default()
                .into_iter()
                .filter(|i| !i.is_legacy && !i.url.as_deref().is_some_and(|u| u.ends_with(".plist") && !std::path::Path::new(u).exists()))
                .collect();
            let known: HashSet<String> = listed.iter().filter_map(|i| i.url.clone()).collect();
            let mut items: Vec<BackgroundItem> = listed;
            items.extend(scan_folders(&known).into_iter().map(resolve));
            let mut items = apply_overrides(items, overrides);
            sort_items(&mut items);
            items
        }
    };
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

/// Seconds between 1970 and 2001, where an archived date counts from.
const REFERENCE_DATE: f64 = 978_307_200.0;

impl Archive {
    fn class_of(&self, d: &Dict) -> Option<&str> {
        match d.get("$class")? {
            Value::Uid(i) => self.objects.get(*i as usize).and_then(Value::as_dict).and_then(|c| c.str("$classname")),
            _ => None,
        }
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
                    Some("NSDate") => d.f64("NS.time").map_or(Value::Other, |t| Value::Date(t + REFERENCE_DATE)),
                    Some("NSURL" | "NSMutableURL") => d.get("NS.relative").map_or(Value::Other, |r| self.resolve(r, depth + 1)),
                    Some("NSString" | "NSMutableString") => d.get("NS.string").cloned().unwrap_or(Value::Other),
                    _ => Value::Dict(d.iter().filter(|(k, _)| k.as_str() != "$class").map(|(k, v)| (k.clone(), self.resolve(v, depth + 1))).collect()),
                }
            }
            other => other.clone(),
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
    let h: Vec<String> = uu.iter().map(|b| format!("{b:02X}")).collect();
    Some(format!("{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat()))
}

/// The user a store belongs to: the shared stores are named for root (0) and nobody (-2).
fn store_uid(identifier: &str, me: u32, my_uuid: Option<&str>) -> Option<i64> {
    if let Some(hex) = identifier.strip_prefix("FFFFEEEE-DDDD-CCCC-BBBB-AAAA") {
        return u32::from_str_radix(hex, 16).ok().map(|n| n as i32 as i64);
    }
    (Some(identifier) == my_uuid).then_some(me as i64)
}

/// Every record in macOS's stores that matters to this person: theirs, root's and nobody's,
/// from the newest version of the store there is. None when there is no store, or none in a
/// shape this knows.
pub fn read_stores(me: u32) -> Option<Vec<Record>> {
    let names: Vec<String> = std::fs::read_dir(BTM_STORES).ok()?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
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

/// An archived item as `sfltool dumpbtm` would print it, then the items inside it.
fn collect_records(item: &Value, uid: i64, parent: Option<&str>, out: &mut Vec<Record>) {
    let Some(d) = item.as_dict() else { return };
    let mut fields = HashMap::new();
    let mut put = |key: &str, value: Option<String>| {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            fields.insert(key.to_string(), v);
        }
    };
    let kind = d.i64("type").unwrap_or(0);
    let disposition = d.i64("disposition").unwrap_or(0);
    put("Type", Some(format!("({kind:#x})")));
    put(
        "Disposition",
        Some(format!(
            "[{}, {}, {}]",
            if disposition & 0x1 != 0 { "enabled" } else { "disabled" },
            if disposition & 0x2 != 0 { "allowed" } else { "disallowed" },
            if disposition & 0x8 != 0 { "notified" } else { "not notified" }
        )),
    );
    let text = |key: &str| d.str(key).map(str::to_owned);
    put("Identifier", text("identifier"));
    put("Name", text("name"));
    put("Developer Name", text("developerName"));
    put("Team Identifier", text("teamIdentifier"));
    put("Executable Path", text("executablePath"));
    put("Bundle Identifier", text("bundleIdentifier"));
    put("Parent Identifier", text("container").or(parent.map(str::to_owned)));
    put("URL", text("url").map(|u| clean_url(&u)));
    let last_use = match d.get("lastUseDate") {
        Some(Value::Date(t)) => Some(*t),
        _ => None,
    };
    let identifier = text("identifier");
    out.push(Record { uid, fields, last_use });
    for inner in d.array("items").unwrap_or_default() {
        collect_records(inner, uid, identifier.as_deref(), out);
    }
}

/// "file:///Applications/Mullvad%20VPN.app/" → "/Applications/Mullvad VPN.app"; a place
/// inside an app ("Contents/Library/…") stays relative.
fn clean_url(url: &str) -> String {
    let path = crate::link::percent_decode(url.strip_prefix("file://").unwrap_or(url));
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() { path } else { trimmed.to_string() }
}

// MARK: launchd's switches

/// The jobs switched on or off with `launchctl`: the system domain's, then this person's.
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub system: HashMap<String, bool>,
    pub user: HashMap<String, bool>,
}

impl Overrides {
    /// The switches in a fixed order, for telling one set from another.
    pub fn digest(&self) -> String {
        let mut all: Vec<String> = self.system.iter().map(|(k, v)| format!("s:{k}={v}")).chain(self.user.iter().map(|(k, v)| format!("u:{k}={v}"))).collect();
        all.sort();
        all.join(",")
    }
}

/// `launchctl print-disabled`'s list: `"label" => disabled` (or `true`) for a job switched off.
pub fn parse_overrides(text: &str) -> HashMap<String, bool> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix('"')?;
            let (label, state) = rest.split_once('"')?;
            let state = state.trim().strip_prefix("=>")?.trim();
            let off = match state {
                "disabled" | "true" => true,
                "enabled" | "false" => false,
                _ => return None,
            };
            Some((label.to_string(), off))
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
                Some(true) if i.state != ItemState::OffInSettings => i.state = ItemState::Disabled,
                Some(false) if i.state == ItemState::NotInUse && i.is_legacy => i.state = ItemState::On,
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
        _ => None,
    }
}

/// A property list of its own in a LaunchAgents or LaunchDaemons folder, rather than one shipped
/// inside an app: what removing an item takes away.
pub fn standalone_plist(item: &BackgroundItem) -> Option<String> {
    let url = item.url.as_deref()?;
    let home = sys::home_dir();
    let folders = [format!("{home}/Library/LaunchAgents/"), "/Library/LaunchAgents/".into(), "/Library/LaunchDaemons/".into()];
    (url.ends_with(".plist") && folders.iter().any(|f| url.starts_with(f.as_str()))).then(|| url.to_string())
}

/// The `launchctl` commands that switch an item off or on, the one that matters first. Turning
/// on also starts it again: a property list of its own is loaded, one inside an app is started.
pub fn switch_commands(item: &BackgroundItem, on: bool, uid: u32) -> Option<Vec<Vec<String>>> {
    let domain = domain(item, uid)?;
    let label = item.label.clone()?;
    let target = format!("{domain}/{label}");
    let lc = |args: &[&str]| std::iter::once("/bin/launchctl").chain(args.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
    Some(if on {
        let start = match standalone_plist(item) {
            Some(p) => lc(&["bootstrap", &domain, &p]),
            None => lc(&["kickstart", &target]),
        };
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

/// One record from `sfltool dumpbtm`, its fields as written.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub uid: i64,
    pub fields: HashMap<String, String>,
    /// When it last ran, when the store gives it as a date rather than as text.
    pub last_use: Option<Date>,
}

impl Record {
    pub fn kind_bits(&self) -> i64 {
        // "legacy daemon (0x10010)" → 0x10010
        let Some(raw) = self.fields.get("Type") else { return 0 };
        let (Some(open), Some(close)) = (raw.rfind('('), raw.rfind(')')) else { return 0 };
        if close <= open {
            return 0;
        }
        i64::from_str_radix(&raw[open + 1..close].replace("0x", ""), 16).unwrap_or(0)
    }
    pub fn disposition(&self) -> HashSet<String> {
        let Some(raw) = self.fields.get("Disposition") else { return HashSet::new() };
        let (Some(open), Some(close)) = (raw.find('['), raw.find(']')) else { return HashSet::new() };
        if close <= open {
            return HashSet::new();
        }
        raw[open + 1..close].split(',').filter(|s| !s.is_empty()).map(|s| s.trim().to_string()).collect()
    }
    pub fn value(&self, key: &str) -> Option<String> {
        self.fields.get(key).filter(|v| v.as_str() != "(null)" && !v.is_empty()).cloned()
    }
}

pub fn records(text: &str) -> Vec<Record> {
    let mut result = Vec::new();
    let mut uid: Option<i64> = None;
    let mut current: Option<Record> = None;
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix(" Records for UID ") {
            if let Some(c) = current.take() {
                result.push(c);
            }
            let number: String = rest.chars().take_while(|&c| c == '-' || c.is_numeric()).collect();
            uid = number.parse().ok();
            continue;
        }
        // " #1:" starts a record; deeper "    #1:" lines list embedded items.
        if line.starts_with(" #") && line.ends_with(':') && line.len() >= 3 && line[2..line.len() - 1].chars().all(|c| c.is_numeric()) {
            if let Some(c) = current.take() {
                result.push(c);
            }
            current = uid.map(|u| Record { uid: u, fields: HashMap::new(), last_use: None });
            continue;
        }
        let Some(cur) = current.as_mut() else { continue };
        let Some(colon) = line.find(": ") else { continue };
        let key = line[..colon].trim();
        if key.is_empty() || key.starts_with('#') || cur.fields.contains_key(key) {
            continue;
        }
        cur.fields.insert(key.to_string(), line[colon + 2..].trim().to_string());
    }
    if let Some(c) = current {
        result.push(c);
    }
    result
}

fn join(base: &str, relative: &str) -> String {
    if base.ends_with('/') { format!("{base}{relative}") } else { format!("{base}/{relative}") }
}

/// The records that matter to the person `uid`: their login items, and every agent, daemon and
/// background task, each once.
pub fn parse_btm(text: &str, uid: u32) -> Vec<BackgroundItem> {
    parse_records(records(text), uid)
}

/// The records that matter to the person `uid`, however they were read.
pub fn parse_records(all: Vec<Record>, uid: u32) -> Vec<BackgroundItem> {
    let me = uid as i64;
    // Parents, so an item can say which app it came with.
    let mut parents: HashMap<String, Record> = HashMap::new();
    for r in all.iter().filter(|r| r.kind_bits() & 0x2 != 0) {
        if let Some(id) = r.value("Identifier") && (!parents.contains_key(&id) || r.uid == me) {
            parents.insert(id, r.clone());
        }
    }
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    // The person's own records win over the shared copies.
    let ordered: Vec<&Record> =
        all.iter().filter(|r| r.uid == me).chain(all.iter().filter(|r| r.uid != me && (r.uid == -2 || r.uid == 0))).collect();
    for record in ordered {
        let t = record.kind_bits();
        let kind = if t == 0x2 {
            // An app record is a login item only in the person's own list, and only once its
            // developer has registered it; in the shared lists it is just a parent.
            if record.uid != me {
                continue;
            }
            ItemKind::LoginItem
        } else if t & 0x4 != 0 {
            ItemKind::LoginItem
        } else if t & 0x8 != 0 {
            ItemKind::Agent
        } else if t & 0x10 != 0 {
            ItemKind::Daemon
        } else if t & 0x2000 != 0 {
            ItemKind::BackgroundTask
        } else {
            // Dock tiles, Quick Look and Spotlight plug-ins and the like.
            continue;
        };
        let identifier = record.value("Identifier").or(record.value("UUID")).unwrap_or_else(sys::new_uuid);
        if !seen.insert(identifier.clone()) {
            continue;
        }
        let disposition = record.disposition();
        let enabled = disposition.contains("enabled");
        let allowed = disposition.contains("allowed");
        let state = if !enabled {
            ItemState::NotInUse
        } else if allowed {
            ItemState::On
        } else {
            ItemState::OffInSettings
        };
        // A login item that was never turned on is not a login item.
        if kind == ItemKind::LoginItem && state == ItemState::NotInUse {
            continue;
        }
        let parent = record.value("Parent Identifier").and_then(|p| parents.get(&p));
        let parent_path = parent.and_then(|p| p.value("URL"));
        let mut url = record.value("URL");
        // Items inside an app give their place relative to it.
        if let (Some(rel), Some(pp)) = (&url, &parent_path) && !rel.starts_with('/') {
            url = Some(join(pp, rel));
        }
        let mut name = record.value("Name").unwrap_or_else(|| identifier.clone());
        if kind == ItemKind::BackgroundTask
            && let Some(pn) = parent.and_then(|p| p.value("Name")).or_else(|| name.split(" - ").next().map(str::to_owned))
        {
            name = pn;
        }
        let mut item = BackgroundItem::new(&identifier, &name, kind, state);
        item.developer = record.value("Developer Name").or_else(|| parent.and_then(|p| p.value("Developer Name")));
        item.team_id = record.value("Team Identifier");
        item.url = url;
        item.executable_path = record.value("Executable Path");
        item.bundle_id = record.value("Bundle Identifier");
        item.parent_name = parent.and_then(|p| p.value("Name"));
        item.parent_path = parent_path;
        item.last_used = record.last_use.or_else(|| record.value("Last Use").and_then(|v| crate::time::parse_iso8601(&v)));
        item.is_legacy = t & 0x10000 != 0;
        items.push(item);
    }
    items
}

/// Property lists in the LaunchAgents and LaunchDaemons folders that macOS's list leaves out.
pub fn scan_folders(known: &HashSet<String>) -> Vec<BackgroundItem> {
    let home = sys::home_dir();
    let folders = [
        (format!("{home}/Library/LaunchAgents"), ItemKind::Agent),
        ("/Library/LaunchAgents".to_string(), ItemKind::Agent),
        ("/Library/LaunchDaemons".to_string(), ItemKind::Daemon),
    ];
    let mut items = Vec::new();
    for (folder, kind) in folders {
        let Ok(rd) = std::fs::read_dir(&folder) else { continue };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names.iter().filter(|n| n.ends_with(".plist")) {
            let path = format!("{folder}/{name}");
            if known.contains(&path) {
                continue;
            }
            let Some(plist) = cf::read_plist_dict(&path) else { continue };
            let label = plist.str("Label").map(str::to_owned).unwrap_or_else(|| name[..name.len() - 6].to_string());
            let disabled = plist.bool("Disabled").unwrap_or(false);
            let mut item = BackgroundItem::new(&path, &label, kind, if disabled { ItemState::NotInUse } else { ItemState::On });
            item.url = Some(path.clone());
            item.executable_path = program(&plist, None);
            item.label = Some(label.clone());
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
        if let Some(signing) = path.as_deref().and_then(inspector::signing_for_path) {
            unsigned = !signing.is_signed;
            if signing.is_apple {
                developer = developer.or(Some("Apple".into()));
            } else if let Some(authority) = &signing.authority {
                // "Developer ID Application: Name (TEAMID)" → "Name"
                let mut name = authority.replace("Developer ID Application: ", "").replace("Apple Development: ", "");
                if let Some(open) = name.rfind(" (") {
                    name.truncate(open);
                }
                developer = developer.or(Some(name));
            }
            team = team.or(signing.team_id.clone());
        }
    }
    BackgroundItem { developer, team_id: team, executable_path: executable, is_unsigned: unsigned, label, ..item }
}
