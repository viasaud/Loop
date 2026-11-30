import Darwin
import Foundation
import IOKit

final class DiskSampler {
    private var lastRead: UInt64?
    private var lastWrite: UInt64?
    private var firstRead: UInt64 = 0
    private var firstWrite: UInt64 = 0
    private var volumes: [VolumeInfo] = []
    private var volumesRefreshed = Date.distantPast

    func sample(interval: TimeInterval, now: Date) -> DiskSnapshot {
        var snapshot = DiskSnapshot()
        if now.timeIntervalSince(volumesRefreshed) > 20 {
            volumes = Self.readVolumes()
            volumesRefreshed = now
        }
        snapshot.volumes = volumes

        var read: UInt64 = 0
        var write: UInt64 = 0
        IOReg.forEach(matching: "IOBlockStorageDriver") { entry in
            guard let stats = IOReg.property(entry, "Statistics") as? [String: Any] else { return }
            read += (stats["Bytes (Read)"] as? NSNumber)?.uint64Value ?? 0
            write += (stats["Bytes (Write)"] as? NSNumber)?.uint64Value ?? 0
        }
        if let lastRead, let lastWrite, interval > 0 {
            snapshot.readRate = Double(read >= lastRead ? read - lastRead : 0) / interval
            snapshot.writeRate = Double(write >= lastWrite ? write - lastWrite : 0) / interval
        } else {
            firstRead = read
            firstWrite = write
        }
        lastRead = read
        lastWrite = write
        snapshot.totalRead = read >= firstRead ? read - firstRead : 0
        snapshot.totalWritten = write >= firstWrite ? write - firstWrite : 0
        return snapshot
    }

    static func readVolumes() -> [VolumeInfo] {
        let keys: [URLResourceKey] = [
            .volumeNameKey, .volumeTotalCapacityKey, .volumeAvailableCapacityKey,
            .volumeAvailableCapacityForImportantUsageKey, .volumeIsInternalKey,
            .volumeIsRemovableKey, .volumeIsEjectableKey, .volumeLocalizedFormatDescriptionKey,
        ]
        let urls = FileManager.default.mountedVolumeURLs(includingResourceValuesForKeys: keys, options: [.skipHiddenVolumes]) ?? []
        var result: [VolumeInfo] = []
        for url in urls {
            guard let values = try? url.resourceValues(forKeys: Set(keys)),
                  let total = values.volumeTotalCapacity, total > 0
            else { continue }
            let important = values.volumeAvailableCapacityForImportantUsage ?? 0
            let available = important > 0 ? UInt64(important) : UInt64(values.volumeAvailableCapacity ?? 0)
            result.append(VolumeInfo(
                path: url.path,
                name: values.volumeName ?? url.lastPathComponent,
                total: UInt64(total),
                available: min(available, UInt64(total)),
                isInternal: values.volumeIsInternal ?? false,
                isRemovable: (values.volumeIsRemovable ?? false) || (values.volumeIsEjectable ?? false),
                isBoot: url.path == "/",
                fileSystem: values.volumeLocalizedFormatDescription ?? ""
            ))
        }
        return result.sorted { ($0.isBoot ? 0 : 1, $0.name) < ($1.isBoot ? 0 : 1, $1.name) }
    }
}
