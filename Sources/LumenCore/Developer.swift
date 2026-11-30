import Darwin
import Foundation

/// Finds listening ports, the projects behind them, and running coding-agent sessions.
final class DeveloperSampler {
    private var cached = DeveloperSnapshot()
    private var refreshed = Date.distantPast
    private var argumentCache: [pid_t: (start: Date, arguments: [String])] = [:]
    private let myUID = getuid()
    private let home = NSHomeDirectory()

    static let agents: [String: String] = [
        "claude": "Claude Code",
        "codex": "Codex",
        "gemini": "Gemini CLI",
        "cursor-agent": "Cursor Agent",
        "copilot": "Copilot CLI",
        "aider": "Aider",
        "opencode": "OpenCode",
        "amp": "Amp",
        "goose": "Goose",
        "qwen": "Qwen Code",
        "droid": "Droid",
        "crush": "Crush",
    ]

    private static let interpreters: Set<String> = ["node", "bun", "deno", "python", "python3", "ruby"]

    func sample(processes: ProcessSnapshot, now: Date, minimumInterval: TimeInterval = 4) -> DeveloperSnapshot {
        if now.timeIntervalSince(refreshed) < minimumInterval {
            return refreshUsage(cached, processes: processes, now: now)
        }
        refreshed = now
        var snapshot = DeveloperSnapshot()
        let mine = processes.processes.filter { $0.uid == myUID && !$0.isRestricted }
        var byPid: [pid_t: ProcessSample] = [:]
        for process in processes.processes { byPid[process.pid] = process }

        // Ports
        var ports: [ListeningPort] = []
        for process in mine {
            let sockets = ProcKit.listeningSockets(process.pid)
            guard !sockets.isEmpty else { continue }
            let cwd = ProcKit.workingDirectory(process.pid)
            let project = cwd.flatMap(projectName)
            let leader = byPid[process.responsiblePid]
            let appName = leader.flatMap { ProcKit.bundlePath(for: $0.path) }.map {
                (($0 as NSString).lastPathComponent as NSString).deletingPathExtension
            }
            var seenPorts = Set<Int>()
            // A server bound to both IPv4 and IPv6 is still one port to the person looking at it.
            for socket in sockets.sorted(by: { !$0.ipv6 && $1.ipv6 }) where !seenPorts.contains(socket.port) {
                seenPorts.insert(socket.port)
                let reachable = sockets.contains { $0.port == socket.port && !$0.localOnly }
                ports.append(ListeningPort(
                    port: socket.port, pid: process.pid, processName: process.name,
                    isLocalOnly: !reachable, isIPv6: socket.ipv6, isSystem: process.isSystem,
                    project: project, cwd: cwd, appName: appName
                ))
            }
        }
        snapshot.ports = ports.sorted { ($0.port, $0.pid) < ($1.port, $1.pid) }

        // Agents
        var children: [pid_t: [pid_t]] = [:]
        for process in processes.processes { children[process.ppid, default: []].append(process.pid) }
        var agentPids: [pid_t: String] = [:]
        for process in mine {
            if let agent = agentName(for: process) { agentPids[process.pid] = agent }
        }
        for (pid, agent) in agentPids {
            guard let process = byPid[pid] else { continue }
            // A session's own helper copies are part of it, not separate sessions.
            if hasAncestor(pid, in: agentPids, byPid: byPid) { continue }
            let cwd = ProcKit.workingDirectory(pid) ?? ""
            let leader = byPid[process.responsiblePid]
            let host = leader.flatMap { ProcKit.bundlePath(for: $0.path) }.map {
                (($0 as NSString).lastPathComponent as NSString).deletingPathExtension
            }
            let tree = descendants(of: pid, children: children)
            snapshot.agents.append(AgentSession(
                pid: pid, agent: agent, project: projectName(cwd) ?? "—", cwd: cwd, startTime: process.startTime,
                cpu: process.cpu + tree.reduce(0) { $0 + (byPid[$1]?.cpu ?? 0) },
                memory: process.memory + tree.reduce(0) { $0 + (byPid[$1]?.memory ?? 0) },
                childCount: tree.count, host: host
            ))
        }
        snapshot.agents.sort { $0.startTime < $1.startTime }
        markActivity(&snapshot.agents, now: now)
        agentTrees = Dictionary(uniqueKeysWithValues: snapshot.agents.map { ($0.pid, descendants(of: $0.pid, children: children)) })

        let alive = Set(processes.processes.map(\.pid))
        argumentCache = argumentCache.filter { alive.contains($0.key) }
        cached = snapshot
        return snapshot
    }

    private var agentTrees: [pid_t: [pid_t]] = [:]

    /// Between full scans, keep CPU and memory figures live without rescanning file descriptors.
    private var lastBusy: [pid_t: Date] = [:]

    /// A session is working while it uses the processor, and for fifteen seconds after.
    private func markActivity(_ sessions: inout [AgentSession], now: Date) {
        for index in sessions.indices {
            if sessions[index].cpu >= AgentSession.workingCPU { lastBusy[sessions[index].pid] = now }
            sessions[index].isWorking = lastBusy[sessions[index].pid].map { now.timeIntervalSince($0) < 15 } ?? false
        }
        let alive = Set(sessions.map(\.pid))
        lastBusy = lastBusy.filter { alive.contains($0.key) }
    }

    private func refreshUsage(_ snapshot: DeveloperSnapshot, processes: ProcessSnapshot, now: Date) -> DeveloperSnapshot {
        guard !snapshot.agents.isEmpty else { return snapshot }
        var byPid: [pid_t: ProcessSample] = [:]
        for process in processes.processes { byPid[process.pid] = process }
        var updated = snapshot
        updated.agents = snapshot.agents.compactMap { session in
            guard let process = byPid[session.pid] else { return nil }
            let tree = agentTrees[session.pid] ?? []
            var copy = session
            copy.cpu = process.cpu + tree.reduce(0) { $0 + (byPid[$1]?.cpu ?? 0) }
            copy.memory = process.memory + tree.reduce(0) { $0 + (byPid[$1]?.memory ?? 0) }
            return copy
        }
        markActivity(&updated.agents, now: now)
        return updated
    }

    private func agentName(for process: ProcessSample) -> String? {
        // GUI apps are never agent sessions, even if they happen to share a name.
        if ProcKit.bundlePath(for: process.path) != nil, !process.path.contains("/Contents/Resources/") {
            return nil
        }
        let name = process.name.lowercased()
        if let agent = Self.agents[name] { return agent }

        let looksLikeVersion = name.first?.isNumber == true
        guard Self.interpreters.contains(name) || looksLikeVersion else { return nil }
        let arguments = cachedArguments(process)
        // Native installs run a versioned binary whose argv[0] is still the command name.
        if let first = arguments.first {
            let base = (first as NSString).lastPathComponent.lowercased()
            if let agent = Self.agents[base] { return agent }
        }
        if Self.interpreters.contains(name), arguments.count > 1 {
            let script = ((arguments[1] as NSString).lastPathComponent as NSString).deletingPathExtension.lowercased()
            if let agent = Self.agents[script] { return agent }
        }
        return nil
    }

    private func cachedArguments(_ process: ProcessSample) -> [String] {
        if let entry = argumentCache[process.pid], entry.start == process.startTime { return entry.arguments }
        let arguments = Array(ProcKit.arguments(process.pid).prefix(4))
        argumentCache[process.pid] = (process.startTime, arguments)
        return arguments
    }

    private func hasAncestor(_ pid: pid_t, in set: [pid_t: String], byPid: [pid_t: ProcessSample]) -> Bool {
        var current = byPid[pid]?.ppid ?? 0
        var hops = 0
        while current > 1, hops < 32 {
            if set[current] != nil { return true }
            current = byPid[current]?.ppid ?? 0
            hops += 1
        }
        return false
    }

    private func descendants(of pid: pid_t, children: [pid_t: [pid_t]]) -> [pid_t] {
        var result: [pid_t] = []
        var queue = children[pid] ?? []
        while let next = queue.popLast(), result.count < 2000 {
            result.append(next)
            queue.append(contentsOf: children[next] ?? [])
        }
        return result
    }

    private func projectName(_ cwd: String) -> String? {
        guard !cwd.isEmpty, cwd != "/", cwd != home else { return nil }
        return (cwd as NSString).lastPathComponent
    }
}
