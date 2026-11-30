import Darwin
import Foundation
import IOKit

/// Which kind of core each logical CPU is, read from the device tree.
public struct CPUTopology: Sendable {
    public let kinds: [CoreKind]

    public var summary: String {
        var parts: [String] = []
        for kind in [CoreKind.superCore, .performance, .efficiency] {
            let n = kinds.filter { $0 == kind }.count
            if n > 0 { parts.append("\(n) \(kind.label.lowercased())") }
        }
        return parts.joined(separator: " + ")
    }

    public static func detect() -> CPUTopology {
        let count = Sysctl.int("hw.logicalcpu") ?? ProcessInfo.processInfo.activeProcessorCount
        let topName = Sysctl.string("hw.perflevel0.name") ?? "Performance"
        let hasSuper = topName.lowercased() == "super"

        // The device tree labels each CPU's cluster: E (efficiency), M (mid / performance), P (top tier).
        var clusterByCPU: [Int: Character] = [:]
        let cpus = IORegistryEntryFromPath(kIOMainPortDefault, "IODeviceTree:/cpus")
        if cpus != 0 {
            var iterator: io_iterator_t = 0
            if IORegistryEntryGetChildIterator(cpus, kIODeviceTreePlane, &iterator) == KERN_SUCCESS {
                var child = IOIteratorNext(iterator)
                while child != 0 {
                    if let id = (IOReg.property(child, "logical-cpu-id") as? NSNumber)?.intValue,
                       let type = IOReg.dataString(IOReg.property(child, "cluster-type"))?.first {
                        clusterByCPU[id] = type
                    }
                    IOObjectRelease(child)
                    child = IOIteratorNext(iterator)
                }
                IOObjectRelease(iterator)
            }
            IOObjectRelease(cpus)
        }

        if clusterByCPU.count == count {
            let kinds = (0..<count).map { index -> CoreKind in
                switch clusterByCPU[index] {
                case "E": return .efficiency
                case "M": return .performance
                case "P": return hasSuper ? .superCore : .performance
                default: return .performance
                }
            }
            return CPUTopology(kinds: kinds)
        }

        // Fallback: slower tiers come first in the logical ordering.
        let levels = Sysctl.int("hw.nperflevels") ?? 1
        if levels >= 2 {
            let top = Sysctl.int("hw.perflevel0.logicalcpu") ?? 0
            let low = max(0, count - top)
            let lowKind: CoreKind = hasSuper ? .performance : .efficiency
            let topKind: CoreKind = hasSuper ? .superCore : .performance
            return CPUTopology(kinds: Array(repeating: lowKind, count: low) + Array(repeating: topKind, count: top))
        }
        return CPUTopology(kinds: Array(repeating: .performance, count: count))
    }
}

final class CPUSampler {
    let topology = CPUTopology.detect()
    private var previous: [[UInt32]] = []

    func sample() -> CPUSnapshot {
        var snapshot = CPUSnapshot()
        var loads = [Double](repeating: 0, count: 3)
        if getloadavg(&loads, 3) == 3 {
            snapshot.load1 = loads[0]
            snapshot.load5 = loads[1]
            snapshot.load15 = loads[2]
        }

        var cpuCount: natural_t = 0
        var info: processor_info_array_t?
        var infoCount: mach_msg_type_number_t = 0
        guard host_processor_info(mach_host_self(), PROCESSOR_CPU_LOAD_INFO, &cpuCount, &info, &infoCount) == KERN_SUCCESS,
              let info
        else { return snapshot }
        defer {
            vm_deallocate(mach_task_self_, vm_address_t(bitPattern: info), vm_size_t(infoCount) * vm_size_t(MemoryLayout<integer_t>.stride))
        }

        let states = Int(CPU_STATE_MAX)
        var current: [[UInt32]] = []
        current.reserveCapacity(Int(cpuCount))
        for cpu in 0..<Int(cpuCount) {
            var ticks = [UInt32](repeating: 0, count: states)
            for state in 0..<states {
                ticks[state] = UInt32(bitPattern: info[cpu * states + state])
            }
            current.append(ticks)
        }
        defer { previous = current }
        guard previous.count == current.count else { return snapshot }

        var totalUser = 0.0, totalSystem = 0.0, totalIdle = 0.0
        var cores: [CoreLoad] = []
        for cpu in 0..<current.count {
            let user = Double(current[cpu][Int(CPU_STATE_USER)] &- previous[cpu][Int(CPU_STATE_USER)])
                + Double(current[cpu][Int(CPU_STATE_NICE)] &- previous[cpu][Int(CPU_STATE_NICE)])
            let system = Double(current[cpu][Int(CPU_STATE_SYSTEM)] &- previous[cpu][Int(CPU_STATE_SYSTEM)])
            let idle = Double(current[cpu][Int(CPU_STATE_IDLE)] &- previous[cpu][Int(CPU_STATE_IDLE)])
            let sum = user + system + idle
            totalUser += user
            totalSystem += system
            totalIdle += idle
            let kind = cpu < topology.kinds.count ? topology.kinds[cpu] : .performance
            cores.append(CoreLoad(id: cpu, kind: kind, user: sum > 0 ? user / sum : 0, system: sum > 0 ? system / sum : 0))
        }
        let total = totalUser + totalSystem + totalIdle
        if total > 0 {
            snapshot.user = totalUser / total
            snapshot.system = totalSystem / total
            snapshot.idle = totalIdle / total
        }
        snapshot.cores = cores
        return snapshot
    }
}
