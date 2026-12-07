//! The Background page, laid out as the Developer page is: one sentence on what opens at login
//! and runs in the background, then a row each, with a switch to turn it off or on and, where
//! there is something to take away, a way to remove it. The rest (where it lives, when it last
//! ran, what it cost over the last 7 days) waits in the row's tooltip.

mod model;

pub use model::BackgroundModel;

use crate::kit::{cpu_capacity, percent_text, reveal_entry, table, table_row, usage_cells, Column, Lead, TableRow as Line, USAGE_MEMORY_W, USAGE_W, and_list, plural, page_title, verdict};
use crate::app::{ask, App, Pending};
use crate::shell;
use crate::store::ChartRange;
use crate::ui::ctx::{action, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{palette, metrics, role, Typo};
use crate::ui::theme::metrics::LIST_ROW;
use crate::ui::widgets::{allow_link, icon_button, icon_slot, link, toggle_at_right, TOGGLE_W};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use velm_core::apphistory::AppUsage;
use velm_core::background::{self as bg, BackgroundItem, ItemKind, ItemState};
use velm_core::format as fmt;
use velm_core::models::{ProcessSample, ProcessSnapshot};
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    opened: |app| app.store.background.refresh(false),
    figure: |st| st.background.items.get().map_or(String::new(), |i| i.len().to_string()),
    ..Page::new(PageId::Background, "Login Items", "rectangle.portrait.and.arrow.forward", Group::Tools, render)
};

pub fn open_settings() {
    crate::app::open_url("x-apple.systempreferences:com.apple.LoginItems-Settings.extension");
}

/// The running processes of every item, found in one pass over the process list.
struct Running {
    by_path: HashMap<String, Vec<ProcessSample>>,
    by_app: HashMap<String, Vec<ProcessSample>>,
}

impl Running {
    fn new(snapshot: &ProcessSnapshot, items: &[BackgroundItem]) -> Running {
        let paths: HashSet<String> = items.iter().filter(|i| i.kind != ItemKind::LoginItem).filter_map(|i| i.executable_path.clone()).collect();
        let apps: HashSet<String> = items.iter().filter(|i| i.kind == ItemKind::LoginItem).filter_map(BackgroundItem::app_id).collect();
        let mut group_of = HashMap::new();
        for a in snapshot.apps.iter().filter(|a| apps.contains(&a.id)) {
            for p in &a.pids {
                group_of.entry(*p).or_insert(a.id.clone());
            }
        }
        let mut r = Running { by_path: HashMap::new(), by_app: HashMap::new() };
        for p in &snapshot.processes {
            if paths.contains(&p.path) {
                r.by_path.entry(p.path.clone()).or_default().push(p.clone());
            }
            // A daemon's program inside an app's bundle is the daemon's, not the app's.
            if let Some(a) = group_of.get(&p.pid).filter(|_| !paths.contains(&p.path)) {
                r.by_app.entry(a.clone()).or_default().push(p.clone());
            }
        }
        r
    }
    fn of(&self, item: &BackgroundItem) -> Vec<ProcessSample> {
        if item.kind == ItemKind::LoginItem {
            return item.app_id().and_then(|a| self.by_app.get(&a).cloned()).unwrap_or_default();
        }
        item.executable_path.as_ref().and_then(|p| self.by_path.get(p).cloned()).unwrap_or_default()
    }
}

// MARK: Login items Velm turned off

/// A login item Velm took out of the list, kept so it can be put back. macOS has no "off" for a
/// login item, only in or out; this is Velm's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct TurnedOff {
    name: String,
    path: String,
}

const TURNED_OFF_KEY: &str = "loginItemsTurnedOff";

fn turned_off() -> Vec<TurnedOff> {
    crate::settings::get_string(TURNED_OFF_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn set_turned_off(list: &[TurnedOff]) {
    crate::settings::set_string(TURNED_OFF_KEY, &serde_json::to_string(list).unwrap_or_else(|_| "[]".into()));
}

/// Keeps the list of login items Velm turned off: `Some(name)` notes the item at `path` as
/// turned off under that name, `None` forgets it.
fn note_off(path: &str, off_as: Option<&str>) {
    let mut list = turned_off();
    list.retain(|t| t.path != path);
    list.extend(off_as.map(|name| TurnedOff { name: name.into(), path: path.into() }));
    set_turned_off(&list);
}

/// A change under way to an item, and which way it goes. The store keeps one per item until
/// macOS's list has been read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    TurningOn,
    TurningOff,
    /// Being removed: it ends off.
    Removing,
}

impl Change {
    fn turning(on: bool) -> Change {
        if on { Change::TurningOn } else { Change::TurningOff }
    }
    /// The state it is headed for.
    fn on(self) -> bool {
        self == Change::TurningOn
    }
}

/// macOS's list, with the login items Velm turned off put back in as turned off. One that is a
/// login item again (put back in System Settings, say) is just itself. Checks each one's
/// signature, so it runs where the list is read, off the main thread.
pub fn with_turned_off(mut items: Vec<BackgroundItem>) -> Vec<BackgroundItem> {
    let present: HashSet<String> = items.iter().filter(|i| i.kind == ItemKind::LoginItem).filter_map(|i| i.url.clone()).collect();
    for t in turned_off() {
        if present.contains(&t.path) || !std::path::Path::new(&t.path).exists() {
            continue;
        }
        let mut item = BackgroundItem::new(&format!("velm.off.{}", t.path), &t.name, ItemKind::LoginItem, ItemState::Disabled);
        item.url = Some(t.path);
        items.push(bg::resolve(item));
    }
    items
}

// MARK: Rows

/// What the row's switch does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Switch {
    /// A login item, in or out of the list through System Events.
    LoginItem,
    /// A launchd job, through `launchctl`.
    Launchd,
    /// Only System Settings can change it: the switch opens it.
    Settings,
}

/// What removing the item does, if anything can.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Removal {
    /// Out of the login items for good.
    LoginItem,
    /// Stopped, and its property list moved to the Trash.
    PropertyList,
}

/// An item with what the page says about it.
struct Row {
    item: BackgroundItem,
    procs: Vec<ProcessSample>,
    usage: Option<AppUsage>,
    /// Who made it, and whether that is cause for doubt.
    maker: String,
    doubtful: bool,
    /// What the row calls it: the app it came with, when it has one, else its own name.
    title: String,
    /// Its own name, when the title is its app's.
    helper: Option<String>,
    /// The change under way, whose end state the row shows.
    busy: Option<Change>,
}

/// The app an item came with: "Mullvad VPN" for a daemon inside Mullvad VPN.app.
fn owner_app(item: &BackgroundItem) -> Option<String> {
    if item.kind == ItemKind::LoginItem {
        return None;
    }
    item.parent_name.clone().or_else(|| {
        let bundle = item.executable_path.as_deref().and_then(velm_core::processes::bundle_path)?;
        let name = std::path::Path::new(&bundle).file_stem()?.to_string_lossy().into_owned();
        (!name.is_empty()).then_some(name)
    })
}

impl Row {
    fn new(item: BackgroundItem, running: &Running, usage: &HashMap<String, AppUsage>, busy: &HashMap<String, Change>) -> Row {
        let (maker, doubtful) = if item.is_unsigned {
            ("Unsigned".to_string(), true)
        } else if let Some(d) = &item.developer {
            (d.clone(), false)
        } else if item.is_apple() {
            ("Apple".into(), false)
        } else if let Some(t) = &item.team_id {
            (format!("Team ID {t}"), false)
        } else {
            ("No Team ID".into(), true)
        };
        let procs = running.of(&item);
        let usage = item.app_id().and_then(|a| usage.get(&a).cloned());
        let own = item.display_name();
        let title = owner_app(&item).unwrap_or_else(|| own.clone());
        // A job named for its app says which part of it this is: "daemon", "updater".
        let leaf = item.label.as_deref().and_then(|l| l.rsplit('.').next()).map(str::to_owned);
        let helper = [Some(own), leaf].into_iter().flatten().find(|h| h.to_lowercase() != title.to_lowercase() && !h.is_empty());
        let busy = busy.get(&item.id).copied();
        Row { item, procs, usage, maker, doubtful, title, helper, busy }
    }
    fn on(&self) -> bool {
        self.busy.map_or(self.item.state == ItemState::On, Change::on)
    }
    fn running(&self) -> bool {
        !self.procs.is_empty()
    }
    fn cpu(&self) -> f64 {
        self.procs.iter().map(|p| p.cpu).sum()
    }
    fn memory(&self) -> u64 {
        self.procs.iter().map(|p| p.memory).sum()
    }
    /// What runs first, then what is on but idle, then what is switched off.
    fn order(&self) -> u8 {
        match (self.item.state == ItemState::On, self.running()) {
            (_, true) => 0,
            (true, false) => 1,
            (false, false) => 2,
        }
    }
    fn switch(&self) -> Switch {
        let item = &self.item;
        match item.kind {
            // Allowed by macOS but switched off in System Settings: only it can switch it back.
            _ if item.state == ItemState::OffInSettings => Switch::Settings,
            ItemKind::LoginItem if item.url.as_deref().is_some_and(|u| u.starts_with('/')) => Switch::LoginItem,
            ItemKind::Agent | ItemKind::Daemon if item.label.is_some() => Switch::Launchd,
            _ => Switch::Settings,
        }
    }
    fn removal(&self) -> Option<Removal> {
        if self.switch() == Switch::LoginItem {
            return Some(Removal::LoginItem);
        }
        (self.item.label.is_some() && bg::standalone_plist(&self.item).is_some()).then_some(Removal::PropertyList)
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    app.store.background.refresh(false);
    let app = &*app;
    let st = &app.store;

    let mut cy = y + page_title(ui, PAGE.title, x, y, w);

    let Some(items) = st.background.items.get() else {
        cy += verdict(ui, "Reading login and background items", "", role::QUIET, palette::GRAY_9, None, x, cy, w);
        return cy - y;
    };
    let usage: HashMap<String, AppUsage> = st.app_usage(ChartRange::Week).unwrap_or_default().into_iter().map(|u| (u.id.clone(), u)).collect();
    let running = Running::new(&st.snapshot.processes, items);
    let mut rows: Vec<Row> = items.iter().map(|i| Row::new(i.clone(), &running, &usage, &st.background.busy)).collect();
    rows.sort_by(|a, b| a.order().cmp(&b.order()).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    let (login, other): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|r| r.item.kind == ItemKind::LoginItem);

    let cap = cpu_capacity(&st.snapshot);
    cy += summary(ui, &rows, login.len(), other.len(), cap, x, cy, w);
    if !st.background.complete {
        cy += 18.0;
        cy += access_line(ui, x + 22.0, cy);
    }
    let now = st.snapshot.date;
    for (title, list) in [("Login items", &login), ("Background items", &other)] {
        if list.is_empty() {
            continue;
        }
        cy += metrics::SECTION_GAP;
        usage_heads(ui, x, cy, w);
        cy += table(ui, title, None, "", list.iter(), x, cy, w, |ui, r, ry| row(ui, r, now, cap, x, ry, w));
    }
    cy += metrics::SECTION_GAP;
    cy += footnote(ui, x, cy);
    cy - y
}

/// How things stand, in one sentence: how many there are, and the one detail worth knowing.
/// Something nobody vouches for comes before anything else.
fn summary(ui: &mut Ui, rows: &[Row], login: usize, other: usize, cap: f64, x: f64, y: f64, w: f64) -> f64 {
    if rows.is_empty() {
        return verdict(ui, "No login or background items", "None found in macOS's list or in the LaunchAgents and LaunchDaemons folders", role::QUIET, palette::GRAY_9, None, x, y, w);
    }
    let mut parts = Vec::new();
    if login > 0 {
        parts.push(plural(login, "login item"));
    }
    if other > 0 {
        parts.push(plural(other, "background item"));
    }
    let headline = parts.join(" and ");

    let doubtful: Vec<&Row> = rows.iter().filter(|r| r.doubtful && r.on()).collect();
    if let [one] = doubtful.as_slice() {
        let detail = if one.item.is_unsigned {
            format!("{} is turned on but isn't signed", one.title)
        } else {
            format!("{} is turned on, but its signature has no developer name or Team ID", one.title)
        };
        return verdict(ui, &headline, &detail, role::WARNING, role::WARNING, None, x, y, w);
    }
    if doubtful.len() > 1 {
        let unsigned = doubtful.iter().filter(|r| r.item.is_unsigned).count();
        let unsigned = if unsigned > 0 { format!(" ({unsigned} unsigned)") } else { String::new() };
        return verdict(
            ui,
            &headline,
            &format!("{} items are turned on but can't be traced to a developer{unsigned}", doubtful.len()),
            role::WARNING,
            role::WARNING,
            None,
            x,
            y,
            w,
        );
    }

    let live: Vec<&Row> = rows.iter().filter(|r| r.running()).collect();
    let off = rows.iter().filter(|r| !r.on()).count();
    let cpu: f64 = live.iter().map(|r| r.cpu()).sum();
    let mem: u64 = live.iter().map(|r| r.memory()).sum();
    let is = |n: usize| if n == 1 { "is" } else { "are" };
    let mut detail = if live.is_empty() {
        "None are running".to_string()
    } else {
        format!("{} of {} {} running, using {} CPU and {} of memory", live.len(), rows.len(), is(live.len()), percent_text(cpu / cap * 100.0), fmt::bytes(mem))
    };
    if off > 0 {
        detail += &format!("; {off} {} turned off", is(off));
    }
    verdict(ui, &headline, &detail, role::HEALTHY, palette::GRAY_9, None, x, y, w)
}

/// The gap between the switch and the remove slot.
const SWITCH_GAP: f64 = 12.0;

/// Where a row's switch ends: just before its remove button.
fn switch_right(x: f64, w: f64) -> f64 {
    icon_slot(x, w, 0.0, 0).x - SWITCH_GAP
}

/// Where a row's CPU and memory end: clear of its switch.
fn usage_right(x: f64, w: f64) -> f64 {
    switch_right(x, w) - TOGGLE_W - 20.0
}

/// "CPU" and "Memory" on a section's head line, each over the right edge of its figures.
fn usage_heads(ui: &Ui, x: f64, y: f64, w: f64) {
    let typo = Typo::LABEL_13;
    let right = usage_right(x, w);
    // Set right-aligned on the figures' own edge: placing a label by its rounded-up width left
    // it up to a point short of them.
    for (label, edge, col) in [("CPU", right - USAGE_MEMORY_W, USAGE_W - USAGE_MEMORY_W), ("Memory", right, USAGE_MEMORY_W)] {
        ui.p.text_in(label, typo, palette::GRAY_9, Rect::new(edge - col, y, col, 20.0), Align::Right, Truncate::Tail);
    }
}

/// One item: its icon, its name and who made it, what it costs while it runs (or that it isn't
/// running), a switch, and a way to remove it. The row opens its process in Apps while it runs.
fn row(ui: &mut Ui, r: &Row, now: f64, cap: f64, x: f64, y: f64, w: f64) {
    let item = &r.item;
    let mid = y + LIST_ROW / 2.0;
    let first_pid = r.procs.first().map(|p| p.pid);
    let click: Option<Action> = first_pid.map(|pid| action(move |app: &mut App| app.store.reveal_process(pid)));
    let icon = if item.kind == ItemKind::LoginItem { item.url.clone() } else { item.parent_path.clone().or_else(|| item.executable_path.as_deref().and_then(velm_core::processes::bundle_path)) };
    // Which part of its app it is, when the title is its app's, then who made it.
    let aside = r.helper.as_ref().map_or_else(|| r.maker.clone(), |h| format!("{h} · {}", r.maker));
    let cells = if r.running() {
        usage_cells(r.cpu() / cap, r.memory(), palette::GRAY_10)
    } else {
        let state = if r.busy.is_some() {
            if r.on() { "Turning on" } else { "Turning off" }
        } else if r.on() {
            "Not running"
        } else {
            "Off"
        };
        vec![Column::Text(state.into(), palette::GRAY_9, USAGE_W)]
    };
    let remove = icon_slot(x, w, mid, 0);
    let switch_right = switch_right(x, w);
    let name_ink = if r.on() { palette::GRAY_10 } else { palette::GRAY_9 };
    let aside_ink = if r.doubtful { role::WARNING } else { palette::GRAY_9 };
    let trailing = x + w - usage_right(x, w);
    let line = Line { key: format!("bg.{}", item.id), lead: Lead::App(icon.as_deref()), name: &r.title, name_ink, aside, aside_ink, cells, gap: 0.0, trailing, tip: Some(tooltip(r, now)), click, menu: Some(row_menu(r)) };
    table_row(ui, line, x, y, w);

    // The switch, drawn after the row so it takes the click.
    let on = r.on();
    let (switch, it, title) = (r.switch(), item.clone(), r.title.clone());
    let click = match switch {
        Switch::Settings => action(|_| open_settings()),
        _ => switch_action(it, title, on),
    };
    toggle_at_right(ui, &format!("bg.switch.{}", item.id), switch_right, mid, on, r.busy.is_none(), click);
    ui.tip(&match switch {
        Switch::Settings if item.state == ItemState::OffInSettings => "Turned off in System Settings. Click to open it.".to_string(),
        Switch::Settings => "Only System Settings can change this. Click to open it.".to_string(),
        _ if on && bg::needs_admin(item, false) => "Turn off. macOS will ask for an administrator's password.".to_string(),
        _ if bg::needs_admin(item, false) => "Turn on. macOS will ask for an administrator's password.".to_string(),
        _ if on => "Turn off".to_string(),
        _ => "Turn on".to_string(),
    });

    if let Some(removal) = r.removal().filter(|_| r.busy.is_none()) {
        icon_button(ui, &format!("bg.remove.{}", item.id), remove, "trash", "Remove", Some(remove_action(item.clone(), r.title.clone(), removal)));
    }
}

/// Flips an item that is `on` now, as its switch and its menu do.
fn switch_action(item: BackgroundItem, title: String, on: bool) -> Action {
    action(move |app: &mut App| set_on(app, &item, &title, !on))
}

/// Asks to remove an item, as its button and its menu do.
fn remove_action(item: BackgroundItem, title: String, removal: Removal) -> Action {
    action(move |_| confirm_remove(&item, &title, removal))
}

/// What the row leaves out: what kind of item it is, why it is off when "Off" doesn't say, its
/// label, where it lives, and when it last ran or what it cost this week. Its title and maker
/// are on the row.
fn tooltip(r: &Row, now: f64) -> String {
    let item = &r.item;
    let kind = match item.kind {
        ItemKind::LoginItem => "Login item",
        ItemKind::Agent => "Launch agent that runs as you",
        ItemKind::Daemon => "Launch daemon that runs as root for all users",
        ItemKind::BackgroundTask => "Background task registered by its app",
    };
    let mut bits = vec![kind.to_string()];
    if !matches!(item.state, ItemState::On | ItemState::Disabled) {
        bits.push(item.state.label().to_string());
    }
    if let Some(l) = item.label.as_ref().filter(|l| **l != r.title) {
        bits.push(l.clone());
    }
    if let Some(u) = r.usage.as_ref().filter(|u| u.cpu_seconds >= 1.0) {
        bits.push(format!("{} of CPU time in the last 7 days", fmt::cpu_time(u.cpu_seconds)));
    } else if let (Some(used), false) = (item.last_used, r.running()) {
        bits.push(format!("Last ran at {}", fmt::when(used, now)));
    }
    if r.running() {
        let pids: Vec<String> = r.procs.iter().take(4).map(|p| p.pid.to_string()).collect();
        let list = if r.procs.len() > 4 { format!("{} and {} more", pids.join(", "), r.procs.len() - 4) } else { and_list(&pids) };
        bits.push(format!("{} {list}", if r.procs.len() == 1 { "PID" } else { "PIDs" }));
    }
    if let Some(p) = item.url.as_deref().or(item.executable_path.as_deref()).filter(|p| p.starts_with('/')) {
        bits.push(fmt::abbreviate_home(p));
    }
    if r.running() {
        bits.push("Click to show in Apps".into());
    }
    bits.join(" · ")
}

/// The row's right-click menu: everything its controls do, and the places it lives.
fn row_menu(r: &Row) -> Action {
    let item = r.item.clone();
    let (title, on, switch, removal) = (r.title.clone(), r.on(), r.switch(), r.removal());
    let first_pid = r.procs.first().map(|p| p.pid);
    let reveal = item.url.clone().or(item.executable_path.clone()).filter(|p| p.starts_with('/'));
    let program = item.executable_path.clone().filter(|p| p.starts_with('/') && Some(p) != item.url.as_ref());
    action(move |_| {
        let mut entries: Vec<(String, Option<Action>)> = Vec::new();
        if switch != Switch::Settings {
            entries.push((if on { "Turn Off" } else { "Turn On" }.into(), Some(switch_action(item.clone(), title.clone(), on))));
        }
        if let Some(rm) = removal {
            entries.push(("Remove".into(), Some(remove_action(item.clone(), title.clone(), rm))));
        }
        if !entries.is_empty() {
            entries.push((String::new(), None));
        }
        if let Some(pid) = first_pid {
            entries.push(("Show in Apps".to_string(), Some(action(move |app: &mut App| app.store.reveal_process(pid)))));
        }
        if let Some(p) = &reveal {
            entries.push(reveal_entry("Show in Finder", p));
        }
        if let Some(p) = &program {
            entries.push(reveal_entry("Show Program in Finder", p));
        }
        entries.push((String::new(), None));
        entries.push(("Open Login Items & Extensions".into(), Some(action(|_| open_settings()))));
        crate::app::popup_menu(entries);
    })
}

/// When macOS won't let Velm read its list: what that costs, and the one switch that fixes it.
/// Full Disk Access is turned on once in System Settings; no password, ever.
fn access_line(ui: &mut Ui, x: f64, y: f64) -> f64 {
    // The same size as the link after it (`allow_link`), so the line reads as one.
    let typo = Typo::LABEL_14;
    let h = line_height(typo);
    let lead = "Showing the last complete list. Velm needs Full Disk Access to read the current one.";
    let lw = ui.p.text(lead, typo, palette::GRAY_9, x, y);
    let tip = "Open Privacy & Security › Full Disk Access and turn Velm on. If it's already on, remove Velm with the − button and add it again: the switch belongs to an older copy of Velm.";
    allow_link(ui, "bg.access", "Allow in System Settings", x + lw + 10.0, y, Some(tip), action(|_| crate::app::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")));
    h
}

/// One quiet line at the end: where macOS keeps its own switches.
fn footnote(ui: &mut Ui, x: f64, y: f64) -> f64 {
    link(ui, "bg.settings", "Open Login Items & Extensions", Typo::LABEL_14, x, y, Some("Opens System Settings"), Some(action(|_| open_settings())));
    line_height(Typo::LABEL_14)
}

// MARK: Changes

/// Commands run as root, behind macOS's password prompt. The first command must succeed; the
/// rest are tried after it.
fn as_admin(commands: &[Vec<String>]) -> Result<(), Option<String>> {
    let rest: String = commands[1..].iter().map(|c| format!(" && ({} || true)", shell::line(c))).collect();
    shell::as_root(&(shell::line(&commands[0]) + &rest))
}

/// After a change: macOS's list read afresh, and the row let go.
fn finish(id: String, failure: Option<String>) {
    bg::invalidate();
    let items = with_turned_off(bg::read());
    let complete = bg::can_read_store();
    crate::app::post_send(move |app| {
        // Replaces the list outright: a read that began before the change would undo it.
        app.store.background.items.replace(items);
        app.store.background.complete = complete;
        app.store.background.busy.remove(&id);
        app.refresh();
    });
    if let Some(f) = failure {
        shell::report_failure(f);
    }
}

/// Shows an item as changing until macOS's list has been read again.
fn mark_busy(app: &mut App, id: &str, change: Change) {
    app.store.background.busy.insert(id.to_string(), change);
}

/// Turns an item off or on. A launchd job is switched with `launchctl` (a daemon's behind
/// macOS's password prompt); a login item is taken out of the list or put back through System
/// Events, which macOS asks permission for the first time.
fn set_on(app: &mut App, item: &BackgroundItem, title: &str, on: bool) {
    if app.store.background.busy.contains_key(&item.id) {
        return;
    }
    mark_busy(app, &item.id, Change::turning(on));
    let (item, title) = (item.clone(), title.to_string());
    let uid = velm_core::sys::user_id();
    crate::app::job(move || {
        let failure = if item.kind == ItemKind::LoginItem {
            let path = item.url.clone().unwrap_or_default();
            let r = if on { add_login_item(&path) } else { remove_login_item(&path, &title) };
            match r {
                Ok(()) if on => note_off(&path, None),
                Ok(()) => note_off(&path, Some(&title)),
                Err(_) => {}
            }
            r.err().flatten()
        } else {
            match bg::switch_commands(&item, on, uid) {
                Some(cmds) if bg::needs_admin(&item, false) => as_admin(&cmds).err().flatten(),
                Some(cmds) => {
                    let ok = shell::run(&cmds[0]);
                    for c in &cmds[1..] {
                        shell::run(c);
                    }
                    (!ok).then(|| format!("Couldn't turn {title} {}.", if on { "on" } else { "off" }))
                }
                None => Some(format!("{title} can only be changed in System Settings.")),
            }
        };
        finish(item.id, failure);
    });
}

/// Puts an app back in the login items.
fn add_login_item(path: &str) -> Result<(), Option<String>> {
    let p = shell::applescript_text(path);
    shell::osascript(&format!("tell application \"System Events\" to make login item at end with properties {{path:\"{p}\", hidden:false}}")).map(|_| ())
}

/// Takes an app out of the login items, found by where it is or, failing that, by name. Some
/// apps keep their login item to themselves; for those, System Settings opens instead.
fn remove_login_item(path: &str, name: &str) -> Result<(), Option<String>> {
    let (p, n) = (shell::applescript_text(path), shell::applescript_text(name));
    let script = format!(
        "tell application \"System Events\"
            if (count of (every login item whose path is \"{p}\" or path is \"{p}/\")) > 0 then
                delete (every login item whose path is \"{p}\" or path is \"{p}/\")
                return \"ok\"
            end if
            if (count of (every login item whose name is \"{n}\")) > 0 then
                delete (every login item whose name is \"{n}\")
                return \"ok\"
            end if
            return \"missing\"
        end tell"
    );
    match shell::osascript(&script) {
        Ok(answer) if answer == "ok" => Ok(()),
        Ok(_) => {
            crate::app::post_send(|_| open_settings());
            Err(Some(format!("{name} manages its own login item, so only System Settings can change it. Login Items & Extensions is now open: turn it off there.")))
        }
        Err(Some(e)) if e.contains("-1743") => Err(Some("Velm needs permission to control System Events. Allow it in System Settings › Privacy & Security › Automation, then try again.".into())),
        Err(e) => Err(e),
    }
}

/// Asks before removing: a login item leaves the list for good; a launch item stops and its
/// property list goes to the Trash, from where it can be put back.
fn confirm_remove(item: &BackgroundItem, title: &str, removal: Removal) {
    let admin = removal == Removal::PropertyList && bg::needs_admin(item, true);
    let message = match removal {
        Removal::LoginItem => format!("{title} will no longer open when you log in. To have it open at login again, turn that on in the app's own settings or add it in System Settings."),
        Removal::PropertyList => format!(
            "Velm will stop {title} and move its .plist file to the Trash, so it won't start again. Reinstalling or updating the app may bring it back.{}",
            if admin { " macOS will ask for an administrator's password." } else { "" }
        ),
    };
    let (item, title) = (item.clone(), title.to_string());
    ask(Pending {
        title: format!("Remove {title}?"),
        message,
        confirm: "Remove".into(),
        destructive: true,
        perform: Box::new(move || {
            crate::app::post_send({
                let id = item.id.clone();
                move |app| {
                    mark_busy(app, &id, Change::Removing);
                }
            });
            crate::app::job(move || {
                let failure = match removal {
                    Removal::LoginItem => {
                        let path = item.url.clone().unwrap_or_default();
                        // One Velm turned off is already out of the list: forgetting it is enough.
                        let r = if item.state == ItemState::Disabled { Ok(()) } else { remove_login_item(&path, &title) };
                        if r.is_ok() {
                            note_off(&path, None);
                        }
                        r.err().flatten()
                    }
                    Removal::PropertyList => remove_plist(&item, admin),
                };
                finish(item.id, failure);
            });
            true
        }),
    });
}

/// A place in the Trash for a file of this name that nothing is in yet.
fn trash_path(name: &str) -> String {
    let trash = format!("{}/.Trash", velm_core::sys::home_dir());
    let first = format!("{trash}/{name}");
    if !std::path::Path::new(&first).exists() {
        return first;
    }
    let stem = name.strip_suffix(".plist").unwrap_or(name);
    format!("{trash}/{stem} {}.plist", velm_core::sys::now() as u64)
}

/// Stops a launch item and moves its property list to the Trash.
fn remove_plist(item: &BackgroundItem, admin: bool) -> Option<String> {
    let uid = velm_core::sys::user_id();
    let plist = bg::standalone_plist(item)?;
    let name = std::path::Path::new(&plist).file_name()?.to_string_lossy().into_owned();
    let dest = trash_path(&name);
    let stop = bg::stop_command(item, uid);
    if admin {
        // Stopping is tried first and fails harmlessly when it isn't running; the move is what
        // has to succeed, so its result is the script's.
        let mv = shell::line(&["/bin/mv".to_string(), plist, dest]);
        return shell::as_root(&stop.map_or(mv.clone(), |s| format!("{} ; {mv}", shell::line(&s)))).err().flatten();
    }
    if let Some(s) = stop {
        shell::run(&s);
    }
    std::fs::rename(&plist, &dest).err().map(|e| format!("Couldn't move {name} to the Trash: {e}"))
}
