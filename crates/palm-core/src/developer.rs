//! Finds listening ports, the projects behind them, and running coding-agent sessions.

use crate::models::{AgentSession, DeveloperSnapshot, ListeningPort, Pid, ProcessSample, ProcessSnapshot, Uid};
use crate::processes as proc_kit;
use crate::sys::{self, Date, DISTANT_PAST};
use std::collections::{HashMap, HashSet};

pub(crate) const AGENTS: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("gemini", "Gemini CLI"),
    ("cursor-agent", "Cursor Agent"),
    ("copilot", "Copilot CLI"),
    ("aider", "Aider"),
    ("opencode", "OpenCode"),
    ("amp", "Amp"),
    ("goose", "Goose"),
    ("qwen", "Qwen Code"),
    ("droid", "Droid"),
    ("crush", "Crush"),
];

pub(crate) fn agent_label(command: &str) -> Option<&'static str> {
    AGENTS.iter().find(|(k, _)| *k == command).map(|(_, v)| *v)
}

const INTERPRETERS: &[&str] = &["node", "bun", "deno", "python", "python3", "ruby"];

/// The name of the app bundle a path runs from, without `.app`.
pub fn app_name(path: &str) -> Option<String> {
    proc_kit::bundle_path(path).map(|b| proc_kit::deleting_extension(proc_kit::last_component(&b)).to_string())
}

pub(crate) struct DeveloperSampler {
    cached: DeveloperSnapshot,
    refreshed: Date,
    argument_cache: HashMap<Pid, (Date, Vec<String>)>,
    my_uid: Uid,
    home: String,
    agent_trees: HashMap<Pid, Vec<Pid>>,
    /// Between full scans, keep CPU and memory figures live without rescanning file descriptors.
    last_busy: HashMap<Pid, Date>,
}

impl Default for DeveloperSampler {
    fn default() -> Self {
        DeveloperSampler {
            cached: DeveloperSnapshot::default(),
            refreshed: DISTANT_PAST,
            argument_cache: HashMap::new(),
            my_uid: unsafe { libc::getuid() },
            home: sys::home_dir(),
            agent_trees: HashMap::new(),
            last_busy: HashMap::new(),
        }
    }
}

impl DeveloperSampler {
    pub fn sample(&mut self, processes: &ProcessSnapshot, now: Date, minimum_interval: f64) -> DeveloperSnapshot {
        if !crate::time::due(now, self.refreshed, minimum_interval) {
            return self.refresh_usage(processes, now);
        }
        self.refreshed = now;
        let mine: Vec<&ProcessSample> =
            processes.processes.iter().filter(|p| p.uid == self.my_uid && !p.is_restricted).collect();
        let by_pid: HashMap<Pid, &ProcessSample> = processes.processes.iter().map(|p| (p.pid, p)).collect();
        let mut snapshot = DeveloperSnapshot { ports: self.ports(&mine, &by_pid), agents: self.agents(&processes.processes, &mine, &by_pid) };
        self.mark_activity(&mut snapshot.agents, now);

        self.argument_cache.retain(|k, _| by_pid.contains_key(k));
        self.cached = snapshot.clone();
        snapshot
    }

    /// The ports the person's own processes listen on, by number: each once, however many
    /// addresses it is bound to.
    fn ports(&self, mine: &[&ProcessSample], by_pid: &HashMap<Pid, &ProcessSample>) -> Vec<ListeningPort> {
        let mut ports = Vec::new();
        for process in mine {
            let mut sockets = proc_kit::listening_sockets(process.pid);
            if sockets.is_empty() {
                continue;
            }
            let cwd = proc_kit::working_directory(process.pid);
            let project = cwd.as_deref().and_then(|c| self.project_name(c));
            let app = by_pid.get(&process.responsible_pid).and_then(|l| app_name(&l.path));
            let mut seen = HashSet::new();
            // A server bound to both IPv4 and IPv6 is still one port to the person looking at it.
            sockets.sort_by_key(|s| s.ipv6);
            for socket in &sockets {
                if !seen.insert(socket.port) {
                    continue;
                }
                let bindings = || sockets.iter().filter(|s| s.port == socket.port);
                // The widest of its bindings is the one that says who can reach it.
                let widest = bindings().find(|s| s.address == "*").or_else(|| bindings().find(|s| !s.local_only)).unwrap_or(socket);
                ports.push(ListeningPort {
                    port: socket.port,
                    pid: process.pid,
                    process_name: process.name.clone(),
                    is_local_only: widest.local_only,
                    is_ipv6: socket.ipv6,
                    address: widest.address.clone(),
                    is_system: process.is_system,
                    project: project.clone(),
                    cwd: cwd.clone(),
                    app_name: app.clone(),
                });
            }
        }
        ports.sort_by_key(|p| (p.port, p.pid));
        ports
    }

    /// The coding-agent sessions among the person's processes, oldest first, each with what its
    /// helpers use added in. Remembers each session's helpers for `refresh_usage`.
    fn agents(&mut self, all: &[ProcessSample], mine: &[&ProcessSample], by_pid: &HashMap<Pid, &ProcessSample>) -> Vec<AgentSession> {
        let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for p in all {
            children.entry(p.ppid).or_default().push(p.pid);
        }
        let mut agent_pids: HashMap<Pid, String> = HashMap::new();
        for process in mine {
            if let Some(agent) = self.agent_name(process) {
                agent_pids.insert(process.pid, agent.to_string());
            }
        }
        let mut sessions = Vec::new();
        self.agent_trees.clear();
        for (&pid, agent) in &agent_pids {
            let Some(process) = by_pid.get(&pid) else { continue };
            // A session's own helper copies are part of it, not separate sessions.
            if has_ancestor(pid, &agent_pids, by_pid) {
                continue;
            }
            let cwd = proc_kit::working_directory(pid).unwrap_or_default();
            let tree = descendants(pid, &children);
            let (cpu, memory) = tree_usage(process, &tree, by_pid);
            sessions.push(AgentSession {
                pid,
                agent: agent.clone(),
                project: self.project_name(&cwd).unwrap_or_else(|| "—".into()),
                cwd,
                start_time: process.start_time,
                cpu,
                memory,
                child_count: tree.len(),
                is_working: false,
            });
            self.agent_trees.insert(pid, tree);
        }
        sessions.sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
        sessions
    }

    /// A session is working while it uses the processor, and for fifteen seconds after.
    fn mark_activity(&mut self, sessions: &mut [AgentSession], now: Date) {
        for s in sessions.iter_mut() {
            if s.cpu >= AgentSession::WORKING_CPU {
                self.last_busy.insert(s.pid, now);
            }
            s.is_working = self.last_busy.get(&s.pid).is_some_and(|t| now - t < 15.0);
        }
        let alive: HashSet<Pid> = sessions.iter().map(|s| s.pid).collect();
        self.last_busy.retain(|k, _| alive.contains(k));
    }

    fn refresh_usage(&mut self, processes: &ProcessSnapshot, now: Date) -> DeveloperSnapshot {
        let mut updated = self.cached.clone();
        if updated.agents.is_empty() {
            return updated;
        }
        let by_pid: HashMap<Pid, &ProcessSample> = processes.processes.iter().map(|p| (p.pid, p)).collect();
        updated.agents.retain_mut(|session| {
            let Some(process) = by_pid.get(&session.pid) else { return false };
            let tree = self.agent_trees.get(&session.pid).map(Vec::as_slice).unwrap_or_default();
            (session.cpu, session.memory) = tree_usage(process, tree, &by_pid);
            true
        });
        self.mark_activity(&mut updated.agents, now);
        updated
    }

    fn agent_name(&mut self, process: &ProcessSample) -> Option<&'static str> {
        // GUI apps are never agent sessions, even if they happen to share a name.
        if proc_kit::bundle_path(&process.path).is_some() && !process.path.contains("/Contents/Resources/") {
            return None;
        }
        let name = process.name.to_lowercase();
        if let Some(a) = agent_label(&name) {
            return Some(a);
        }
        let looks_like_version = name.chars().next().is_some_and(char::is_numeric);
        let interpreter = INTERPRETERS.contains(&name.as_str());
        if !interpreter && !looks_like_version {
            return None;
        }
        let arguments = self.cached_arguments(process);
        // Native installs run a versioned binary whose argv[0] is still the command name.
        if let Some(first) = arguments.first() && let Some(a) = agent_label(&proc_kit::last_component(first).to_lowercase()) {
            return Some(a);
        }
        if interpreter && let Some(script) = script_argument(&arguments) {
            let script = proc_kit::deleting_extension(proc_kit::last_component(script)).to_lowercase();
            if let Some(a) = agent_label(&script) {
                return Some(a);
            }
        }
        None
    }

    fn cached_arguments(&mut self, process: &ProcessSample) -> Vec<String> {
        if let Some((start, args)) = self.argument_cache.get(&process.pid) && *start == process.start_time {
            return args.clone();
        }
        let args: Vec<String> = proc_kit::arguments(process.pid).into_iter().take(4).collect();
        self.argument_cache.insert(process.pid, (process.start_time, args.clone()));
        args
    }

    fn project_name(&self, cwd: &str) -> Option<String> {
        if cwd.is_empty() || cwd == "/" || cwd == self.home {
            return None;
        }
        Some(proc_kit::last_component(cwd).to_string())
    }
}

/// The script an interpreter runs: the first argument after the program that is not a flag
/// (`node --no-warnings cli.js` runs `cli.js`).
fn script_argument(arguments: &[String]) -> Option<&String> {
    arguments.iter().skip(1).find(|a| !a.starts_with('-'))
}

/// The processor and memory a process and its helpers (`tree`) use together.
fn tree_usage(process: &ProcessSample, tree: &[Pid], by_pid: &HashMap<Pid, &ProcessSample>) -> (f64, u64) {
    let helpers = || tree.iter().filter_map(|p| by_pid.get(p));
    (process.cpu + helpers().map(|x| x.cpu).sum::<f64>(), process.memory + helpers().map(|x| x.memory).sum::<u64>())
}

fn has_ancestor(pid: Pid, set: &HashMap<Pid, String>, by_pid: &HashMap<Pid, &ProcessSample>) -> bool {
    let mut current = by_pid.get(&pid).map_or(0, |p| p.ppid);
    let mut hops = 0;
    while current > 1 && hops < 32 {
        if set.contains_key(&current) {
            return true;
        }
        current = by_pid.get(&current).map_or(0, |p| p.ppid);
        hops += 1;
    }
    false
}

fn descendants(pid: Pid, children: &HashMap<Pid, Vec<Pid>>) -> Vec<Pid> {
    let mut result = Vec::new();
    let mut queue = children.get(&pid).cloned().unwrap_or_default();
    while result.len() < 2000 {
        let Some(next) = queue.pop() else { break };
        result.push(next);
        if let Some(c) = children.get(&next) {
            queue.extend_from_slice(c);
        }
    }
    result
}

#[cfg(test)]
mod script_tests {
    use super::script_argument;

    #[test]
    fn flags_before_the_script_are_skipped() {
        let args: Vec<String> = ["node", "--no-warnings", "-r", "cli.js"].map(String::from).into();
        assert_eq!(script_argument(&args), Some(&args[3]));
        assert_eq!(script_argument(&args[..1]), None);
    }
}
