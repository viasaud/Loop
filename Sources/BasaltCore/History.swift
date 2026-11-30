import Foundation

/// Fixed-capacity buffer that overwrites its oldest element.
public struct RingBuffer<Element>: Sendable where Element: Sendable {
    private var storage: [Element] = []
    private var head = 0
    public let capacity: Int

    public init(capacity: Int) {
        self.capacity = max(1, capacity)
        storage.reserveCapacity(self.capacity)
    }

    public var count: Int { storage.count }
    public var isEmpty: Bool { storage.isEmpty }

    public mutating func append(_ element: Element) {
        if storage.count < capacity {
            storage.append(element)
        } else {
            storage[head] = element
            head = (head + 1) % capacity
        }
    }

    /// Elements from oldest to newest.
    public var elements: [Element] {
        guard storage.count == capacity, head != 0 else { return storage }
        return Array(storage[head...]) + Array(storage[..<head])
    }

    public var last: Element? {
        guard !storage.isEmpty else { return nil }
        return storage[(head + storage.count - 1) % storage.count]
    }

    /// The newest `n` elements, oldest first, read in place.
    public func suffix(_ n: Int) -> [Element] {
        let take = min(max(0, n), storage.count)
        let first = storage.count == capacity ? head : 0
        return (storage.count - take..<storage.count).map { storage[(first + $0) % storage.count] }
    }
}

/// The metrics Basalt keeps a timeline for.
public enum MetricKey: Int, CaseIterable, Sendable, Codable {
    case cpu, cpuUser, cpuSystem
    case memory, memoryPressure, swap
    case gpu
    case netDown, netUp
    case diskRead, diskWrite
    case temperature
    case power
    case battery
    case fan

    public var title: String {
        switch self {
        case .cpu: return "CPU"
        case .cpuUser: return "User"
        case .cpuSystem: return "System"
        case .memory: return "Memory"
        case .memoryPressure: return "Memory Pressure"
        case .swap: return "Swap"
        case .gpu: return "GPU"
        case .netDown: return "Download"
        case .netUp: return "Upload"
        case .diskRead: return "Read"
        case .diskWrite: return "Write"
        case .temperature: return "Temperature"
        case .power: return "Power"
        case .battery: return "Battery"
        case .fan: return "Fan"
        }
    }
}

public struct TimedValue: Sendable, Equatable {
    public let date: Date
    public let value: Double
    public init(date: Date, value: Double) {
        self.date = date
        self.value = value
    }
}

/// One averaged minute of readings. Stored inline and fixed-size, so a year of history is a single
/// block of memory and stays small on disk.
public struct MinuteRecord: Sendable, Equatable {
    public var timestamp: Double
    /// Room for every metric, with a little to spare. Unused slots hold NaN.
    private var slots: InlineArray<16, Float>

    /// How many readings a record can hold. `MetricKey` must never outgrow it.
    public static let capacity = 16
    public static let fieldCount = MetricKey.allCases.count
    public static let byteSize = byteSize(fieldCount: fieldCount)

    static func byteSize(fieldCount: Int) -> Int {
        MemoryLayout<Double>.size + fieldCount * MemoryLayout<Float>.size
    }

    /// Readings beyond `values.count` are recorded as missing.
    public init(timestamp: Double, values: [Float]) {
        self.timestamp = timestamp
        var slots = InlineArray<16, Float>(repeating: .nan)
        for index in 0..<min(values.count, Self.capacity) { slots[index] = values[index] }
        self.slots = slots
    }

    public var values: [Float] { (0..<Self.fieldCount).map { slots[$0] } }

    /// The minute's average, or NaN when that reading was not available during the minute.
    public func value(_ key: MetricKey) -> Double { Double(slots[key.rawValue]) }

    /// Missing readings compare equal to each other, unlike NaN itself.
    public static func == (lhs: MinuteRecord, rhs: MinuteRecord) -> Bool {
        guard lhs.timestamp == rhs.timestamp else { return false }
        for index in 0..<capacity where lhs.slots[index].bitPattern != rhs.slots[index].bitPattern {
            if !(lhs.slots[index].isNaN && rhs.slots[index].isNaN) { return false }
        }
        return true
    }

    public func encoded() -> Data {
        var data = Data(capacity: Self.byteSize)
        withUnsafeBytes(of: timestamp.bitPattern.littleEndian) { data.append(contentsOf: $0) }
        for index in 0..<Self.fieldCount {
            withUnsafeBytes(of: slots[index].bitPattern.littleEndian) { data.append(contentsOf: $0) }
        }
        return data
    }

    /// Decodes records written with `storedFields` readings each. A file from a build that tracked
    /// fewer metrics reads back with the newer ones missing; extra ones are ignored.
    public static func decode(_ data: Data, storedFields: Int = fieldCount) -> [MinuteRecord] {
        guard storedFields > 0 else { return [] }
        let size = byteSize(fieldCount: storedFields)
        var records: [MinuteRecord] = []
        let count = data.count / size
        records.reserveCapacity(count)
        data.withUnsafeBytes { raw in
            for index in 0..<count {
                let base = index * size
                let timestamp = Double(bitPattern: UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: base, as: UInt64.self)))
                guard timestamp.isFinite, timestamp > 0 else { continue }
                var values = [Float](repeating: .nan, count: fieldCount)
                for field in 0..<min(storedFields, fieldCount) {
                    let offset = base + 8 + field * 4
                    values[field] = Float(bitPattern: UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: offset, as: UInt32.self)))
                }
                records.append(MinuteRecord(timestamp: timestamp, values: values))
            }
        }
        return records
    }
}

/// Averages live samples into one record per minute and persists them.
///
/// The file is a 16-byte header (`BASALT2\n`, then how many readings each record holds) followed by
/// fixed-size records. Only one process writes it: a second copy of Basalt reads the history but
/// leaves the file alone.
public final class HistoryStore: @unchecked Sendable {
    private var records: [MinuteRecord] = []
    private var bucketStart: Double = 0
    private var sums = [Double](repeating: 0, count: MinuteRecord.fieldCount)
    /// How many samples reported each reading this minute. Some, like power, come and go.
    private var counts = [Int](repeating: 0, count: MinuteRecord.fieldCount)
    private var bucketCount = 0
    private let fileURL: URL?
    private var retention: TimeInterval
    private var days: Int
    /// How many days of history this store keeps.
    public var retentionDays: Int { lock.withLock { days } }

    /// Changes how long history is kept, at once. A shorter period drops the older records now.
    public func setRetention(days newDays: Int) {
        lock.lock()
        defer { lock.unlock() }
        days = max(1, newDays)
        retention = TimeInterval(days) * 86400
        let cutoff = Date().timeIntervalSince1970 - retention
        if let first = records.first, first.timestamp < cutoff {
            records.removeAll { $0.timestamp < cutoff }
            rewrite()
        }
    }
    /// False when another copy of Basalt already owns the file, or there is no file.
    public let isWritable: Bool
    private var lockDescriptor: Int32 = -1
    private let lock = NSLock()

    public static let magic = Data("BASALT2\n".utf8)
    /// The first format: no field count, always fifteen readings per record.
    static let legacyMagic = Data("BASALT1\n".utf8)
    static let legacyFieldCount = 15
    static let headerSize = 16

    static func header(fieldCount: Int = MinuteRecord.fieldCount) -> Data {
        var data = magic
        withUnsafeBytes(of: UInt32(fieldCount).littleEndian) { data.append(contentsOf: $0) }
        data.append(contentsOf: [0, 0, 0, 0])
        return data
    }

    /// Reads a history file of either format. Nil when it is not one.
    static func parse(_ data: Data) -> (records: [MinuteRecord], current: Bool)? {
        if data.starts(with: magic), data.count >= headerSize {
            let stored = data.subdata(in: magic.count..<magic.count + 4).withUnsafeBytes { Int(UInt32(littleEndian: $0.loadUnaligned(as: UInt32.self))) }
            guard stored > 0, stored <= 4096 else { return nil }
            // A file that ends part-way through a record (a full disk, a power cut) is not
            // current: it is rewritten whole, so nothing is ever appended after the stray bytes.
            let whole = (data.count - headerSize) % MinuteRecord.byteSize(fieldCount: stored) == 0
            return (MinuteRecord.decode(data.subdata(in: headerSize..<data.count), storedFields: stored), stored == MinuteRecord.fieldCount && whole)
        }
        if data.starts(with: legacyMagic) {
            return (MinuteRecord.decode(data.subdata(in: legacyMagic.count..<data.count), storedFields: legacyFieldCount), false)
        }
        return nil
    }

    /// `readOnly` opens the history without ever writing to it, whoever else has it open.
    public init(fileURL: URL?, retentionDays: Int = 30, readOnly: Bool = false) {
        self.fileURL = fileURL
        retention = TimeInterval(max(1, retentionDays)) * 86400
        days = max(1, retentionDays)
        if let fileURL, !readOnly {
            // An advisory lock on a file beside the history marks the one copy allowed to write it.
            lockDescriptor = open(fileURL.path + ".lock", O_CREAT | O_RDWR, 0o644)
            isWritable = lockDescriptor >= 0 && flock(lockDescriptor, LOCK_EX | LOCK_NB) == 0
        } else {
            isWritable = false
        }
        load()
    }

    deinit {
        if lockDescriptor >= 0 { close(lockDescriptor) }
    }

    public static func defaultURL() -> URL? {
        guard let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
        let directory = base.appendingPathComponent("Basalt", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory.appendingPathComponent("history.basalt")
    }

    private func load() {
        guard let fileURL, let data = try? Data(contentsOf: fileURL), let parsed = Self.parse(data) else { return }
        let cutoff = Date().timeIntervalSince1970 - retention
        records = parsed.records.filter { $0.timestamp >= cutoff }.sorted { $0.timestamp < $1.timestamp }
        // Rewrite when old records were dropped, so the file never grows without bound, and when
        // the file came from an older format, so appending to it stays valid.
        if records.count < parsed.records.count || !parsed.current { rewrite() }
    }

    private func rewrite() {
        guard isWritable, let fileURL else { return }
        var data = Self.header()
        data.reserveCapacity(Self.headerSize + records.count * MinuteRecord.byteSize)
        for record in records { data.append(record.encoded()) }
        try? data.write(to: fileURL, options: .atomic)
    }

    /// Feeds one live sample. Returns the minute record it completed, if any.
    @discardableResult
    public func add(date: Date, values: [MetricKey: Double]) -> MinuteRecord? {
        lock.lock()
        defer { lock.unlock() }
        let minute = (date.timeIntervalSince1970 / 60).rounded(.down) * 60
        // A clock set back must not put an older minute after a newer one: the records are
        // searched in time order.
        if let last = records.last, minute <= last.timestamp { return nil }
        var finished: MinuteRecord?
        if bucketCount > 0, minute != bucketStart {
            finished = flushLocked()
        }
        bucketStart = minute
        for key in MetricKey.allCases {
            guard let value = values[key], value.isFinite else { continue }
            sums[key.rawValue] += value
            counts[key.rawValue] += 1
        }
        bucketCount += 1
        return finished
    }

    private func flushLocked() -> MinuteRecord? {
        guard bucketCount > 0 else { return nil }
        // A reading nobody reported is recorded as missing, never as a zero that would draw a dip.
        let record = MinuteRecord(timestamp: bucketStart, values: zip(sums, counts).map { $1 > 0 ? Float($0 / Double($1)) : .nan })
        sums = [Double](repeating: 0, count: MinuteRecord.fieldCount)
        counts = [Int](repeating: 0, count: MinuteRecord.fieldCount)
        bucketCount = 0
        records.append(record)

        let cutoff = record.timestamp - retention
        if let first = records.first, first.timestamp < cutoff - 86400 {
            records.removeAll { $0.timestamp < cutoff }
            rewrite()
        } else if isWritable, let fileURL {
            if let handle = try? FileHandle(forWritingTo: fileURL), let end = try? handle.seekToEnd(),
               end >= UInt64(Self.headerSize), (Int(end) - Self.headerSize) % MinuteRecord.byteSize == 0 {
                defer { try? handle.close() }
                try? handle.write(contentsOf: record.encoded())
            } else {
                rewrite()
            }
        }
        return record
    }

    public func flush() {
        lock.lock()
        defer { lock.unlock() }
        _ = flushLocked()
    }

    /// Every record kept, oldest first. Taking it is free; the array is copied once, the next time
    /// a minute is added while the caller still holds it (about 70 bytes a record).
    public func snapshot() -> [MinuteRecord] {
        lock.lock()
        defer { lock.unlock() }
        return records
    }

    /// The index of the first record at or after `timestamp`, by binary search: records are in
    /// time order, so a window never needs a pass over the whole history.
    public static func firstIndex(in records: [MinuteRecord], atOrAfter timestamp: Double) -> Int {
        var low = 0
        var high = records.count
        while low < high {
            let middle = (low + high) / 2
            if records[middle].timestamp < timestamp {
                low = middle + 1
            } else {
                high = middle
            }
        }
        return low
    }

    /// One metric over a time window, thinned to about `maxPoints`. Each point is the highest
    /// minute in its stretch of time, at the moment it happened, so a spike is never averaged away
    /// and the tallest point is always the window's peak.
    public static func series(_ records: [MinuteRecord], key: MetricKey, since: Date, maxPoints: Int = 400, keepLowest: Bool = false) -> [TimedValue] {
        let start = since.timeIntervalSince1970
        let first = firstIndex(in: records, atOrAfter: start)
        guard first < records.count else { return [] }
        let span = max(60, records[records.count - 1].timestamp - start)
        // Whole minutes, anchored to the clock, so a point does not change as the window slides.
        let step = max(60, (span / Double(max(1, maxPoints)) / 60).rounded(.up) * 60)
        var result: [TimedValue] = []
        result.reserveCapacity(min(records.count - first, maxPoints + 2))
        var bucket = -Double.infinity
        var best: TimedValue?
        for index in first..<records.count {
            let record = records[index]
            let value = record.value(key)
            // Minutes with no reading leave a gap in the line rather than a point.
            guard value.isFinite else { continue }
            let current = (record.timestamp / step).rounded(.down)
            if current != bucket {
                if let best { result.append(best) }
                best = nil
                bucket = current
            }
            if best == nil || (keepLowest ? value < best!.value : value > best!.value) {
                best = TimedValue(date: Date(timeIntervalSince1970: record.timestamp + 30), value: value)
            }
        }
        if let best { result.append(best) }
        return result
    }

    /// The highest minute of one metric in a window, with when it happened.
    public static func peak(_ records: [MinuteRecord], key: MetricKey, since: Date) -> TimedValue? {
        var best: TimedValue?
        for index in firstIndex(in: records, atOrAfter: since.timeIntervalSince1970)..<records.count {
            let value = records[index].value(key)
            guard value.isFinite, best == nil || value > best!.value else { continue }
            best = TimedValue(date: Date(timeIntervalSince1970: records[index].timestamp + 30), value: value)
        }
        return best
    }
}

public extension Snapshot {
    /// The value of each tracked metric at this instant.
    var metricValues: [MetricKey: Double] {
        var values: [MetricKey: Double] = [
            .cpu: cpu.total,
            .cpuUser: cpu.user,
            .cpuSystem: cpu.system,
            .memory: memory.usedFraction,
            .memoryPressure: Double(100 - memory.availablePercent) / 100,
            .swap: Double(memory.swapUsed),
            .gpu: gpu.utilization,
            .netDown: network.downRate,
            .netUp: network.upRate,
            .diskRead: disk.readRate,
            .diskWrite: disk.writeRate,
        ]
        if let hottest = sensors.hottest { values[.temperature] = hottest.celsius }
        if let power = battery.systemPower { values[.power] = power }
        if battery.present { values[.battery] = Double(battery.percent) / 100 }
        if let fan = sensors.fans.map(\.rpm).max() { values[.fan] = fan }
        return values
    }
}
