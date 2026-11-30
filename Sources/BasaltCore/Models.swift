import Foundation

// MARK: - CPU

public enum CoreKind: String, Sendable, Codable {
    case efficiency, performance, superCore

    public var label: String {
        switch self {
        case .efficiency: return "Efficiency"
        case .performance: return "Performance"
        case .superCore: return "Super"
        }
    }

    /// Higher is faster. Used to list the fastest cores first.
    public var rank: Int {
        switch self {
        case .efficiency: return 0
        case .performance: return 1
        case .superCore: return 2
        }
    }
}

public struct CoreLoad: Sendable, Identifiable, Equatable {
    public let id: Int
    public let kind: CoreKind
    public var user: Double
    public var system: Double
    public var total: Double { user + system }
}

public struct CPUSnapshot: Sendable, Equatable {
    public var user: Double = 0
    public var system: Double = 0
    public var idle: Double = 1
    public var cores: [CoreLoad] = []
    public var load1: Double = 0
    public var load5: Double = 0
    public var load15: Double = 0
    public var total: Double { user + system }
    public init() {}
}

// MARK: - Memory

public enum MemoryPressure: Int, Sendable, Codable {
    case normal = 1, warning = 2, critical = 4

    public var label: String {
        switch self {
        case .normal: return "Normal"
        case .warning: return "Warning"
        case .critical: return "Critical"
        }
    }
}

public struct MemorySnapshot: Sendable, Equatable {
    public var total: UInt64 = 0
    public var app: UInt64 = 0
    public var wired: UInt64 = 0
    public var compressed: UInt64 = 0
    public var cached: UInt64 = 0
    public var free: UInt64 = 0
    public var swapUsed: UInt64 = 0
    public var swapTotal: UInt64 = 0
    public var pressure: MemoryPressure = .normal
    /// The kernel's own "memory available" percentage (0...100).
    public var availablePercent: Int = 100
    public var pageIns: UInt64 = 0
    public var pageOuts: UInt64 = 0

    /// Matches Activity Monitor's "Memory Used".
    public var used: UInt64 { app + wired + compressed }
    public var usedFraction: Double { total == 0 ? 0 : Double(used) / Double(total) }
    public init() {}
}

// MARK: - GPU

public struct GPUSnapshot: Sendable, Equatable {
    public var name: String = ""
    public var utilization: Double = 0
    public var renderer: Double = 0
    public var tiler: Double = 0
    public var memoryInUse: UInt64 = 0
    public var memoryAllocated: UInt64 = 0
    public var available: Bool = false
    public init() {}
}

// MARK: - Disk

public struct VolumeInfo: Sendable, Identifiable, Equatable {
    public var id: String { path }
    public let path: String
    public let name: String
    public let total: UInt64
    public let available: UInt64
    public let isInternal: Bool
    public let isRemovable: Bool
    public let isBoot: Bool
    public let fileSystem: String
    public var used: UInt64 { total > available ? total - available : 0 }
    public var usedFraction: Double { total == 0 ? 0 : Double(used) / Double(total) }
}

public struct DiskSnapshot: Sendable, Equatable {
    public var volumes: [VolumeInfo] = []
    public var readRate: Double = 0
    public var writeRate: Double = 0
    public var totalRead: UInt64 = 0
    public var totalWritten: UInt64 = 0
    public var boot: VolumeInfo? { volumes.first(where: \.isBoot) ?? volumes.first }
    public init() {}
}

// MARK: - Network

public struct NetworkInterface: Sendable, Identifiable, Equatable {
    public var id: String { name }
    public let name: String
    public var ipv4: String?
    public var ipv6: String?
    public var mac: String?
    public var isUp: Bool
    public var bytesIn: UInt64
    public var bytesOut: UInt64
}

public struct NetworkSnapshot: Sendable, Equatable {
    public var downRate: Double = 0
    public var upRate: Double = 0
    public var sessionIn: UInt64 = 0
    public var sessionOut: UInt64 = 0
    public var primaryInterface: String?
    public var primaryKind: String?
    public var router: String?
    public var dns: [String] = []
    public var interfaces: [NetworkInterface] = []
    public var vpnActive: Bool = false
    public var primary: NetworkInterface? {
        guard let primaryInterface else { return nil }
        return interfaces.first { $0.name == primaryInterface }
    }
    public init() {}
}

// MARK: - Battery

public struct BatterySnapshot: Sendable, Equatable {
    public var present: Bool = false
    public var percent: Int = 0
    public var isCharging: Bool = false
    public var onAC: Bool = false
    public var fullyCharged: Bool = false
    /// Minutes until empty (on battery) or full (charging). Nil while macOS is still estimating.
    public var minutesRemaining: Int?
    public var cycleCount: Int?
    public var designCycles: Int?
    /// Maximum capacity relative to design, 0...100.
    public var healthPercent: Int?
    public var condition: String?
    public var temperature: Double?
    public var voltage: Double = 0
    /// Amps. Negative while discharging.
    public var amperage: Double = 0
    /// Watts flowing into (+) or out of (−) the battery.
    public var batteryPower: Double { voltage * amperage }
    /// Watts the whole Mac is drawing right now, when macOS reports it.
    public var systemPower: Double?
    public var adapterWatts: Int?
    public var adapterName: String?
    public init() {}
}

// MARK: - Sensors

public enum SensorGroup: String, Sendable, CaseIterable, Codable {
    case cpu = "Processor"
    case gpu = "Graphics"
    case storage = "Storage"
    case battery = "Battery"
    case other = "Other"
}

public struct TemperatureReading: Sendable, Identifiable, Equatable {
    public var id: String { name }
    public let name: String
    /// The name the hardware gives the sensor, for anyone who needs to look it up.
    public var rawName: String = ""
    public let group: SensorGroup
    public let celsius: Double

    public init(name: String, rawName: String = "", group: SensorGroup, celsius: Double) {
        self.name = name
        self.rawName = rawName
        self.group = group
        self.celsius = celsius
    }
}

public struct FanReading: Sendable, Identifiable, Equatable {
    public let id: Int
    public let rpm: Double
    public let minRPM: Double
    public let maxRPM: Double
    public var fraction: Double {
        guard maxRPM > minRPM else { return 0 }
        return min(1, max(0, (rpm - minRPM) / (maxRPM - minRPM)))
    }
}

public enum ThermalLevel: Int, Sendable, Codable, Comparable {
    case nominal, fair, serious, critical

    public static func < (lhs: ThermalLevel, rhs: ThermalLevel) -> Bool { lhs.rawValue < rhs.rawValue }

    public var label: String {
        switch self {
        case .nominal: return "Normal"
        case .fair: return "Elevated"
        case .serious: return "High"
        case .critical: return "Critical"
        }
    }
}

public struct SensorSnapshot: Sendable, Equatable {
    public var temperatures: [TemperatureReading] = []
    public var fans: [FanReading] = []
    public var thermal: ThermalLevel = .nominal
    public var hottest: TemperatureReading? { temperatures.max { $0.celsius < $1.celsius } }
    public var cpuAverage: Double? {
        let cpu = temperatures.filter { $0.group == .cpu }
        guard !cpu.isEmpty else { return nil }
        return cpu.reduce(0) { $0 + $1.celsius } / Double(cpu.count)
    }
    public init() {}
}

// MARK: - Processes

public struct ProcessSample: Sendable, Identifiable, Equatable {
    public var id: pid_t { pid }
    public let pid: pid_t
    public let ppid: pid_t
    public let responsiblePid: pid_t
    public let uid: uid_t
    public let user: String
    public let name: String
    public let path: String
    public let startTime: Date
    /// Percent of one core. 100 means a full core.
    public var cpu: Double
    public var memory: UInt64
    public var cpuTime: Double
    public var diskReadRate: Double
    public var diskWriteRate: Double
    public var diskRead: UInt64
    public var diskWritten: UInt64
    /// Watts attributed to this process by the kernel's energy accounting.
    public var power: Double
    public var wakeups: Double
    public var netInRate: Double
    public var netOutRate: Double
    public var peakMemory: UInt64
    public var isSuspended: Bool
    public var isTranslated: Bool
    /// True when the kernel won't hand us detailed accounting and we fall back to `ps`.
    public var isRestricted: Bool
    public var isSystem: Bool

    /// The outermost `.app` bundle this process runs from, if any.
    public var bundlePath: String? { ProcKit.bundlePath(for: path) }
}

public struct AppGroup: Sendable, Identifiable, Equatable {
    public let id: String
    public let name: String
    public let bundlePath: String?
    public let leaderPid: pid_t
    public var pids: [pid_t]
    public var cpu: Double
    public var memory: UInt64
    public var power: Double
    public var diskRate: Double
    public var netInRate: Double
    public var netOutRate: Double
    public var isSystem: Bool
    public var isSuspended: Bool
    public var startTime: Date
    /// How many of its processes macOS lets Basalt measure in detail (power, disk, peak memory).
    public var measuredCount: Int
    /// True when none of them can be: the app's power and disk figures are unknown, not zero.
    public var isRestricted: Bool { measuredCount == 0 }
    public var processCount: Int { pids.count }
    public var netRate: Double { netInRate + netOutRate }
}

public struct ProcessSnapshot: Sendable, Equatable {
    public var processes: [ProcessSample] = []
    public var apps: [AppGroup] = []
    public var threadCount: Int = 0
    public init() {}

    public func process(_ pid: pid_t) -> ProcessSample? {
        processes.first { $0.pid == pid }
    }
}

// MARK: - Developer

public struct ListeningPort: Sendable, Identifiable, Equatable {
    public var id: String { "\(pid):\(port):\(isIPv6 ? 6 : 4)" }
    public let port: Int
    public let pid: pid_t
    public let processName: String
    public let isLocalOnly: Bool
    public let isIPv6: Bool
    /// True for macOS services such as AirPlay, which a person should not be offered to stop.
    public let isSystem: Bool
    public var project: String?
    public var cwd: String?
    public var appName: String?
}

public struct AgentSession: Sendable, Identifiable, Equatable {
    public var id: pid_t { pid }
    public let pid: pid_t
    public let agent: String
    public let project: String
    public let cwd: String
    public let startTime: Date
    public var cpu: Double
    public var memory: UInt64
    public var childCount: Int
    public var host: String?
    /// True while the session is doing something, and for a few seconds after: agents work in
    /// bursts, and a label that flickered with every pause would say nothing.
    public var isWorking = false

    /// CPU, as a percentage of one core, above which a session counts as working.
    public static let workingCPU = 1.0
}

public struct DeveloperSnapshot: Sendable, Equatable {
    public var ports: [ListeningPort] = []
    public var agents: [AgentSession] = []
    public init() {}
}

// MARK: - System

public struct SystemInfo: Sendable, Equatable {
    public var modelName: String = "Mac"
    public var modelIdentifier: String = ""
    public var chip: String = ""
    public var osVersion: String = ""
    public var bootTime: Date = .distantPast
    public var physicalMemory: UInt64 = 0
    public var coreCount: Int = 0
    public var coreSummary: String = ""
    public init() {}
}

/// Everything Basalt knows about the Mac at one instant.
public struct Snapshot: Sendable {
    public var date: Date = Date()
    public var interval: TimeInterval = 0
    public var cpu = CPUSnapshot()
    public var memory = MemorySnapshot()
    public var gpu = GPUSnapshot()
    public var disk = DiskSnapshot()
    public var network = NetworkSnapshot()
    public var battery = BatterySnapshot()
    public var sensors = SensorSnapshot()
    public var processes = ProcessSnapshot()
    public var developer = DeveloperSnapshot()
    public init() {}
}
