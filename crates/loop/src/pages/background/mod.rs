//! The Login Items page: what opens at login and what runs in the background, drawn from the
//! shared kit. A card of readings leads (how many are on, how many run and the memory they hold,
//! and how many no developer vouches for), with the line that asks for Full Disk Access while
//! macOS keeps its list from Loop. Then a card each for login items and background items: a row
//! per item, its name (in the warning's colour when nobody vouches for it), what it costs while
//! it runs and its switch. A row opens in place to show its maker, what kind of item it is, when it
//! last ran, where it lives, and what can be done with it.

mod changes;
pub mod fake;
mod item;
mod model;
#[cfg(test)]
mod tests;

pub use changes::{with_turned_off, Change};
pub use model::{BackgroundModel, Section};

use crate::app::App;
use crate::kit::{self, and_list, aside, card, cpu_capacity, even_columns, flip, percent_text, plural, reveal_entry, sheet, usage_cells, Card, Trail, Fact, Lead, SheetCell, CARD_PAD, CARD_ROW, COLUMN_GAP, GUTTER, USAGE_MEMORY_W, USAGE_W};
use crate::store::ChartRange;
use crate::ui::ctx::{action, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, role, size, text};
use crate::ui::widgets::{button_icon, button_icon_width, button_width, icon_only_button, toggle_at_right, write_width, TOGGLE_W};
use changes::{confirm_remove, confirm_trash_app, open_full_disk_access, open_settings, set_on, Removal, Switch};
use item::{kind_words, Entry, Running};
use std::collections::HashMap;
use loop_core::apphistory::AppUsage;
use loop_core::background::{self as bg, BackgroundItem};
use loop_core::format as fmt;
use crate::pages::page::{Group, Page};
use loop_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    opened: |app| app.store.background.refresh(false),
    figure: |st| st.background.items.get().map_or(String::new(), |i| i.len().to_string()),
    key,
    ..Page::new(PageId::Background, "Login Items", "rectangle.portrait.and.arrow.forward", Group::Tools, render)
};

/// An item's row: one line, as every card's rows are.
const ROW: f64 = CARD_ROW;

/// Room at a row's right for its switch, clear of its figures.
const TRAIL: f64 = TOGGLE_W + COLUMN_GAP;

/// What the page draws from: macOS's list (or a made-up one), whether it is complete, the
/// changes under way and the processes running.
pub struct View {
    pub items: Option<Vec<BackgroundItem>>,
    pub complete: bool,
    pub busy: HashMap<String, Change>,
    pub running: Running,
}

fn view(app: &App) -> View {
    if let Some(v) = fake::view() {
        return v;
    }
    let st = &app.store;
    let items = st.background.items.get().cloned();
    let running = items.as_deref().map(|i| Running::new(&st.snapshot.processes, i)).unwrap_or_default();
    View { items, complete: st.background.complete, busy: st.background.busy.clone(), running }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    if !fake::apply(app) {
        app.store.background.refresh(false);
    }
    let v = view(app);
    let usage: HashMap<String, AppUsage> = app.store.app_usage(ChartRange::Week).iter().flat_map(|u| u.iter()).map(|u| (u.id.clone(), u.clone())).collect();
    let mut entries: Vec<Entry> = v.items.iter().flatten().map(|i| Entry::new(i.clone(), &v.running, &usage, &v.busy)).collect();
    item::sort(&mut entries);
    let shown = |e: &&Entry| !app.store.background.collapsed.contains(&e.section());
    let order: Vec<String> = [Section::Login, Section::Background].iter().flat_map(|s| entries.iter().filter(move |e| e.section() == *s)).filter(shown).map(|e| e.item.id.clone()).collect();
    app.store.background.order = order;
    let app = &*app;
    let st = &app.store;

    let mut cy = y + kit::page_header(ui, PAGE.title, x, y, w, |ui, right, ty| {
        let r = Rect::new(right - size::SMALL, ty, size::SMALL, size::SMALL);
        icon_only_button(ui, "bg.settings", r, "gearshape", Some(action(|_| open_settings())));
        ui.tip("Open Login Items & Extensions");
    }) + GUTTER;

    if v.items.is_none() {
        return cy + kit::nothing(ui, "bg.wait", "Reading login and background items", None, x, cy, w) - y;
    }
    if entries.is_empty() {
        cy += kit::nothing(ui, "bg.none", "No login or background items", None, x, cy, w) + GUTTER;
        if !v.complete {
            cy += card(ui, &Card::headless(), x, cy, w, 0.0, access_row) + GUTTER;
        }
        return cy - GUTTER - y;
    }

    let cap = cpu_capacity(&st.snapshot);
    cy += card(ui, &Card::headless(), x, cy, w, 0.0, |ui, x, y, w| {
        let cells = readings(&entries, cap);
        let mut h = sheet(ui, &cells, even_columns(cells.len(), w + CARD_PAD * 2.0, 120.0), x, y, w);
        if !v.complete {
            kit::hairline(ui, x, y + h, w);
            h += access_row(ui, x, y + h, w);
        }
        h
    }) + GUTTER;

    let now = st.snapshot.date;
    for section in [Section::Login, Section::Background] {
        let list: Vec<&Entry> = entries.iter().filter(|e| e.section() == section).collect();
        if !list.is_empty() {
            cy += section_card(app, ui, section, &list, cap, now, x, cy, w) + GUTTER;
        }
    }
    cy - GUTTER - y
}

// MARK: Readings

/// The lead card's readings: how many items are on, how many run and the memory they hold, and
/// how many no developer vouches for.
fn readings(entries: &[Entry], cap: f64) -> Vec<SheetCell> {
    let on = entries.iter().filter(|e| e.on()).count();
    let live: Vec<&Entry> = entries.iter().filter(|e| e.running()).collect();
    let cpu: f64 = live.iter().map(|e| e.cpu()).sum();
    let memory: u64 = live.iter().map(|e| e.memory()).sum();
    let doubtful: Vec<&Entry> = entries.iter().filter(|e| e.doubtful).collect();

    let mut turned_on = SheetCell::new("Turned on", vec![(on.to_string(), format!("/ {}", entries.len()))]);
    turned_on.tip = Some(match entries.len() - on {
        0 => "All of them are turned on".to_string(),
        off => format!("{} turned off", plural(off, "item")),
    });

    let mut running = SheetCell::new("Running", vec![(live.len().to_string(), String::new())]);
    running.tip = (!live.is_empty()).then(|| format!("Using {} CPU between them", percent_text(cpu / cap * 100.0)));

    let (number, unit) = if live.is_empty() { ("—".to_string(), String::new()) } else { fmt::bytes_reading(memory) };
    let mut held = SheetCell::new("Memory", vec![(number, unit)]);
    held.tip = (!live.is_empty()).then(|| "Held by the items that are running".to_string());

    let mut unverified = SheetCell::new("Unverified", vec![(doubtful.len().to_string(), String::new())]);
    unverified.ink = if doubtful.is_empty() { palette::GRAY_10 } else { role::WARNING };
    unverified.tip = Some(unverified_words(&doubtful));
    vec![turned_on, running, held, unverified]
}

/// Which items no developer vouches for, and why, in a sentence.
fn unverified_words(doubtful: &[&Entry]) -> String {
    let names = |list: &[&&Entry]| and_list(&list.iter().map(|e| e.title.clone()).collect::<Vec<_>>());
    let (unsigned, unnamed): (Vec<&&Entry>, Vec<&&Entry>) = doubtful.iter().partition(|e| e.item.is_unsigned);
    let mut parts = Vec::new();
    match unsigned.len() {
        0 => {}
        1 => parts.push(format!("{} isn't signed", names(&unsigned))),
        _ => parts.push(format!("{} aren't signed", names(&unsigned))),
    }
    match unnamed.len() {
        0 => {}
        1 => parts.push(format!("{}'s signature names no developer or Team ID", names(&unnamed))),
        _ => parts.push(format!("The signatures of {} name no developer or Team ID", names(&unnamed))),
    }
    if parts.is_empty() { "All items are signed by a known developer".into() } else { parts.join(". ") }
}

/// The line that asks for Full Disk Access, without which macOS keeps its list from Loop.
fn access_row(ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let tip = "Open Privacy & Security › Full Disk Access and turn Loop on. If it's already on, remove Loop with the − button and add it again: the switch belongs to an older copy of Loop.";
    kit::allow_row(ui, "bg.access", "Showing the last complete list", "Allow Full Disk Access", tip, action(|_| open_full_disk_access()), x, y, w)
}

// MARK: Cards

/// A card of items: its name and count, the CPU and Memory heads over the figures of those that
/// run, and a row each, the open one opened in place. Folds to its head.
#[allow(clippy::too_many_arguments, reason = "a card is placed by its left, top and width")]
fn section_card(app: &App, ui: &mut Ui, section: Section, list: &[&Entry], cap: f64, now: f64, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store.background;
    let open = !st.collapsed.contains(&section);
    let count = list.len().to_string();
    let key = format!("bg.section.{}", section.title());
    let fold = Some(action(move |app: &mut App| flip(&mut app.store.background.collapsed, section)));
    let any_running = list.iter().any(|e| e.running());
    let heads = |ui: &mut Ui, right: f64, mid: f64| {
        if open && any_running {
            let memory = right - TRAIL;
            aside(ui, text::META, "Memory", memory, mid);
            aside(ui, text::META, "CPU", memory - USAGE_MEMORY_W - COLUMN_GAP, mid);
        }
    };
    let head = Card::plain(section.title()).count(&count).fold(&key, open, fold).control(&heads);
    let open_id = st.open.as_deref();
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        for (i, e) in list.iter().enumerate() {
            let is_open = open_id == Some(e.item.id.as_str());
            // A shut row off the painted part of the page is only stepped over.
            if !is_open && !ui.visible(Rect::new(x - CARD_PAD, cy, w + CARD_PAD * 2.0, ROW)) {
                cy += ROW;
                continue;
            }
            let top = cy;
            let (h, _) = kit::unfold(ui, &format!("bg.row.{}", e.item.id), is_open, x - CARD_PAD, top, w + CARD_PAD * 2.0, |ui, full| {
                let mut hy = top + kit::row(ui, kit::Row { tint: is_open.into(), rule: (i > 0).into(), ..entry_line(e, cap) }, x, top, w);
                switch(ui, e, x + w, top + ROW / 2.0);
                if full {
                    hy += detail(ui, e, now, x, hy, w);
                }
                hy - top
            });
            cy += h;
        }
        cy - y
    })
}

/// An item's row: its icon, its name (in the warning's colour when nobody vouches for it) and the
/// part of its app it is, and what it costs while it runs or else its state. A click opens it in
/// place, its maker first.
fn entry_line<'a>(e: &'a Entry, cap: f64) -> kit::Row<'a> {
    let mut l = kit::Row::new(format!("bg.row.{}", e.item.id), Lead::App(e.icon.as_deref()), &e.title);
    l.name_style = match (e.doubtful, e.on()) {
        (true, _) => text::BODY.ink(role::WARNING),
        (false, true) => text::BODY,
        (false, false) => text::MUTED,
    };
    l.aside = e.helper.clone();
    l.cells = if e.running() { usage_cells(e.cpu() / cap, e.memory(), palette::GRAY_10) } else { vec![Trail::Text(e.state_words().into(), palette::GRAY_9, USAGE_W + COLUMN_GAP)] };
    l.trail = TRAIL;
    l.h = ROW;
    let id = e.item.id.clone();
    l.click = Some(action(move |app: &mut App| {
        let open = &mut app.store.background.open;
        *open = if open.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
    }));
    l.menu = Some(row_menu(e));
    l
}

/// An item's switch, ending at `right` on the row's middle: drawn after the row, so it takes the
/// click. One only System Settings can change opens it.
fn switch(ui: &mut Ui, e: &Entry, right: f64, mid: f64) {
    let click = match e.switch() {
        Switch::Settings => action(|_| open_settings()),
        Switch::LoginItem | Switch::Launchd => switch_action(&e.item, &e.title, e.on()),
    };
    toggle_at_right(ui, &format!("bg.switch.{}", e.item.id), right, mid, e.on(), e.busy.is_none().then_some(click));
    ui.tip(e.switch_tip());
}

/// What an open row adds: its kind, when it last ran or what it used this week, its processes;
/// its label, and where it lives; then its actions. Each line is a strip of facts.
fn detail(ui: &mut Ui, e: &Entry, now: f64, x: f64, y: f64, w: f64) -> f64 {
    let key = format!("bg.detail.{}", e.item.id);
    let mut cy = y;
    cy += kit::facts(ui, &format!("{key}.fact"), &facts(e, now), x, cy, w);
    let label = e.item.label.as_deref().filter(|l| *l != e.title).map(|l| (l.to_string(), String::new()));
    let path = |name: &str, p: Option<&str>| {
        let whole = fmt::abbreviate_home(p?);
        let room = w - write_width(ui, text::META, &format!("{name} "));
        let shown = kit::fitted_path(ui, kit::bold(palette::GRAY_10), &whole, room);
        let tip = if shown == whole { String::new() } else { whole };
        Some((shown, tip))
    };
    let places = [("Label", label), ("Location", path("Location", e.location())), ("Program", path("Program", e.program()))];
    for (name, place) in places {
        if let Some((value, tip)) = place {
            cy += kit::facts(ui, &format!("{key}.{name}"), &[Fact::new(name, value, tip)], x, cy, w);
        }
    }
    cy += actions(ui, e, x, cy, w);
    cy - y
}

/// An open row's facts: who made it, what kind of item it is, then what it used this week or when
/// it last ran, then its processes while it runs.
fn facts(e: &Entry, now: f64) -> Vec<Fact> {
    let (kind, how) = kind_words(e.item.kind);
    let mut facts = vec![Fact::new("Developer", e.maker.clone(), ""), Fact::new("Kind", kind, how)];
    if let Some(u) = e.usage.as_ref().filter(|u| u.cpu_seconds >= 1.0) {
        facts.push(Fact::new("This week", format!("{} CPU", fmt::cpu_time(u.cpu_seconds)), "Processor time used over the last 7 days"));
    } else if let Some(used) = e.item.last_used {
        facts.push(Fact::new("Last ran", fmt::when(used, now), ""));
    }
    if e.running() {
        let pids: Vec<String> = e.procs.iter().map(|p| p.pid.to_string()).collect();
        let shown = if pids.len() > 3 { format!("{} and {} more", pids[..2].join(", "), pids.len() - 2) } else { and_list(&pids) };
        facts.push(Fact::new(if pids.len() == 1 { "PID" } else { "PIDs" }, shown, if pids.len() > 3 { and_list(&pids) } else { String::new() }));
    }
    facts
}

/// The row of an open item's actions, at its right: Show in Finder, Show in Apps while it runs,
/// Remove where it can be removed (a lock on it when macOS will ask for a password), then the menu of the rest.
fn actions(ui: &mut Ui, e: &Entry, x: f64, y: f64, w: f64) -> f64 {
    kit::hairline(ui, x, y, w);
    let h = size::TINY;
    let top = y + (CARD_ROW - h) / 2.0;
    let key = format!("bg.act.{}", e.item.id);
    let more = Rect::new(x + w - h, top, h, h);
    icon_only_button(ui, &format!("{key}.more"), more, "ellipsis", Some(row_menu(e)));
    let mut right = more.x - size::UNIT * 2.0;
    if let Some(removal) = e.removal() {
        let admin = bg::needs_admin(&e.item, true) && removal == Removal::PropertyList;
        let bw = if admin { button_icon_width(ui, "Remove") } else { button_width(ui, "Remove") };
        let click = remove_action(&e.item, &e.title, removal);
        button_icon(ui, &format!("{key}.remove"), Rect::new(right - bw, top, bw, h), admin.then_some("lock.fill"), "Remove", e.busy.is_none(), Some(click));
        if admin {
            ui.tip("macOS will ask for an administrator's password");
        }
        right -= bw + size::UNIT * 2.0;
    }
    if let Some(path) = e.trashable_app() {
        let bw = button_width(ui, "Move to Trash");
        let click = trash_app_action(&e.item, &e.title, path, e.procs.iter().map(|p| p.pid).collect());
        button_icon(ui, &format!("{key}.trash"), Rect::new(right - bw, top, bw, h), None, "Move to Trash", e.busy.is_none(), Some(click));
        right -= bw + size::UNIT * 2.0;
    }
    if let Some(pid) = e.procs.first().map(|p| p.pid) {
        let bw = button_width(ui, "Show in Apps");
        button_icon(ui, &format!("{key}.apps"), Rect::new(right - bw, top, bw, h), None, "Show in Apps", true, Some(action(move |app: &mut App| app.store.reveal_process(pid))));
        right -= bw + size::UNIT * 2.0;
    }
    if let Some(p) = e.location().map(str::to_owned) {
        let bw = button_width(ui, "Show in Finder");
        button_icon(ui, &format!("{key}.finder"), Rect::new(right - bw, top, bw, h), None, "Show in Finder", true, Some(action(move |_| crate::app::reveal_in_finder(&p))));
    }
    CARD_ROW
}

/// Flips an item that is `on` now, as its switch and its menu do.
fn switch_action(item: &BackgroundItem, title: &str, on: bool) -> Action {
    let (item, title) = (item.clone(), title.to_string());
    action(move |app: &mut App| set_on(app, &item, &title, !on))
}

/// Asks to remove an item, as its button and its menu do.
fn remove_action(item: &BackgroundItem, title: &str, removal: Removal) -> Action {
    let (item, title) = (item.clone(), title.to_string());
    action(move |_| confirm_remove(&item, &title, removal))
}

/// Asks to move an app to the Trash, as its button does.
fn trash_app_action(item: &BackgroundItem, title: &str, path: &str, pids: Vec<i32>) -> Action {
    let (item, title, path) = (item.clone(), title.to_string(), path.to_string());
    action(move |_| confirm_trash_app(&item, &title, &path, pids.clone()))
}

/// The row's right-click menu, and its ⋯ button's: everything its controls do, and the places it
/// lives.
fn row_menu(e: &Entry) -> Action {
    let (item, title, on, switch, removal) = (e.item.clone(), e.title.clone(), e.on(), e.switch(), e.removal());
    let first_pid = e.procs.first().map(|p| p.pid);
    let (location, program) = (e.location().map(str::to_owned), e.program().map(str::to_owned));
    let idle = e.busy.is_none();
    action(move |_| {
        let mut entries: Vec<(String, Option<Action>)> = Vec::new();
        if switch != Switch::Settings {
            entries.push((if on { "Turn Off" } else { "Turn On" }.into(), idle.then(|| switch_action(&item, &title, on))));
        }
        if let Some(rm) = removal {
            entries.push(("Remove".into(), idle.then(|| remove_action(&item, &title, rm))));
        }
        if !entries.is_empty() {
            entries.push((String::new(), None));
        }
        if let Some(pid) = first_pid {
            entries.push(("Show in Apps".to_string(), Some(action(move |app: &mut App| app.store.reveal_process(pid)))));
        }
        if let Some(p) = &location {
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

// MARK: Keyboard

/// Up and down open the next or the last row; Escape shuts the open one.
fn key(app: &mut App, code: u16) -> bool {
    let st = &mut app.store.background;
    match code {
        125 | 126 if !st.order.is_empty() => {
            let at = st.open.as_ref().and_then(|o| st.order.iter().position(|x| x == o));
            let next = match (at, code == 125) {
                (Some(i), true) => (i + 1).min(st.order.len() - 1),
                (Some(i), false) => i.saturating_sub(1),
                (None, true) => 0,
                (None, false) => st.order.len() - 1,
            };
            st.open = Some(st.order[next].clone());
            app.refresh();
            true
        }
        53 if st.open.is_some() => {
            st.open = None;
            app.refresh();
            true
        }
        _ => false,
    }
}
