import Foundation

public enum Severity: Int, Sendable, Comparable, Codable {
    case good, info, warning, serious, critical

    public static func < (lhs: Severity, rhs: Severity) -> Bool { lhs.rawValue < rhs.rawValue }

    public var label: String {
        switch self {
        case .good: return "Good"
        case .info: return "Note"
        case .warning: return "Warning"
        case .serious: return "Serious"
        case .critical: return "Critical"
        }
    }
}

public struct Insight: Sendable, Identifiable, Equatable, Codable {
    /// Stable across samples so the UI can animate and notifications fire once.
    public let id: String
    public let severity: Severity
    public let title: String
    public let detail: String
    public let symbol: String
    public let since: Date
    public var appID: String?
}

public struct Health: Sendable, Equatable {
    public var score: Int = 100
    public var severity: Severity = .good
    public var headline: String = "Running smoothly"
    public var detail: String = "Nothing needs your attention."
    public init() {}
}

/// Tunable thresholds. Defaults aim to stay quiet unless something is actually wrong.
public struct InsightThresholds: Sendable, Equatable {
    public var appCPU: Double = 90
    public var appCPUSeconds: TimeInterval = 120
    public var growthBytes: UInt64 = 1 << 30
    public var growthWindow: TimeInterval = 900
    public var hotCelsius: Double = 105
    /// How long the hottest sensor must stay above the limit before it counts.
    public var hotSeconds: TimeInterval = 30
    /// Temperatures in alert text are written in the unit the person chose.
    public var fahrenheit = false
    public var lowDiskFraction: Double = 0.10
    public init() {}
}

/// Watches successive snapshots and reports what is worth a look.
public final class InsightEngine: @unchecked Sendable {
    public var thresholds = InsightThresholds()

    private var busySince: [String: Date] = [:]
    private var memoryTrail: [String: [(date: Date, bytes: UInt64)]] = [:]
    private var lastTrailSample = Date.distantPast
    private var firstSeen: [String: Date] = [:]
    private var loadHighSince: Date?
    private var lastBusy: [String: Date] = [:]
    private var pressureSeen: (level: MemoryPressure, at: Date)?
    private var diskLow = false
    private var hotSince: Date?
    private var hotActive = false
    /// When each app's growth was first seen, and which apps' growth alerts are up.
    private var growthSince: [String: Date] = [:]
    private var growthActive: Set<String> = []
    private var loadLowSince: Date?
    private var loadActive = false

    public init() {}

    public func evaluate(_ snapshot: Snapshot) -> (health: Health, insights: [Insight]) {
        let now = snapshot.date
        var insights: [Insight] = []

        func since(_ id: String) -> Date {
            if let date = firstSeen[id] { return date }
            firstSeen[id] = now
            return now
        }

        // Memory pressure
        let memory = snapshot.memory
        let biggest = snapshot.processes.apps.max { $0.memory < $1.memory }
        let biggestText = biggest.map { " \($0.name) is using \(Fmt.bytes($0.memory))." } ?? ""
        // Pressure that eases is still reported for half a minute, so it cannot flicker.
        var pressure = memory.pressure
        if pressure != .normal {
            pressureSeen = (pressure, now)
        } else if let seen = pressureSeen, now.timeIntervalSince(seen.at) < 30 {
            pressure = seen.level
        } else {
            pressureSeen = nil
        }
        switch pressure {
        case .critical:
            insights.append(Insight(
                id: "memory.pressure", severity: .critical, title: "Memory is critically low",
                detail: "macOS is compressing and swapping heavily (\(Fmt.bytes(memory.swapUsed)) of swap in use).\(biggestText)",
                symbol: "memorychip.fill", since: since("memory.pressure"), appID: biggest?.id
            ))
        case .warning:
            insights.append(Insight(
                id: "memory.pressure", severity: .warning, title: "Memory is under pressure",
                detail: "\(Fmt.percent(memory.usedFraction)) of memory is in use with \(Fmt.bytes(memory.swapUsed)) swapped.\(biggestText)",
                symbol: "memorychip", since: since("memory.pressure"), appID: biggest?.id
            ))
        case .normal:
            break
        }

        // Sustained CPU per app
        // An app counts as busy from the limit up, and stays counted until it has been well
        // under it for ten seconds: one quiet reading does not clear the alert and restart it.
        var stillBusy = Set<String>()
        for app in snapshot.processes.apps {
            if app.cpu >= thresholds.appCPU * 0.8 { lastBusy[app.id] = now }
            let tracked = busySince[app.id] != nil
            guard app.cpu >= thresholds.appCPU || (tracked && now.timeIntervalSince(lastBusy[app.id] ?? .distantPast) < 10) else { continue }
            stillBusy.insert(app.id)
            let start = busySince[app.id] ?? now
            busySince[app.id] = start
            let elapsed = now.timeIntervalSince(start)
            if elapsed >= thresholds.appCPUSeconds {
                insights.append(Insight(
                    id: "cpu.\(app.id)", severity: app.cpu >= 300 ? .serious : .warning,
                    title: "\(app.name) is working hard",
                    detail: "Using \(Fmt.cpu(app.cpu)) of one core.",
                    symbol: "cpu", since: start, appID: app.id
                ))
            }
        }
        busySince = busySince.filter { stillBusy.contains($0.key) }
        lastBusy = lastBusy.filter { now.timeIntervalSince($0.value) < 60 }

        // Memory growth per app, sampled once a minute
        if now.timeIntervalSince(lastTrailSample) >= 60 {
            lastTrailSample = now
            var alive = Set<String>()
            for app in snapshot.processes.apps where app.memory > 200 << 20 {
                alive.insert(app.id)
                var trail = memoryTrail[app.id] ?? []
                trail.append((now, app.memory))
                trail.removeAll { now.timeIntervalSince($0.date) > thresholds.growthWindow * 2 }
                memoryTrail[app.id] = trail
            }
            memoryTrail = memoryTrail.filter { alive.contains($0.key) }
        }
        // Growth has to last a minute to be raised, and ease well off to be cleared, so an app
        // that briefly balloons and gives the memory back is not an alert, let alone several.
        var growing = Set<String>()
        for app in snapshot.processes.apps {
            guard let trail = memoryTrail[app.id],
                  let baseline = trail.first(where: { now.timeIntervalSince($0.date) <= thresholds.growthWindow }),
                  now.timeIntervalSince(baseline.date) >= 120,
                  app.memory > baseline.bytes
            else { continue }
            let growth = app.memory - baseline.bytes
            let key = "growth.\(app.id)"
            let raised = growth >= thresholds.growthBytes && Double(growth) >= Double(baseline.bytes) * 0.4
            let held = growthActive.contains(app.id) && growth >= thresholds.growthBytes / 2 && Double(growth) >= Double(baseline.bytes) * 0.25
            guard raised || held else { continue }
            growing.insert(app.id)
            let start = growthSince[app.id] ?? now
            growthSince[app.id] = start
            if now.timeIntervalSince(start) >= 60 { growthActive.insert(app.id) }
            if growthActive.contains(app.id) {
                insights.append(Insight(
                    id: key, severity: .warning,
                    title: "\(app.name) is growing fast",
                    detail: "Up \(Fmt.bytes(growth)) in \(Fmt.duration(now.timeIntervalSince(baseline.date))), now \(Fmt.bytes(app.memory)).",
                    symbol: "chart.line.uptrend.xyaxis", since: since(key), appID: app.id
                ))
            }
        }
        growthSince = growthSince.filter { growing.contains($0.key) }
        growthActive.formIntersection(growing)

        // Whole-Mac CPU saturation: counted from 90%, and only let go after ten seconds below
        // 75%, so a build swinging between 85% and 100% is one busy stretch, not none.
        if snapshot.cpu.total >= 0.9 {
            loadHighSince = loadHighSince ?? now
            loadLowSince = nil
        } else if snapshot.cpu.total < 0.75 {
            let low = loadLowSince ?? now
            loadLowSince = low
            if now.timeIntervalSince(low) >= 10 {
                loadHighSince = nil
                loadActive = false
            }
        } else {
            loadLowSince = nil
        }
        if let start = loadHighSince {
            if now.timeIntervalSince(start) >= 120 { loadActive = true }
            if loadActive {
                let top = snapshot.processes.apps.max { $0.cpu < $1.cpu }
                insights.append(Insight(
                    id: "cpu.saturated", severity: .warning, title: "Every core is busy",
                    detail: "The processor has been above 90%." + (top.map { " \($0.name) leads at \(Fmt.cpu($0.cpu)) of one core." } ?? ""),
                    symbol: "gauge.with.dots.needle.100percent", since: start, appID: top?.id
                ))
            }
        }

        // Heat
        // A sensor has to stay above the limit for a while to raise the alert, and drop well
        // below it to clear it, so a reading hovering at the limit cannot raise it over and over.
        let hottest = snapshot.sensors.hottest
        let heat = hottest?.celsius ?? 0
        if heat >= thresholds.hotCelsius {
            let start = hotSince ?? now
            hotSince = start
            if now.timeIntervalSince(start) >= thresholds.hotSeconds { hotActive = true }
        } else if heat < thresholds.hotCelsius - 5 {
            hotSince = nil
            hotActive = false
        } else if !hotActive {
            hotSince = nil
        }
        if snapshot.sensors.thermal >= .serious || hotActive {
            // How serious it is comes from macOS's own verdict. A hot sensor on its own is
            // ordinary under load on Apple silicon, and is only worth a warning.
            let severity: Severity = snapshot.sensors.thermal == .critical ? .critical : (snapshot.sensors.thermal >= .serious ? .serious : .warning)
            let top = snapshot.processes.apps.max { $0.cpu < $1.cpu }
            var detail = hottest.map { "\($0.name) is at \(Fmt.temperature($0.celsius, fahrenheit: thresholds.fahrenheit))." } ?? "macOS is throttling to cool down."
            if let top, top.cpu > 50 { detail += " \(top.name) is the busiest app." }
            insights.append(Insight(
                id: "thermal", severity: severity, title: "Your Mac is running hot",
                detail: detail, symbol: "thermometer.high", since: since("thermal"), appID: top?.id
            ))
        }

        // Storage
        if let boot = snapshot.disk.boot, boot.total > 0 {
            let freeFraction = Double(boot.available) / Double(boot.total)
            // Raised below the limit, cleared a point above it: a disk hovering at the limit
            // is one alert, not one for every file written and deleted.
            if freeFraction < thresholds.lowDiskFraction {
                diskLow = true
            } else if freeFraction > thresholds.lowDiskFraction + 0.01 {
                diskLow = false
            }
            if diskLow {
                insights.append(Insight(
                    id: "disk.low", severity: freeFraction < 0.05 ? .serious : .warning,
                    title: "Startup disk is nearly full",
                    detail: "\(Fmt.storage(boot.available)) free of \(Fmt.storage(boot.total)).",
                    symbol: "internaldrive", since: since("disk.low")
                ))
            }
        }

        // Battery
        let battery = snapshot.battery
        if battery.present {
            if battery.percent <= 10, !battery.onAC {
                insights.append(Insight(
                    id: "battery.low", severity: .warning, title: "Battery is low",
                    detail: "\(battery.percent)% left" + (battery.minutesRemaining.map { ", about \(Fmt.duration(Double($0) * 60))." } ?? "."),
                    symbol: "battery.25percent", since: since("battery.low")
                ))
            }
            if let health = battery.healthPercent, health < 80 {
                insights.append(Insight(
                    id: "battery.health", severity: .info, title: "Battery capacity is reduced",
                    detail: "Maximum capacity is \(health)% of the original.",
                    symbol: "battery.50percent", since: since("battery.health")
                ))
            }
        }

        // Swap in use while pressure is still fine is worth a quiet note.
        if memory.pressure == .normal, memory.swapUsed > 4 << 30 {
            insights.append(Insight(
                id: "swap", severity: .info, title: "Swap is in heavy use",
                detail: "\(Fmt.bytes(memory.swapUsed)) has been moved to disk to free memory.",
                symbol: "arrow.left.arrow.right", since: since("swap")
            ))
        }

        // An alert that has cleared starts afresh if it ever comes back.
        let live = Set(insights.map(\.id))
        firstSeen = firstSeen.filter { live.contains($0.key) }
        insights.sort { ($0.severity, $1.since) > ($1.severity, $0.since) }
        return (Self.health(snapshot, insights: insights), insights)
    }

    static func health(_ snapshot: Snapshot, insights: [Insight]) -> Health {
        var score = 100.0
        // Short CPU bursts are normal; only sustained saturation should move the needle much.
        score -= max(0, snapshot.cpu.total - 0.6) * 35
        switch snapshot.memory.pressure {
        case .normal: score -= max(0, Double(100 - snapshot.memory.availablePercent) - 70) * 0.3
        case .warning: score -= 25
        case .critical: score -= 45
        }
        switch snapshot.sensors.thermal {
        case .nominal: break
        case .fair: score -= 6
        case .serious: score -= 25
        case .critical: score -= 45
        }
        for insight in insights {
            switch insight.id {
            case "disk.low": score -= insight.severity >= .serious ? 25 : 12
            case "battery.low": score -= 5
            case "cpu.saturated": score -= 10
            default:
                if insight.id.hasPrefix("growth.") { score -= 6 }
                if insight.id.hasPrefix("cpu."), insight.id != "cpu.saturated" { score -= 5 }
            }
        }

        var health = Health()
        health.score = Int(min(100, max(0, score)).rounded())
        let worst = insights.first { $0.severity >= .warning }
        if let worst {
            health.severity = worst.severity
            health.headline = worst.title
            health.detail = worst.detail
        } else if health.score < 80 {
            health.severity = .info
            health.headline = "Busy, but healthy"
            health.detail = "Your Mac is working hard and keeping up."
        } else {
            health.severity = .good
            health.headline = "Running smoothly"
            // A note, if there is one, is introduced as a note: it is not what "smoothly" means.
            health.detail = insights.first.map { "All fine. One note: \($0.title.prefix(1).lowercased() + $0.title.dropFirst())." } ?? "Memory, temperature and storage are all fine."
        }
        return health
    }
}
