//! The Developer page: what you have running. One sentence on it, then the coding agents and
//! the servers you started, a row each; macOS's own listeners get one quiet line at the end.

use super::common::{cpu_capacity, table, table_row, usage_cells, Cell, Lead, Row};
use super::text::{and_list, plural};
use crate::app::{ask, App, Pending};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{ds, metrics, role, Color, Typo};
use crate::ui::theme::metrics::LIST_ROW;
use crate::ui::widgets::{self, dotted_line, icon_button, icon_slot, icon_slots_width, page_title, Bit};
use velm_core::format as fmt;
use velm_core::inspector::ProcessAction;
use velm_core::models::{AgentSession, DeveloperSnapshot, ListeningPort, Pid};

/// An address and port: code, so Geist Mono.
const PORT: Typo = Typo::LABEL_14_MONO;

/// The room a row's two icon buttons take at its trailing edge, with the gap before them.
const ICONS_ROOM: f64 = icon_slots_width(2) + 16.0;

pub fn developer(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let d = app.store.snapshot.developer.clone();
    let now = app.store.snapshot.date;
    let cap = cpu_capacity(&app.store.snapshot);
    // What you started is the page; what macOS runs for itself is a footnote.
    let mine: Vec<&ListeningPort> = d.ports.iter().filter(|p| !p.is_system).collect();
    let system: Vec<&ListeningPort> = d.ports.iter().filter(|p| p.is_system).collect();

    let mut cy = y + page_title(ui, "Developer", x, y, w);
    cy += verdict(ui, &d, &mine, x, cy, w);

    if !d.agents.is_empty() {
        cy += metrics::SECTION_GAP;
        cy += table(ui, "Coding agents", None, "", &d.agents, x, cy, w, |ui, s, ry| agent_row(ui, s, now, cap, x, ry, w));
    }
    if !mine.is_empty() {
        cy += metrics::SECTION_GAP;
        cy += table(ui, "Listening TCP ports", None, "", &mine, x, cy, w, |ui, p, ry| server_row(app, ui, p, x, ry, w));
    }
    if !system.is_empty() {
        cy += metrics::SECTION_GAP;
        cy += macos_line(ui, &system, x, cy, w);
    }
    cy - y
}

/// How things stand, in one sentence, and the one detail worth knowing: a server other devices
/// can reach comes before anything else.
fn verdict(ui: &mut Ui, d: &DeveloperSnapshot, mine: &[&ListeningPort], x: f64, y: f64, w: f64) -> f64 {
    let mut servers: Vec<Pid> = mine.iter().map(|p| p.pid).collect();
    servers.sort_unstable();
    servers.dedup();
    let (agents, working) = (d.agents.len(), d.agents.iter().filter(|a| a.is_working).count());

    let mut parts = Vec::new();
    if agents > 0 {
        parts.push(plural(agents, "agent"));
    }
    if !servers.is_empty() {
        parts.push(plural(servers.len(), "server"));
    }
    let headline = if parts.is_empty() { "0 agents, 0 servers".to_string() } else { format!("{} running", parts.join(" and ")) };

    let exposed: Vec<String> = mine.iter().filter(|p| !p.is_local_only).map(|p| p.port.to_string()).collect();
    let (detail, dot): (String, Color) = if !exposed.is_empty() {
        let ports = if exposed.len() == 1 { format!("Port {}", exposed[0]) } else { format!("Ports {}", and_list(&exposed)) };
        let verb = if exposed.len() == 1 { "is" } else { "are" };
        (format!("{ports} {verb} bound to a non-loopback address: reachable from other hosts unless a firewall blocks it"), role::WARNING)
    } else if parts.is_empty() {
        ("No agent processes and no TCP listeners owned by your user".into(), role::QUIET)
    } else {
        let mut bits = Vec::new();
        if agents > 0 {
            // Working: at least 1% of one core within the last 15 seconds.
            bits.push(format!("{working} of {} working (≥ 1% of one core in the last 15s)", plural(agents, "agent")));
        }
        if !servers.is_empty() {
            bits.push(if servers.len() == 1 { "listener bound to loopback only".into() } else { "all listeners bound to loopback only".to_string() });
        }
        (bits.join(" · "), role::HEALTHY)
    };
    let ink = if exposed.is_empty() { ds::GRAY_900 } else { ds::AMBER_900 };
    widgets::verdict(ui, &headline, &detail, dot, ink, None, x, y, w)
}

/// A coding agent: whether it is working, where, for how long, what it costs, and a way to its
/// folder or to end it. The row itself opens it in Apps.
fn agent_row(ui: &mut Ui, s: &AgentSession, now: f64, cap: f64, x: f64, y: f64, w: f64) {
    let mid = y + LIST_ROW / 2.0;
    let pid = s.pid;
    let place = if s.project.is_empty() || s.project == "—" { fmt::abbreviate_home(&s.cwd) } else { s.project.clone() };
    let tip = format!(
        "{} (CPU ≥ 1% of one core in the last 15s: {})\nPID {} · {} subprocesses · started {}\n{}",
        if s.is_working { "Working" } else { "Idle" },
        if s.is_working { "yes" } else { "no" },
        s.pid,
        s.child_count,
        fmt::when(s.start_time, now),
        fmt::abbreviate_home(&s.cwd)
    );
    let ink = if s.is_working { ds::GRAY_1000 } else { ds::GRAY_900 };
    // The session and its subprocesses.
    let (lead, aside) = (Lead::Dot(if s.is_working { Some(role::LIVE) } else { None }), format!("{place} · {}", fmt::duration(now - s.start_time)));
    let click = Some(action(move |app: &mut App| app.store.reveal_process(pid)));
    let row = Row { key: format!("agent.{pid}"), lead, name: &s.agent, aside, cells: usage_cells(s.cpu / cap, s.memory, ink), gap: 0.0, trailing: ICONS_ROOM, tip: Some(tip), click, ..Default::default() };
    table_row(ui, row, x, y, w);

    let cwd = s.cwd.clone();
    if !cwd.is_empty() {
        icon_button(ui, &format!("agent.folder.{pid}"), icon_slot(x, w, mid, 1), "folder", "Show Folder", Some(action(move |_| crate::app::reveal_in_finder(&cwd))));
    }
    let (agent, children, start) = (s.agent.clone(), s.child_count, s.start_time);
    icon_button(ui, &format!("agent.end.{pid}"), icon_slot(x, w, mid, 0), "stop.circle", "End Session", Some(action(move |_| {
        let mut message = format!("Sends SIGTERM to {agent} (PID {pid}) in {place}.");
        if children > 0 {
            message += &format!(" Its {} normally exit with it.", plural(children, "subprocess"));
        }
        ask(Pending {
            title: format!("End this {agent} session?"),
            message,
            confirm: "End Session".into(),
            destructive: true,
            perform: Box::new(move || !ProcessAction::is_still_running(pid, start) || ProcessAction::Terminate.send(pid)),
        });
    })));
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

/// A server you started, laid out as an agent's row is: a dot (amber, a warning, when other
/// devices can reach it; green otherwise), what runs it and from which folder, its address, and a way to open or stop it.
/// The row itself opens the process in Apps.
fn server_row(app: &App, ui: &mut Ui, p: &ListeningPort, x: f64, y: f64, w: f64) {
    let mid = y + LIST_ROW / 2.0;
    let (pid, port) = (p.pid, p.port);
    let exposed = !p.is_local_only;
    let reach = if exposed { "Non-loopback bind: reachable from other hosts unless a firewall blocks it" } else { "Loopback bind: reachable from this Mac only" };
    let proto = if p.is_ipv6 { "TCP6" } else { "TCP" };
    let cwd = p.cwd.as_deref().map(|c| format!("{}\n", fmt::abbreviate_home(c))).unwrap_or_default();
    let tip = format!("{} · PID {pid} · {proto} {}:{port} LISTEN\n{cwd}{reach}", p.process_name, p.address);
    // The folder it runs from says which project it is; failing that, the app it belongs to.
    let aside = p.project.clone().or_else(|| p.app_name.clone().filter(|a| *a != p.process_name)).unwrap_or_default();
    let (lead, cells) = (Lead::Dot(Some(if exposed { role::WARNING } else { role::HEALTHY })), vec![Cell::Text(String::new(), ds::GRAY_1000, ADDRESS_W)]);
    let click = Some(action(move |app: &mut App| app.store.reveal_process(pid)));
    let row = Row { key: format!("port.{}", p.id()), lead, name: &p.process_name, aside, cells, trailing: ICONS_ROOM, tip: Some(tip), click, ..Default::default() };
    let addr_x = table_row(ui, row, x, y, w);
    // The address in the row's cell: the port bright (amber, like the dot, when other devices
    // can reach it), the host quiet before it.
    let pw = ui.p.text_in(&port.to_string(), PORT.strong(), if exposed { ds::AMBER_900 } else { ds::GRAY_1000 }, Rect::new(addr_x, y, ADDRESS_W, LIST_ROW), Align::Right, Truncate::Tail);
    ui.p.text_in(&format!("{}:", p.address), PORT, ds::GRAY_900, Rect::new(addr_x, y, ADDRESS_W - pw, LIST_ROW), Align::Right, Truncate::Tail);

    if looks_like_web(p) {
        let open = action(move |_| crate::app::open_url(&format!("http://localhost:{port}")));
        icon_button(ui, &format!("port.open.{}", p.id()), icon_slot(x, w, mid, 1), "arrow.up.right", &format!("Open localhost:{port} in your browser"), Some(open));
    }
    let started = app.store.snapshot.processes.process(pid).map(|x| x.start_time);
    let (pname, app_name) = (p.process_name.clone(), p.app_name.clone());
    icon_button(ui, &format!("port.stop.{}", p.id()), icon_slot(x, w, mid, 0), "stop.circle", "Stop", Some(action(move |_| {
        let owner = app_name.clone().filter(|a| *a != pname);
        let mut message = format!("Sends SIGTERM to {pname} (PID {pid}).");
        match (&owner, &app_name) {
            (Some(o), _) => message += &format!(" It is part of {o}, which may stop working."),
            (None, Some(_)) => message += " The app may stop working.",
            _ => {}
        }
        ask(Pending {
            title: format!("Stop the server on port {port}?"),
            message,
            confirm: "Stop".into(),
            destructive: true,
            perform: Box::new(move || {
                if let Some(s) = started && !ProcessAction::is_still_running(pid, s) {
                    return true;
                }
                ProcessAction::Terminate.send(pid)
            }),
        });
    })));
}

/// The width of a server's address.
const ADDRESS_W: f64 = 190.0;

/// macOS's own name for a listener people know by another.
fn macos_name(p: &ListeningPort) -> String {
    match p.process_name.as_str() {
        "ControlCenter" if p.port == 5000 || p.port == 7000 => "AirPlay Receiver (ControlCenter)".into(),
        "rapportd" => "rapportd (Handoff)".into(),
        n => n.into(),
    }
}

/// macOS's own listeners, on one quiet line: each name a way to its process, and AirPlay
/// Receiver, the one other devices use, a way to the setting that turns it off.
fn macos_line(ui: &mut Ui, ports: &[&ListeningPort], x: f64, y: f64, w: f64) -> f64 {
    let mut groups: Vec<(String, Pid, Vec<u16>)> = Vec::new();
    for p in ports {
        let name = macos_name(p);
        match groups.iter_mut().find(|g| g.0 == name) {
            Some(g) => g.2.push(p.port),
            None => groups.push((name, p.pid, vec![p.port])),
        }
    }
    let labels: Vec<(String, String, String)> = groups
        .iter()
        .map(|(name, pid, list)| {
            let ports = list.iter().map(u16::to_string).collect::<Vec<_>>().join(", ");
            let tip = if name.starts_with("AirPlay Receiver") {
                "AirPlay Receiver listens on all addresses. Click to turn it off in System Settings.".to_string()
            } else {
                format!("macOS process, PID {pid}")
            };
            (format!("macos.{name}"), format!("{name} {ports}"), tip)
        })
        .collect();
    let bits = groups
        .iter()
        .zip(&labels)
        .map(|((name, pid, _), (key, label, tip))| {
            let click = if name.starts_with("AirPlay Receiver") {
                action(|_| crate::app::open_url("x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension"))
            } else {
                let pid = *pid;
                action(move |app: &mut App| app.store.reveal_process(pid))
            };
            Bit::Link(key, label, Some(tip.as_str()), click)
        })
        .collect();
    dotted_line(ui, Typo::LABEL_13, Some("Also listening, macOS processes:"), bits, x, y, w)
}
