//! The Developer page: what you have running. One sentence on it, then the coding agents and
//! the servers you started, a row each; macOS's own listeners get one quiet line at the end.

use super::common::{cpu_capacity, percent_text, table};
use super::text::{and_list, plural};
use crate::app::{ask, App, Pending};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{metrics, shade, status, Color, Typo, Weight};
use crate::ui::theme::metrics::LIST_ROW;
use crate::ui::widgets::{self, link, page_title, list_row};
use velm_core::format as fmt;
use velm_core::inspector::ProcessAction;
use velm_core::models::{AgentSession, DeveloperSnapshot, ListeningPort, Pid};

/// A row's icon buttons, and the room they take at its trailing edge.
pub(super) const ICON: f64 = 26.0;
const ICONS_W: f64 = ICON * 2.0 + 2.0;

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
        (format!("{ports} {verb} bound to a non-loopback address: reachable from other hosts unless a firewall blocks it"), status::WARNING)
    } else if parts.is_empty() {
        ("No agent processes and no TCP listeners owned by your user".into(), shade::TEXT3)
    } else {
        let mut bits = Vec::new();
        if agents > 0 {
            // Working: at least 1% of one core within the last 15 seconds.
            bits.push(format!("{working} of {} working (≥ 1% of one core in the last 15s)", plural(agents, "agent")));
        }
        if !servers.is_empty() {
            bits.push(if servers.len() == 1 { "listener bound to loopback only".into() } else { "all listeners bound to loopback only".to_string() });
        }
        (bits.join(" · "), status::GOOD)
    };
    let ink = if exposed.is_empty() { shade::TEXT2 } else { status::WARNING };
    widgets::verdict(ui, &headline, &detail, dot, ink, None, x, y, w)
}

/// An icon button with no frame: a quiet glyph that lights up, on a soft round, under the
/// pointer. Drawn after its row, so it takes the click.
pub(super) fn icon_button(ui: &mut Ui, key: &str, r: Rect, symbol: &str, tip: &str, click: Action) {
    let (hover, pressed) = ui.hit(id(key), r, Some(click));
    ui.tip(tip);
    if pressed {
        ui.p.fill_round(r, metrics::CONTROL_RADIUS, shade::KEY_PRESSED);
    } else if hover {
        ui.p.fill_round(r, metrics::CONTROL_RADIUS, shade::KEY_HOVER);
    }
    ui.p.symbol(symbol, 13.0, Weight::Medium, if hover { shade::TEXT } else { shade::TEXT3 }, Point::new(r.mid_x(), r.mid_y()));
}

/// The two icon slots at a row's trailing edge: `first` (optional) then `last`.
fn icon_slots(x: f64, w: f64, mid: f64) -> (Rect, Rect) {
    let last = Rect::new(x + w - ICON + 4.0, mid - ICON / 2.0, ICON, ICON);
    let first = Rect::new(last.x - ICON - 2.0, last.y, ICON, ICON);
    (first, last)
}

/// A name, then something quieter after it: the row's left side.
pub(super) fn name_and_aside(ui: &Ui, name: &str, aside: &str, x: f64, y: f64, w: f64) {
    name_and_aside_in(ui, name, shade::TEXT, aside, shade::TEXT3, x, y, w);
}

/// `name_and_aside` in inks of the row's choosing.
pub(super) fn name_and_aside_in(ui: &Ui, name: &str, name_ink: Color, aside: &str, aside_ink: Color, x: f64, y: f64, w: f64) {
    let nw = ui.p.text_in(name, Typo::ROW, name_ink, Rect::new(x, y, (w * 0.6).max(w - 140.0).min(w), LIST_ROW), Align::Left, Truncate::Tail);
    let ax = x + nw + 10.0;
    if !aside.is_empty() && x + w - ax > 30.0 {
        ui.p.text_in(aside, Typo::BODY, aside_ink, Rect::new(ax, y, x + w - ax, LIST_ROW), Align::Left, Truncate::Middle);
    }
}

/// The width of `usage`'s two figures.
pub(super) const USAGE_W: f64 = 56.0 + 80.0;

/// What something running costs, as a row's figures: its share of the whole processor, then
/// its memory.
pub(super) fn usage(ui: &Ui, cpu_share: f64, memory: u64, ink: Color, x: f64, y: f64) {
    ui.p.text_in(&percent_text(cpu_share * 100.0), Typo::BODY, ink, Rect::new(x, y, 56.0, LIST_ROW), Align::Right, Truncate::Tail);
    ui.p.text_in(&fmt::bytes(memory), Typo::BODY, ink, Rect::new(x + 56.0, y, 80.0, LIST_ROW), Align::Right, Truncate::Tail);
}

/// A coding agent: whether it is working, where, for how long, what it costs, and a way to its
/// folder or to end it. The row itself opens it in Apps.
fn agent_row(ui: &mut Ui, s: &AgentSession, now: f64, cap: f64, x: f64, y: f64, w: f64) {
    let mid = y + LIST_ROW / 2.0;
    let pid = s.pid;
    list_row(ui, &format!("agent.{pid}"), x, y, w, Some(action(move |app: &mut App| app.store.reveal_process(pid))));
    let place = if s.project.is_empty() || s.project == "—" { fmt::abbreviate_home(&s.cwd) } else { s.project.clone() };
    ui.tip(&format!(
        "{} (CPU ≥ 1% of one core in the last 15s: {})\nPID {} · {} subprocesses · started {}\n{}",
        if s.is_working { "Working" } else { "Idle" },
        if s.is_working { "yes" } else { "no" },
        s.pid,
        s.child_count,
        fmt::when(s.start_time, now),
        fmt::abbreviate_home(&s.cwd)
    ));

    ui.p.circle(Point::new(x + 5.0, mid), 3.5, if s.is_working { status::GOOD } else { shade::TEXT3 });
    let figures_x = x + w - ICONS_W - 16.0 - USAGE_W;
    let aside = format!("{place} · {}", fmt::duration(now - s.start_time));
    name_and_aside(ui, &s.agent, &aside, x + 22.0, y, figures_x - x - 22.0 - 16.0);
    let ink = if s.is_working { shade::TEXT } else { shade::TEXT2 };
    // The session and its subprocesses.
    usage(ui, s.cpu / cap, s.memory, ink, figures_x, y);

    let (first, last) = icon_slots(x, w, mid);
    let cwd = s.cwd.clone();
    if !cwd.is_empty() {
        icon_button(ui, &format!("agent.folder.{pid}"), first, "folder", "Show Folder", action(move |_| crate::app::reveal_in_finder(&cwd)));
    }
    let (agent, children, start) = (s.agent.clone(), s.child_count, s.start_time);
    icon_button(ui, &format!("agent.end.{pid}"), last, "stop.circle", "End Session", action(move |_| {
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
    }));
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

/// A server you started, laid out as an agent's row is: a dot (peach when other devices can
/// reach it), what runs it and from which folder, its address, and a way to open or stop it.
/// The row itself opens the process in Apps.
fn server_row(app: &App, ui: &mut Ui, p: &ListeningPort, x: f64, y: f64, w: f64) {
    let mid = y + LIST_ROW / 2.0;
    let (pid, port) = (p.pid, p.port);
    let exposed = !p.is_local_only;
    list_row(ui, &format!("port.{}", p.id()), x, y, w, Some(action(move |app: &mut App| app.store.reveal_process(pid))));
    let reach = if exposed { "Non-loopback bind: reachable from other hosts unless a firewall blocks it" } else { "Loopback bind: reachable from this Mac only" };
    let proto = if p.is_ipv6 { "TCP6" } else { "TCP" };
    ui.tip(&match p.cwd.as_deref().map(fmt::abbreviate_home) {
        Some(c) => format!("{} · PID {pid} · {proto} {}:{port} LISTEN\n{c}\n{reach}", p.process_name, p.address),
        None => format!("{} · PID {pid} · {proto} {}:{port} LISTEN\n{reach}", p.process_name, p.address),
    });

    ui.p.circle(Point::new(x + 5.0, mid), 3.5, if exposed { status::WARNING } else { status::GOOD });
    let addr_w = 190.0;
    let addr_right = x + w - ICONS_W - 16.0;
    // The folder it runs from says which project it is; failing that, the app it belongs to.
    let aside = p.project.clone().or_else(|| p.app_name.clone().filter(|a| *a != p.process_name)).unwrap_or_default();
    name_and_aside(ui, &p.process_name, &aside, x + 22.0, y, addr_right - addr_w - x - 22.0 - 16.0);
    // The address: the port bright (peach, like the dot, when other devices can reach it), the
    // host quiet before it.
    let pw = ui.p.text_in(&port.to_string(), Typo::BODY_STRONG, if exposed { status::WARNING } else { shade::TEXT }, Rect::new(addr_right - addr_w, y, addr_w, LIST_ROW), Align::Right, Truncate::Tail);
    ui.p.text_in(&format!("{}:", p.address), Typo::BODY, shade::TEXT3, Rect::new(addr_right - addr_w, y, addr_w - pw, LIST_ROW), Align::Right, Truncate::Tail);

    let (first, last) = icon_slots(x, w, mid);
    if looks_like_web(p) {
        icon_button(ui, &format!("port.open.{}", p.id()), first, "arrow.up.right", &format!("Open localhost:{port} in your browser"), action(move |_| crate::app::open_url(&format!("http://localhost:{port}"))));
    }
    let started = app.store.snapshot.processes.process(pid).map(|x| x.start_time);
    let (pname, app_name) = (p.process_name.clone(), p.app_name.clone());
    icon_button(ui, &format!("port.stop.{}", p.id()), last, "stop.circle", "Stop", action(move |_| {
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
    }));
}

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
    let typo = Typo::CAPTION;
    let h = line_height(typo);
    let lead = "Also listening, macOS processes:";
    let mut cx = x + ui.p.text(lead, typo, shade::TEXT3, x, y) + 8.0;
    for (i, (name, pid, list)) in groups.iter().enumerate() {
        let ports = list.iter().map(u16::to_string).collect::<Vec<_>>().join(", ");
        let label = format!("{name} {ports}");
        let lw = ui.p.text_width(&label, typo);
        let sep = if i > 0 { ui.p.text_width("·", typo) + 20.0 } else { 0.0 };
        if cx + sep + lw > x + w {
            break;
        }
        if i > 0 {
            ui.p.text("·", typo, shade::TEXT3, cx + 10.0, y);
            cx += sep;
        }
        let (tip, click) = if name.starts_with("AirPlay Receiver") {
            ("AirPlay Receiver listens on all addresses. Click to turn it off in System Settings.".to_string(), action(|_| crate::app::open_url("x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension")))
        } else {
            let pid = *pid;
            (format!("macOS process, PID {pid}"), action(move |app: &mut App| app.store.reveal_process(pid)))
        };
        cx += link(ui, &format!("macos.{name}"), &label, typo, cx, y, Some(&tip), Some(click));
    }
    h
}
