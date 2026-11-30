import Darwin
import Foundation
import IOKit

// The HID event system is how Apple silicon exposes its thermal sensors. These symbols live in IOKit
// but are not in the public headers.
@_silgen_name("IOHIDEventSystemClientCreate")
private func IOHIDEventSystemClientCreate(_ allocator: CFAllocator?) -> Unmanaged<AnyObject>?
@_silgen_name("IOHIDEventSystemClientSetMatching")
private func IOHIDEventSystemClientSetMatching(_ client: AnyObject, _ matching: CFDictionary) -> Int32
@_silgen_name("IOHIDEventSystemClientCopyServices")
private func IOHIDEventSystemClientCopyServices(_ client: AnyObject) -> Unmanaged<CFArray>?
@_silgen_name("IOHIDServiceClientCopyProperty")
private func IOHIDServiceClientCopyProperty(_ service: AnyObject, _ key: CFString) -> Unmanaged<CFTypeRef>?
@_silgen_name("IOHIDServiceClientCopyEvent")
private func IOHIDServiceClientCopyEvent(_ service: AnyObject, _ type: Int64, _ options: Int32, _ timestamp: Int64) -> Unmanaged<AnyObject>?
@_silgen_name("IOHIDEventGetFloatValue")
private func IOHIDEventGetFloatValue(_ event: AnyObject, _ field: Int32) -> Double

final class SensorSampler {
    private let client: AnyObject?
    private var services: [(name: String, service: AnyObject)] = []
    private var servicesLoaded = Date.distantPast
    private let smc = SMC()
    private var fanCount: Int?
    private var fanLimits: [Int: (min: Double, max: Double)] = [:]
    private var cached = SensorSnapshot()
    private var refreshed = Date.distantPast

    private static let temperatureEvent: Int64 = 15
    private static let temperatureField: Int32 = 15 << 16

    init() {
        client = IOHIDEventSystemClientCreate(kCFAllocatorDefault)?.takeRetainedValue()
        if let client {
            let matching: [String: Any] = ["PrimaryUsagePage": 0xff00, "PrimaryUsage": 5]
            _ = IOHIDEventSystemClientSetMatching(client, matching as CFDictionary)
        }
    }

    func sample(now: Date) -> SensorSnapshot {
        if now.timeIntervalSince(refreshed) < 1.5 { return cached }
        refreshed = now
        var snapshot = SensorSnapshot()
        snapshot.temperatures = readTemperatures(now: now)
        snapshot.fans = readFans()
        switch ProcessInfo.processInfo.thermalState {
        case .nominal: snapshot.thermal = .nominal
        case .fair: snapshot.thermal = .fair
        case .serious: snapshot.thermal = .serious
        case .critical: snapshot.thermal = .critical
        @unknown default: snapshot.thermal = .nominal
        }
        cached = snapshot
        return snapshot
    }

    /// Watts the whole system is drawing according to the SMC, when the key exists.
    func systemPower() -> Double? {
        guard let value = smc?.readNumber("PSTR"), value > 0, value < 1000 else { return nil }
        return value
    }

    private func readTemperatures(now: Date) -> [TemperatureReading] {
        guard let client else { return [] }
        if services.isEmpty || now.timeIntervalSince(servicesLoaded) > 300 {
            servicesLoaded = now
            let list = IOHIDEventSystemClientCopyServices(client)?.takeRetainedValue() as? [AnyObject] ?? []
            services = list.compactMap { service in
                guard let name = IOHIDServiceClientCopyProperty(service, "Product" as CFString)?.takeRetainedValue() as? String
                else { return nil }
                return (name, service)
            }
        }

        // Several services can share one name (one per power-management IC), so they are averaged.
        var sums: [String: (total: Double, count: Int)] = [:]
        for (name, service) in services {
            guard let event = IOHIDServiceClientCopyEvent(service, Self.temperatureEvent, 0, 0)?.takeRetainedValue()
            else { continue }
            let value = IOHIDEventGetFloatValue(event, Self.temperatureField)
            guard value.isFinite, value > 0, value < 130 else { continue }
            let entry = sums[name] ?? (0, 0)
            sums[name] = (entry.total + value, entry.count + 1)
        }
        // Raw names in a fixed order, so two that read alike are always numbered the same way.
        var taken: [String: Int] = [:]
        var readings: [TemperatureReading] = []
        for raw in sums.keys.sorted() {
            guard let entry = sums[raw], let described = Self.describe(raw) else { continue }
            let seen = (taken[described.name] ?? 0) + 1
            taken[described.name] = seen
            readings.append(TemperatureReading(name: seen == 1 ? described.name : "\(described.name) (\(seen))", rawName: raw,
                                               group: described.group, celsius: entry.total / Double(entry.count)))
        }
        return readings.sorted { ($0.group.sortIndex, $0.name.sensorSortKey) < ($1.group.sortIndex, $1.name.sensorSortKey) }
    }

    /// Turns a raw sensor name into something a person can read. Returns nil for calibration channels.
    static func describe(_ raw: String) -> (name: String, group: SensorGroup)? {
        let lower = raw.lowercased()
        if lower.contains("tcal") { return nil }
        if lower.contains("tdie") {
            let number = raw.drop { !$0.isNumber }
            return ("Chip die \(number)", .cpu)
        }
        if lower.contains("tdev") {
            let number = raw.drop { !$0.isNumber }
            return ("Power stage \(number)", .other)
        }
        if lower.contains("nand") { return ("SSD", .storage) }
        if lower.contains("battery") { return ("Battery", .battery) }
        // The sensor's own number, when its name ends in one ("GPU MTR Temp Sensor1").
        let digits = String(raw.reversed().prefix { $0.isNumber }.reversed())
        let suffix = digits.isEmpty ? "" : " \(digits)"
        if lower.contains("gpu") { return ("Graphics" + suffix, .gpu) }
        if lower.contains("cpu") || lower.contains("soc") || lower.contains("pmu") { return ("Chip" + suffix, .cpu) }
        return (plain(raw), .other)
    }

    /// A vendor's sensor name with the boilerplate removed, in sentence case.
    static func plain(_ raw: String) -> String {
        var words: [String] = []
        for word in raw.split(whereSeparator: { $0 == " " || $0 == "_" }).map(String.init) {
            let lower = word.lowercased()
            if ["mtr", "temp", "temperature", "sensor"].contains(lower) { continue }
            // A number glued to a dropped word ("Sensor1") is kept on its own.
            if lower.hasPrefix("sensor"), word.dropFirst(6).allSatisfy(\.isNumber) {
                words.append(String(word.dropFirst(6)))
            } else {
                words.append(word)
            }
        }
        let joined = words.joined(separator: " ")
        guard let first = joined.first else { return "Sensor" }
        // Short all-capital names are abbreviations and stay as they are; shouted words do not.
        let rest = joined.dropFirst()
        return joined.count <= 4 ? joined : first.uppercased() + (rest == rest.uppercased() ? rest.lowercased() : String(rest))
    }

    private func readFans() -> [FanReading] {
        guard let smc else { return [] }
        if fanCount == nil {
            fanCount = Int(smc.readNumber("FNum") ?? 0)
        }
        guard let fanCount, fanCount > 0 else { return [] }
        var fans: [FanReading] = []
        for index in 0..<min(fanCount, 8) {
            guard let rpm = smc.readNumber("F\(index)Ac") else { continue }
            if fanLimits[index] == nil {
                let low = smc.readNumber("F\(index)Mn") ?? 0
                let high = smc.readNumber("F\(index)Mx") ?? 0
                fanLimits[index] = (low, high)
            }
            let limits = fanLimits[index] ?? (0, 0)
            fans.append(FanReading(id: index, rpm: max(0, rpm), minRPM: limits.min, maxRPM: limits.max))
        }
        return fans
    }
}

private extension SensorGroup {
    var sortIndex: Int { SensorGroup.allCases.firstIndex(of: self) ?? 0 }
}

private extension String {
    /// Sorts "Chip die 2" before "Chip die 10".
    var sensorSortKey: String {
        let digits = self.filter(\.isNumber)
        let prefix = self.filter { !$0.isNumber }
        return prefix + String(repeating: "0", count: max(0, 4 - digits.count)) + digits
    }
}

// MARK: - SMC

/// Minimal read-only client for the System Management Controller (fans and power rails).
final class SMC {
    private var connection: io_connect_t = 0

    private struct KeyData {
        struct Version {
            var major: UInt8 = 0
            var minor: UInt8 = 0
            var build: UInt8 = 0
            var reserved: UInt8 = 0
            var release: UInt16 = 0
        }
        struct LimitData {
            var version: UInt16 = 0
            var length: UInt16 = 0
            var cpuPLimit: UInt32 = 0
            var gpuPLimit: UInt32 = 0
            var memPLimit: UInt32 = 0
        }
        struct KeyInfo {
            var dataSize: UInt32 = 0
            var dataType: UInt32 = 0
            var dataAttributes: UInt8 = 0
        }
        var key: UInt32 = 0
        var version = Version()
        var limits = LimitData()
        var keyInfo = KeyInfo()
        var padding: UInt16 = 0
        var result: UInt8 = 0
        var status: UInt8 = 0
        var data8: UInt8 = 0
        var data32: UInt32 = 0
        var bytes: (UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8,
                    UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8,
                    UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8,
                    UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8) =
            (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
    }

    private var infoCache: [UInt32: (size: UInt32, type: UInt32)] = [:]

    init?() {
        guard MemoryLayout<KeyData>.stride == 80 else { return nil }
        let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleSMC"))
        guard service != 0 else { return nil }
        defer { IOObjectRelease(service) }
        guard IOServiceOpen(service, mach_task_self_, 0, &connection) == KERN_SUCCESS else { return nil }
    }

    deinit {
        if connection != 0 { IOServiceClose(connection) }
    }

    private static func fourCC(_ text: String) -> UInt32 {
        text.utf8.prefix(4).reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
    }

    private func call(_ input: inout KeyData) -> KeyData? {
        var output = KeyData()
        var outputSize = MemoryLayout<KeyData>.stride
        let result = IOConnectCallStructMethod(connection, 2, &input, MemoryLayout<KeyData>.stride, &output, &outputSize)
        guard result == KERN_SUCCESS, output.result == 0 else { return nil }
        return output
    }

    /// Reads a numeric key, decoding the handful of SMC data types Basalt needs.
    func readNumber(_ key: String) -> Double? {
        let code = Self.fourCC(key)
        let info: (size: UInt32, type: UInt32)
        if let cachedInfo = infoCache[code] {
            info = cachedInfo
        } else {
            var request = KeyData()
            request.key = code
            request.data8 = 9
            guard let response = call(&request), response.keyInfo.dataSize > 0 else { return nil }
            info = (response.keyInfo.dataSize, response.keyInfo.dataType)
            infoCache[code] = info
        }

        var request = KeyData()
        request.key = code
        request.keyInfo.dataSize = info.size
        request.data8 = 5
        guard let response = call(&request) else { return nil }
        let bytes = withUnsafeBytes(of: response.bytes) { Array($0) }

        switch info.type {
        case Self.fourCC("flt "):
            guard info.size == 4 else { return nil }
            let value = bytes.withUnsafeBytes { $0.loadUnaligned(as: Float32.self) }
            return value.isFinite ? Double(value) : nil
        case Self.fourCC("ui8 "):
            return Double(bytes[0])
        case Self.fourCC("ui16"):
            return Double(UInt16(bytes[0]) << 8 | UInt16(bytes[1]))
        case Self.fourCC("ui32"):
            return Double(UInt32(bytes[0]) << 24 | UInt32(bytes[1]) << 16 | UInt32(bytes[2]) << 8 | UInt32(bytes[3]))
        case Self.fourCC("fpe2"):
            return Double(UInt16(bytes[0]) << 8 | UInt16(bytes[1])) / 4
        case Self.fourCC("sp78"):
            return Double(Int16(bitPattern: UInt16(bytes[0]) << 8 | UInt16(bytes[1]))) / 256
        default:
            return nil
        }
    }
}
