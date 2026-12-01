//! The Background page, laid out as the Developer page is: one sentence on what opens at login
//! and runs in the background, then a row each, with a switch to turn it off or on and, where
//! there is something to take away, a way to remove it. The rest (where it lives, when it last
//! ran, what it cost over the last 7 days) waits in the row's tooltip.

use super::common::{app_icon, cpu_capacity, glow_dot, percent_text, table_head};
use super::tools::{icon_button, ICON, PITCH, ROW};
use crate::app::{ask, App, Pending};
use crate::store::ChartRange;
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{metrics, shade, status, Color, Typo};
use crate::ui::widgets::{fit_text, row_button, toggle};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use velm_core::apphistory::AppUsage;
use velm_core::background::{self as bg, BackgroundItem, ItemKind, ItemState};
use velm_core::format as fmt;
use velm_core::models::{ProcessSample, ProcessSnapshot};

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
        let apps: HashSet<String> = items.iter().filter(|i| i.kind == ItemKind::LoginItem).filter_map(|i| i.app_id()).collect();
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

fn remember_off(name: &str, path: &str) {
    let mut list = turned_off();
    list.retain(|t| t.path != path);
    list.push(TurnedOff { name: name.into(), path: path.into() });
    set_turned_off(&list);
}

fn forget_off(path: &str) {
    let mut list = turned_off();
    list.retain(|t| t.path != path);
    set_turned_off(&list);
}

/// macOS's list, with the login items Velm turned off put back in as turned off. One that is a
/// login item again (put back in System Settings, say) is just itself.
fn with_turned_off(mut items: Vec<BackgroundItem>) -> Vec<BackgroundItem> {
    let present: HashSet<String> = items.iter().filter(|i| i.kind == ItemKind::LoginItem).filter_map(|i| i.url.clone()).collect();
    for t in turned_off() {
        if present.contains(&t.path) || !std::path::Path::new(&t.path).exists() {
            continue;
        }
        let mut item = BackgroundItem::new(&format!("velm.off.{}", t.path), &t.name, ItemKind::LoginItem, ItemState::Disabled);
        item.url = Some(t.path.clone());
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
    /// The state it is headed for while a change is under way.
    busy: Option<bool>,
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
    fn new(item: BackgroundItem, running: &Running, usage: &HashMap<String, AppUsage>, busy: &HashMap<String, bool>) -> Row {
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
        self.busy.unwrap_or(self.item.state == ItemState::On)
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

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    app.store.refresh_background_items(false);
    let app = &*app;
    let st = &app.store;

    let mut cy = y;
    let title_h = 24.0;
    let th = line_height(Typo::TITLE);
    ui.p.text("Background", Typo::TITLE, shade::TEXT, x, cy + (title_h - th) / 2.0);
    cy += title_h + 16.0;

    let Some(items) = st.background_items.clone() else {
        cy += verdict(ui, "Reading the background task database", "", shade::TEXT3, shade::TEXT2, x, cy, w);
        return cy - y;
    };
    let items = with_turned_off(items);
    let usage: HashMap<String, AppUsage> = st.app_usage(ChartRange::Week).unwrap_or_default().into_iter().map(|u| (u.id.clone(), u)).collect();
    let running = Running::new(&st.snapshot.processes, &items);
    let mut rows: Vec<Row> = items.into_iter().map(|i| Row::new(i, &running, &usage, &st.background_busy)).collect();
    rows.sort_by(|a, b| a.order().cmp(&b.order()).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    let (login, other): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|r| r.item.kind == ItemKind::LoginItem);

    let cap = cpu_capacity(&st.snapshot);
    cy += summary(ui, &rows, login.len(), other.len(), cap, x, cy, w);
    if !st.background_complete {
        cy += 18.0;
        cy += access_line(ui, x + 22.0, cy);
    }
    let now = st.snapshot.date;
    for (title, list) in [("Login items", &login), ("Launch agents, daemons and background tasks", &other)] {
        if list.is_empty() {
            continue;
        }
        cy += 30.0;
        cy += table_head(ui, title, None, x, cy, w);
        for r in list.iter() {
            row(ui, r, now, cap, x, cy, w);
            cy += PITCH;
        }
        cy -= PITCH - ROW;
    }
    cy += 30.0;
    cy += footnote(ui, x, cy);
    cy - y
}

/// How things stand, in one sentence: how many there are, and the one detail worth knowing.
/// Something nobody vouches for comes before anything else.
fn summary(ui: &mut Ui, rows: &[Row], login: usize, other: usize, cap: f64, x: f64, y: f64, w: f64) -> f64 {
    if rows.is_empty() {
        return verdict(ui, "0 login items and 0 background items", "None registered with Background Task Management or in the LaunchAgents and LaunchDaemons folders", shade::TEXT3, shade::TEXT2, x, y, w);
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
        let why = if one.item.is_unsigned { "is unsigned" } else { "has no developer name or Team ID in its code signature" };
        return verdict(ui, &headline, &format!("{} {why}, and is switched on", one.title), status::WARNING, status::WARNING, x, y, w);
    }
    if doubtful.len() > 1 {
        let unsigned = doubtful.iter().filter(|r| r.item.is_unsigned).count();
        return verdict(
            ui,
            &headline,
            &format!("{} switched-on items lack a developer name or Team ID ({unsigned} unsigned)", doubtful.len()),
            status::WARNING,
            status::WARNING,
            x,
            y,
            w,
        );
    }

    let live: Vec<&Row> = rows.iter().filter(|r| r.running()).collect();
    let off = rows.iter().filter(|r| !r.on()).count();
    let mut bits = Vec::new();
    let cpu: f64 = live.iter().map(|r| r.cpu()).sum();
    let mem: u64 = live.iter().map(|r| r.memory()).sum();
    bits.push(format!("{} of {} with a running process", live.len(), rows.len()));
    if !live.is_empty() {
        bits.push(format!("CPU {} · memory {}", percent_text(cpu / cap * 100.0), fmt::bytes(mem)));
    }
    bits.push(format!("{off} off"));
    verdict(ui, &headline, &bits.join(" · "), status::GOOD, shade::TEXT2, x, y, w)
}

/// The page's sentence: a lit dot, the headline, and a quieter line under it.
pub(super) fn verdict(ui: &mut Ui, headline: &str, detail: &str, dot: Color, ink: Color, x: f64, y: f64, w: f64) -> f64 {
    let hh = line_height(Typo::HERO);
    let dh = line_height(Typo::ROW);
    glow_dot(ui, Point::new(x + 5.0, y + hh / 2.0), dot);
    fit_text(ui, headline, Typo::HERO, shade::TEXT, Rect::new(x + 22.0, y, w - 22.0, hh));
    if detail.is_empty() {
        return hh;
    }
    ui.p.text_in(detail, Typo::ROW, ink, Rect::new(x + 22.0, y + hh + 6.0, w - 22.0, dh), Align::Left, Truncate::Tail);
    hh + 6.0 + dh
}

/// The switch: 32 wide, and the gap before the remove slot.
const SWITCH_W: f64 = 32.0;
const SWITCH_GAP: f64 = 12.0;

/// One item: its icon, its name and who made it, what it costs while it runs (or that it isn't
/// running), a switch, and a way to remove it. The row opens its process in Apps while it runs.
fn row(ui: &mut Ui, r: &Row, now: f64, cap: f64, x: f64, y: f64, w: f64) {
    let item = &r.item;
    let mid = y + ROW / 2.0;
    let first_pid = r.procs.first().map(|p| p.pid);
    let click: Option<Action> = first_pid.map(|pid| action(move |app: &mut App| app.store.reveal_process(pid)));
    row_button(ui, &format!("bg.{}", item.id), Rect::new(x - 8.0, y, w + 16.0, ROW), metrics::CONTROL_RADIUS, shade::SELECTED, click);
    ui.tip(&tooltip(r, now));
    ui.menu(row_menu(r));

    let icon = if item.kind == ItemKind::LoginItem { item.url.clone() } else { item.parent_path.clone().or_else(|| item.executable_path.as_deref().and_then(velm_core::processes::bundle_path)) };
    app_icon(ui, icon.as_deref(), x, mid, 20.0);

    let (cpu_w, mem_w) = (56.0, 80.0);
    let remove_x = x + w - ICON + 4.0;
    let switch_x = remove_x - SWITCH_GAP - SWITCH_W;
    let figures_x = switch_x - 20.0 - cpu_w - mem_w;
    let name_x = x + 30.0;
    let name_room = figures_x - name_x - 16.0;
    let name_ink = if r.on() { shade::TEXT } else { shade::TEXT2 };
    let nw = ui.p.text_in(&r.title, Typo::ROW, name_ink, Rect::new(name_x, y, (name_room * 0.6).max(name_room - 140.0), ROW), Align::Left, Truncate::Tail);
    let ax = name_x + nw + 10.0;
    if name_x + name_room - ax > 30.0 {
        // Which part of its app it is, when the title is its app's, then who made it.
        let aside = match &r.helper {
            Some(h) => format!("{h} · {}", r.maker),
            None => r.maker.clone(),
        };
        ui.p.text_in(&aside, Typo::BODY, if r.doubtful { status::WARNING } else { shade::TEXT3 }, Rect::new(ax, y, name_x + name_room - ax, ROW), Align::Left, Truncate::Tail);
    }

    if r.running() {
        // A share of the whole processor, as the Apps page shows it.
        ui.p.text_in(&percent_text(r.cpu() / cap * 100.0), Typo::BODY, shade::TEXT, Rect::new(figures_x, y, cpu_w, ROW), Align::Right, Truncate::Tail);
        ui.p.text_in(&fmt::bytes(r.memory()), Typo::BODY, shade::TEXT, Rect::new(figures_x + cpu_w, y, mem_w, ROW), Align::Right, Truncate::Tail);
    } else {
        let state = if r.busy.is_some() {
            if r.on() { "Turning on" } else { "Turning off" }
        } else if r.on() {
            "On · no process"
        } else {
            "Off"
        };
        ui.p.text_in(state, Typo::BODY, shade::TEXT3, Rect::new(figures_x, y, cpu_w + mem_w, ROW), Align::Right, Truncate::Tail);
    }

    // The switch, drawn after the row so it takes the click.
    let on = r.on();
    let (switch, it, title) = (r.switch(), item.clone(), r.title.clone());
    let click = match switch {
        Switch::Settings => action(|_| open_settings()),
        _ => action(move |app: &mut App| set_on(app, &it, &title, !on)),
    };
    toggle(ui, &format!("bg.switch.{}", item.id), switch_x, mid - 9.5, on, r.busy.is_none(), click);
    ui.tip(&match switch {
        Switch::Settings if item.state == ItemState::OffInSettings => "Switched off in System Settings. Click to open it.".to_string(),
        Switch::Settings => "Only System Settings can switch this. Click to open it.".to_string(),
        _ if on && bg::needs_admin(item, false) => "Turn off. macOS asks for your password.".to_string(),
        _ if bg::needs_admin(item, false) => "Turn on. macOS asks for your password.".to_string(),
        _ if on => "Turn off".to_string(),
        _ => "Turn on".to_string(),
    });

    if let Some(removal) = r.removal().filter(|_| r.busy.is_none()) {
        let (it, title) = (item.clone(), r.title.clone());
        let slot = Rect::new(remove_x, mid - ICON / 2.0, ICON, ICON);
        icon_button(ui, &format!("bg.remove.{}", item.id), slot, "trash", "Remove", action(move |_| confirm_remove(&it, &title, removal)));
    }
}

/// What the row leaves out: what kind of item it is, its state, where it lives, and when it last
/// ran or what it cost this week.
fn tooltip(r: &Row, now: f64) -> String {
    let item = &r.item;
    let kind = match item.kind {
        ItemKind::LoginItem => "Login item",
        ItemKind::Agent => "LaunchAgent (runs as your user)",
        ItemKind::Daemon => "LaunchDaemon (runs as root, system-wide)",
        ItemKind::BackgroundTask => "Background task (SMAppService)",
    };
    let mut bits = vec![kind.to_string()];
    if item.state != ItemState::On {
        bits.push(item.state.label().to_string());
    }
    if let Some(l) = item.label.as_ref().filter(|l| **l != r.title) {
        bits.push(l.clone());
    }
    bits.push(r.maker.clone());
    if let Some(u) = r.usage.as_ref().filter(|u| u.cpu_seconds >= 1.0) {
        bits.push(format!("CPU time {} over the last 7d", fmt::cpu_time(u.cpu_seconds)));
    } else if let (Some(used), false) = (item.last_used, r.running()) {
        bits.push(format!("Last run {}", fmt::when(used, now)));
    }
    if r.running() {
        let pids: Vec<String> = r.procs.iter().take(4).map(|p| p.pid.to_string()).collect();
        bits.push(format!("PID {}{}", pids.join(", "), if r.procs.len() > 4 { format!(" and {} more", r.procs.len() - 4) } else { String::new() }));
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
            let (it, t) = (item.clone(), title.clone());
            entries.push((if on { "Turn Off" } else { "Turn On" }.into(), Some(action(move |app: &mut App| set_on(app, &it, &t, !on)))));
        }
        if let Some(rm) = removal {
            let (it, t) = (item.clone(), title.clone());
            entries.push(("Remove".into(), Some(action(move |_| confirm_remove(&it, &t, rm)))));
        }
        if !entries.is_empty() {
            entries.push((String::new(), None));
        }
        if let Some(pid) = first_pid {
            entries.push(("Show in Apps".to_string(), Some(action(move |app: &mut App| app.store.reveal_process(pid)))));
        }
        if let Some(p) = reveal.clone() {
            entries.push(("Show in Finder".into(), Some(action(move |_| crate::app::reveal_in_finder(&p)))));
        }
        if let Some(p) = program.clone() {
            entries.push(("Show Program in Finder".into(), Some(action(move |_| crate::app::reveal_in_finder(&p)))));
        }
        entries.push((String::new(), None));
        entries.push(("Login Items Settings".into(), Some(action(|_| open_settings()))));
        crate::app::popup_menu(entries);
    })
}

/// When macOS won't let Velm read its list: what that costs, and the one switch that fixes it.
/// Full Disk Access is turned on once in System Settings; no password, ever.
fn access_line(ui: &mut Ui, x: f64, y: f64) -> f64 {
    let typo = Typo::BODY;
    let h = line_height(typo);
    let lead = "Showing the last complete list: reading /private/var/db/com.apple.backgroundtaskmanagement needs Full Disk Access.";
    let lw = ui.p.text(lead, typo, status::WARNING, x, y);
    let label = "Allow";
    let ax = x + lw + 10.0;
    let aw = ui.p.text_width(label, Typo::BODY_STRONG);
    let (hover, _) = ui.hit(id("bg.access"), Rect::new(ax, y - 2.0, aw, h + 4.0), Some(action(|_| crate::app::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"))));
    ui.tip("Open Privacy & Security › Full Disk Access, then switch Velm on. Already on? Remove Velm with − and add it again: the switch belongs to an older build");
    ui.p.text(label, Typo::BODY_STRONG, if hover { shade::TEXT } else { shade::TEXT2 }, ax, y);
    h
}

/// One quiet line at the end: where macOS keeps its own switches.
fn footnote(ui: &mut Ui, x: f64, y: f64) -> f64 {
    let typo = Typo::CAPTION;
    let label = "Login Items Settings";
    let lw = ui.p.text_width(label, typo);
    let h = line_height(typo);
    let (hover, _) = ui.hit(id("bg.settings"), Rect::new(x, y - 2.0, lw, h + 4.0), Some(action(|_| open_settings())));
    ui.tip("Open Login Items & Extensions in System Settings");
    ui.p.text(label, typo, if hover { shade::TEXT } else { shade::TEXT2 }, x, y);
    h
}

// MARK: Changes

/// Runs a command; true when it exited cleanly.
fn run(command: &[String]) -> bool {
    let Some((program, args)) = command.split_first() else { return false };
    std::process::Command::new(program).args(args).output().is_ok_and(|o| o.status.success())
}

/// What osascript answered, or why it didn't: None when the person pressed Cancel.
fn osascript(script: &str) -> Result<String, Option<String>> {
    match std::process::Command::new("/usr/bin/osascript").args(["-e", script]).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            // -128 is the person pressing Cancel.
            Err((!err.contains("-128")).then_some(err))
        }
        Err(e) => Err(Some(e.to_string())),
    }
}

/// Text inside an AppleScript string literal.
fn applescript_text(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Commands run as root, behind macOS's password prompt; Velm never sees the password. The
/// first command must succeed; the rest are tried after it.
fn as_admin(commands: &[Vec<String>]) -> Result<(), Option<String>> {
    let line = |c: &Vec<String>| c.iter().map(|w| bg::shell_quote(w)).collect::<Vec<_>>().join(" ");
    let mut shell = line(&commands[0]);
    for c in &commands[1..] {
        shell += &format!(" && ({} || true)", line(c));
    }
    osascript(&format!("do shell script \"{}\" with administrator privileges", applescript_text(&shell))).map(|_| ())
}

/// After a change: macOS's list read afresh, and the row let go.
fn finish(id: String, failure: Option<String>) {
    bg::invalidate();
    let items = bg::read();
    let complete = bg::can_read_store();
    crate::app::post_send(move |app| {
        app.store.background_items = Some(items);
        app.store.background_complete = complete;
        app.store.background_busy.remove(&id);
        app.refresh();
        if let Some(f) = failure {
            crate::app::run_free(move || crate::app::notice("Couldn't do that", &f));
        }
    });
}

/// Turns an item off or on. A launchd job is switched with `launchctl` (a daemon's behind
/// macOS's password prompt); a login item is taken out of the list or put back through System
/// Events, which macOS asks permission for the first time.
fn set_on(app: &mut App, item: &BackgroundItem, title: &str, on: bool) {
    if app.store.background_busy.contains_key(&item.id) {
        return;
    }
    app.store.background_busy.insert(item.id.clone(), on);
    let (item, title) = (item.clone(), title.to_string());
    let uid = velm_core::sys::user_id();
    crate::app::job(move || {
        let failure = if item.kind == ItemKind::LoginItem {
            let path = item.url.clone().unwrap_or_default();
            let r = if on { add_login_item(&path) } else { remove_login_item(&path, &title) };
            match r {
                Ok(()) if on => forget_off(&path),
                Ok(()) => remember_off(&title, &path),
                Err(_) => {}
            }
            r.err().flatten()
        } else {
            match bg::switch_commands(&item, on, uid) {
                Some(cmds) if bg::needs_admin(&item, false) => as_admin(&cmds).err().flatten(),
                Some(cmds) => {
                    let ok = run(&cmds[0]);
                    for c in &cmds[1..] {
                        run(c);
                    }
                    (!ok).then(|| format!("launchctl couldn't turn {title} {}.", if on { "on" } else { "off" }))
                }
                None => Some(format!("{title} can only be changed in System Settings.")),
            }
        };
        finish(item.id.clone(), failure);
    });
}

/// Puts an app back in the login items.
fn add_login_item(path: &str) -> Result<(), Option<String>> {
    let p = applescript_text(path);
    osascript(&format!("tell application \"System Events\" to make login item at end with properties {{path:\"{p}\", hidden:false}}")).map(|_| ())
}

/// Takes an app out of the login items, found by where it is or, failing that, by name. Some
/// apps keep their login item to themselves; for those, System Settings opens instead.
fn remove_login_item(path: &str, name: &str) -> Result<(), Option<String>> {
    let (p, n) = (applescript_text(path), applescript_text(name));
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
    match osascript(&script) {
        Ok(answer) if answer == "ok" => Ok(()),
        Ok(_) => {
            crate::app::post_send(|_| open_settings());
            Err(Some(format!("{name} manages its own login item, so macOS only lets System Settings change it. Login Items Settings is open: turn it off there.")))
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
        Removal::LoginItem => format!("{title} no longer opens when you log in. To have it open again, turn it on in its own settings or add it in System Settings."),
        Removal::PropertyList => format!(
            "{title} stops now and its property list moves to the Trash, so it won't start again. Reinstalling or updating its app may bring it back.{}",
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
                    app.store.background_busy.insert(id, false);
                }
            });
            crate::app::job(move || {
                let failure = match removal {
                    Removal::LoginItem => {
                        let path = item.url.clone().unwrap_or_default();
                        // One Velm turned off is already out of the list: forgetting it is enough.
                        let r = if item.state == ItemState::Disabled { Ok(()) } else { remove_login_item(&path, &title) };
                        if r.is_ok() {
                            forget_off(&path);
                        }
                        r.err().flatten()
                    }
                    Removal::PropertyList => remove_plist(&item, admin),
                };
                finish(item.id.clone(), failure);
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
        let line = |c: &[String]| c.iter().map(|w| bg::shell_quote(w)).collect::<Vec<_>>().join(" ");
        // Stopping is tried first and fails harmlessly when it isn't running; the move is what
        // has to succeed, so its result is the script's.
        let mv = line(&["/bin/mv".to_string(), plist.clone(), dest]);
        let shell = match stop {
            Some(s) => format!("{} ; {mv}", line(&s)),
            None => mv,
        };
        return osascript(&format!("do shell script \"{}\" with administrator privileges", applescript_text(&shell))).err().flatten();
    }
    if let Some(s) = stop {
        run(&s);
    }
    std::fs::rename(&plist, &dest).err().map(|e| format!("Couldn't move {name} to the Trash: {e}"))
}
