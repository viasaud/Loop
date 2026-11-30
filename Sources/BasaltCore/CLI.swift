import Foundation

/// `basalt status`, `basalt top`, `basalt ports`… — the same engine as the app, in a terminal.
public enum CLI {
    public static let version = "1.0.0"

    enum TopKey: String, CaseIterable, Equatable {
        case cpu, memory, power, disk
    }

    enum Command: Equatable {
        case help
        case version
        case status(json: Bool)
        case top(key: TopKey, count: Int, json: Bool)
        case ports(json: Bool)
        case sensors(json: Bool)
        case agents(json: Bool)
    }

    struct UsageError: Error, Equatable {
        let message: String
    }

    /// What the arguments ask for. Nil means "open the app": no arguments at all, or only options
    /// (`--hidden`, `--tab cpu`, and whatever macOS adds when it launches an app).
    static func parse(_ arguments: [String]) throws -> Command? {
        guard let first = arguments.first else { return nil }
        let rest = Array(arguments.dropFirst())
        switch first {
        case "help", "--help", "-h", "version", "--version":
            guard rest.isEmpty else { throw UsageError(message: "'basalt \(first)' takes nothing after it.") }
            return first.contains("version") ? .version : .help
        default:
            break
        }
        if first.hasPrefix("-") {
            // Options open the app, but only the app's own and the ones macOS passes when it
            // launches one. Anything else is a mistake, and is said to be.
            try checkLaunchOptions(arguments)
            return nil
        }

        guard ["status", "top", "ports", "sensors", "agents"].contains(first) else {
            throw UsageError(message: "'\(first)' is not a basalt command.")
        }
        var json = false
        var key: TopKey?
        var count: Int?
        for argument in rest {
            if argument == "-h" || argument == "--help" { return .help }
            if argument == "--json" {
                guard !json else { throw UsageError(message: "'--json' was given twice.") }
                json = true
            } else if first == "top", let parsed = TopKey(rawValue: argument) {
                if let key {
                    throw UsageError(message: "'basalt top' sorts by one thing; both '\(key.rawValue)' and '\(argument)' were given.")
                }
                key = parsed
            } else if first == "top", let parsed = Int(argument) {
                if let count {
                    throw UsageError(message: "'basalt top' takes one number of apps; both \(count) and \(argument) were given.")
                }
                guard (1...500).contains(parsed) else { throw UsageError(message: "The number of apps must be between 1 and 500.") }
                count = parsed
            } else {
                throw UsageError(message: "'\(argument)' is not something 'basalt \(first)' understands.")
            }
        }
        switch first {
        case "status": return .status(json: json)
        case "top": return .top(key: key ?? .cpu, count: count ?? 10, json: json)
        case "ports": return .ports(json: json)
        case "sensors": return .sensors(json: json)
        case "agents": return .agents(json: json)
        default: throw UsageError(message: "'\(first)' is not a basalt command.")
        }
    }

    static var pages: [String] { PageID.allCases.map(\.rawValue) }

    /// The page renderer exists only in debug builds.
    static var isDebugBuild: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }

    static func checkLaunchOptions(_ arguments: [String]) throws {
        var index = 0
        while index < arguments.count {
            let option = arguments[index]
            if option == "--hidden" || option == "--popover" {
                index += 1
            } else if option == "--tab" {
                guard index + 1 < arguments.count, pages.contains(arguments[index + 1]) else {
                    throw UsageError(message: "'--tab' needs a page: \(pages.joined(separator: ", ")).")
                }
                index += 2
            } else if option == "--snapshot", isDebugBuild {
                guard index + 1 < arguments.count else { throw UsageError(message: "'--snapshot' needs a folder.") }
                index += 2
            } else if option.hasPrefix("-NS") || option.hasPrefix("-Apple") || option.hasPrefix("-psn_") {
                // A defaults override from macOS or Xcode, with its value, unless what follows
                // is another option.
                let hasValue = !option.hasPrefix("-psn_") && index + 1 < arguments.count && !arguments[index + 1].hasPrefix("-")
                    && !["status", "top", "ports", "sensors", "agents", "help", "version"].contains(arguments[index + 1])
                if !hasValue, index + 1 < arguments.count, !arguments[index + 1].hasPrefix("-") {
                    throw UsageError(message: "'\(arguments[index + 1])' cannot follow '\(option)'.")
                }
                index += hasValue ? 2 : 1
            } else {
                let commands = ["status", "top", "ports", "sensors", "agents"]
                if commands.contains(option) { throw UsageError(message: "Commands come first: 'basalt \(option)'.") }
                throw UsageError(message: "'\(option)' is not a basalt option." + (option == "--json" ? " Did you mean 'basalt status --json'?" : ""))
            }
        }
    }

    /// Returns an exit code when the arguments were a command, or nil to launch the app.
    public static func run(_ arguments: [String]) -> Int32? {
        let command: Command
        do {
            guard let parsed = try parse(arguments) else { return nil }
            command = parsed
        } catch let error as UsageError {
            FileHandle.standardError.write(Data("basalt: \(error.message)\nRun 'basalt help' for the commands.\n".utf8))
            return 64
        } catch {
            return 64
        }

        switch command {
        case .help:
            print(help)
            return 0
        case .version:
            print("Basalt \(version)")
            return 0
        default:
            break
        }

        let wantsDeveloper: Bool
        switch command {
        case .ports, .agents: wantsDeveloper = true
        default: wantsDeveloper = false
        }
        let sampler = Sampler()
        defer { sampler.shutdown() }
        var options = SamplerOptions(processes: true, developer: wantsDeveloper, perAppNetwork: false)
        // So the second sample, a second on, measures other users' processes too.
        options.restrictedInterval = 0.5
        _ = sampler.sample(options)
        if case .status = command { sampler.loadBatteryHealth() }
        var snapshot: Snapshot
        if case .sensors = command {
            // Temperatures and fan speeds are readings, not rates: one look is enough.
            snapshot = sampler.sample(options)
        } else {
            // Rates need two readings a known interval apart.
            Thread.sleep(forTimeInterval: 1.0)
            snapshot = sampler.sample(options)
        }
        // The command itself is not part of what it reports on.
        let own = getpid()
        snapshot.processes.processes.removeAll { $0.pid == own }
        snapshot.processes.apps = ProcessSampler.group(snapshot.processes.processes)

        switch command {
        case .status(let json):
            return json ? printJSON(statusJSON(snapshot, system: sampler.system)) : printStatus(snapshot, system: sampler.system)
        case .top(let key, let count, let json):
            return json ? printJSON(topJSON(snapshot, key: key, count: count)) : printTop(snapshot, key: key, count: count)
        case .ports(let json):
            return json ? printJSON(portsJSON(snapshot)) : printPorts(snapshot)
        case .sensors(let json):
            return json ? printJSON(sensorsJSON(snapshot)) : printSensors(snapshot)
        case .agents(let json):
            return json ? printJSON(agentsJSON(snapshot)) : printAgents(snapshot)
        case .help, .version:
            return 0
        }
    }

    static let help = """
    Basalt \(version) — a system monitor for Mac

    USAGE
      basalt                       Open the app
      basalt status [--json]       CPU, memory, GPU, disk, network, battery and health at a glance
      basalt top [cpu|memory|power|disk] [N] [--json]
                                  The N busiest apps (default 10, by CPU)
      basalt ports [--json]        Listening TCP ports and the projects behind them
      basalt sensors [--json]      Every temperature sensor and fan
      basalt agents [--json]       Running coding-agent sessions
      basalt help                  This text
      basalt version               The version number

    Opening the app takes these options: --hidden (menu bar only), --popover (show the panel),
    --tab <page> (open on a page).

    `basalt` is the program inside the app. To call it by that name, link it into your PATH:
      ln -s /Applications/Basalt.app/Contents/MacOS/Basalt /usr/local/bin/basalt

    JSON
      Sizes are bytes and rates are bytes per second. A reading the Mac does not report is null,
      and so is a whole section (gpu, battery, sensors) the Mac does not have. "schema" is 1;
      keys are only ever added. Alerts that take minutes of readings to raise (a busy or
      fast-growing app, heat) come from the app, not from a one-off `status`.
      In `status`, percentages are 0–100 of the whole processor, and a core's kind is
      "efficiency", "performance" or "super". In `top` and `agents`,
      cpuPercentOfCore is a percentage of one core, as Activity Monitor shows it.
      battery.flowWatts is positive while the battery charges and negative while it drains;
      powerWatts is what the whole Mac draws.

    Exit status is 0 on success, 64 when the arguments are not understood, and 70 if the result
    could not be encoded.
    """

    // MARK: Numbers

    /// A number written with a fixed number of decimals, so JSON never shows 33.758000000000003.
    static func number(_ value: Double, places: Int) -> Any {
        guard value.isFinite else { return NSNull() }
        return NSDecimalNumber(string: String(format: "%.\(places)f", locale: Locale(identifier: "en_US_POSIX"), value))
    }

    private static func percent(_ fraction: Double) -> Any { number(fraction * 100, places: 1) }

    private static func optional(_ value: String?) -> Any {
        guard let value, !value.isEmpty else { return NSNull() }
        return value
    }

    private static func printJSON(_ object: Any) -> Int32 {
        guard JSONSerialization.isValidJSONObject(object),
              let data = try? JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]),
              let text = String(data: data, encoding: .utf8)
        else {
            FileHandle.standardError.write(Data("basalt: could not write the result as JSON.\n".utf8))
            return 70
        }
        print(text)
        return 0
    }

    // MARK: Text

    private static func row(_ label: String, _ value: String) {
        print("  " + label.padding(toLength: 12, withPad: " ", startingAt: 0) + value)
    }

    /// A column of fixed width; text that does not fit ends in an ellipsis rather than mid-word.
    static func column(_ text: String, _ width: Int) -> String {
        let room = width - 2
        let shown = text.count > room ? String(text.prefix(max(1, room - 1))) + "…" : text
        return shown.padding(toLength: width, withPad: " ", startingAt: 0)
    }

    static func fanText(_ fan: FanReading) -> String {
        let range = "\(Fmt.count(Fmt.whole(fan.minRPM)))–\(Fmt.count(Fmt.whole(fan.maxRPM))) rpm"
        return fan.rpm < 1 ? "Off (runs at \(range) when needed)" : "\(Fmt.count(Fmt.whole(fan.rpm))) rpm (range \(range))"
    }

    /// Groups that are apps a person would recognise, as opposed to background services.
    private static func appCount(_ s: Snapshot) -> Int {
        s.processes.apps.filter { $0.bundlePath != nil }.count
    }

    private static func printStatus(_ s: Snapshot, system: SystemInfo) -> Int32 {
        let (health, insights) = InsightEngine().evaluate(s)
        print("\(system.modelName) · \(system.chip) · \(system.osVersion) · up \(Fmt.duration(Date().timeIntervalSince(system.bootTime)))")
        print("")
        row("Health", "\(health.score)/100 — \(health.headline)")
        row("CPU", "\(Fmt.percent(s.cpu.total)) (user \(Fmt.percent(s.cpu.user)), system \(Fmt.percent(s.cpu.system))) · load \(String(format: "%.2f %.2f %.2f", s.cpu.load1, s.cpu.load5, s.cpu.load15))")
        row("Memory", "\(Fmt.bytes(s.memory.used)) of \(Fmt.capacity(s.memory.total)) · pressure \(s.memory.pressure.label.lowercased()) · swap \(Fmt.bytes(s.memory.swapUsed))")
        if s.gpu.available {
            row("GPU", "\(Fmt.percent(s.gpu.utilization)) · \(Fmt.bytes(s.gpu.memoryInUse)) in use")
        }
        if let boot = s.disk.boot {
            row("Disk", "\(Fmt.storage(boot.available)) free of \(Fmt.storage(boot.total)) · read \(Fmt.rate(s.disk.readRate)) · write \(Fmt.rate(s.disk.writeRate))")
        }
        row("Network", "↓ \(Fmt.rate(s.network.downRate))  ↑ \(Fmt.rate(s.network.upRate))" + (s.network.primaryInterface.map { " · \($0)" } ?? "") + (s.network.primary?.ipv4.map { " · \($0)" } ?? ""))
        if s.battery.present {
            var text = "\(s.battery.percent)%"
            text += s.battery.isCharging ? " charging" : (s.battery.onAC ? (s.battery.fullyCharged ? " fully charged" : " on the adapter") : " on battery")
            if let minutes = s.battery.minutesRemaining { text += " · \(Fmt.duration(Double(minutes) * 60)) left" }
            if let health = s.battery.healthPercent { text += " · health \(health)%" }
            if let cycles = s.battery.cycleCount { text += " · \(cycles) cycles" }
            row("Battery", text)
        }
        if let power = s.battery.systemPower { row("Power", Fmt.power(power)) }
        if let hottest = s.sensors.hottest {
            var text = "\(Fmt.temperature(hottest.celsius)) hottest (\(hottest.name)) · thermal state \(s.sensors.thermal.label.lowercased())"
            if !s.sensors.fans.isEmpty {
                let fastest = s.sensors.fans.map(\.rpm).max() ?? 0
                text += fastest < 1 ? " · fans off" : " · fans " + s.sensors.fans.map { "\(Fmt.count(Fmt.whole($0.rpm))) rpm" }.joined(separator: ", ")
            }
            row("Sensors", text)
        }
        row("Processes", "\(Fmt.count(s.processes.processes.count)) running, \(appCount(s)) of them apps")
        if !insights.isEmpty {
            print("")
            print("Alerts")
            for insight in insights {
                print("  [\(insight.severity.label)] \(insight.title) — \(insight.detail)")
            }
        }
        return 0
    }

    static func sorted(_ s: Snapshot, by key: TopKey) -> [AppGroup] {
        switch key {
        case .cpu: return s.processes.apps.sorted { ($0.cpu, $1.name) > ($1.cpu, $0.name) }
        case .memory: return s.processes.apps.sorted { ($0.memory, $1.name) > ($1.memory, $0.name) }
        case .power: return s.processes.apps.sorted { ($0.power, $1.name) > ($1.power, $0.name) }
        case .disk: return s.processes.apps.sorted { ($0.diskRate, $1.name) > ($1.diskRate, $0.name) }
        }
    }

    private static func printTop(_ s: Snapshot, key: TopKey, count: Int) -> Int32 {
        print(column("APP", 34) + "CPU/CORE".leftPad(9) + "MEMORY".leftPad(11) + "POWER".leftPad(10) + "DISK".leftPad(11) + "PROCS".leftPad(7))
        for app in sorted(s, by: key).prefix(count) {
            print(column(app.name, 34) + Fmt.cpu(app.cpu).leftPad(9) + Fmt.bytes(app.memory).leftPad(11)
                + (app.isRestricted ? "—" : Fmt.power(app.power)).leftPad(10)
                + (app.isRestricted ? "—" : Fmt.rate(app.diskRate)).leftPad(11) + String(app.processCount).leftPad(7))
        }
        return 0
    }

    private static func printPorts(_ s: Snapshot) -> Int32 {
        let ports = s.developer.ports
        if ports.isEmpty {
            print("None of your processes is listening on a TCP port.")
            return 0
        }
        print(column("PORT", 8) + column("PROCESS", 26) + column("PID", 9) + column("REACH", 11) + column("APP", 22) + "PROJECT")
        for port in ports {
            print(column(String(port.port), 8) + column(port.processName, 26) + column(String(port.pid), 9)
                + column(port.isLocalOnly ? "this Mac" : "network", 11) + column(port.appName ?? "—", 22) + (port.project ?? "—"))
        }
        return 0
    }

    private static func printSensors(_ s: Snapshot) -> Int32 {
        print("Thermal state: \(s.sensors.thermal.label)")
        for group in SensorGroup.allCases {
            let readings = s.sensors.temperatures.filter { $0.group == group }
            guard !readings.isEmpty else { continue }
            print("\n\(group.rawValue)")
            for reading in readings {
                print("  " + column(reading.name, 22) + Fmt.temperature(reading.celsius))
            }
        }
        if !s.sensors.fans.isEmpty {
            print("\nFans")
            for fan in s.sensors.fans {
                print("  " + column("Fan \(fan.id + 1)", 22) + fanText(fan))
            }
        }
        return 0
    }

    private static func printAgents(_ s: Snapshot) -> Int32 {
        let agents = s.developer.agents
        if agents.isEmpty {
            print("No coding agents are running.")
            return 0
        }
        print(column("AGENT", 16) + column("PROJECT", 30) + column("STATE", 10) + "CPU/CORE".leftPad(9) + "MEMORY".leftPad(11) + "RUNTIME".leftPad(10))
        for agent in agents {
            print(column(agent.agent, 16) + column(agent.project, 30) + column(agent.isWorking ? "working" : "idle", 10)
                + Fmt.cpu(agent.cpu).leftPad(9) + Fmt.bytes(agent.memory).leftPad(11)
                + Fmt.duration(Date().timeIntervalSince(agent.startTime)).leftPad(10))
        }
        return 0
    }

    // MARK: JSON

    static func statusJSON(_ s: Snapshot, system: SystemInfo) -> [String: Any] {
        let (health, insights) = InsightEngine().evaluate(s)
        var result: [String: Any] = [
            "system": [
                "model": system.modelName, "chip": system.chip, "os": system.osVersion,
                "cores": system.coreCount, "coreLayout": system.coreSummary,
                "uptimeSeconds": Int(max(0, Date().timeIntervalSince(system.bootTime))),
            ],
            "health": ["score": health.score, "headline": health.headline],
            "cpu": [
                "usagePercent": percent(s.cpu.total), "userPercent": percent(s.cpu.user), "systemPercent": percent(s.cpu.system),
                "load": [s.cpu.load1, s.cpu.load5, s.cpu.load15].map { number($0, places: 2) },
                "cores": s.cpu.cores.map { ["id": $0.id, "kind": $0.kind.label.lowercased(), "usagePercent": percent($0.total)] as [String: Any] },
            ],
            "memory": [
                "totalBytes": s.memory.total, "usedBytes": s.memory.used, "appBytes": s.memory.app, "wiredBytes": s.memory.wired,
                "compressedBytes": s.memory.compressed, "cachedBytes": s.memory.cached, "freeBytes": s.memory.free,
                "swapUsedBytes": s.memory.swapUsed, "pressure": s.memory.pressure.label.lowercased(),
            ],
            "network": [
                "downBytesPerSecond": Fmt.whole(s.network.downRate), "upBytesPerSecond": Fmt.whole(s.network.upRate),
                "interface": optional(s.network.primaryInterface), "ipv4": optional(s.network.primary?.ipv4),
            ],
            "disk": [
                "readBytesPerSecond": Fmt.whole(s.disk.readRate), "writeBytesPerSecond": Fmt.whole(s.disk.writeRate),
                "volumes": s.disk.volumes.map { ["name": $0.name, "path": $0.path, "totalBytes": $0.total, "availableBytes": $0.available] as [String: Any] },
            ],
            "processes": ["count": s.processes.processes.count, "apps": appCount(s), "groups": s.processes.apps.count],
            "insights": insights.map { ["id": $0.id, "severity": $0.severity.label.lowercased(), "title": $0.title, "detail": $0.detail] },
            "schema": 1,
            // Present on every Mac; null where the Mac has none.
            "gpu": NSNull(), "battery": NSNull(), "sensors": NSNull(),
            "powerWatts": s.battery.systemPower.map { number($0, places: 2) } ?? NSNull(),
        ]
        if s.gpu.available {
            result["gpu"] = ["usagePercent": percent(s.gpu.utilization), "memoryInUseBytes": s.gpu.memoryInUse, "name": s.gpu.name] as [String: Any]
        }
        if s.battery.present {
            result["battery"] = [
                "percent": s.battery.percent, "charging": s.battery.isCharging, "onAC": s.battery.onAC, "fullyCharged": s.battery.fullyCharged,
                "flowWatts": number(s.battery.batteryPower, places: 2),
                "cycles": s.battery.cycleCount.map { $0 as Any } ?? NSNull(),
                "healthPercent": s.battery.healthPercent.map { $0 as Any } ?? NSNull(),
                "minutesRemaining": s.battery.minutesRemaining.map { $0 as Any } ?? NSNull(),
            ] as [String: Any]
        }
        if let hottest = s.sensors.hottest {
            result["sensors"] = [
                "hottestCelsius": number(hottest.celsius, places: 1), "hottest": hottest.name,
                "thermal": s.sensors.thermal.label.lowercased(), "fansRPM": s.sensors.fans.map { Fmt.whole($0.rpm) },
            ] as [String: Any]
        }
        return result
    }

    static func topJSON(_ s: Snapshot, key: TopKey, count: Int) -> [[String: Any]] {
        sorted(s, by: key).prefix(count).map {
            ["name": $0.name, "cpuPercentOfCore": number($0.cpu, places: 1), "memoryBytes": $0.memory,
             // Power and disk are unknown, not zero, for apps macOS will not let Basalt measure.
             "powerWatts": $0.isRestricted ? NSNull() : number($0.power, places: 2),
             "diskBytesPerSecond": $0.isRestricted ? NSNull() : Fmt.whole($0.diskRate) as Any,
             "processes": $0.processCount, "pid": Int($0.leaderPid),
             "id": $0.id, "bundlePath": optional($0.bundlePath), "restricted": $0.isRestricted] as [String: Any]
        }
    }

    static func portsJSON(_ s: Snapshot) -> [[String: Any]] {
        s.developer.ports.map {
            ["port": $0.port, "pid": Int($0.pid), "process": $0.processName, "localOnly": $0.isLocalOnly,
             "project": optional($0.project), "cwd": optional($0.cwd), "app": optional($0.appName), "system": $0.isSystem] as [String: Any]
        }
    }

    static func sensorsJSON(_ s: Snapshot) -> [String: Any] {
        [
            "temperatures": s.sensors.temperatures.map {
                ["name": $0.name, "sensor": optional($0.rawName), "group": $0.group.rawValue, "celsius": number($0.celsius, places: 1)] as [String: Any]
            },
            "fans": s.sensors.fans.map { ["id": $0.id, "rpm": Fmt.whole($0.rpm), "minRPM": Fmt.whole($0.minRPM), "maxRPM": Fmt.whole($0.maxRPM)] },
            "thermal": s.sensors.thermal.label.lowercased(),
        ]
    }

    static func agentsJSON(_ s: Snapshot) -> [[String: Any]] {
        s.developer.agents.map {
            ["agent": $0.agent, "pid": Int($0.pid), "project": $0.project, "cwd": optional($0.cwd),
             "cpuPercentOfCore": number($0.cpu, places: 1), "memoryBytes": $0.memory, "subprocesses": $0.childCount,
             "working": $0.isWorking, "runtimeSeconds": Int(max(0, Date().timeIntervalSince($0.startTime)))] as [String: Any]
        }
    }
}

private extension String {
    func leftPad(_ width: Int) -> String {
        count >= width ? self : String(repeating: " ", count: width - count) + self
    }
}

/// The window's pages, by the names used on the command line and in `basalt://` links.
public enum PageID: String, CaseIterable, Sendable, Identifiable {
    case overview, apps
    case cpu, memory, gpu, disk, network, battery, sensors
    case developer, history
    case settings

    public var id: String { rawValue }
}

/// What a `basalt://` link asks for.
public enum BasaltLink: Equatable, Sendable {
    case open(page: PageID?, filter: String?, selectTop: Bool)
    case popover

    public static func parse(_ url: URL) -> BasaltLink? {
        guard url.scheme == "basalt" else { return nil }
        switch url.host {
        case "popover":
            return .popover
        case "open":
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            func value(_ name: String) -> String? { items.first { $0.name == name }?.value }
            return .open(page: value("tab").flatMap(PageID.init), filter: value("filter"), selectTop: value("select") == "top")
        default:
            return nil
        }
    }
}
