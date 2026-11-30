import Darwin
import Foundation
import IOKit

public struct SamplerOptions: Sendable {
    /// Sample every process and roll them up into apps.
    public var processes = true
    /// Scan for listening ports and agent sessions.
    public var developer = false
    /// Run `nettop` to attribute traffic to apps.
    public var perAppNetwork = false
    /// The least time between two reads of the process list. Reading every process is most of
    /// the cost of a sample, so while nobody is looking at them it is done less often.
    public var processInterval: TimeInterval = 0
    /// The least time between two runs of `ps`, which fills in other users' processes. A
    /// one-off reading (the command line) sets it below the gap between its two samples.
    public var restrictedInterval: TimeInterval = 3.5

    public init(processes: Bool = true, developer: Bool = false, perAppNetwork: Bool = false) {
        self.processes = processes
        self.developer = developer
        self.perAppNetwork = perAppNetwork
    }
}

/// Reads every sensor Basalt supports. Call `sample` from one thread at a time.
public final class Sampler: @unchecked Sendable {
    public let system: SystemInfo
    public let topology: CPUTopology

    private let cpu = CPUSampler()
    private let memory = MemorySampler()
    private let gpu = GPUSampler()
    private let disk = DiskSampler()
    private let network = NetworkSampler()
    private let battery = BatterySampler()
    private let sensors = SensorSampler()
    private let processes = ProcessSampler()
    private let developer = DeveloperSampler()
    private let netTop = NetTopMonitor()
    private var lastSample: Date?
    private var lastProcessSample: Date?
    private var lastProcesses = ProcessSnapshot()
    private var lastDeveloper = DeveloperSnapshot()

    public init() {
        topology = cpu.topology
        system = Self.readSystemInfo(topology: cpu.topology)
    }

    public func sample(_ options: SamplerOptions = SamplerOptions()) -> Snapshot {
        let now = Date()
        let interval = lastSample.map { now.timeIntervalSince($0) } ?? 0
        lastSample = now

        var snapshot = Snapshot()
        snapshot.date = now
        snapshot.interval = interval
        snapshot.cpu = cpu.sample()
        snapshot.memory = memory.sample()
        snapshot.gpu = gpu.sample()
        snapshot.disk = disk.sample(interval: interval, now: now)
        snapshot.network = network.sample(interval: interval, now: now)
        snapshot.sensors = sensors.sample(now: now)
        snapshot.battery = battery.sample(now: now)
        if snapshot.battery.present, snapshot.battery.temperature == nil {
            snapshot.battery.temperature = snapshot.sensors.temperatures.first { $0.group == .battery }?.celsius
        }
        if snapshot.battery.systemPower == nil || !snapshot.battery.present {
            snapshot.battery.systemPower = sensors.systemPower() ?? snapshot.battery.systemPower
        }

        var traffic: [pid_t: (down: Double, up: Double)] = [:]
        if options.perAppNetwork {
            traffic = netTop.poll(now: now)
        } else {
            netTop.reset()
        }

        let processesDue = lastProcessSample.map { now.timeIntervalSince($0) >= options.processInterval - 0.25 } ?? true
        if options.processes, processesDue {
            // Per-process rates are measured over the time since processes were last read, which
            // is longer than the sampling interval when a pass skipped them.
            let processInterval = lastProcessSample.map { now.timeIntervalSince($0) } ?? 0
            // A list that could not be read leaves the last one, and its counters, in place.
            processes.restrictedInterval = options.restrictedInterval
            if let fresh = processes.sample(interval: processInterval, now: now, network: traffic) {
                lastProcessSample = now
                lastProcesses = fresh
            }
            if options.developer {
                lastDeveloper = developer.sample(processes: lastProcesses, now: now)
            }
        }
        // A pass that skips the process list still carries the last one, so nothing that reads
        // a snapshot ever sees the Mac with no apps running.
        snapshot.processes = lastProcesses
        if options.developer { snapshot.developer = lastDeveloper }
        return snapshot
    }

    /// Blocks until battery health has been read. Only the command line needs this.
    public func loadBatteryHealth() {
        battery.loadHealthNow()
    }

    public func shutdown() {
        netTop.reset()
    }

    private static func readSystemInfo(topology: CPUTopology) -> SystemInfo {
        var info = SystemInfo()
        info.modelIdentifier = Sysctl.string("hw.model") ?? ""
        info.chip = Sysctl.string("machdep.cpu.brand_string") ?? ""
        info.physicalMemory = ProcessInfo.processInfo.physicalMemory
        info.coreCount = topology.kinds.count
        info.coreSummary = topology.summary
        let version = ProcessInfo.processInfo.operatingSystemVersion
        info.osVersion = "macOS \(version.majorVersion).\(version.minorVersion)" + (version.patchVersion > 0 ? ".\(version.patchVersion)" : "")

        if let boot = Sysctl.value("kern.boottime", as: timeval.self, initial: timeval()) {
            info.bootTime = Date(timeIntervalSince1970: Double(boot.tv_sec) + Double(boot.tv_usec) / 1_000_000)
        }

        let product = IORegistryEntryFromPath(kIOMainPortDefault, "IODeviceTree:/product")
        if product != 0 {
            if let name = IOReg.dataString(IOReg.property(product, "product-name")) {
                info.modelName = name
            }
            IOObjectRelease(product)
        }
        if info.modelName == "Mac", !info.modelIdentifier.isEmpty {
            info.modelName = info.modelIdentifier
        }
        return info
    }
}
