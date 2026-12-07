//! Development aid, debug builds only: the Developer page drawn from made-up agents and servers,
//! so states this Mac is rarely in can be checked. `--snapshot <folder> --only developer
//! --developer-case <many|open|long|one|empty|loading>`.

use crate::app::App;
use std::sync::Mutex;
use velm_core::models::{AgentSession, DeveloperSnapshot, ListeningPort};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *CASE.lock().unwrap() = Some(name.to_string());
}

fn case() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    CASE.lock().unwrap().clone()
}

/// The made-up reading asked for, in a debug build: `Some(None)` for one not taken yet.
pub fn developer(now: f64) -> Option<Option<DeveloperSnapshot>> {
    match case()?.as_str() {
        "many" | "open" => Some(Some(many(now))),
        "long" => Some(Some(long(now))),
        "one" => Some(Some(DeveloperSnapshot { agents: many(now).agents.into_iter().take(1).collect(), ports: vec![port(4120, 5173, "node", false, true, Some("site"))] })),
        "empty" => Some(Some(DeveloperSnapshot { agents: Vec::new(), ports: vec![macos(612, 5000, "ControlCenter", true), macos(612, 7000, "ControlCenter", true), macos(588, 64647, "rapportd", false)] })),
        "loading" => Some(None),
        _ => None,
    }
}

/// The `open` case opens the first agent and server and macOS's card, once.
pub fn apply(app: &mut App) {
    if case().as_deref() == Some("open") && !app.page_state.flags.contains("developer.macos") {
        for key in ["developer.macos", "developer.agent.4012", "developer.port.4120.5173"] {
            app.page_state.flags.insert(key.into());
        }
    }
}

fn agent(pid: i32, agent: &str, project: &str, cwd: &str, age: f64, cpu: f64, mb: u64, children: usize, now: f64) -> AgentSession {
    AgentSession { pid, agent: agent.into(), project: project.into(), cwd: cwd.into(), start_time: now - age, cpu, memory: mb << 20, child_count: children, is_working: cpu >= AgentSession::WORKING_CPU }
}

fn port(pid: i32, port: u16, name: &str, v6: bool, local: bool, project: Option<&str>) -> ListeningPort {
    let address = match (v6, local) {
        (false, true) => "127.0.0.1",
        (true, true) => "[::1]",
        (false, false) => "*",
        (true, false) => "[::]",
    };
    ListeningPort { port, pid, process_name: name.into(), is_local_only: local, is_ipv6: v6, address: address.into(), is_system: false, project: project.map(str::to_string), cwd: project.map(|p| format!("/Users/me/Code/{p}")), app_name: None }
}

fn macos(pid: i32, p: u16, name: &str, open: bool) -> ListeningPort {
    ListeningPort { is_system: true, ..port(pid, p, name, false, !open, None) }
}

/// Four agents, one hard at work, and servers: one open to the network, one over both protocols.
fn many(now: f64) -> DeveloperSnapshot {
    let agents = vec![
        agent(4012, "Claude Code", "velm", "/Users/me/Code/velm", 6000.0, 38.4, 412, 6, now),
        agent(4388, "Codex", "site", "/Users/me/Code/site", 840.0, 0.2, 186, 1, now),
        agent(4410, "Claude Code", "api", "/Users/me/Code/api", 660.0, 0.4, 181, 0, now),
        agent(4523, "Cursor Agent", "", "/Users/me/Code/scratch", 60.0, 2.6, 272, 3, now),
    ];
    let mut t3 = port(3301, 3773, "T3 Code (Beta)", false, true, None);
    t3.app_name = Some("T3 Code (Beta)".into());
    let ports = vec![
        port(4120, 5173, "node", false, true, Some("site")),
        port(4120, 5173, "node", true, true, Some("site")),
        port(4500, 8000, "python3", false, false, Some("api")),
        t3,
        port(4602, 5432, "postgres", false, true, None),
        macos(612, 5000, "ControlCenter", true),
        macos(612, 7000, "ControlCenter", true),
        macos(588, 64647, "rapportd", false),
    ];
    DeveloperSnapshot { agents, ports }
}

/// Long project names, folders and process names, to see what gives way.
fn long(now: f64) -> DeveloperSnapshot {
    let agents = vec![
        agent(5001, "Claude Code", "overhaul-developer-a38f753058a62261", "/Users/me/.t3/worktrees/velm/overhaul-developer-a38f753058a62261", 66.0, 4.2, 272, 2, now),
        agent(5002, "Claude Code", "an-extremely-long-project-name-that-goes-on-and-on", "/Users/me/Code/an-extremely-long-project-name-that-goes-on-and-on", 90000.0, 0.0, 1800, 12, now),
    ];
    let mut wide = port(5100, 49152, "com.example.SomeVeryLongHelperProcessName", true, false, Some("a-project-with-a-long-name-too"));
    wide.address = "[fe80::1c2b:3a4d:5e6f:7a8b]".into();
    DeveloperSnapshot { agents, ports: vec![wide, port(5101, 3000, "node", false, true, Some("overhaul-developer-a38f753058a62261"))] }
}
