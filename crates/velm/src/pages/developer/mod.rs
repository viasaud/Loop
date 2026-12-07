//! The Developer page ("Code" in the sidebar): what you have running, in the shared kit's cards.
//! Top to bottom:
//!
//! - the coding agents: with two or more, a sheet of how many are busy and what they cost
//!   together; then a row each, its dot lit while it works, its folder and kind, its CPU and
//!   memory. A row opens in place to its state, age, subprocesses and number, where it runs, and
//!   ways to its folder, to Apps, or to end it;
//! - the servers you started: a row for each process and port, its address, and a warning badge
//!   when other devices can connect. A row opens to its reach, protocol, number and age, and ways
//!   to its folder, to Apps, to your browser, or to stop it;
//! - macOS's own listeners, in a card that stays folded until opened.
//!
//! Agents and ports are read only while this page or Apps is open: until the first reading the
//! page says it is looking, never that nothing runs.

pub mod fake;

use crate::kit::{self, card, columns_x, flip, percent_text, share_text, sheet, split_reading, split_unit, even_columns, Card, Column, Fact, Lead, Line, MeterFigure, RowAction, SheetCell, CARD_PAD, GUTTER, MAX_W};
use crate::control::{ask_to_end, menu, Target};
use crate::app::App;
use crate::ui::ctx::{action, Action, Ui};
use crate::ui::theme::{palette, role, HEALTHY_HUE};
use crate::ui::widgets::Tone;
use velm_core::format as fmt;
use velm_core::models::{AgentSession, DeveloperSnapshot, ListeningPort, Pid, Snapshot};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    reads: Reads { developer: true, ..Reads::NONE },
    ..Page::new(PageId::Developer, "Code", "terminal", Group::Tools, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    fake::apply(app);
    let app = &*app;
    let s = &app.store.snapshot;
    let w = w.min(MAX_W);
    let mut cy = y + kit::page_title(ui, PAGE.title, x, y, w) + GUTTER;
    let Some(d) = fake::developer(s.date).unwrap_or_else(|| s.developer.clone()) else {
        return cy + kit::nothing(ui, "developer.wait", "Looking for agents and servers", None, x, cy, w) - y;
    };
    let (mine, system) = (servers(&d.ports, false), servers(&d.ports, true));
    if d.agents.is_empty() && mine.is_empty() {
        cy += kit::nothing(ui, "developer.none", "No coding agents or servers are running", None, x, cy, w) + GUTTER;
    }
    if !d.agents.is_empty() {
        cy += agents_card(app, ui, &d, x, cy, w) + GUTTER;
    }
    if !mine.is_empty() {
        cy += servers_card(app, ui, &mine, x, cy, w) + GUTTER;
    }
    if !system.is_empty() {
        cy += macos_card(app, ui, &system, x, cy, w) + GUTTER;
    }
    cy - GUTTER - y
}

/// Whether a row (by its key) is open.
fn is_open(app: &App, key: &str) -> bool {
    app.page_state.flags.contains(key)
}

/// Opens a row (by its key), or shuts it when it is open.
fn toggle(key: &str) -> Action {
    let key = key.to_string();
    action(move |app: &mut App| flip(&mut app.page_state.flags, key.clone()))
}

/// Quit, Force Quit and Suspend for a process, on a right-click of its row, while it is listed.
fn process_menu(s: &Snapshot, pid: Pid) -> Option<Action> {
    let p = s.processes.process(pid)?.clone();
    Some(action(move |_| menu(Target::Process(p.clone()), true)))
}

/// Opens the process in Apps.
fn show_in_apps(key: String, pid: Pid) -> RowAction<'static> {
    RowAction { key, symbol: Some("square.stack.3d.up"), label: None, tip: Some("Show in Apps".into()), click: Some(action(move |app: &mut App| app.store.reveal_process(pid))) }
}

/// Shows a folder in Finder.
fn show_folder(key: String, folder: &str) -> RowAction<'static> {
    let folder = folder.to_string();
    RowAction { key, symbol: Some("folder"), label: None, tip: Some("Show in Finder".into()), click: Some(action(move |_| crate::app::reveal_in_finder(&folder))) }
}

/// A row of a list in a card, as `line` makes it, opening in place to what `detail` draws under
/// it. Returns its height.
fn opening_row<'a>(ui: &mut Ui, key: &str, open: bool, line: impl Fn() -> Line<'a>, detail: impl Fn(&mut Ui, f64, f64, f64) -> f64, x: f64, y: f64, w: f64) -> f64 {
    let (h, _) = kit::unfold(ui, key, open, x - CARD_PAD, y, w + CARD_PAD * 2.0, |ui, full| {
        let mut hy = y + kit::line(ui, line(), x, y, w);
        if full {
            hy += detail(ui, x, hy, w);
        }
        hy - y
    });
    h
}

/// The least room the figure columns leave a row's name and what follows it.
const NAME_ROOM: f64 = 170.0;

/// How many of a row's figure columns fit across w: both, or CPU alone.
fn figure_columns(w: f64) -> usize {
    if columns_x(0.0, w, 2) - Lead::DOT - 12.0 < NAME_ROOM { 1 } else { 2 }
}

// MARK: Agents

/// The agents' card: how many and what they cost together, then a row each.
fn agents_card(app: &App, ui: &mut Ui, d: &DeveloperSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let s = &app.store.snapshot;
    let count = d.agents.len().to_string();
    let head = Card::plain("Agents").count(&count);
    let summary = (d.agents.len() > 1).then(|| agent_cells(&d.agents, kit::cpu_capacity(s), s.memory.total));
    let places: Vec<String> = d.agents.iter().map(place).collect();
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        if let Some(cells) = &summary {
            cy += sheet(ui, cells, even_columns(cells.len(), w, 120.0), x, cy, w);
        }
        for (i, (a, place)) in d.agents.iter().zip(&places).enumerate() {
            let key = format!("developer.agent.{}", a.pid);
            let open = is_open(app, &key);
            let line = || {
                let mut l = agent_line(s, a, place, figure_columns(w), &key, open);
                l.rule = i > 0 || summary.is_some();
                l
            };
            cy += opening_row(ui, &key, open, line, |ui, x, y, w| agent_detail(s, ui, a, place, x, y, w), x, cy, w);
        }
        cy - y
    })
}

/// What names an agent's row: the project it works on, or failing that its folder.
fn place(a: &AgentSession) -> String {
    if a.project.is_empty() || a.project == "—" { fmt::abbreviate_home(&a.cwd) } else { a.project.clone() }
}

/// Whether an agent was working, as its row says on hover and its detail in full.
fn state_words(a: &AgentSession) -> (&'static str, &'static str) {
    if a.is_working {
        ("Busy", "Used at least 1% of one core in the last 15 seconds")
    } else {
        ("Idle", "Used less than 1% of one core in the last 15 seconds")
    }
}

/// The agents together: how many were busy, and their CPU and memory, each with a meter.
fn agent_cells(agents: &[AgentSession], capacity: f64, ram: u64) -> Vec<SheetCell> {
    let working = agents.iter().filter(|a| a.is_working).count();
    let mut busy = SheetCell::new("Busy", vec![(working.to_string(), format!("of {}", agents.len()))]);
    busy.tip = Some("Agents that used at least 1% of a core in the last 15 seconds".into());
    let cpu = agents.iter().map(|a| a.cpu).sum::<f64>() / capacity.max(1.0);
    let ink = crate::ui::chart::load_color(HEALTHY_HUE.main, cpu);
    let mut c = SheetCell::new("CPU", vec![split_reading(&percent_text(cpu * 100.0))]);
    c.meter = Some(vec![(cpu * 100.0, ink)]);
    c.tip = Some("The agents and their subprocesses, as a share of the whole processor".into());
    let bytes: u64 = agents.iter().map(|a| a.memory).sum();
    let share = bytes as f64 / ram.max(1) as f64;
    let mut m = SheetCell::new("Memory", vec![split_unit(&fmt::bytes(bytes))]);
    m.meter = Some(vec![(share * 100.0, crate::ui::chart::load_color(HEALTHY_HUE.main, share))]);
    m.tip = (ram > 0).then(|| format!("{} of RAM, the agents and their subprocesses together", share_text(share)));
    vec![busy, c, m]
}

/// An agent's row: its dot lit while it works, where it works and what it is, and its CPU and
/// memory. A click opens it; a right-click offers Quit and the rest.
fn agent_line<'a>(s: &Snapshot, a: &AgentSession, place: &'a str, columns: usize, key: &str, open: bool) -> Line<'a> {
    let mut l = Line::new(key, Lead::Dot(if a.is_working { role::HEALTHY } else { palette::GRAY_6 }), place);
    l.aside = Some(a.agent.clone());
    let cpu = a.cpu / kit::cpu_capacity(s).max(1.0);
    let ram = a.memory as f64 / s.memory.total.max(1) as f64;
    l.cells = vec![Column::Figure(MeterFigure::load(percent_text(cpu * 100.0), cpu, HEALTHY_HUE.main)), Column::Figure(MeterFigure::load(fmt::bytes(a.memory), ram, HEALTHY_HUE.main))];
    l.cells.truncate(columns);
    let (state, why) = state_words(a);
    l.tip = Some(format!("{state}: {}", kit::decapitalized(why)));
    l.click = Some(toggle(key));
    l.menu = process_menu(s, a.pid);
    l.chosen = open;
    l
}

/// An agent's facts: whether it is working, how long it has run, its subprocesses and number.
fn agent_facts(a: &AgentSession, now: f64) -> Vec<Fact> {
    let (state, why) = state_words(a);
    vec![
        Fact::new("State", state, why),
        Fact::new("Running", fmt::duration(now - a.start_time), format!("Started at {}", fmt::when(a.start_time, now))),
        Fact::new("Subprocesses", a.child_count.to_string(), "Processes it started that are still running"),
        Fact::new("PID", a.pid.to_string(), ""),
    ]
}

/// What an opened agent adds: its facts, then its folder, and ways to it, to Apps, and to end it.
fn agent_detail(s: &Snapshot, ui: &mut Ui, a: &AgentSession, place: &str, x: f64, y: f64, w: f64) -> f64 {
    let pid = a.pid;
    let mut cy = y + kit::facts(ui, &format!("developer.agent.fact.{pid}"), &agent_facts(a, s.date), x, y, w);
    let mut buttons = Vec::new();
    if !a.cwd.is_empty() {
        buttons.push(show_folder(format!("developer.agent.folder.{pid}"), &a.cwd));
    }
    buttons.push(show_in_apps(format!("developer.agent.apps.{pid}"), pid));
    let (agent, children, start, place) = (a.agent.clone(), a.child_count, a.start_time, place.to_string());
    let end = action(move |_| {
        let mut message = format!("Velm will ask {agent} (PID {pid}) in {place} to quit.");
        match children {
            0 => {}
            1 => message += " Its subprocess usually quits with it.",
            n => message += &format!(" Its {n} subprocesses usually quit with it."),
        }
        ask_to_end(format!("End this {agent} session?"), message, "End Session", pid, Some(start));
    });
    buttons.push(RowAction { key: format!("developer.agent.end.{pid}"), symbol: None, label: Some("End Session"), tip: None, click: Some(end) });
    cy += kit::action_row(ui, &format!("developer.agent.do.{pid}"), &fmt::abbreviate_home(&a.cwd), &buttons, x, cy, w);
    cy - y
}

// MARK: Servers

/// A process listening on a port, over IPv4, IPv6 or both: one row, however many sockets.
#[derive(Debug, PartialEq)]
pub struct Server<'a> {
    /// Its first socket: the IPv4 one when there is one.
    pub port: &'a ListeningPort,
    pub v4: bool,
    pub v6: bool,
    /// Whether any of its sockets takes connections from other devices.
    pub exposed: bool,
}

impl Server<'_> {
    pub fn key(&self) -> String {
        format!("developer.port.{}.{}", self.port.pid, self.port.port)
    }

    fn protocol(&self) -> &'static str {
        match (self.v4, self.v6) {
            (true, true) => "IPv4, IPv6",
            (false, true) => "IPv6",
            _ => "IPv4",
        }
    }

    /// Its address in a row: the host quiet, then the port.
    fn address(&self) -> Column {
        Column::Split(format!("{}:", self.port.address), self.port.port.to_string(), palette::GRAY_10, ADDRESS_W)
    }
}

/// A server's dot: yellow, a warning, when other devices can connect; quiet otherwise.
fn reach_dot(v: &Server) -> Lead<'static> {
    Lead::Dot(if v.exposed { role::WARNING } else { palette::GRAY_6 })
}

/// The width of a server's address.
const ADDRESS_W: f64 = 190.0;

/// The ports macOS listens on (`system`), or the rest, as one server per process and port, in
/// the order of their ports.
pub fn servers(ports: &[ListeningPort], system: bool) -> Vec<Server<'_>> {
    let mut out: Vec<Server> = Vec::new();
    for p in ports.iter().filter(|p| p.is_system == system) {
        match out.iter_mut().find(|s| s.port.pid == p.pid && s.port.port == p.port) {
            Some(s) => {
                if s.port.is_ipv6 && !p.is_ipv6 {
                    s.port = p;
                }
                s.v4 |= !p.is_ipv6;
                s.v6 |= p.is_ipv6;
                s.exposed |= !p.is_local_only;
            }
            None => out.push(Server { port: p, v4: !p.is_ipv6, v6: p.is_ipv6, exposed: !p.is_local_only }),
        }
    }
    out.sort_by_key(|s| (s.port.port, s.port.pid));
    out
}

/// Whether the port is likely to answer a browser.
fn looks_like_web(p: &ListeningPort) -> bool {
    let name = p.process_name.to_lowercase();
    if ["node", "bun", "deno", "python", "python3", "ruby", "vite", "php", "caddy", "nginx"].iter().any(|n| name.contains(n)) {
        return true;
    }
    if [3306, 3307, 3389, 8086, 8125].contains(&p.port) {
        return false;
    }
    [80, 443, 1313, 4200, 5173].contains(&p.port) || (3000..=3999).contains(&p.port) || (8000..=8999).contains(&p.port)
}

/// What a badge says of a server other devices can connect to, and on hover.
const OPEN_BADGE: &str = "Open to the network";
const OPEN_TIP: &str = "Other devices can connect unless a firewall blocks them";

/// The servers' card: a row for each process and port.
fn servers_card(app: &App, ui: &mut Ui, list: &[Server], x: f64, y: f64, w: f64) -> f64 {
    let s = &app.store.snapshot;
    let count = list.len().to_string();
    let head = Card::plain("Servers").count(&count);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        for (i, v) in list.iter().enumerate() {
            let key = v.key();
            let open = is_open(app, &key);
            let line = || {
                let mut l = server_line(s, v, &key, open);
                l.rule = i > 0;
                l
            };
            cy += opening_row(ui, &key, open, line, |ui, x, y, w| server_detail(s, ui, v, x, y, w), x, cy, w);
        }
        cy - y
    })
}

/// A server's row: what runs it and from which project (or app), a badge when other devices can
/// connect, and its address. A click opens it; a right-click offers Quit and the rest.
fn server_line<'a>(s: &Snapshot, v: &Server<'a>, key: &str, open: bool) -> Line<'a> {
    let p = v.port;
    let mut l = Line::new(key, reach_dot(v), &p.process_name);
    l.aside = p.project.clone().or_else(|| p.app_name.clone().filter(|a| *a != p.process_name));
    l.badge = v.exposed.then_some((OPEN_BADGE, Tone::Warning));
    l.cells = vec![v.address()];
    l.tip = v.exposed.then(|| OPEN_TIP.into());
    l.click = Some(toggle(key));
    l.menu = process_menu(s, p.pid);
    l.chosen = open;
    l
}

/// A server's facts: who can connect, over which protocol, its number and how long it has run.
fn server_facts(v: &Server, started: Option<f64>, now: f64) -> Vec<Fact> {
    let reach = if v.exposed { Fact::new("Reach", "Network", OPEN_TIP) } else { Fact::new("Reach", "This Mac", "Only apps on this Mac can connect") };
    let running = match started {
        Some(t) => Fact::new("Running", fmt::duration(now - t), format!("Started at {}", fmt::when(t, now))),
        None => Fact::new("Running", "—", ""),
    };
    let protocol = Fact::new("Protocol", v.protocol(), "");
    let protocol = if v.v4 && v.v6 { protocol.short("Both") } else { protocol };
    vec![reach, protocol, Fact::new("PID", v.port.pid.to_string(), ""), running]
}

/// What an opened server adds: its facts, then its folder, and ways to it, to Apps, to the
/// browser and to stop it.
fn server_detail(s: &Snapshot, ui: &mut Ui, v: &Server, x: f64, y: f64, w: f64) -> f64 {
    let p = v.port;
    let (pid, port, key) = (p.pid, p.port, v.key());
    let started = s.processes.process(pid).map(|x| x.start_time);
    let mut cy = y + kit::facts(ui, &format!("{key}.fact"), &server_facts(v, started, s.date), x, y, w);
    let mut buttons = Vec::new();
    if let Some(cwd) = &p.cwd {
        buttons.push(show_folder(format!("{key}.folder"), cwd));
    }
    buttons.push(show_in_apps(format!("{key}.apps"), pid));
    if looks_like_web(p) {
        let open = action(move |_| crate::app::open_url(&format!("http://localhost:{port}")));
        buttons.push(RowAction { key: format!("{key}.browse"), symbol: Some("arrow.up.right"), label: Some("Open"), tip: Some(format!("Open localhost:{port} in your browser")), click: Some(open) });
    }
    let (pname, app_name) = (p.process_name.clone(), p.app_name.clone());
    let stop = action(move |_| {
        let mut message = format!("Velm will ask {pname} (PID {pid}) to quit.");
        match (app_name.clone().filter(|a| *a != pname), &app_name) {
            (Some(o), _) => message += &format!(" It's part of {o}, which may stop working."),
            (None, Some(_)) => message += " This quits the app.",
            _ => {}
        }
        ask_to_end(format!("Stop the server on port {port}?"), message, "Stop", pid, started);
    });
    buttons.push(RowAction { key: format!("{key}.stop"), symbol: None, label: Some("Stop"), tip: None, click: Some(stop) });
    let words = p.cwd.as_deref().map(fmt::abbreviate_home).or_else(|| p.app_name.clone()).unwrap_or_default();
    cy += kit::action_row(ui, &format!("{key}.do"), &words, &buttons, x, cy, w);
    cy - y
}

// MARK: macOS

/// The flag that keeps macOS's card open.
const MACOS_OPEN: &str = "developer.macos";

/// What people know a macOS listener as, and its process's name after it.
fn macos_name(p: &ListeningPort) -> (&str, &str) {
    match p.process_name.as_str() {
        "ControlCenter" if p.port == 5000 || p.port == 7000 => ("AirPlay Receiver", "ControlCenter"),
        "rapportd" => ("Handoff", "rapportd"),
        n => (n, ""),
    }
}

/// macOS's own listeners, folded until opened: each a row that opens it in Apps, AirPlay
/// Receiver's the setting that turns it off.
fn macos_card(app: &App, ui: &mut Ui, list: &[Server], x: f64, y: f64, w: f64) -> f64 {
    let open = is_open(app, MACOS_OPEN);
    let count = list.len().to_string();
    let head = Card::plain("macOS").count(&count).fold(MACOS_OPEN, open, Some(toggle(MACOS_OPEN)));
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        for (i, v) in list.iter().enumerate() {
            let (name, process) = macos_name(v.port);
            let airplay = name == "AirPlay Receiver";
            let mut l = Line::new(format!("developer.macos.{}.{}", v.port.pid, v.port.port), reach_dot(v), name);
            l.aside = (!process.is_empty()).then(|| process.to_string());
            l.badge = v.exposed.then_some((OPEN_BADGE, Tone::Warning));
            l.cells = vec![v.address()];
            l.rule = i > 0;
            let pid = v.port.pid;
            l.click = Some(if airplay {
                action(|_| crate::app::open_url("x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension"))
            } else {
                action(move |app: &mut App| app.store.reveal_process(pid))
            });
            l.tip = Some(if airplay { "Turn it off in AirDrop & Handoff settings".into() } else { format!("Part of macOS, PID {pid}") });
            cy += kit::line(ui, l, x, cy, w);
        }
        cy - y
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(pid: Pid, port: u16, v6: bool, local: bool) -> ListeningPort {
        ListeningPort { port, pid, process_name: "node".into(), is_local_only: local, is_ipv6: v6, address: if v6 { "[::1]".into() } else { "127.0.0.1".into() }, is_system: false, project: None, cwd: None, app_name: None }
    }

    fn agent(pid: Pid, working: bool, cpu: f64, memory: u64) -> AgentSession {
        AgentSession { pid, agent: "Claude Code".into(), project: "velm".into(), cwd: "/tmp/velm".into(), start_time: 0.0, cpu, memory, child_count: 2, is_working: working }
    }

    #[test]
    fn a_port_over_both_protocols_is_one_server_shown_by_its_ipv4_address() {
        let ports = [port(7, 3000, true, true), port(7, 3000, false, true), port(7, 3001, false, false), port(9, 3000, false, true)];
        let list = servers(&ports, false);
        assert_eq!(list.len(), 3);
        assert_eq!((list[0].port.pid, list[0].port.port, list[0].port.address.as_str()), (7, 3000, "127.0.0.1"));
        assert_eq!(list[0].protocol(), "IPv4, IPv6");
        assert!(!list[0].exposed);
        assert_eq!((list[1].port.pid, list[1].port.port), (9, 3000));
        assert!(list[2].exposed);
        assert_eq!(list[2].protocol(), "IPv4");
    }

    #[test]
    fn macos_listeners_are_kept_apart_from_yours() {
        let mut airplay = port(1, 7000, false, false);
        airplay.is_system = true;
        airplay.process_name = "ControlCenter".into();
        let ports = [airplay, port(2, 5173, false, true)];
        assert_eq!(servers(&ports, false).len(), 1);
        let system = servers(&ports, true);
        assert_eq!(macos_name(system[0].port), ("AirPlay Receiver", "ControlCenter"));
    }

    #[test]
    fn a_server_that_others_can_reach_says_so() {
        let ports = [port(7, 3000, false, false), port(7, 3000, true, true)];
        let v = &servers(&ports, false)[0];
        let facts = server_facts(v, Some(0.0), 7200.0);
        assert_eq!((facts[0].name.as_str(), facts[0].value.as_str()), ("Reach", "Network"));
        assert_eq!(facts[1].value, "IPv4, IPv6");
        assert_eq!(facts[3].value, "2h 0m");
        let unknown = server_facts(v, None, 7200.0);
        assert_eq!(unknown[3].value, "—");
    }

    #[test]
    fn the_agents_together_are_how_many_were_busy_and_what_they_cost() {
        let agents = [agent(1, true, 50.0, 1 << 30), agent(2, false, 0.0, 1 << 30)];
        let cells = agent_cells(&agents, 800.0, 16 << 30);
        assert_eq!(cells[0].figure, vec![("1".to_string(), "of 2".to_string())]);
        assert_eq!(cells[1].meter.as_ref().unwrap()[0].0, 6.25);
        assert_eq!(cells[2].tip.as_deref(), Some("12.50% of RAM, the agents and their subprocesses together"));
    }

    #[test]
    fn an_agent_is_named_by_its_project_or_its_folder() {
        let mut a = agent(1, true, 0.0, 0);
        assert_eq!(place(&a), "velm");
        a.project = "—".into();
        assert_eq!(place(&a), "/tmp/velm");
        let facts = agent_facts(&a, 90.0);
        assert_eq!(facts.iter().map(|f| f.value.as_str()).collect::<Vec<_>>(), ["Busy", "1m", "2", "1"]);
    }

    #[test]
    fn web_servers_are_offered_to_the_browser() {
        assert!(looks_like_web(&port(1, 9999, false, true)));
        let mut db = port(1, 3306, false, true);
        db.process_name = "mysqld".into();
        assert!(!looks_like_web(&db));
    }
}
