import Darwin
import Foundation
import IOKit
import IOKit.ps

final class BatterySampler: @unchecked Sendable {
    private var cached = BatterySnapshot()
    private var refreshed = Date.distantPast
    private let lock = NSLock()
    private var profilerHealth: Int?
    private var profilerCondition: String?
    private var profilerRequested = Date.distantPast

    func sample(now: Date, force: Bool = false) -> BatterySnapshot {
        if !force, now.timeIntervalSince(refreshed) < 5 { return cached }
        refreshed = now
        cached = read(now: now)
        return cached
    }

    private func read(now: Date) -> BatterySnapshot {
        var snapshot = BatterySnapshot()
        let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleSmartBattery"))
        guard service != 0 else { return snapshot }
        defer { IOObjectRelease(service) }
        let props = IOReg.properties(service)
        guard (props["BatteryInstalled"] as? Bool) ?? !props.isEmpty else { return snapshot }

        snapshot.present = true
        let current = (props["CurrentCapacity"] as? NSNumber)?.intValue ?? 0
        let maxCapacity = (props["MaxCapacity"] as? NSNumber)?.intValue ?? 100
        snapshot.percent = maxCapacity > 0 ? min(100, Int((Double(current) / Double(maxCapacity) * 100).rounded())) : current
        snapshot.isCharging = (props["IsCharging"] as? Bool) ?? false
        snapshot.onAC = (props["ExternalConnected"] as? Bool) ?? false
        snapshot.fullyCharged = (props["FullyCharged"] as? Bool) ?? false
        snapshot.cycleCount = (props["CycleCount"] as? NSNumber)?.intValue
        snapshot.designCycles = (props["DesignCycleCount9C"] as? NSNumber)?.intValue
        snapshot.voltage = Double((props["Voltage"] as? NSNumber)?.intValue ?? 0) / 1000
        snapshot.amperage = Double(signedValue(props["InstantAmperage"]) ?? signedValue(props["Amperage"]) ?? 0) / 1000

        let minutes: Int?
        if snapshot.isCharging {
            minutes = (props["AvgTimeToFull"] as? NSNumber)?.intValue
        } else if !snapshot.onAC {
            minutes = (props["AvgTimeToEmpty"] as? NSNumber)?.intValue
        } else {
            minutes = nil
        }
        if let minutes, minutes > 0, minutes < 6000 { snapshot.minutesRemaining = minutes }

        if let kelvinTenths = (props["Temperature"] as? NSNumber)?.doubleValue, kelvinTenths > 0 {
            snapshot.temperature = kelvinTenths / 10 - 273.15
        }

        // Older systems publish raw capacities; newer ones only share the rounded health figure elsewhere.
        if let raw = (props["AppleRawMaxCapacity"] as? NSNumber)?.doubleValue,
           let design = (props["DesignCapacity"] as? NSNumber)?.doubleValue, design > 0 {
            snapshot.healthPercent = min(100, Int((raw / design * 100).rounded()))
        }

        if let telemetry = props["PowerTelemetryData"] as? [String: Any] {
            let powerIn = Double(signedValue(telemetry["SystemPowerIn"]) ?? 0) / 1000
            let load = Double(signedValue(telemetry["SystemLoad"]) ?? 0) / 1000
            // What the Mac itself uses. Power coming in from the adapter also covers whatever
            // is going into the battery, which is not the Mac's draw and is reported separately.
            if load > 0 {
                snapshot.systemPower = load
            } else if snapshot.onAC, powerIn > 0 {
                snapshot.systemPower = max(0, powerIn - max(0, snapshot.batteryPower))
            }
        }
        if !snapshot.onAC, snapshot.batteryPower < 0 {
            // On battery, what leaves the pack is what the Mac is using.
            snapshot.systemPower = -snapshot.batteryPower
        }

        if let adapter = props["AdapterDetails"] as? [String: Any] {
            if let watts = (adapter["Watts"] as? NSNumber)?.intValue, watts > 0 { snapshot.adapterWatts = watts }
            snapshot.adapterName = adapter["Name"] as? String
        }

        mergePowerSourceInfo(into: &snapshot)
        mergeProfiler(into: &snapshot, now: now)
        return snapshot
    }

    private func mergePowerSourceInfo(into snapshot: inout BatterySnapshot) {
        guard let blob = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
              let sources = IOPSCopyPowerSourcesList(blob)?.takeRetainedValue() as? [CFTypeRef]
        else { return }
        for source in sources {
            guard let description = IOPSGetPowerSourceDescription(blob, source)?.takeUnretainedValue() as? [String: Any],
                  (description[kIOPSTypeKey] as? String) == kIOPSInternalBatteryType
            else { continue }
            if let health = description["BatteryHealth"] as? String, snapshot.condition == nil {
                snapshot.condition = health
            }
            if let capacity = description[kIOPSCurrentCapacityKey] as? Int,
               let maximum = description[kIOPSMaxCapacityKey] as? Int, maximum > 0 {
                snapshot.percent = min(100, Int((Double(capacity) / Double(maximum) * 100).rounded()))
            }
            // The same estimate the system battery menu shows, so the two never disagree.
            let key = snapshot.isCharging ? kIOPSTimeToFullChargeKey : kIOPSTimeToEmptyKey
            if let minutes = description[key] as? Int {
                snapshot.minutesRemaining = minutes > 0 ? minutes : nil
            }
            if snapshot.onAC, !snapshot.isCharging { snapshot.minutesRemaining = nil }
        }
    }

    /// `system_profiler` is the one unprivileged place that still reports maximum capacity on current macOS.
    private func mergeProfiler(into snapshot: inout BatterySnapshot, now: Date) {
        lock.lock()
        let health = profilerHealth
        let condition = profilerCondition
        let shouldRequest = now.timeIntervalSince(profilerRequested) > 3600
        if shouldRequest { profilerRequested = now }
        lock.unlock()

        if snapshot.healthPercent == nil { snapshot.healthPercent = health }
        if let condition { snapshot.condition = condition }
        guard shouldRequest else { return }

        DispatchQueue.global(qos: .utility).async { [weak self] in
            let result = Self.runProfiler()
            guard let self else { return }
            self.lock.lock()
            self.profilerHealth = result.health
            self.profilerCondition = result.condition
            self.lock.unlock()
        }
    }

    /// Runs the profiler synchronously. Used by the command line, where there is no second sample.
    func loadHealthNow() {
        let result = Self.runProfiler()
        lock.lock()
        profilerHealth = result.health
        profilerCondition = result.condition
        profilerRequested = Date()
        lock.unlock()
        refreshed = .distantPast
    }

    private static func runProfiler() -> (health: Int?, condition: String?) {
        guard let data = Tool.run("/usr/sbin/system_profiler", ["SPPowerDataType", "-json"], timeout: 15) else { return (nil, nil) }
        return parseProfiler(data)
    }

    static func parseProfiler(_ data: Data) -> (health: Int?, condition: String?) {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let items = root["SPPowerDataType"] as? [[String: Any]]
        else { return (nil, nil) }
        for item in items {
            guard let health = item["sppower_battery_health_info"] as? [String: Any] else { continue }
            var percent: Int?
            if let text = health["sppower_battery_health_maximum_capacity"] as? String {
                percent = Int(text.trimmingCharacters(in: CharacterSet(charactersIn: "% ")))
            }
            return (percent, health["sppower_battery_health"] as? String)
        }
        return (nil, nil)
    }
}
