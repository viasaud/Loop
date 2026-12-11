//! The apps that are running, ranked by one thing at a time, in a card for each kind (apps,
//! background apps, macOS), drawn from the shared kit. A row opens in place to show how the app
//! has been doing, its other figures, what can be done about it and its processes.

pub mod fake;
mod model;

pub use model::{AppSection, AppsModel, Selection};

use crate::kit::{Col, self, figure, flip, is_idle, percent_text, Trail, Lead, COLUMNS, COLUMN_GAP, column_title, hairline, CARD_PAD, CARD_ROW, GUTTER, card, Card, plural, page_header};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::{Rect, Slot};
use crate::ui::paint::Align;
use crate::ui::theme::{metrics, palette, role, size, text, Typo};
use crate::ui::widgets::{button, button_width, disclosure, show_more, write};
use crate::control::{self, Target};
use std::collections::{HashMap, HashSet};
use palm_core::format as fmt;
use palm_core::models::{AppGroup, Pid, ProcessSample, ProcessSnapshot, Snapshot};
use palm_core::query::{ProcessQuery, QuerySubject, Scope};
use crate::pages::page::{Group, Page, Read};
use palm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    key,
    reads: &[Read::Developer, Read::AppTraffic],
    fields: &[("apps.search", "Search", crate::app::SearchField::AppsSearch)],
    ..Page::new(PageId::Apps, "Apps", "square.stack.3d.up", Group::Monitor, render)
};

#[derive(Default)]
pub struct AppsState {
    /// The order of the rows while the pointer is over them.
    pub held: Option<Vec<String>>,
    /// The apps on show, top to bottom: what the arrow keys walk.
    pub order: Vec<String>,
    /// Where the open row sits on the page, for bringing it into view.
    pub open_y: Option<(f64, f64)>,
    pub show_all: HashSet<String>,
}


pub fn section_of(a: &AppGroup) -> AppSection {
    if a.is_system {
        AppSection::System
    } else if a.bundle_path.is_some() {
        AppSection::Apps
    } else {
        AppSection::Background
    }
}

fn section_title(s: AppSection) -> &'static str {
    match s {
        AppSection::Apps => "Apps",
        AppSection::Background => "Background",
        AppSection::System => "macOS",
    }
}

fn metric(app: &App) -> AppMetric {
    if COLUMNS.contains(&app.store.apps.metric) { app.store.apps.metric } else { AppMetric::Cpu }
}

/// The app whose row is open: the one selected, or the one holding the selected process.
pub fn open_app(app: &App) -> Option<String> {
    match &app.store.apps.selection {
        Some(Selection::App(id)) => Some(id.clone()),
        Some(Selection::Process(pid)) => app.store.snapshot.processes.apps.iter().find(|a| a.pids.contains(pid)).map(|a| a.id.clone()),
        None => None,
    }
}

/// The listening ports by process, for `port:` filters.
pub fn ports_by_pid(s: &Snapshot) -> HashMap<Pid, Vec<u16>> {
    let mut ports: HashMap<Pid, Vec<u16>> = HashMap::new();
    for p in s.developer.iter().flat_map(|d| &d.ports) {
        ports.entry(p.pid).or_default().push(p.port);
    }
    ports
}

/// What a filter tests an app against: its own figures, and the names, owners and ports of the
/// processes in it (`members`).
pub fn app_subject(a: &AppGroup, members: &[&ProcessSample], ports_by_pid: &HashMap<Pid, Vec<u16>>) -> QuerySubject {
    let mut users: Vec<String> = members.iter().map(|m| m.user.clone()).collect();
    users.sort();
    users.dedup();
    QuerySubject {
        name: a.name.clone(),
        path: a.bundle_path.clone().or_else(|| members.first().map(|m| m.path.clone())).unwrap_or_default(),
        cpu: a.cpu,
        memory: a.memory,
        power: a.power,
        network: a.net_rate(),
        disk: a.disk_rate,
        pids: a.pids.clone(),
        users,
        is_suspended: a.is_suspended,
        ports: a.pids.iter().flat_map(|p| ports_by_pid.get(p).cloned().unwrap_or_default()).collect(),
        is_restricted: a.is_restricted(),
    }
}

/// What a filter tests one process against.
fn process_subject(m: &ProcessSample, ports_by_pid: &HashMap<Pid, Vec<u16>>) -> QuerySubject {
    QuerySubject {
        name: m.name.clone(),
        path: m.path.clone(),
        cpu: m.cpu,
        memory: m.memory,
        power: m.power,
        network: m.net_in_rate + m.net_out_rate,
        disk: m.disk_read_rate + m.disk_write_rate,
        pids: vec![m.pid],
        users: vec![m.user.clone()],
        is_suspended: m.is_suspended,
        ports: ports_by_pid.get(&m.pid).cloned().unwrap_or_default(),
        is_restricted: false,
    }
}

/// How a filter matches an app: not at all, as a whole, or through some of its processes only.
enum Match {
    No,
    Whole,
    Some(Vec<Pid>),
}

/// Whether a filter matches an app, and when it singles out some of its processes, which.
fn match_app(query: &ProcessQuery, a: &AppGroup, members: &[&ProcessSample], ports_by_pid: &HashMap<Pid, Vec<u16>>) -> Match {
    let subject = app_subject(a, members, ports_by_pid);
    let whole = |yes: bool| if yes { Match::Whole } else { Match::No };
    // A search that names one process points at that process.
    if query.matches(&subject, Scope::All) && !query.targets_members() {
        return Match::Whole;
    }
    if !query.has_identity_terms() {
        return Match::No;
    }
    let matching: Vec<Pid> = members.iter().filter(|m| query.matches(&process_subject(m, ports_by_pid), Scope::Identity)).map(|m| m.pid).collect();
    if matching.is_empty() || !query.matches(&subject, Scope::Figures) {
        return whole(query.matches(&subject, Scope::All));
    }
    if matching.len() < members.len() { Match::Some(matching) } else { Match::Whole }
}

struct Listing<'a> {
    sections: Vec<(AppSection, Vec<&'a AppGroup>, bool)>,
    order: Vec<String>,
    partial: HashMap<String, Vec<Pid>>,
    unrecognised: Vec<String>,
    filtering: bool,
}

/// The rows to show, in order, by section. `procs` is the snapshot's process list, shared, so the
/// rows can point into it rather than copy every app.
fn listing<'a>(app: &App, procs: &'a ProcessSnapshot, held: Option<&Vec<String>>) -> Listing<'a> {
    let st = &app.store;
    let s = &st.snapshot;
    let by_pid: HashMap<Pid, &ProcessSample> = procs.processes.iter().map(|p| (p.pid, p)).collect();
    let query = ProcessQuery::new(&st.apps.search);
    let ports_by_pid = if query.is_empty() { HashMap::new() } else { ports_by_pid(s) };
    let mut partial = HashMap::new();
    let filtered: Vec<&AppGroup> = procs
        .apps
        .iter()
        .filter(|a| {
            if query.is_empty() {
                return true;
            }
            let members: Vec<&ProcessSample> = a.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
            match match_app(&query, a, &members, &ports_by_pid) {
                Match::No => false,
                Match::Whole => true,
                Match::Some(pids) => {
                    partial.insert(a.id.clone(), pids);
                    true
                }
            }
        })
        .collect();
    let m = metric(app);
    let by_name = st.apps.by_name;
    // Each row's keys worked out once, not in every comparison: a name lowercased, and the
    // column's full scale (for some columns, the busiest app of all), found again per
    // comparison, made sorting most of the cost of laying out the page.
    let scale = crate::kit::full(m, s);
    let mut keyed: Vec<(f64, f64, String, &AppGroup)> = filtered
        .into_iter()
        .map(|a| {
            let (rank, cpu) = if by_name { (0.0, 0.0) } else { (crate::kit::rank(a, m, scale), (a.cpu * 10.0).round()) };
            (rank, cpu, a.name.to_lowercase(), a)
        })
        .collect();
    keyed.sort_by(|l, r| r.0.total_cmp(&l.0).then(r.1.total_cmp(&l.1)).then_with(|| l.2.cmp(&r.2)).then_with(|| l.3.id.cmp(&r.3.id)));
    let mut sorted: Vec<&AppGroup> = keyed.into_iter().map(|(_, _, _, a)| a).collect();
    if let Some(order) = held {
        // The order from when the pointer arrived; anything new since goes after it.
        let place: HashMap<&String, usize> = order.iter().enumerate().map(|(i, k)| (k, i)).collect();
        let (mut known, new): (Vec<&AppGroup>, Vec<&AppGroup>) = sorted.into_iter().partition(|a| place.contains_key(&a.id));
        known.sort_by_key(|a| place[&a.id]);
        known.extend(new);
        sorted = known;
    }
    let mut out = Listing { sections: Vec::new(), order: Vec::new(), partial, unrecognised: query.unrecognised.clone(), filtering: !query.is_empty() };
    for kind in [AppSection::Apps, AppSection::Background, AppSection::System] {
        let apps: Vec<&AppGroup> = sorted.iter().copied().filter(|a| section_of(a) == kind).collect();
        if apps.is_empty() {
            continue;
        }
        let open = !query.is_empty() || !st.apps.collapsed.contains(&kind);
        if open {
            out.order.extend(apps.iter().map(|a| a.id.clone()));
        }
        out.sections.push((kind, apps, open));
    }
    out
}

/// Carries out a request to show a row, on the measuring pass: clears what could hide it and
/// opens its section. Then forgets the open process lists of apps down to one process.
fn settle_requests(app: &mut App, ui: &Ui) {
    if app.store.apps.requests.reveal && ui.dry() {
        app.store.apps.requests.reveal = false;
        set_search(app, String::new());
        app.page_state.apps.held = None;
        // Where the open row was on an earlier visit says nothing of where it is now: wait for
        // this pass to place it before scrolling.
        app.page_state.apps.open_y = None;
        let target = open_app(app).and_then(|i| app.store.app(&i).cloned());
        if let Some(t) = target {
            app.store.apps.collapsed.remove(&section_of(&t));
            if matches!(app.store.apps.selection, Some(Selection::Process(_))) && t.process_count() > 1 {
                app.store.apps.expanded.insert(t.id);
            }
        }
        app.store.apps.requests.scroll = true;
    }
    // An app that is down to one process has no list of them left to show.
    let single: Vec<String> = app.store.apps.expanded.iter().filter(|id| app.store.app(id).is_some_and(|a| a.process_count() <= 1)).cloned().collect();
    for s in single {
        app.store.apps.expanded.remove(&s);
    }
}

/// Holds the order of the rows while the pointer is over them (from `list_top` down), so a row
/// doesn't move out from under it; lets it go as the pointer leaves.
fn hold_order(app: &mut App, ui: &Ui, list_top: f64, x: f64, w: f64) {
    let hovering = ui.mouse.is_some_and(|m| m.y >= list_top && m.x >= x - 10.0 && m.x <= x + w + 10.0);
    if ui.dry() && hovering {
        return;
    }
    let state = &mut app.page_state.apps;
    if !hovering {
        state.held = None;
    } else if state.held.is_none() && !state.order.is_empty() {
        state.held = Some(state.order.clone());
    }
}

pub fn render(app: &mut App, ui: &mut Ui, at @ Slot { x, y, w }: Slot) -> f64 {
    settle_requests(app, ui);
    fake::apply(app);
    // The rows start under the title and the first card's head. The heads are not part of the
    // list: a click on a column name re-sorts at once.
    let list_top = y + metrics::HEADER_H + GUTTER + CARD_ROW;
    hold_order(app, ui, list_top, x, w);
    let held = app.page_state.apps.held.clone();
    let mut procs = app.store.snapshot.processes.clone();
    fake::dress(&mut procs);
    let l = listing(app, &procs, held.as_ref());
    app.page_state.apps.order = l.order.clone();
    let app = &*app;
    let st = &app.store;

    let unread = l.unrecognised.clone();
    let mut col = Col::new(at);
    col.add(page_header(ui, PAGE.title, at, |ui, right, ty| {
        let fw = kit::FILTER_W;
        super::request_field(ui, "apps.search", Rect::new(right - fw, ty, fw, size::SMALL));
        if !unread.is_empty() {
            let words = format!("{}: {}", if unread.len() == 1 { "Unknown term" } else { "Unknown terms" }, unread.join(", "));
            let room = (right - fw - 12.0 - x - 120.0).max(0.0);
            write(ui, kit::fitted(ui, text::META.ink(role::WARNING), &words, room), &words, Rect::new(right - fw - 12.0 - room, ty, room, size::SMALL), Align::Right);
        }
    }));

    let open_y = std::cell::Cell::new(None);
    if l.sections.is_empty() {
        col.add(if l.filtering {
            let words = format!("No apps match “{}”", st.apps.search);
            kit::nothing(ui, "apps.clear", &words, Some(("Clear Search", action(|app: &mut App| set_search(app, String::new())))), col.at())
        } else {
            kit::nothing(ui, "apps.wait", "Measuring", None, col.at())
        });
    }
    let by_pid: HashMap<Pid, &ProcessSample> = st.snapshot.processes.processes.iter().map(|p| (p.pid, p)).collect();
    for (kind, apps, open) in &l.sections {
        col.add(section_card(app, ui, &l, &by_pid, *kind, apps, *open, &open_y, col.at()));
    }
    if st.apps.show_filter_help {
        filter_help(ui, x + w - 440.0, y + 40.0, x, w);
    }
    // Where the open row ended up, for scrolling it into view once the page is laid out.
    if let Some(o) = open_y.get().filter(|_| !ui.dry()) {
        crate::app::post(move |app| {
            app.page_state.apps.open_y = Some(o);
            if app.store.apps.requests.scroll {
                app.layout();
            }
        });
    }
    col.height()
}

/// The column names over a section's figures: a click sorts by that column, and on the column
/// sorted by, by name.
fn heads(app: &App, cols: &[AppMetric], x: f64, w: f64) -> Vec<kit::Head<'static>> {
    let sorted = (!app.store.apps.by_name).then(|| metric(app));
    cols.iter()
        .zip(kit::column_rights(x, w, cols.len()))
        .map(|(c, right)| {
            let (c, on) = (*c, sorted == Some(*c));
            let click = action(move |app: &mut App| {
                app.store.apps.by_name = on;
                app.store.apps.metric = c;
                // The order held for the pointer goes, and none is held until the list is laid out anew.
                app.page_state.apps.held = None;
                app.page_state.apps.order.clear();
            });
            kit::Head { name: column_title(c), right, sorted: on, click, tip: on.then(|| "Sort by name".to_string()) }
        })
        .collect()
}

/// A section of the list in its card: its name and count over its column names, and its rows,
/// the open one opened in place. Folds while the search is empty.
fn section_card(app: &App, ui: &mut Ui, l: &Listing, by_pid: &HashMap<Pid, &ProcessSample>, kind: AppSection, apps: &[&AppGroup], open: bool, open_y: &std::cell::Cell<Option<(f64, f64)>>, at @ Slot { x, w, .. }: Slot) -> f64 {
    let count = apps.len().to_string();
    let fold = (!l.filtering).then(|| action(move |app: &mut App| flip(&mut app.store.apps.collapsed, kind)));
    let title = section_title(kind);
    let key = format!("apps.section.{title}");
    let (ix, iw) = (x + CARD_PAD, w - CARD_PAD * 2.0);
    let cols = kit::fitting_columns((!app.store.apps.by_name).then(|| metric(app)), iw);
    let cols = &cols[..];
    let control = |ui: &mut Ui, _right: f64, mid: f64| {
        if open {
            kit::column_heads(ui, &format!("{key}.sort"), heads(app, cols, ix, iw), mid);
        }
    };
    let head = Card::plain(title).count(&count).fold(&key, open, fold).control(&control);
    let open_id = open_app(app);
    card(ui, &head, at, 0.0, |ui, at @ Slot { x, w, .. }| {
        let mut col = Col::tight(at);
        for (i, a) in apps.iter().enumerate() {
            let is_open = open_id.as_deref() == Some(a.id.as_str());
            // A shut row off the painted part of the page is only stepped over.
            if !is_open && !ui.visible(Rect::new(x - CARD_PAD, col.at().y, w + CARD_PAD * 2.0, CARD_ROW)) {
                col.add(CARD_ROW);
                continue;
            }
            let matches: Vec<&ProcessSample> = l.partial.get(&a.id).map(|p| p.iter().filter_map(|x| by_pid.get(x).copied()).collect()).unwrap_or_default();
            let top = col.at().y;
            let h = kit::opening_row(ui, &format!("apps.row.{}", a.id), is_open, || kit::Row { tint: is_open.into(), rule: (i > 0).into(), ..app_line(app, a, cols, &matches) }, |ui, at| detail(app, ui, a, cols, by_pid, at), Slot::new(x, top, w));
            if is_open {
                open_y.set(Some((top, h)));
            }
            col.add(h);
        }
        col.height()
    })
}

/// An app's row: its icon, name, any badge and what it matches, and its figures.
fn app_line<'a>(app: &App, a: &'a AppGroup, cols: &[AppMetric], matches: &[&ProcessSample]) -> kit::Row<'a> {
    let aid = a.id.clone();
    let mut l = kit::Row::new(format!("apps.row.{}", a.id), Lead::App(a.bundle_path.as_deref()), &a.name);
    l.click = Some(action(move |app: &mut App| {
        app.store.apps.selection = if open_app(app).as_deref() == Some(aid.as_str()) { None } else { Some(Selection::App(aid.clone())) };
    }));
    let menu_id = a.id.clone();
    l.menu = Some(action(move |app: &mut App| {
        if let Some(a) = app.store.app(&menu_id) {
            control::menu(Target::app(&app.store, a), true);
        }
    }));
    l.badge = a.is_suspended.then_some("Suspended");
    l.note = matches_note(&matches.iter().map(|m| (short_name(&m.name, &a.name), m.pid)).collect::<Vec<_>>());
    l.cells = cols.iter().map(|c| Trail::Figure(figure(a, *c, &app.store.snapshot))).collect();
    l
}

/// "Matches Helper (812), Renderer (813) and 3 more": the processes a search singles out.
fn matches_note(matches: &[(&str, Pid)]) -> Option<String> {
    if matches.is_empty() {
        return None;
    }
    let named: Vec<String> = matches.iter().take(2).map(|(name, pid)| format!("{name} ({pid})")).collect();
    Some(match matches.len() {
        1 => format!("Matches {}", named[0]),
        2 => format!("Matches {} and {}", named[0], named[1]),
        n => format!("Matches {}, {} and {} more", named[0], named[1], n - 2),
    })
}

/// What an open row adds: under its name, the app's other figures; under each of its figures,
/// how that figure has moved; then its actions, and its processes on request. All that is the
/// app's sits in from its icon, where its name does.
fn detail(app: &App, ui: &mut Ui, a: &AppGroup, cols: &[AppMetric], by_pid: &HashMap<Pid, &ProcessSample>, at @ Slot { x, w, .. }: Slot) -> f64 {
    let st = &app.store;
    let s = &st.snapshot;
    let trail = st.trail(&a.id);
    let (nx, nw) = indented(x, w);
    let cols_x = kit::figures_x(x, w, cols.len());
    let mut col = Col::tight(at);
    hairline(ui, col.at());
    let items: Vec<kit::Trend> = cols
        .iter()
        .map(|&m| {
            let (values, min_span, full): (Vec<f64>, f64, f64) = match m {
                AppMetric::Cpu => (trail.iter().map(|t| s.cpu.share(t.cpu)).collect(), 2.0, 100.0),
                AppMetric::Gpu => (trail.iter().map(|t| t.gpu).collect(), 2.0, 100.0),
                AppMetric::Memory | AppMetric::Disk | AppMetric::Network => (trail.iter().map(|t| t.memory).collect(), 64.0 * 1024.0 * 1024.0, s.memory.total.max(1) as f64),
            };
            kit::Trend { label: column_title(m).into(), values, hue: crate::ui::theme::HEALTHY_HUE.main, full, min_span }
        })
        .collect();
    let band = kit::fact_grid(ui, &format!("apps.fact.{}", a.id), &facts(a, s.date), Slot::new(nx, col.at().y, cols_x - COLUMN_GAP - nx), kit::TRENDS_H);
    kit::trends(ui, &format!("apps.trend.{}", a.id), &items, cols_x, col.at().y, band);
    col.add(band);
    col.add(actions(app, ui, a, col.at()));
    if a.process_count() > 1 && st.apps.expanded.contains(&a.id) {
        col.add(process_list(app, ui, a, cols, by_pid, Slot::new(nx, col.at().y, nw)));
    }
    col.height()
}

/// Where what belongs to a row starts and how wide it runs: in from the row's icon, to its edge.
fn indented(x: f64, w: f64) -> (f64, f64) {
    let inset = Lead::App(None).name_inset();
    (x + inset, w - inset)
}

/// An app's memory, power, disk and network figures, and how long it has run.
fn facts(a: &AppGroup, now: f64) -> Vec<crate::kit::Fact> {
    let unread = "Not shown for processes Palm isn't allowed to read.";
    let guarded = |v: String| if a.is_restricted() { "—".to_string() } else { v };
    vec![
        crate::kit::Fact::new("Memory", fmt::bytes(a.memory), ""),
        crate::kit::Fact::new("Power", guarded(fmt::power(a.power)), format!("As macOS measures it. {unread}")),
        crate::kit::Fact::new("Disk", guarded(fmt::rate(a.disk_rate)), format!("Read from and written to disk per second. {unread}")),
        crate::kit::Fact::new("Network", fmt::net_rate(a.net_rate()), "Received and sent over the network per second"),
        crate::kit::Fact::new("Running", fmt::duration(now - a.start_time), format!("Started at {}", fmt::when(a.start_time, now))),
    ]
}

/// The row of an open app's actions: its processes (a list that opens, or the one's number) on
/// the left; Quit, then the menu of everything else, on the right.
fn actions(app: &App, ui: &mut Ui, a: &AppGroup, at @ Slot { x, y, w }: Slot) -> f64 {
    hairline(ui, at);
    let (nx, _) = indented(x, w);
    let sh = size::TINY;
    let top = y + (CARD_ROW - sh) / 2.0;
    if a.process_count() > 1 {
        let open = app.store.apps.expanded.contains(&a.id);
        let aid = a.id.clone();
        let label = plural(a.process_count(), "process");
        disclosure(ui, &format!("apps.procs.{}", a.id), &label, open, nx, y, CARD_ROW, action(move |app: &mut App| toggle_processes(app, &aid)));
    } else {
        let mut l = kit::Row::new(format!("apps.pid.{}", a.id), Lead::Bare, "Process");
        l.name_style = text::MUTED;
        l.aside = Some(a.leader_pid.to_string());
        l.rule = kit::Rule::None;
        kit::row(ui, l, Slot::new(nx, y, w * 0.5));
    }
    let more = Rect::new(x + w - sh, top, sh, sh);
    let ma = a.clone();
    button(ui, &format!("apps.more.{}", a.id), more, Some("ellipsis"), "", Some(action(move |app: &mut App| control::menu(Target::app(&app.store, &ma), false))));
    // Behind macOS's password prompt, with a lock on the button, when the app isn't the person's.
    let (qa, restricted) = (a.clone(), a.is_restricted());
    // Quit that has not worked becomes Force Quit.
    let force = crate::control::quit_overdue(&a.id);
    let quit = action(move |app: &mut App| control::quit(&Target::app(&app.store, &qa), force));
    let label = if force { "Force Quit" } else { "Quit" };
    let lock = restricted.then_some("lock.fill");
    // As wide as the wider label, so Quit turning to Force Quit does not move under the pointer.
    let qw = button_width(ui, lock, label).max(button_width(ui, lock, "Force Quit"));
    button(ui, &format!("apps.quit.{}", a.id), Rect::new(more.x - 6.0 - qw, top, qw, sh), lock, label, Some(quit));
    if restricted {
        let whose = if a.is_system { "Part of macOS" } else { "Belongs to another user" };
        ui.tip(&format!("{whose}. Quitting it requires an administrator's password."));
    }
    CARD_ROW
}

/// The processes shown before "Show all".
const FEW: usize = 8;
const PROC_ROW: f64 = 32.0;

/// An app's processes, their figures under the list's own CPU, GPU and Memory columns.
fn process_list(app: &App, ui: &mut Ui, a: &AppGroup, cols: &[AppMetric], by_pid: &HashMap<Pid, &ProcessSample>, at @ Slot { x, w, .. }: Slot) -> f64 {
    let m = metric(app);
    let rank = |p: &ProcessSample| match m {
        AppMetric::Memory => (p.memory / (100 * 1024)) as f64,
        AppMetric::Gpu => (p.gpu * 100.0).round(),
        AppMetric::Cpu | AppMetric::Disk | AppMetric::Network => (p.cpu * 10.0).round(),
    };
    let mut members: Vec<&ProcessSample> = a.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
    members.sort_by(|l, r| rank(r).total_cmp(&rank(l)).then(l.pid.cmp(&r.pid)));
    let show_all = app.page_state.apps.show_all.contains(&a.id);
    let mut col = Col::tight(at);
    for p in members.iter().take(FEW) {
        col.add(kit::row(ui, process_line(app, a, p, m, cols), col.at()));
    }
    // The rest grow open under the first few, and close again, as an app's details do.
    let rest = members.get(FEW..).unwrap_or_default();
    if !rest.is_empty() {
        let (h, _) = kit::unfold(ui, &format!("apps.procs.rest.{}", a.id), show_all, col.at(), |ui, open| {
            let mut ry = col.at().y;
            if open {
                for p in rest {
                    ry += kit::row(ui, process_line(app, a, p, m, cols), Slot::new(x, ry, w));
                }
            }
            ry - col.at().y
        });
        col.add(h);
    }
    if members.len() > FEW {
        let aid = a.id.clone();
        col.add(4.0);
        col.add(show_more(ui, &format!("apps.procs.all.{}", a.id), members.len(), show_all, x, col.at().y, action(move |app: &mut App| flip(&mut app.page_state.apps.show_all, aid.clone()))));
    }
    col.height() + 8.0
}

/// A process's row under its app: its name, number and any badge, and its figures under the
/// list's own columns, the one ranked by (`m`) brightest.
fn process_line<'a>(app: &App, a: &AppGroup, p: &'a ProcessSample, m: AppMetric, cols: &[AppMetric]) -> kit::Row<'a> {
    let s = &app.store.snapshot;
    let selected = app.store.apps.selection == Some(Selection::Process(p.pid));
    let name = short_name(&p.name, &a.name);
    let mut l = kit::Row::new(format!("apps.proc.{}", p.pid), Lead::Bare, name);
    l.name_style = text::MUTED;
    l.h = PROC_ROW;
    l.rule = kit::Rule::None;
    l.tint = selected.into();
    l.aside = Some(p.pid.to_string());
    l.aside_tip = Some(format!("Process {}", p.pid));
    l.badge = p.is_suspended.then_some("Suspended");
    let (pid, aid) = (p.pid, a.id.clone());
    l.click = Some(action(move |app: &mut App| {
        app.store.apps.selection = if app.store.apps.selection == Some(Selection::Process(pid)) { Some(Selection::App(aid.clone())) } else { Some(Selection::Process(pid)) };
    }));
    let mp = p.clone();
    l.menu = Some(action(move |_app: &mut App| control::menu(Target::Process(mp.clone()), true)));
    let cpu = s.cpu.share(p.cpu);
    let words = [(AppMetric::Cpu, percent_text(cpu), is_idle(cpu)), (AppMetric::Gpu, percent_text(p.gpu), is_idle(p.gpu)), (AppMetric::Memory, percent_text(p.memory as f64 / s.memory.total.max(1) as f64 * 100.0), false)];
    // Its share of memory sits under the app's share; its size is said on hover.
    l.tip = Some(format!("Using {} of memory", fmt::bytes(p.memory)));
    l.cells = kit::under_figures(words.into_iter().filter(|(c, ..)| cols.contains(c)).map(|(c, words, idle)| (words, if idle { palette::GRAY_8 } else if c == m { palette::GRAY_10 } else { palette::GRAY_9 })).collect());
    l.cell_typo = Typo::LABEL_13;
    l
}

/// A helper named after its app is told apart by the rest of its name, so that is what is shown.
fn short_name<'a>(process: &'a str, app: &str) -> &'a str {
    if process.starts_with(app) && process.len() > app.len() {
        let rest = process[app.len()..].trim();
        if !rest.is_empty() {
            return rest;
        }
    }
    process
}

fn toggle_processes(app: &mut App, id: &str) {
    if app.store.apps.expanded.remove(id) {
        // A selected process inside hands the selection back to its app.
        if let Some(Selection::Process(pid)) = app.store.apps.selection && app.store.app(id).is_some_and(|a| a.pids.contains(&pid)) {
            app.store.apps.selection = Some(Selection::App(id.to_string()));
        }
    } else {
        app.store.apps.expanded.insert(id.to_string());
    }
}

/// The search's whole vocabulary, as examples that can be clicked.
fn filter_help(ui: &mut Ui, x: f64, y: f64, page_x: f64, page_w: f64) {
    let rows: [(&[&str], &str); 7] = [
        (&["cpu>10"], "CPU above 10% of one core"),
        (&["mem>1GB"], "Memory above 1 GB"),
        (&["disk>1MB/s", "net>100KB/s"], "Disk or network per second"),
        (&["power>1"], "Power above 1 W"),
        (&["port:3000", "pid:123", "user:root"], "Port, PID or user"),
        (&["is:suspended", "not:suspended"], "Suspended or running"),
        (&["\"two words\""], "Exact name"),
    ];
    let pick = |t: &str| {
        let term = t.to_string();
        action(move |app: &mut App| add_term(app, &term))
    };
    kit::examples(ui, "apps.help", &rows, Slot::new(x, y, 440.0), (page_x, page_w), pick, action(|app: &mut App| app.store.apps.show_filter_help = false));
}

/// Puts `text` in the search, and in its field.
pub fn set_search(app: &mut App, text: String) {
    if let Some(f) = app.fields.get("apps.search") {
        f.setStringValue(&objc2_foundation::NSString::from_str(&text));
    }
    app.store.apps.search = text;
}

/// Adds a term to the search, in place of any term of the same kind already there.
fn add_term(app: &mut App, term: &str) {
    let key: String = term.chars().take_while(|c| *c != '>' && *c != ':').collect::<String>().to_lowercase();
    let mut words = palm_core::query::words(&app.store.apps.search);
    if term.contains('>') || term.contains(':') {
        words.retain(|w| ![">", "<", ":"].iter().any(|s| w.to_lowercase().starts_with(&format!("{key}{s}"))));
    }
    words.push(term.to_string());
    set_search(app, words.join(" "));
    app.store.apps.requests.focus_search = true;
    app.store.apps.show_filter_help = false;
}

// MARK: Keyboard

pub fn key(app: &mut App, code: u16) -> bool {
    let order = app.page_state.apps.order.clone();
    match code {
        125 | 126 => {
            if order.is_empty() {
                return false;
            }
            let offset: i64 = if code == 125 { 1 } else { -1 };
            let index = open_app(app).and_then(|o| order.iter().position(|x| *x == o));
            let next = match index {
                Some(i) => i as i64 + offset,
                None => if offset > 0 { 0 } else { order.len() as i64 - 1 },
            };
            if next < 0 {
                app.store.apps.selection = None;
                app.store.apps.requests.focus_search = true;
                super::place_native(app);
            } else if (next as usize) < order.len() {
                app.store.apps.selection = Some(Selection::App(order[next as usize].clone()));
                app.store.apps.requests.scroll = true;
            }
            app.refresh();
            true
        }
        36 | 76 => {
            if let Some(o) = open_app(app) {
                toggle_processes(app, &o);
                app.refresh();
                return true;
            }
            false
        }
        53 => {
            if app.store.apps.show_filter_help {
                app.store.apps.show_filter_help = false;
            } else if app.store.apps.selection.is_some() {
                app.store.apps.selection = None;
            } else {
                return false;
            }
            app.refresh();
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::{COLUMN_GAP, COLUMN_W};

    /// Every figure column fits beside the apps' names at the window's width, inside the
    /// section's card: about a dozen characters of a name (100 points) are left. A fourth column leaves
    /// none, so a new figure goes in an opened app's rows or the sort menu, or takes a column's
    /// place; never a second, narrow layout of the list.
    #[test]
    fn the_columns_fit_beside_names_at_the_windows_width() {
        let frame = crate::settings::WINDOW_FRAME;
        let w = crate::app::WINDOW_W - crate::app::SIDEBAR_WIDTH - frame - crate::ui::theme::metrics::PAGE_MARGIN * 2.0;
        let names = kit::figures_x(CARD_PAD, w - CARD_PAD * 2.0, COLUMNS.len()) - COLUMN_GAP - CARD_PAD - Lead::App(None).name_inset();
        assert!(names >= 100.0, "{} columns leave {names:.0} points for names at the window's width", COLUMNS.len());
    }

    #[test]
    fn a_search_names_the_processes_it_singles_out() {
        let (a, b, c) = (("Helper", 1), ("Renderer", 2), ("GPU", 3));
        assert_eq!(matches_note(&[]), None);
        assert_eq!(matches_note(&[a]).as_deref(), Some("Matches Helper (1)"));
        assert_eq!(matches_note(&[a, b]).as_deref(), Some("Matches Helper (1) and Renderer (2)"));
        assert_eq!(matches_note(&[a, b, c]).as_deref(), Some("Matches Helper (1), Renderer (2) and 1 more"));
    }

    #[test]
    fn a_helper_is_shown_by_what_follows_its_apps_name() {
        assert_eq!(short_name("Safari Networking", "Safari"), "Networking");
        assert_eq!(short_name("Safari", "Safari"), "Safari");
        assert_eq!(short_name("WebKit", "Safari"), "WebKit");
    }

    #[test]
    fn words_under_figures_line_up_with_the_figures_columns() {
        let cells = kit::under_figures(vec![("1%".into(), palette::GRAY_10), ("2%".into(), palette::GRAY_10)]);
        let width = |t: &Trail| match t {
            Trail::Text(_, _, w) => *w,
            Trail::Figure(_) | Trail::Split(..) | Trail::Value(..) | Trail::Switch(..) | Trail::Spread(_) => 0.0,
        };
        let total = cells.iter().map(width).sum::<f64>() + COLUMN_GAP * (cells.len() - 1) as f64;
        assert!((total - (2.0 * COLUMN_W + COLUMN_GAP)).abs() < 0.01);
    }
}
