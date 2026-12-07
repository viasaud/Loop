//! The apps that are running, ranked by one thing at a time. A row opens in place to show how the
//! app has been doing and what can be done about it.

pub(super) mod control;

use control::Target;
use super::common::{app_icon, draw_cells, figure, figures_x, flip, is_idle, metric_heads, percent_text, tip_if_cut, Cell, COLUMNS, COLUMN_GAP, COLUMN_W};
use super::text::plural;
use crate::app::App;
use crate::store::{AppMetric, AppSection, Selection};
use crate::ui::chart::step_chart;
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::Rect;
use crate::ui::motion;
use crate::ui::paint::{centred_baseline, line_height, Align, Truncate};
use crate::ui::theme::{palette, material, metrics, role, size, HEALTHY_HUE, Typo};
use crate::ui::widgets::{
    badge, badge_width, button, button_icon, button_icon_width, button_width, card_surface, disclosure, empty_state, icon_only_button,
    page_header, popover_surface, row_button, rule, show_more, tag, Tone,
};
use std::collections::{HashMap, HashSet};
use velm_core::format as fmt;
use velm_core::models::{AppGroup, Pid, ProcessSample, ProcessSnapshot, Snapshot};
use velm_core::query::{ProcessQuery, QuerySubject};

#[derive(Default)]
pub struct AppsState {
    /// The order of the rows while the pointer is over them.
    pub held: Option<Vec<String>>,
    /// The apps on show, top to bottom: what the arrow keys walk.
    pub order: Vec<String>,
    /// Where the open row sits on the page, for bringing it into view.
    pub open_y: Option<(f64, f64)>,
    pub show_all: HashSet<String>,
    /// What Quit was pressed on, by app id or process number.
    pub asked: HashMap<String, control::Asked>,
}

const INSET: f64 = 10.0;
const ICON: f64 = 24.0;
const ICON_GAP: f64 = 12.0;
const NAME_COLUMN: f64 = INSET + ICON + ICON_GAP;
const ROW_H: f64 = 44.0;
/// A process's row, in an opened app.
const PROC_ROW: f64 = 28.0;
/// A process's number.
const PID: Typo = Typo::LABEL_12;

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
    if COLUMNS.contains(&app.store.apps_metric) { app.store.apps_metric } else { AppMetric::Cpu }
}

/// The app whose row is open: the one selected, or the one holding the selected process.
pub fn open_app(app: &App) -> Option<String> {
    match &app.store.selection {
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
    if query.matches(&subject, false, false) && !query.targets_members() {
        return Match::Whole;
    }
    if !query.has_identity_terms() {
        return Match::No;
    }
    let matching: Vec<Pid> = members.iter().filter(|m| query.matches(&process_subject(m, ports_by_pid), true, false)).map(|m| m.pid).collect();
    if matching.is_empty() || !query.matches(&subject, false, true) {
        return whole(query.matches(&subject, false, false));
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
    let query = ProcessQuery::new(&st.search);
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
    let by_name = st.apps_by_name;
    // Each row's keys worked out once, not in every comparison: a name lowercased, and the
    // column's full scale (for some columns, the busiest app of all), found again per
    // comparison, made sorting most of the cost of laying out the page.
    let scale = super::common::full(m, s);
    let mut keyed: Vec<(f64, f64, String, &AppGroup)> = filtered
        .into_iter()
        .map(|a| {
            let (rank, cpu) = if by_name { (0.0, 0.0) } else { (super::common::rank(a, m, scale), (a.cpu * 10.0).round()) };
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
        let open = !query.is_empty() || !st.apps_collapsed.contains(&kind);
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
    if app.store.apps_requests.reveal && ui.dry() {
        app.store.apps_requests.reveal = false;
        set_search(app, String::new());
        app.page_state.apps.held = None;
        // Where the open row was on an earlier visit says nothing of where it is now: wait for
        // this pass to place it before scrolling.
        app.page_state.apps.open_y = None;
        let target = open_app(app).and_then(|i| app.store.app(&i).cloned());
        if let Some(t) = target {
            app.store.apps_collapsed.remove(&section_of(&t));
            if matches!(app.store.selection, Some(Selection::Process(_))) && t.process_count() > 1 {
                app.store.apps_expanded.insert(t.id);
            }
        }
        app.store.apps_requests.scroll = true;
    }
    // An app that is down to one process has no list of them left to show.
    let single: Vec<String> = app.store.snapshot.processes.apps.iter().filter(|a| a.process_count() <= 1).map(|a| a.id.clone()).collect();
    for s in single {
        app.store.apps_expanded.remove(&s);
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
    } else if state.held.is_none() {
        state.held = Some(state.order.clone());
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    settle_requests(app, ui);
    // The rows start under the title, the column names and their rule. The column names are not
    // part of the list: the order holds still only while the pointer is over the rows themselves,
    // so a click on a column name re-sorts at once.
    let list_top = y + metrics::HEADER_H + super::common::TABLE_HEAD_H;
    hold_order(app, ui, list_top, x, w);
    let held = app.page_state.apps.held.clone();
    let procs = app.store.snapshot.processes.clone();
    let l = listing(app, &procs, held.as_ref());
    app.page_state.apps.order = l.order.clone();
    let app = &*app;
    let st = &app.store;

    let mut cy = y;
    let unread = l.unrecognised.clone();
    cy += page_header(ui, "Apps", x, y, w, |ui, right, ty| {
        let fw = 180.0;
        super::request_field(ui, "apps.search", Rect::new(right - fw, ty, fw, size::SMALL));
        if !unread.is_empty() {
            let text = format!("{}: {}", if unread.len() == 1 { "Unknown term" } else { "Unknown terms" }, unread.join(", "));
            // Right-aligned to the field's gap, centred on the field like the title beside it.
            let note = Rect::new(x, ty, (right - fw - 12.0 - x).max(0.0), size::SMALL);
            ui.p.text_in(&text, Typo::LABEL_13, role::WARNING, note, Align::Right, Truncate::Tail);
        }
    });

    // Every column's name, over the column. Clicking one sorts the list by it.
    let m = metric(app);
    let lx = x - 10.0;
    let lw = w + 20.0;
    let cols_x = figures_x(x, w, COLUMNS.len());
    let by_name = action(|app: &mut App| {
        app.store.apps_by_name = true;
        // A new order is asked for: drop the one held for the pointer.
        app.page_state.apps.held = None;
    });
    let sorted = (!st.apps_by_name).then_some(m);
    cy += metric_heads(ui, "apps.sort", lx + NAME_COLUMN, Some((st.apps_by_name, by_name)), sorted, |c| {
        action(move |app: &mut App| {
            app.store.apps_by_name = false;
            app.store.apps_metric = c;
            app.page_state.apps.held = None;
        })
    }, x, cy, w);
    debug_assert!(ui.dry() || (cy - list_top).abs() < 0.5, "the list starts where the hover zone does");

    let (h, open_y) = sections(app, ui, &l, lx, cy, lw, cols_x);
    cy += h;
    if l.order.is_empty() && l.filtering {
        cy += 60.0;
        let msg = format!("No apps match “{}”", st.search);
        cy += empty_state(ui, "apps.showall", &msg, "Try a broader search, or clear it to see every app.", Some(("Clear search", action(|app: &mut App| set_search(app, String::new())))), x, cy, w);
    }
    if st.show_filter_help {
        filter_help(ui, x + w - 420.0, y + 40.0, x, w);
    }
    // Where the open row ended up, for scrolling it into view once the page is laid out.
    if let Some(o) = open_y.filter(|_| !ui.dry()) {
        crate::app::post(move |app| {
            app.page_state.apps.open_y = Some(o);
            if app.store.apps_requests.scroll {
                app.layout();
            }
        });
    }
    cy - y
}

/// Each section of the list: its foldable head (unless it is the only one, or the plain list of
/// apps), then its rows, the open one set apart. Returns the height, and where the open row is
/// and how tall.
fn sections(app: &App, ui: &mut Ui, l: &Listing, lx: f64, y: f64, lw: f64, cols_x: f64) -> (f64, Option<(f64, f64)>) {
    let open = open_app(app);
    let by_pid: HashMap<Pid, &ProcessSample> = app.store.snapshot.processes.processes.iter().map(|p| (p.pid, p)).collect();
    let mut open_y = None;
    let mut cy = y;
    for (si, (kind, apps, is_open)) in l.sections.iter().enumerate() {
        if *kind != AppSection::Apps || (l.sections.len() > 1 && l.filtering) {
            if si > 0 {
                cy += 14.0;
            }
            let can_fold = !l.filtering;
            let k = *kind;
            let count = apps.len().to_string();
            let fold = can_fold.then(|| action(move |app: &mut App| flip(&mut app.store.apps_collapsed, k)));
            let title = section_title(*kind);
            disclosure(ui, &format!("apps.section.{title}"), title, Some(&count), *is_open, lx + 10.0, cy, 30.0, fold);
            cy += 30.0;
        }
        if !is_open {
            continue;
        }
        for a in apps {
            let is_row_open = open.as_deref() == Some(a.id.as_str());
            // How far open the row is, as it opens or closes: the rows under it make room as it
            // goes, and an open row stands 6 points clear of its neighbours, a closed one 2.
            let opened = ui.glide(motion::key(id(&format!("apps.row.{}", a.id)), "open"), if is_row_open { 1.0 } else { 0.0 }, motion::OPEN);
            cy += 6.0 * opened;
            // A closed row off the painted part of the page is only stepped over.
            let room = Rect::new(lx, cy - 4.0, lw, ROW_H + 8.0);
            if opened == 0.0 && !is_row_open && !ui.visible(room) {
                cy += ROW_H + 2.0;
                continue;
            }
            let matches: Vec<&ProcessSample> = l.partial.get(&a.id).map(|p| p.iter().filter_map(|x| by_pid.get(x).copied()).collect()).unwrap_or_default();
            let h = app_row(app, ui, a, is_row_open, opened, &matches, &by_pid, lx, cy, lw, cols_x);
            if is_row_open {
                open_y = Some((cy, h));
            }
            cy += h + 2.0 + 4.0 * opened;
        }
    }
    (cy - y, open_y)
}

/// An app's row, `opened` (0 to 1) as far as it is open: its details show as far as that, in a
/// card that grows with them. `is_open` is whether it is the open row, which keeps its card's
/// tint rather than tinting under the pointer.
fn app_row(app: &App, ui: &mut Ui, a: &AppGroup, is_open: bool, opened: f64, matches: &[&ProcessSample], by_pid: &HashMap<Pid, &ProcessSample>, x: f64, y: f64, w: f64, cols_x: f64) -> f64 {
    let draw = |ui: &mut Ui| -> f64 {
        app_header(ui, a, is_open, matches, &app.store.snapshot, x, y, w, cols_x);
        let mut cy = y + ROW_H;
        if opened > 0.0 {
            cy += detail(app, ui, a, by_pid, x + NAME_COLUMN, cy + 2.0, w - NAME_COLUMN - INSET, cols_x) + 2.0 + 14.0;
        }
        cy - y
    };
    let full = ui.measure(draw);
    let h = ROW_H + (full - ROW_H) * opened;
    if !ui.dry() {
        let r = Rect::new(x, y, w, h);
        if opened > 0.0 {
            card_surface(ui, r);
        }
        // Part way open, the details show as far as the card has grown.
        let part = opened < 1.0 && opened > 0.0;
        if part {
            ui.p.save();
            ui.p.clip(r.inset(1.0, 1.0));
        }
        draw(ui);
        if part {
            ui.p.restore();
        }
    }
    h
}

/// An app's row as it shows closed: its icon, name, any badge and what it matches, and its figures.
fn app_header(ui: &mut Ui, a: &AppGroup, is_open: bool, matches: &[&ProcessSample], s: &Snapshot, x: f64, y: f64, w: f64, cols_x: f64) {
    let header = Rect::new(x, y, w, ROW_H);
    let aid = a.id.clone();
    let toggle = action(move |app: &mut App| {
        app.store.selection = if open_app(app).as_deref() == Some(aid.as_str()) { None } else { Some(Selection::App(aid.clone())) };
    });
    // Open, the row is the top of its card, which is tint enough.
    let key = format!("apps.row.{}", a.id);
    if is_open {
        ui.hit(id(&key), header, Some(toggle));
    } else {
        row_button(ui, &key, header, material::BASE_RADIUS, Some(toggle));
    }
    let chip_room = suspended_room(ui, a.is_suspended);
    tip_if_cut(ui, &a.name, Typo::LABEL_14, cols_x - COLUMN_GAP - (x + NAME_COLUMN) - chip_room);
    let menu_app = a.clone();
    ui.menu(action(move |app: &mut App| control::menu(Target::app(&app.store, &menu_app), true)));
    let mid = y + ROW_H / 2.0;
    app_icon(ui, a.bundle_path.as_deref(), x + INSET, mid, ICON);
    let name_x = x + NAME_COLUMN;
    let name_w = cols_x - COLUMN_GAP - name_x;
    let rh = line_height(Typo::LABEL_14);
    let mh = line_height(Typo::LABEL_12);
    let text_top = if matches.is_empty() { mid - rh / 2.0 } else { mid - (rh + 1.0 + mh) / 2.0 };
    let nw = ui.p.text_in(&a.name, Typo::LABEL_14, palette::GRAY_10, Rect::new(name_x, text_top, name_w - chip_room, rh), Align::Left, Truncate::Middle);
    suspended_badge(ui, a.is_suspended, name_x + nw + 8.0, text_top, rh);
    if !matches.is_empty() {
        let mut text = format!("Matches {}", matches.iter().take(2).map(|m| format!("{} ({})", m.name, m.pid)).collect::<Vec<_>>().join(", "));
        if matches.len() > 2 {
            text += &format!(" and {} more", matches.len() - 2);
        }
        ui.p.text_in(&text, Typo::LABEL_12, palette::GRAY_9, Rect::new(name_x, text_top + rh + 1.0, name_w, mh), Align::Left, Truncate::Tail);
    }
    let cells: Vec<Cell> = COLUMNS.iter().map(|c| Cell::Figure(figure(a, *c, s))).collect();
    draw_cells(ui, &cells, cols_x, y, ROW_H, COLUMN_GAP, Typo::LABEL_14);
}

/// What an open row adds: how CPU and memory have moved, the app's other figures, its actions,
/// and its processes on request.
fn detail(app: &App, ui: &mut Ui, a: &AppGroup, by_pid: &HashMap<Pid, &ProcessSample>, x: f64, y: f64, w: f64, cols_x: f64) -> f64 {
    let st = &app.store;
    let s = &st.snapshot;
    let trail = st.trail(&a.id);
    let mut cy = y + 4.0;
    // Three trends side by side.
    let cols = Rect::new(x, cy, w, 60.0).columns(3, 24.0);
    let trends: [(&str, String, Vec<f64>, AppMetric, f64, f64); 3] = [
        ("CPU", percent_text(s.cpu.share(a.cpu)), trail.iter().map(|t| s.cpu.share(t.cpu)).collect(), AppMetric::Cpu, 2.0, 100.0),
        ("GPU", percent_text(a.gpu), trail.iter().map(|t| t.gpu).collect(), AppMetric::Gpu, 2.0, 100.0),
        ("Memory", fmt::bytes(a.memory), trail.iter().map(|t| t.memory).collect(), AppMetric::Memory, 64.0 * 1024.0 * 1024.0, s.memory.total.max(1) as f64),
    ];
    for (i, (title, value, values, metric, min_span, full)) in trends.iter().enumerate() {
        let r = cols[i];
        step_chart(ui, &format!("apps.trend.{}.{title}", a.id), values, value, super::common::hue(*metric).main, *full, *min_span, 60, r);
        // On the chart's label row, centred with the figure the chart sets at its marker.
        ui.p.text_in(title, Typo::LABEL_12, palette::GRAY_9, Rect::new(r.x, r.y, r.w, 20.0), Align::Left, Truncate::Tail);
    }
    cy += 60.0 + 14.0;
    // Tags, then actions.
    let tags = [
        ("powermeter", Some(HEALTHY_HUE.main), "Power in use, as macOS measures it. Not shown for processes Velm isn't allowed to read.".to_string(), if a.is_restricted() { "—".into() } else { fmt::power(a.power) }),
        ("internaldrive", Some(HEALTHY_HUE.main), "Data read from and written to disk per second. Not shown for processes Velm isn't allowed to read.".to_string(), if a.is_restricted() { "—".into() } else { fmt::rate(a.disk_rate) }),
        ("arrow.up.arrow.down", Some(HEALTHY_HUE.main), "Data received and sent over the network per second".to_string(), fmt::net_rate(a.net_rate())),
        ("clock", None, format!("Running since {} · PID {} · {}", fmt::when(a.start_time, s.date), a.leader_pid, plural(a.process_count(), "process")), fmt::duration(s.date - a.start_time)),
    ];
    let mut tx = x;
    for (icon, hue, label, value) in tags.iter() {
        tx += tag(ui, &format!("apps.tag.{}.{icon}", a.id), icon, *hue, value, label, tx, cy) + 6.0;
    }
    let sh = size::TINY;
    let more = Rect::new(x + w - sh, cy, sh, sh);
    let ma = a.clone();
    icon_only_button(ui, &format!("apps.more.{}", a.id), more, "ellipsis", Some(action(move |app: &mut App| control::menu(Target::app(&app.store, &ma), false))));
    // Behind macOS's password prompt, with a lock on the button, when the app isn't the person's.
    let (qa, restricted) = (a.clone(), a.is_restricted());
    // Quit that has not worked becomes Force Quit.
    let force = app.page_state.apps.asked.get(&a.id).is_some_and(control::Asked::overdue);
    let quit = action(move |app: &mut App| control::quit(app, &Target::app(&app.store, &qa), force));
    let label = if force { "Force Quit" } else { "Quit" };
    let lock = restricted.then_some("lock.fill");
    let qw = if restricted { button_icon_width(ui, label) } else { button_width(ui, label) };
    button_icon(ui, &format!("apps.quit.{}", a.id), Rect::new(more.x - 6.0 - qw, cy, qw, sh), lock, label, true, Some(quit));
    if restricted {
        let whose = if a.is_system { "Part of macOS" } else { "Belongs to another user" };
        ui.tip(&format!("{whose}. Quitting it requires an administrator's password."));
    }
    cy += sh;
    if a.process_count() > 1 {
        cy += 14.0;
        cy += process_list(app, ui, a, by_pid, x, cy, w, cols_x);
    }
    cy - y
}

/// An app's processes, their figures under the list's own CPU, GPU and Memory columns.
fn process_list(app: &App, ui: &mut Ui, a: &AppGroup, by_pid: &HashMap<Pid, &ProcessSample>, x: f64, y: f64, w: f64, cols_x: f64) -> f64 {
    let st = &app.store;
    let open = st.apps_expanded.contains(&a.id);
    let mut cy = y;
    let label = format!("{} processes", a.process_count());
    let aid = a.id.clone();
    disclosure(ui, &format!("apps.procs.{}", a.id), &label, None, open, x, cy, 22.0, Some(action(move |app: &mut App| toggle_processes(app, &aid))));
    cy += 22.0;
    if !open {
        return cy - y;
    }
    cy += 6.0;
    let m = metric(app);
    let rank = |p: &ProcessSample| match m {
        AppMetric::Memory => (p.memory / (100 * 1024)) as f64,
        AppMetric::Gpu => (p.gpu * 100.0).round(),
        _ => (p.cpu * 10.0).round(),
    };
    let mut members: Vec<&ProcessSample> = a.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
    members.sort_by(|l, r| rank(r).total_cmp(&rank(l)).then(l.pid.cmp(&r.pid)));
    let show_all = app.page_state.apps.show_all.contains(&a.id);
    let limit = if show_all { members.len() } else { 8 };
    for p in members.iter().take(limit) {
        process_row(app, ui, a, p, m, x, cy, w, cols_x);
        cy += PROC_ROW;
    }
    if members.len() > 8 {
        cy += 8.0;
        let aid = a.id.clone();
        cy += show_more(ui, &format!("apps.procs.all.{}", a.id), members.len(), show_all, x, cy, action(move |app: &mut App| flip(&mut app.page_state.apps.show_all, aid.clone())));
    }
    cy - y
}

/// A process's row under its app: its name, number and any badge, and its figures under the
/// list's own CPU, GPU and Memory columns. `m` is the column the list is ranked by.
fn process_row(app: &App, ui: &mut Ui, a: &AppGroup, p: &ProcessSample, m: AppMetric, x: f64, cy: f64, w: f64, cols_x: f64) {
    let st = &app.store;
    let s = &st.snapshot;
    let selected = st.selection == Some(Selection::Process(p.pid));
    let r = Rect::new(x - 8.0, cy, w + 16.0, PROC_ROW);
    let (pid, aid) = (p.pid, a.id.clone());
    row_button(ui, &format!("apps.proc.{}", p.pid), r, material::BASE_RADIUS, Some(action(move |app: &mut App| {
        app.store.selection = if app.store.selection == Some(Selection::Process(pid)) { Some(Selection::App(aid.clone())) } else { Some(Selection::Process(pid)) };
    })));
    // Over the pointer's tint: a selected row stays selected under it.
    if selected {
        ui.p.fill_round(r, material::BASE_RADIUS, palette::GRAY_3);
    }
    // The name, its number and any badge share the room left of the figures.
    let name = short_name(p, a);
    let pid = p.pid.to_string();
    let chip_room = suspended_room(ui, p.is_suspended);
    let room = (cols_x - COLUMN_GAP - x - ui.p.text_width(&pid, PID) - 8.0 - chip_room).max(40.0);
    // The row shows a helper by what follows its app's name: the tooltip gives the whole of it.
    if name != p.name {
        ui.tip(&p.name);
    } else {
        tip_if_cut(ui, &p.name, Typo::LABEL_13, room);
    }
    let mp = (*p).clone();
    ui.menu(action(move |_app: &mut App| control::menu(Target::Process(mp.clone()), true)));
    let mut nx = x;
    let row = Rect::new(nx, cy, room, PROC_ROW);
    nx += ui.p.text_in(&name, Typo::LABEL_13, palette::GRAY_10, row, Align::Left, Truncate::Tail) + 8.0;
    // The number reads on from the name, so it sits on the name's baseline.
    let pw = ui.p.text_width(&pid, PID);
    ui.p.text_at_baseline(&pid, PID, palette::GRAY_9, Rect::new(nx, cy, pw + 1.0, PROC_ROW), centred_baseline(row, Typo::LABEL_13), Align::Left, Truncate::Tail);
    nx += pw + 8.0;
    suspended_badge(ui, p.is_suspended, nx, cy, PROC_ROW);
    let cpu = s.cpu.share(p.cpu);
    let cells: Vec<Cell> = [
        (AppMetric::Cpu, percent_text(cpu), is_idle(cpu)),
        (AppMetric::Gpu, percent_text(p.gpu), is_idle(p.gpu)),
        (AppMetric::Memory, fmt::bytes(p.memory), false),
    ]
    .into_iter()
    .map(|(c, text, idle)| Cell::Text(text, if idle { palette::GRAY_8 } else if c == m { palette::GRAY_10 } else { palette::GRAY_9 }, COLUMN_W))
    .collect();
    draw_cells(ui, &cells, cols_x, cy, PROC_ROW, COLUMN_GAP, Typo::LABEL_13);
}

/// The room a "Suspended" badge takes beside a name: none for a process that runs.
fn suspended_room(ui: &Ui, suspended: bool) -> f64 {
    if suspended { badge_width(ui, "Suspended") + 8.0 } else { 0.0 }
}

/// The "Suspended" badge at `x`, centred on the line `h` tall at `top`.
fn suspended_badge(ui: &mut Ui, suspended: bool, x: f64, top: f64, h: f64) {
    if suspended {
        badge(ui, "Suspended", Tone::Warning, x, top + (h - size::TINY) / 2.0);
    }
}

/// A helper named after its app is told apart by the rest of its name, so that is what is shown.
fn short_name(p: &ProcessSample, a: &AppGroup) -> String {
    if p.name.starts_with(&a.name) && p.name.len() > a.name.len() {
        let rest = p.name[a.name.len()..].trim();
        if !rest.is_empty() {
            return rest.to_string();
        }
    }
    p.name.clone()
}

fn toggle_processes(app: &mut App, id: &str) {
    if app.store.apps_expanded.remove(id) {
        // A selected process inside hands the selection back to its app.
        if let Some(Selection::Process(pid)) = app.store.selection && app.store.app(id).is_some_and(|a| a.pids.contains(&pid)) {
            app.store.selection = Some(Selection::App(id.to_string()));
        }
    } else {
        app.store.apps_expanded.insert(id.to_string());
    }
}

/// The search's whole vocabulary, as examples that can be clicked.
fn filter_help(ui: &mut Ui, x: f64, y: f64, page_x: f64, page_w: f64) {
    let rows: [(&[&str], &str); 7] = [
        (&["cpu>10"], "CPU above 10% of one core"),
        (&["mem>1GB"], "Memory above 1 GB"),
        (&["disk>1MB/s", "net>100KB/s"], "Disk or network activity per second"),
        (&["power>1"], "Power above 1 W"),
        (&["port:3000", "pid:123", "user:root"], "Port, PID or user"),
        (&["is:suspended", "not:suspended"], "Suspended or running"),
        (&["\"two words\""], "Exact name"),
    ];
    let w = 420.0;
    let row_h = 24.0;
    let note_h = line_height(Typo::COPY_13);
    let h = 12.0 + rows.len() as f64 * (row_h + 8.0) - 8.0 + 8.0 + 1.0 + 8.0 + note_h + 12.0;
    // A click anywhere else closes it.
    ui.hit(id("apps.help.outside"), Rect::new(page_x - 30.0, -10000.0, page_w + 60.0, 30000.0), Some(action(|app: &mut App| app.store.show_filter_help = false)));
    let r = Rect::new(x, y, w, h);
    popover_surface(ui, r);
    ui.hit(id("apps.help.card"), r, Some(action(|_| {})));
    let mut cy = y + 12.0;
    for (examples, words) in rows {
        let mut bx = x + 12.0;
        for e in examples {
            let bw = button_width(ui, e);
            let term = e.to_string();
            button(ui, &format!("apps.help.{e}"), Rect::new(bx, cy, bw, row_h), e, true, Some(action(move |app: &mut App| add_term(app, &term))));
            bx += bw + 6.0;
        }
        ui.p.text_in(words, Typo::LABEL_13, palette::GRAY_9, Rect::new(bx + 4.0, cy, x + w - 12.0 - bx - 4.0, row_h), Align::Right, Truncate::Tail);
        cy += row_h + 8.0;
    }
    rule(ui, x + 12.0, cy, w - 24.0);
    cy += 9.0;
    ui.p.text("Combine terms: chrome mem>1GB. >= and <= work too.", Typo::COPY_13, palette::GRAY_9, x + 12.0, cy);
}

/// Puts `text` in the search, and in its field.
pub fn set_search(app: &mut App, text: String) {
    if let Some(f) = app.fields.get("apps.search") {
        f.setStringValue(&objc2_foundation::NSString::from_str(&text));
    }
    app.store.search = text;
}

/// Adds a term to the search, in place of any term of the same kind already there.
fn add_term(app: &mut App, term: &str) {
    let key: String = term.chars().take_while(|c| *c != '>' && *c != ':').collect::<String>().to_lowercase();
    let mut words = velm_core::query::words(&app.store.search);
    if term.contains('>') || term.contains(':') {
        words.retain(|w| ![">", "<", ":"].iter().any(|s| w.to_lowercase().starts_with(&format!("{key}{s}"))));
    }
    words.push(term.to_string());
    set_search(app, words.join(" "));
    app.store.apps_requests.focus_search = true;
    app.store.show_filter_help = false;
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
                app.store.selection = None;
                app.store.apps_requests.focus_search = true;
                super::place_native(app);
            } else if (next as usize) < order.len() {
                app.store.selection = Some(Selection::App(order[next as usize].clone()));
                app.store.apps_requests.scroll = true;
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
            if app.store.show_filter_help {
                app.store.show_filter_help = false;
            } else if app.store.selection.is_some() {
                app.store.selection = None;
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

    /// Every figure column fits beside the apps' names at the window's width, inside its
    /// frame: about a dozen characters of a name (100 points) are left. A fourth column leaves
    /// none, so a new figure goes in an opened app's rows or the sort menu, or takes a column's
    /// place; never a second, narrow layout of the list.
    #[test]
    fn the_columns_fit_beside_names_at_the_windows_width() {
        let frame = crate::settings::WINDOW_FRAME;
        let w = crate::app::WINDOW_W - crate::app::SIDEBAR_WIDTH - frame - crate::ui::theme::metrics::PAGE_MARGIN * 2.0;
        let names = figures_x(0.0, w, COLUMNS.len()) - COLUMN_GAP - NAME_COLUMN;
        assert!(names >= 100.0, "{} columns leave {names:.0} points for names at the window's width", COLUMNS.len());
    }
}
