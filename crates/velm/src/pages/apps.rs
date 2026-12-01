//! The apps that are running, ranked by one thing at a time. A row opens in place to show how the
//! app has been doing and what can be done about it.

use super::common::{app_icon, column_title, cpu_share, figure, figure_cell, is_idle, percent_text, rank, tip_if_cut, COLUMNS, COLUMN_GAP, COLUMN_W};
use crate::app::{ask, App, Pending};
use crate::store::{AppMetric, AppSection, Selection};
use crate::ui::chart::step_chart;
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{ascender, line_height, Align, Truncate};
use crate::ui::theme::{metrics, shade, status, Color, Typo, Weight};
use crate::ui::widgets::{chip, icon_pill, page_header, pill, pill_width, rule};
use std::collections::{HashMap, HashSet};
use velm_core::format as fmt;
use velm_core::inspector::ProcessAction;
use velm_core::models::{AppGroup, Pid, ProcessSample, Snapshot};
use velm_core::query::{ProcessQuery, QuerySubject};

#[derive(Default)]
pub struct AppsState {
    /// The order of the rows while the pointer is over them.
    pub held: Option<Vec<String>>,
    /// The apps on show, top to bottom: what the arrow keys walk.
    pub order: Vec<String>,
    /// Where the open row sits on the page, for bringing it into view.
    pub open_y: Option<(f64, f64)>,
    pub scroll_pending: bool,
    pub show_all: HashSet<String>,
}

const INSET: f64 = 10.0;
const ICON: f64 = 24.0;
const ICON_GAP: f64 = 12.0;
const NAME_COLUMN: f64 = INSET + ICON + ICON_GAP;
const ROW_H: f64 = 44.0;
/// The row of column names that sort the list.
const SORT_ROW_H: f64 = 20.0;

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
    for p in &s.developer.ports {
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

struct Listing {
    sections: Vec<(AppSection, Vec<AppGroup>, bool)>,
    order: Vec<String>,
    partial: HashMap<String, Vec<Pid>>,
    unrecognised: Vec<String>,
    filtering: bool,
}

fn listing(app: &App, held: Option<&Vec<String>>) -> Listing {
    let st = &app.store;
    let s = &st.snapshot;
    let by_pid: HashMap<Pid, &ProcessSample> = s.processes.processes.iter().map(|p| (p.pid, p)).collect();
    let query = ProcessQuery::new(&st.search);
    let ports_by_pid = if query.is_empty() { HashMap::new() } else { ports_by_pid(s) };
    let mut partial = HashMap::new();
    let filtered: Vec<AppGroup> = s
        .processes
        .apps
        .iter()
        .filter(|a| {
            if query.is_empty() {
                return true;
            }
            let members: Vec<&ProcessSample> = a.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
            let subject = app_subject(a, &members, &ports_by_pid);
            // A search that names one process points at that process.
            if query.matches(&subject, false, false) && !query.targets_members() {
                return true;
            }
            if !query.has_identity_terms() {
                return false;
            }
            let matching: Vec<Pid> = members
                .iter()
                .filter(|m| {
                    query.matches(
                        &QuerySubject {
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
                        },
                        true,
                        false,
                    )
                })
                .map(|m| m.pid)
                .collect();
            if matching.is_empty() || !query.matches(&subject, false, true) {
                return query.matches(&subject, false, false);
            }
            if matching.len() < members.len() {
                partial.insert(a.id.clone(), matching);
            }
            true
        })
        .cloned()
        .collect();
    let m = metric(app);
    let by_name = st.apps_by_name;
    let mut sorted = filtered;
    sorted.sort_by(|l, r| {
        if by_name {
            return l.name.to_lowercase().cmp(&r.name.to_lowercase()).then(l.id.cmp(&r.id));
        }
        let (a, b) = (rank(l, m, s), rank(r, m, s));
        b.total_cmp(&a)
            .then(((r.cpu * 10.0).round()).total_cmp(&(l.cpu * 10.0).round()))
            .then(l.name.to_lowercase().cmp(&r.name.to_lowercase()))
            .then(l.id.cmp(&r.id))
    });
    if let Some(order) = held {
        // The order from when the pointer arrived; anything new since goes after it.
        let place: HashMap<&String, usize> = order.iter().enumerate().map(|(i, k)| (k, i)).collect();
        let mut known: Vec<AppGroup> = sorted.iter().filter(|a| place.contains_key(&a.id)).cloned().collect();
        known.sort_by_key(|a| place[&a.id]);
        known.extend(sorted.iter().filter(|a| !place.contains_key(&a.id)).cloned());
        sorted = known;
    }
    let mut out = Listing { sections: Vec::new(), order: Vec::new(), partial, unrecognised: query.unrecognised.clone(), filtering: !query.is_empty() };
    for kind in [AppSection::Apps, AppSection::Background, AppSection::System] {
        let apps: Vec<AppGroup> = sorted.iter().filter(|a| section_of(a) == kind).cloned().collect();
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

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    // Showing a row another page asked for: clear what could hide it, open its section.
    if app.store.pending_reveal && ui.dry() {
        app.store.pending_reveal = false;
        app.store.search.clear();
        if let Some(f) = app.fields.get("apps.search") {
            f.setStringValue(&objc2_foundation::NSString::from_str(""));
        }
        app.page_state.apps.held = None;
        let target = open_app(app).and_then(|i| app.store.app(&i).cloned());
        if let Some(t) = target {
            app.store.apps_collapsed.remove(&section_of(&t));
            if matches!(app.store.selection, Some(Selection::Process(_))) && t.process_count() > 1 {
                app.store.apps_expanded.insert(t.id.clone());
            }
        }
        app.page_state.apps.scroll_pending = true;
    }
    // An app that is down to one process has no list of them left to show.
    let single: Vec<String> = app.store.snapshot.processes.apps.iter().filter(|a| a.process_count() <= 1).map(|a| a.id.clone()).collect();
    for s in single {
        app.store.apps_expanded.remove(&s);
    }

    // The rows start under the title, the column names and their rule. The column names are not
    // part of the list: the order holds still only while the pointer is over the rows themselves,
    // so a click on a column name re-sorts at once.
    let list_top = y + metrics::CONTROL_HEIGHT + 6.0 + (metrics::GAP - 6.0) + SORT_ROW_H + 6.0 + 1.0 + 4.0;
    let hovering = ui.mouse.is_some_and(|m| m.y >= list_top && m.x >= x - 10.0 && m.x <= x + w + 10.0);
    if !ui.dry() || !hovering {
        if hovering {
            if app.page_state.apps.held.is_none() {
                app.page_state.apps.held = Some(app.page_state.apps.order.clone());
            }
        } else {
            app.page_state.apps.held = None;
        }
    }
    let held = app.page_state.apps.held.clone();
    let l = listing(app, held.as_ref());
    app.page_state.apps.order = l.order.clone();
    let app = &*app;
    let st = &app.store;

    let mut cy = y;
    let unread = l.unrecognised.clone();
    cy += page_header(ui, "Apps", x, y, w, |ui, right, ty| {
        let fw = 180.0;
        super::request_field(ui, "apps.search", Rect::new(right - fw, ty, fw, metrics::CONTROL_HEIGHT));
        if !unread.is_empty() {
            let text = format!("Not understood: {}", unread.join(", "));
            let tw = ui.p.text_width(&text, Typo::CAPTION);
            ui.p.text(&text, Typo::CAPTION, status::WARNING, right - fw - 12.0 - tw, ty + (metrics::CONTROL_HEIGHT - line_height(Typo::CAPTION)) / 2.0);
        }
    });
    cy += metrics::GAP - 6.0;

    // Every column's name, over the column. Clicking one sorts the list by it.
    let m = metric(app);
    let lx = x - 10.0;
    let lw = w + 20.0;
    let cols_x = lx + lw - INSET - (COLUMN_W * 3.0 + COLUMN_GAP * 2.0);
    let ch = line_height(Typo::CAPTION_STRONG);
    let sort_button = |ui: &mut Ui, key: &str, title: &str, sorted: bool, chevron: &str, sx: f64, act: Action| {
        let tw = ui.p.text_width(title, Typo::CAPTION_STRONG);
        let (hover, _) = ui.hit(id(key), Rect::new(sx, cy, tw + 16.0, SORT_ROW_H), Some(act));
        let ink = if sorted || hover { shade::TEXT } else { shade::TEXT3 };
        ui.p.text(title, Typo::CAPTION_STRONG, ink, sx, cy + (20.0 - ch) / 2.0);
        if sorted {
            ui.p.symbol(chevron, 7.0, Weight::Bold, ink, Point::new(sx + tw + 8.0, cy + 10.0));
        }
    };
    sort_button(ui, "apps.sort.name", "Name", st.apps_by_name, "chevron.up", lx + NAME_COLUMN, action(|app: &mut App| {
        app.store.apps_by_name = true;
        // A new order is asked for: drop the one held for the pointer.
        app.page_state.apps.held = None;
    }));
    for (i, c) in COLUMNS.iter().enumerate() {
        let cc = *c;
        sort_button(ui, &format!("apps.sort.{i}"), column_title(*c), !st.apps_by_name && *c == m, "chevron.down", cols_x + i as f64 * (COLUMN_W + COLUMN_GAP), action(move |app: &mut App| {
            app.store.apps_by_name = false;
            app.store.apps_metric = cc;
            app.page_state.apps.held = None;
        }));
    }
    cy += SORT_ROW_H + 6.0;
    rule(ui, x, cy, w);
    cy += 1.0 + 4.0;
    debug_assert!(ui.dry() || (cy - list_top).abs() < 0.5, "the list starts where the hover zone does");

    let open = open_app(app);
    let by_pid: HashMap<Pid, &ProcessSample> = st.snapshot.processes.processes.iter().map(|p| (p.pid, p)).collect();
    let mut open_y = None;
    for (si, (kind, apps, is_open)) in l.sections.iter().enumerate() {
        if *kind != AppSection::Apps || (l.sections.len() > 1 && l.filtering) {
            if si > 0 {
                cy += 14.0;
            }
            let can_fold = !l.filtering;
            let k = *kind;
            let r = Rect::new(lx, cy, lw, 30.0);
            let (hover, _) = ui.hit(id(&format!("apps.section.{}", section_title(*kind))), r, can_fold.then(|| action(move |app: &mut App| {
                if !app.store.apps_collapsed.remove(&k) {
                    app.store.apps_collapsed.insert(k);
                }
            })));
            let ink = if hover && can_fold { shade::TEXT } else { shade::TEXT2 };
            let tw = ui.p.text(section_title(*kind), Typo::CAPTION_STRONG, ink, lx + 10.0, cy + (30.0 - ch) / 2.0);
            let count = apps.len().to_string();
            let cw = ui.p.text(&count, Typo::CAPTION, shade::TEXT3, lx + 10.0 + tw + 7.0, cy + (30.0 - line_height(Typo::CAPTION)) / 2.0);
            if can_fold {
                ui.p.symbol(if *is_open { "chevron.down" } else { "chevron.right" }, 8.0, Weight::Semibold, ink, Point::new(lx + 10.0 + tw + 7.0 + cw + 10.0, cy + 15.0));
            }
            cy += 30.0;
        }
        if !is_open {
            continue;
        }
        for a in apps {
            let is_row_open = open.as_deref() == Some(a.id.as_str());
            if is_row_open {
                cy += 6.0;
            }
            let matches: Vec<&ProcessSample> = l.partial.get(&a.id).map(|p| p.iter().filter_map(|x| by_pid.get(x).copied()).collect()).unwrap_or_default();
            let h = app_row(app, ui, a, is_row_open, &matches, &by_pid, lx, cy, lw, cols_x);
            if is_row_open {
                open_y = Some((cy, h));
                cy += h + 6.0;
            } else {
                cy += h + 2.0;
            }
        }
    }
    if l.order.is_empty() && l.filtering {
        cy += 60.0;
        let msg = format!("Nothing matches “{}”", st.search);
        ui.p.text_in(&msg, Typo::BODY_STRONG, shade::TEXT, Rect::new(x, cy, w, 20.0), Align::Center, Truncate::Middle);
        cy += 26.0;
        ui.p.text_in("Try a broader search, or show everything.", Typo::BODY, shade::TEXT2, Rect::new(x, cy, w, 20.0), Align::Center, Truncate::Tail);
        cy += 26.0;
        let bw = pill_width(ui, "Show All", false);
        pill(ui, "apps.showall", Rect::new(x + (w - bw) / 2.0, cy, bw, metrics::CONTROL_HEIGHT), "Show All", false, true, Some(action(|app: &mut App| {
            app.store.search.clear();
            if let Some(f) = app.fields.get("apps.search") {
                f.setStringValue(&objc2_foundation::NSString::from_str(""));
            }
        })));
        cy += metrics::CONTROL_HEIGHT;
    }
    if st.show_filter_help {
        filter_help(ui, x + w - 380.0, y + 40.0, x, w);
    }
    // Where the open row ended up, for scrolling it into view once the page is laid out.
    if let Some(o) = open_y.filter(|_| !ui.dry()) {
        crate::app::post(move |app| {
            app.page_state.apps.open_y = Some(o);
            if app.page_state.apps.scroll_pending {
                app.layout();
            }
        });
    }
    cy - y
}

fn app_row(app: &App, ui: &mut Ui, a: &AppGroup, is_open: bool, matches: &[&ProcessSample], by_pid: &HashMap<Pid, &ProcessSample>, x: f64, y: f64, w: f64, cols_x: f64) -> f64 {
    let st = &app.store;
    let s = &st.snapshot;
    let draw = |ui: &mut Ui| -> f64 {
        let header = Rect::new(x, y, w, ROW_H);
        let aid = a.id.clone();
        let (hover, pressed) = ui.hit(id(&format!("apps.row.{}", a.id)), header, Some(action(move |app: &mut App| {
            app.store.selection = if open_app(app).as_deref() == Some(aid.as_str()) { None } else { Some(Selection::App(aid.clone())) };
        })));
        tip_if_cut(ui, &a.name, Typo::ROW, cols_x - COLUMN_GAP - (x + NAME_COLUMN) - if a.is_suspended { 100.0 } else { 0.0 });
        let menu_app = a.clone();
        ui.menu(action(move |app: &mut App| app_menu(app, &menu_app, true)));
        if !is_open {
            if pressed {
                ui.p.fill_round(header, metrics::CARD_RADIUS, shade::RAISED);
            } else if hover {
                ui.p.fill_round(header, metrics::CARD_RADIUS, shade::CARD);
            }
        }
        let mid = y + ROW_H / 2.0;
        app_icon(ui, a.bundle_path.as_deref(), x + INSET, mid, ICON);
        let name_x = x + NAME_COLUMN;
        let name_w = cols_x - COLUMN_GAP - name_x;
        let rh = line_height(Typo::ROW);
        let mh = line_height(Typo::CAPTION);
        let text_top = if matches.is_empty() { mid - rh / 2.0 } else { mid - (rh + 1.0 + mh) / 2.0 };
        let nw = ui.p.text_in(&a.name, Typo::ROW, shade::TEXT, Rect::new(name_x, text_top, name_w - if a.is_suspended { 100.0 } else { 0.0 }, rh), Align::Left, Truncate::Middle);
        if a.is_suspended {
            chip(ui, "Suspended", status::WARNING, name_x + nw + 8.0, text_top - 2.0);
        }
        if !matches.is_empty() {
            let mut text = format!("Matches {}", matches.iter().take(2).map(|m| format!("{} {}", m.name, m.pid)).collect::<Vec<_>>().join(", "));
            if matches.len() > 2 {
                text += &format!(" and {} more", matches.len() - 2);
            }
            ui.p.text_in(&text, Typo::CAPTION, shade::TEXT3, Rect::new(name_x, text_top + rh + 1.0, name_w, mh), Align::Left, Truncate::Tail);
        }
        for (i, c) in COLUMNS.iter().enumerate() {
            figure_cell(ui, &figure(a, *c, s), cols_x + i as f64 * (COLUMN_W + COLUMN_GAP), mid, Typo::ROW);
        }
        let mut cy = y + ROW_H;
        if is_open {
            cy += detail(app, ui, a, by_pid, x + NAME_COLUMN, cy + 2.0, w - NAME_COLUMN - INSET, cols_x) + 2.0 + 14.0;
        }
        cy - y
    };
    let h = ui.measure(draw);
    if is_open && !ui.dry() {
        let r = Rect::new(x, y, w, h);
        ui.p.fill_round(r, metrics::CARD_RADIUS, shade::CARD);
        ui.p.stroke_round(r, metrics::CARD_RADIUS, shade::LINE, 1.0);
    }
    if !ui.dry() {
        draw(ui);
    }
    h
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
    let trends: [(&str, String, Vec<f64>, f64, f64); 3] = [
        ("CPU", percent_text(cpu_share(a.cpu, s)), trail.iter().map(|t| cpu_share(t.cpu, s)).collect(), 2.0, 100.0),
        ("GPU", percent_text(a.gpu), trail.iter().map(|t| t.gpu).collect(), 2.0, 100.0),
        ("Memory", fmt::bytes(a.memory), trail.iter().map(|t| t.memory).collect(), 64.0 * 1024.0 * 1024.0, s.memory.total.max(1) as f64),
    ];
    for (i, (title, value, values, min_span, full)) in trends.iter().enumerate() {
        let r = cols[i];
        step_chart(ui, &format!("apps.trend.{}.{title}", a.id), values, value, *full, *min_span, 60, r);
        ui.p.text(title, Typo::CAPTION, shade::TEXT2, r.x, r.y + (20.0 - line_height(Typo::CAPTION)) / 2.0);
    }
    cy += 60.0 + 14.0;
    // Tags, then actions.
    let tags = [
        ("powermeter", "Power, from kernel energy accounting (unknown for processes Velm can't inspect)".to_string(), if a.is_restricted() { "—".into() } else { fmt::power(a.power) }),
        ("internaldrive", "Disk read + write rate (unknown for processes Velm can't inspect)".to_string(), if a.is_restricted() { "—".into() } else { fmt::rate(a.disk_rate) }),
        ("arrow.up.arrow.down", "Network in + out rate".to_string(), fmt::net_rate(a.net_rate())),
        ("clock", format!("Started {} · PID {} · {} process{}", fmt::when(a.start_time, s.date), a.leader_pid, a.process_count(), if a.process_count() == 1 { "" } else { "es" }), fmt::duration(s.date - a.start_time)),
    ];
    let mut tx = x;
    for (icon, label, value) in tags.iter() {
        let vw = ui.p.text_width(value, Typo::BODY);
        let tw = 9.0 + 14.0 + 6.0 + vw + 9.0;
        let r = Rect::new(tx, cy, tw, 24.0);
        ui.p.fill_round(r, 12.0, shade::RAISED);
        ui.p.stroke_round(r, 12.0, shade::LINE, 1.0);
        ui.p.symbol(icon, 11.0, Weight::Regular, shade::TEXT3, Point::new(tx + 9.0 + 7.0, cy + 12.0));
        ui.p.text_in(value, Typo::BODY, shade::TEXT, Rect::new(tx + 9.0 + 20.0, cy, vw + 2.0, 24.0), Align::Left, Truncate::Tail);
        ui.hit(id(&format!("apps.tag.{}.{icon}", a.id)), r, None);
        ui.tip(label);
        tx += tw + 6.0;
    }
    let more = Rect::new(x + w - 24.0, cy, 24.0, 24.0);
    let ma = a.clone();
    icon_pill(ui, &format!("apps.more.{}", a.id), more, "ellipsis", 12.0, Some(action(move |app: &mut App| app_menu(app, &ma, false))));
    let qa = a.clone();
    if a.is_restricted() {
        let label = "Quit";
        let qw = pill_width(ui, label, true) + 14.0;
        let r = Rect::new(more.x - 6.0 - qw, cy, qw, 24.0);
        pill(ui, &format!("apps.quit.{}", a.id), r, "", true, true, Some(action(move |app: &mut App| {
            let members = app.store.processes_in(&qa).into_iter().cloned().collect::<Vec<_>>();
            quit_as_admin(&qa.name, qa.is_system, members, false);
        })));
        ui.tip(if a.is_system { "Runs from a macOS system path. Sending it SIGTERM needs an administrator's password." } else { "Owned by another user. Sending it SIGTERM needs an administrator's password." });
        ui.p.symbol("lock.fill", 9.0, Weight::Regular, shade::TEXT, Point::new(r.x + 12.0, r.mid_y()));
        ui.p.text_in(label, Typo::CAPTION_STRONG, shade::TEXT, Rect::new(r.x + 20.0, r.y, r.w - 24.0, r.h), Align::Center, Truncate::Tail);
    } else {
        let qw = pill_width(ui, "Quit", true);
        pill(ui, &format!("apps.quit.{}", a.id), Rect::new(more.x - 6.0 - qw, cy, qw, 24.0), "Quit", true, true, Some(action(move |app: &mut App| {
            let members = app.store.processes_in(&qa).into_iter().cloned().collect::<Vec<_>>();
            ask(quit_app(&qa, &members));
        })));
    }
    cy += 24.0;
    if a.process_count() > 1 {
        cy += 14.0;
        cy += process_list(app, ui, a, by_pid, x, cy, w, cols_x);
    }
    cy - y
}

/// An app's processes, their figures under the list's own CPU, GPU and Memory columns.
fn process_list(app: &App, ui: &mut Ui, a: &AppGroup, by_pid: &HashMap<Pid, &ProcessSample>, x: f64, y: f64, w: f64, cols_x: f64) -> f64 {
    let st = &app.store;
    let s = &st.snapshot;
    let open = st.apps_expanded.contains(&a.id);
    let mut cy = y;
    let label = format!("{} processes", a.process_count());
    let lw = ui.p.text_width(&label, Typo::CAPTION_STRONG);
    let aid = a.id.clone();
    let (hover, _) = ui.hit(id(&format!("apps.procs.{}", a.id)), Rect::new(x, cy, lw + 20.0, 22.0), Some(action(move |app: &mut App| toggle_processes(app, &aid))));
    let ink = if hover { shade::TEXT } else { shade::TEXT2 };
    ui.p.text(&label, Typo::CAPTION_STRONG, ink, x, cy + (22.0 - line_height(Typo::CAPTION_STRONG)) / 2.0);
    ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, 8.0, Weight::Semibold, ink, Point::new(x + lw + 10.0, cy + 11.0));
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
        let selected = st.selection == Some(Selection::Process(p.pid));
        let r = Rect::new(x - 8.0, cy, w + 16.0, 28.0);
        let (pid, aid) = (p.pid, a.id.clone());
        let (hover, pressed) = ui.hit(id(&format!("apps.proc.{}", p.pid)), r, Some(action(move |app: &mut App| {
            app.store.selection = if app.store.selection == Some(Selection::Process(pid)) { Some(Selection::App(aid.clone())) } else { Some(Selection::Process(pid)) };
        })));
        // The row shows a helper by what follows its app's name: the tooltip gives the whole of it.
        let room = cols_x - COLUMN_GAP - x - ui.p.text_width(&p.pid.to_string(), Typo::CAPTION) - 8.0 - if p.is_suspended { 100.0 } else { 0.0 };
        if short_name(p, a) != p.name {
            ui.tip(&p.name);
        } else {
            tip_if_cut(ui, &p.name, Typo::BODY, room.max(40.0));
        }
        let mp = (*p).clone();
        ui.menu(action(move |_app: &mut App| process_menu(&mp)));
        if selected || pressed {
            ui.p.fill_round(r, metrics::CHIP_RADIUS, shade::SELECTED);
        } else if hover {
            ui.p.fill_round(r, metrics::CHIP_RADIUS, shade::HOVER);
        }
        let name = short_name(p, a);
        let pid = p.pid.to_string();
        let mut nx = x;
        // The name, its number and any chip share the room left of the figures.
        let room = cols_x - COLUMN_GAP - x - ui.p.text_width(&pid, Typo::CAPTION) - 8.0 - if p.is_suspended { 100.0 } else { 0.0 };
        let nw = ui.p.text_in(&name, Typo::BODY, shade::TEXT, Rect::new(nx, cy, room.max(40.0), 28.0), Align::Left, Truncate::Tail);
        nx += nw + 8.0;
        // The number sits on the name's baseline, not merely centred beside it.
        let body_top = cy + ((28.0 - ui.p.measure(&name, Typo::BODY).1) / 2.0).round();
        let pw = ui.p.text(&pid, Typo::CAPTION, shade::TEXT3, nx, body_top + ascender(Typo::BODY) - ascender(Typo::CAPTION));
        nx += pw + 8.0;
        if p.is_suspended {
            chip(ui, "Suspended", status::WARNING, nx, cy + 3.0);
        }
        let cpu = cpu_share(p.cpu, s);
        let cells = [
            (AppMetric::Cpu, percent_text(cpu), is_idle(cpu)),
            (AppMetric::Gpu, percent_text(p.gpu), is_idle(p.gpu)),
            (AppMetric::Memory, fmt::bytes(p.memory), false),
        ];
        for (i, (c, text, idle)) in cells.iter().enumerate() {
            let ink = if *idle { shade::TEXT3 } else if *c == m { shade::TEXT } else { shade::TEXT2 };
            let r = Rect::new(cols_x + i as f64 * (COLUMN_W + COLUMN_GAP), cy, COLUMN_W, 28.0);
            ui.p.text_in(text, Typo::BODY, ink, r, Align::Right, Truncate::Tail);
        }
        cy += 28.0;
    }
    if members.len() > 8 {
        cy += 8.0;
        let label = if show_all { "Show Fewer".to_string() } else { format!("Show All {}", members.len()) };
        let bw = pill_width(ui, &label, true);
        let aid = a.id.clone();
        pill(ui, &format!("apps.procs.all.{}", a.id), Rect::new(x, cy, bw, 24.0), &label, true, true, Some(action(move |app: &mut App| {
            if !app.page_state.apps.show_all.remove(&aid) {
                app.page_state.apps.show_all.insert(aid.clone());
            }
        })));
        cy += 24.0;
    }
    cy - y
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
        (&["disk>1MB/s", "net>100KB/s"], "Rates per second"),
        (&["power>1"], "Power above 1 W"),
        (&["port:3000", "pid:123", "user:root"], "Port, PID, owner"),
        (&["is:suspended", "not:suspended"], "SIGSTOP state, or not"),
        (&["\"two words\""], "Exact name"),
    ];
    let w = 380.0;
    let row_h = 24.0;
    let note_h = line_height(Typo::CAPTION);
    let h = 12.0 + rows.len() as f64 * (row_h + 8.0) - 8.0 + 8.0 + 1.0 + 8.0 + note_h + 12.0;
    // A click anywhere else closes it.
    ui.hit(id("apps.help.outside"), Rect::new(page_x - 30.0, -10000.0, page_w + 60.0, 30000.0), Some(action(|app: &mut App| app.store.show_filter_help = false)));
    let r = Rect::new(x, y, w, h);
    for i in 0..6 {
        let s = 2.0 + i as f64 * 2.0;
        ui.p.fill_round(r.offset(0.0, 4.0).inset(-s, -s), metrics::INNER_RADIUS + s, Color::BLACK.alpha(0.06));
    }
    ui.p.fill_round(r, metrics::INNER_RADIUS, shade::CARD);
    ui.p.stroke_round(r, metrics::INNER_RADIUS, shade::LINE_STRONG, 1.0);
    ui.hit(id("apps.help.card"), r, Some(action(|_| {})));
    let mut cy = y + 12.0;
    for (examples, words) in rows {
        let mut bx = x + 12.0;
        for e in examples {
            let bw = pill_width(ui, e, true);
            let term = e.to_string();
            pill(ui, &format!("apps.help.{e}"), Rect::new(bx, cy, bw, row_h), e, true, true, Some(action(move |app: &mut App| add_term(app, &term))));
            bx += bw + 6.0;
        }
        ui.p.text_in(words, Typo::CAPTION, shade::TEXT2, Rect::new(bx + 4.0, cy, x + w - 12.0 - bx - 4.0, row_h), Align::Right, Truncate::Tail);
        cy += row_h + 8.0;
    }
    rule(ui, x + 12.0, cy, w - 24.0);
    cy += 9.0;
    ui.p.text("Words combine: chrome mem>1GB. Also >= and <=.", Typo::CAPTION, shade::TEXT3, x + 12.0, cy);
}

/// Adds a term to the search, in place of any term of the same kind already there.
fn add_term(app: &mut App, term: &str) {
    let key: String = term.chars().take_while(|c| *c != '>' && *c != ':').collect::<String>().to_lowercase();
    let mut words = velm_core::query::words(&app.store.search);
    if term.contains('>') || term.contains(':') {
        words.retain(|w| ![">", "<", ":"].iter().any(|s| w.to_lowercase().starts_with(&format!("{key}{s}"))));
    }
    words.push(term.to_string());
    app.store.search = words.join(" ");
    if let Some(f) = app.fields.get("apps.search") {
        f.setStringValue(&objc2_foundation::NSString::from_str(&app.store.search));
    }
    app.store.search_focus_pending = true;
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
                app.store.search_focus_pending = true;
                super::place_native(app);
            } else if (next as usize) < order.len() {
                app.store.selection = Some(Selection::App(order[next as usize].clone()));
                app.page_state.apps.scroll_pending = true;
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

// MARK: Process control

/// Said before stopping anything macOS itself runs.
fn system_warning(name: &str, is_system: bool) -> String {
    if is_system { format!("{name} is part of macOS. Stopping it can log you out or restart parts of the system. ") } else { String::new() }
}

fn still_running(p: &ProcessSample) -> bool {
    ProcessAction::is_still_running(p.pid, p.start_time)
}

/// Sends a signal to each process that is still the one meant.
fn send(action: ProcessAction, processes: &[ProcessSample]) -> bool {
    let current: Vec<&ProcessSample> = processes.iter().filter(|p| still_running(p)).collect();
    if current.is_empty() {
        return true;
    }
    let mut ok = false;
    for p in current {
        ok = action.send(p.pid) || ok;
        // A suspended process cannot act on a request to quit until it runs again.
        if action == ProcessAction::Terminate && p.is_suspended {
            ProcessAction::Resume.send(p.pid);
        }
    }
    ok
}

fn owned(members: &[ProcessSample]) -> Vec<ProcessSample> {
    let me = std::process::id() as Pid;
    members.iter().filter(|m| !m.is_restricted && m.pid != me).cloned().collect()
}

/// Things an app started that are not part of it: stopping the group stops these too.
fn also_stops(a: &AppGroup, members: &[ProcessSample]) -> String {
    let Some(bundle) = &a.bundle_path else { return String::new() };
    let mut outside: Vec<String> = owned(members).into_iter().filter(|m| !m.path.starts_with(&format!("{bundle}/"))).map(|m| m.name).collect();
    outside.sort();
    outside.dedup();
    if outside.is_empty() {
        return String::new();
    }
    let named = outside.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let more = if outside.len() > 3 { format!(" and {} more.", outside.len() - 3) } else { ".".into() };
    format!(" This includes what it started: {named}{more}")
}

fn left_alone(members: &[ProcessSample]) -> String {
    let others = members.len() - owned(members).len();
    if others == 0 {
        return String::new();
    }
    format!(" {others} belong{} to macOS or another user and {} left alone.", if others == 1 { "s" } else { "" }, if others == 1 { "is" } else { "are" })
}

pub fn quit_app(a: &AppGroup, members: &[ProcessSample]) -> Pending {
    let mine = owned(members);
    if a.bundle_path.is_some() {
        let mut message = system_warning(&a.name, a.is_system);
        if a.is_suspended {
            message += &format!("{} is suspended. Velm resumes it so it can quit. ", a.name);
        }
        if a.process_count() > 1 {
            message += &format!("Its {} processes will close. ", a.process_count());
        }
        message += "Velm sends it a quit request, as the Dock's Quit does (SIGTERM if that fails). Unsaved changes may be lost if the app doesn't ask to save them.";
        let leader = members.iter().find(|m| m.pid == a.leader_pid).or(members.first()).cloned();
        return Pending {
            title: format!("Quit {}?", a.name),
            message,
            confirm: "Quit".into(),
            destructive: false,
            perform: Box::new(move || {
                let Some(leader) = leader.filter(still_running) else { return true };
                // A real app is asked to quit the way the Dock would ask it.
                let asked = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(leader.pid).is_some_and(|r| r.terminate())
                    || ProcessAction::Terminate.send(leader.pid);
                for m in mine.iter().filter(|m| m.is_suspended && still_running(m)) {
                    ProcessAction::Resume.send(m.pid);
                }
                asked
            }),
        };
    }
    let message = system_warning(&a.name, a.is_system)
        + &if members.len() > 1 { format!("Sends SIGTERM to the {} you own.{}", mine.len(), left_alone(members)) } else { format!("Sends SIGTERM to PID {}.", a.leader_pid) };
    Pending {
        title: if members.len() > 1 { format!("Quit {} {} process{}?", mine.len(), a.name, if mine.len() == 1 { "" } else { "es" }) } else { format!("Quit {}?", a.name) },
        message,
        confirm: "Quit".into(),
        destructive: false,
        perform: Box::new(move || send(ProcessAction::Terminate, &mine)),
    }
}

fn force_quit_app(a: &AppGroup, members: &[ProcessSample]) -> Pending {
    let mine = owned(members);
    let message = format!(
        "{}{}{}{} Anything unsaved is lost.",
        system_warning(&a.name, a.is_system),
        if mine.len() > 1 { format!("Sends SIGKILL to {} processes: they stop immediately.", mine.len()) } else { "Sends SIGKILL: it stops immediately.".into() },
        also_stops(a, members),
        left_alone(members)
    );
    Pending { title: format!("Force quit {}?", a.name), message, confirm: "Force Quit".into(), destructive: true, perform: Box::new(move || send(ProcessAction::Kill, &mine)) }
}

fn suspend_app(suspended: bool, a: &AppGroup, members: &[ProcessSample]) -> Pending {
    let mine = owned(members);
    let is_app = a.bundle_path.is_some();
    let freeze = if is_app {
        format!("Sends SIGSTOP to its {} process{}: they stop running until SIGCONT. Its windows won't respond meanwhile.", mine.len(), if mine.len() == 1 { "" } else { "es" })
    } else if mine.len() > 1 {
        format!("Sends SIGSTOP to its {} processes: they stop running until SIGCONT.", mine.len())
    } else {
        "Sends SIGSTOP: the process stops running until SIGCONT.".into()
    };
    let message = if suspended {
        format!("{}{}{}{}", system_warning(&a.name, a.is_system), freeze, also_stops(a, members), left_alone(members))
    } else {
        format!("Sends SIGCONT to {} process{}: they continue where they stopped.", mine.len(), if mine.len() == 1 { "" } else { "es" })
    };
    Pending {
        title: format!("{} {}?", if suspended { "Suspend" } else { "Resume" }, a.name),
        message,
        confirm: if suspended { "Suspend" } else { "Resume" }.into(),
        destructive: false,
        perform: Box::new(move || send(if suspended { ProcessAction::Suspend } else { ProcessAction::Resume }, &mine)),
    }
}

fn quit_process(p: &ProcessSample, force: bool) -> Pending {
    let target = vec![p.clone()];
    Pending {
        title: format!("{} {}?", if force { "Force quit" } else { "Quit" }, p.name),
        message: format!("{}{}", system_warning(&p.name, p.is_system), if force { format!("Sends SIGKILL to PID {}: it stops immediately. Anything unsaved is lost.", p.pid) } else { format!("Sends SIGTERM to PID {}.", p.pid) }),
        confirm: if force { "Force Quit" } else { "Quit" }.into(),
        destructive: force,
        perform: Box::new(move || send(if force { ProcessAction::Kill } else { ProcessAction::Terminate }, &target)),
    }
}

fn suspend_process(suspended: bool, p: &ProcessSample) -> Pending {
    let target = vec![p.clone()];
    Pending {
        title: format!("{} {}?", if suspended { "Suspend" } else { "Resume" }, p.name),
        message: if suspended { format!("{}Sends SIGSTOP to PID {}: it stops running until SIGCONT.", system_warning(&p.name, p.is_system), p.pid) } else { format!("Sends SIGCONT to PID {}.", p.pid) },
        confirm: if suspended { "Suspend" } else { "Resume" }.into(),
        destructive: false,
        perform: Box::new(move || send(if suspended { ProcessAction::Suspend } else { ProcessAction::Resume }, &target)),
    }
}

/// Quits or force quits processes that belong to macOS or another user. macOS asks for an
/// administrator's password first; Velm never sees it.
fn quit_as_admin(name: &str, is_system: bool, members: Vec<ProcessSample>, force: bool) {
    let me = std::process::id() as Pid;
    let targets: Vec<ProcessSample> = members.into_iter().filter(|m| m.pid > 1 && m.pid != me).collect();
    let count = targets.len();
    let logs_out = if targets.iter().any(|m| m.name == "WindowServer") {
        "WindowServer draws everything on screen: stopping it logs you out at once, and every app's unsaved work is lost. "
    } else {
        ""
    };
    let message = format!(
        "{}{}{}macOS will ask for an administrator's password.",
        logs_out,
        system_warning(name, is_system && logs_out.is_empty()),
        if force {
            if count > 1 { format!("Sends SIGKILL to its {count} processes. ") } else { "Sends SIGKILL. ".into() }
        } else if count > 1 {
            format!("Sends SIGTERM to its {count} processes. ")
        } else {
            "Sends SIGTERM. ".into()
        }
    );
    ask(Pending {
        title: format!("{} {name}?", if force { "Force quit" } else { "Quit" }),
        message,
        confirm: if force { "Force Quit" } else { "Quit" }.into(),
        destructive: true,
        perform: Box::new(move || {
            let pids: Vec<String> = targets.iter().filter(|p| still_running(p)).map(|p| p.pid.to_string()).collect();
            if pids.is_empty() {
                return true;
            }
            // Numbers only, so nothing in the command comes from outside Velm.
            let command = format!("/bin/kill -s {} {} 2>/dev/null; exit 0", if force { "KILL" } else { "TERM" }, pids.join(" "));
            let script = format!("do shell script \"{command}\" with administrator privileges");
            // The prompt belongs to another process, so Velm keeps drawing while it is open.
            crate::app::job(move || {
                let out = std::process::Command::new("/usr/bin/osascript").args(["-e", &script]).output();
                let failure = match out {
                    Ok(o) if !o.status.success() => {
                        let err = String::from_utf8_lossy(&o.stderr).to_string();
                        // -128 is the person pressing Cancel.
                        (!err.contains("-128")).then(|| format!("macOS didn't allow it. {}", err.trim()))
                    }
                    Err(e) => Some(format!("Velm couldn't ask macOS for permission: {e}")),
                    _ => None,
                };
                if let Some(f) = failure {
                    crate::app::post_send(move |_| crate::app::run_free(move || crate::app::notice("Couldn't do that", &f)));
                }
            });
            true
        }),
    });
}

/// An app's actions. The open row's "" leaves out Quit, which has a button of its own.
fn app_menu(app: &mut App, a: &AppGroup, with_quit: bool) {
    let members: Vec<ProcessSample> = app.store.processes_in(a).into_iter().cloned().collect();
    let mut entries: Vec<(String, Option<Action>)> = Vec::new();
    if a.is_restricted() {
        let (n, s) = (a.name.clone(), a.is_system);
        if with_quit {
            let (n, m) = (n.clone(), members.clone());
            entries.push((format!("Quit {}", a.name), Some(action(move |_| quit_as_admin(&n, s, m.clone(), false)))));
        }
        let m = members.clone();
        entries.push(("Force Quit".into(), Some(action(move |_| quit_as_admin(&n, s, m.clone(), true)))));
    } else {
        if with_quit {
            let (a1, m1) = (a.clone(), members.clone());
            entries.push((format!("Quit {}", a.name), Some(action(move |_| ask(quit_app(&a1, &m1))))));
        }
        let (a2, m2) = (a.clone(), members.clone());
        entries.push(("Force Quit".into(), Some(action(move |_| ask(force_quit_app(&a2, &m2))))));
        entries.push((String::new(), None));
        let (a3, m3) = (a.clone(), members.clone());
        entries.push(((if a.is_suspended { "Resume" } else { "Suspend" }).into(), Some(action(move |_| ask(suspend_app(!a3.is_suspended, &a3, &m3))))));
    }
    entries.push((String::new(), None));
    if let Some(b) = a.bundle_path.clone() {
        entries.push(("Show in Finder".into(), Some(action(move |_| crate::app::reveal_in_finder(&b)))));
    }
    let name = a.name.clone();
    entries.push(("Copy Name".into(), Some(action(move |_| crate::app::copy_to_clipboard(&name)))));
    crate::app::popup_menu(entries);
}

fn process_menu(p: &ProcessSample) {
    let mut entries: Vec<(String, Option<Action>)> = Vec::new();
    if p.is_restricted {
        let (n, s, m) = (p.name.clone(), p.is_system, vec![p.clone()]);
        entries.push(("Quit Process".into(), Some(action(move |_| quit_as_admin(&n, s, m.clone(), false)))));
        let (n, s, m) = (p.name.clone(), p.is_system, vec![p.clone()]);
        entries.push(("Force Quit Process".into(), Some(action(move |_| quit_as_admin(&n, s, m.clone(), true)))));
    } else {
        let p1 = p.clone();
        entries.push(("Quit Process".into(), Some(action(move |_| ask(quit_process(&p1, false))))));
        let p2 = p.clone();
        entries.push(("Force Quit Process".into(), Some(action(move |_| ask(quit_process(&p2, true))))));
        entries.push((String::new(), None));
        let p3 = p.clone();
        entries.push(((if p.is_suspended { "Resume" } else { "Suspend" }).into(), Some(action(move |_| ask(suspend_process(!p3.is_suspended, &p3))))));
    }
    entries.push((String::new(), None));
    let path = p.path.clone();
    entries.push(("Show in Finder".into(), Some(action(move |_| crate::app::reveal_in_finder(&path)))));
    let pid = p.pid.to_string();
    entries.push(("Copy PID".into(), Some(action(move |_| crate::app::copy_to_clipboard(&pid)))));
    crate::app::popup_menu(entries);
}

