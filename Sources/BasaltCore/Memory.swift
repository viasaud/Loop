import Darwin
import Foundation
import IOKit

final class MemorySampler {
    /// The kernel's page size, which the virtual memory counters are counted in.
    private static let pageSize: UInt64 = {
        var size: vm_size_t = 0
        return host_page_size(mach_host_self(), &size) == KERN_SUCCESS && size > 0 ? UInt64(size) : UInt64(getpagesize())
    }()

    private let total = ProcessInfo.processInfo.physicalMemory

    func sample() -> MemorySnapshot {
        var snapshot = MemorySnapshot()
        snapshot.total = total

        var stats = vm_statistics64()
        var count = mach_msg_type_number_t(MemoryLayout<vm_statistics64>.stride / MemoryLayout<integer_t>.stride)
        let result = withUnsafeMutablePointer(to: &stats) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics64(mach_host_self(), HOST_VM_INFO64, $0, &count)
            }
        }
        if result == KERN_SUCCESS {
            let page = Self.pageSize
            let purgeable = UInt64(stats.purgeable_count)
            let internalPages = UInt64(stats.internal_page_count)
            // The same arithmetic Activity Monitor uses for its memory breakdown.
            snapshot.app = (internalPages > purgeable ? internalPages - purgeable : 0) * page
            snapshot.wired = UInt64(stats.wire_count) * page
            snapshot.compressed = UInt64(stats.compressor_page_count) * page
            snapshot.cached = (UInt64(stats.external_page_count) + purgeable) * page
            let accounted = snapshot.used + snapshot.cached
            snapshot.free = total > accounted ? total - accounted : 0
            snapshot.pageIns = UInt64(stats.pageins)
            snapshot.pageOuts = UInt64(stats.pageouts)
        }

        if let swap = Sysctl.value("vm.swapusage", as: xsw_usage.self, initial: xsw_usage()) {
            snapshot.swapUsed = swap.xsu_used
            snapshot.swapTotal = swap.xsu_total
        }
        if let level = Sysctl.int("kern.memorystatus_vm_pressure_level"),
           let pressure = MemoryPressure(rawValue: level) {
            snapshot.pressure = pressure
        }
        if let available = Sysctl.int("kern.memorystatus_level") {
            snapshot.availablePercent = min(100, max(0, available))
        }
        return snapshot
    }
}

final class GPUSampler {
    func sample() -> GPUSnapshot {
        var snapshot = GPUSnapshot()
        IOReg.forEach(matching: "IOAccelerator") { entry in
            guard let stats = IOReg.property(entry, "PerformanceStatistics") as? [String: Any] else { return }
            let utilization = (stats["Device Utilization %"] as? NSNumber)?.doubleValue ?? 0
            // With several GPUs, report the busiest one.
            guard !snapshot.available || utilization / 100 > snapshot.utilization else { return }
            snapshot.available = true
            snapshot.utilization = min(1, utilization / 100)
            snapshot.renderer = min(1, ((stats["Renderer Utilization %"] as? NSNumber)?.doubleValue ?? 0) / 100)
            snapshot.tiler = min(1, ((stats["Tiler Utilization %"] as? NSNumber)?.doubleValue ?? 0) / 100)
            snapshot.memoryInUse = (stats["In use system memory"] as? NSNumber)?.uint64Value ?? 0
            snapshot.memoryAllocated = (stats["Alloc system memory"] as? NSNumber)?.uint64Value ?? 0
            if let model = IOReg.dataString(IOReg.property(entry, "model")) {
                snapshot.name = model
            }
        }
        return snapshot
    }
}
