import Foundation
import Testing
@testable import BasaltCore

/// The history file: its format, its one writer, and thinning that keeps the peaks.
@Suite struct HistoryFileTests {
    private func temporaryFile() -> URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("basalt-test-\(UUID().uuidString).basalt")
    }

    private func remove(_ url: URL) {
        try? FileManager.default.removeItem(at: url)
        try? FileManager.default.removeItem(atPath: url.path + ".lock")
    }

    @Test func storeDropsRecordsOlderThanRetention() throws {
        let url = temporaryFile()
        defer { remove(url) }
        let values = [Float](repeating: 0.5, count: MinuteRecord.fieldCount)
        var data = HistoryStore.header()
        data.append(MinuteRecord(timestamp: Date().timeIntervalSince1970 - 40 * 86400, values: values).encoded())
        data.append(MinuteRecord(timestamp: Date().timeIntervalSince1970 - 3600, values: values).encoded())
        try data.write(to: url)
        #expect(HistoryStore(fileURL: url, retentionDays: 30).snapshot().count == 1)
        // The file was rewritten without the old record.
        #expect(try Data(contentsOf: url).count == HistoryStore.headerSize + MinuteRecord.byteSize)
    }

    @Test func seriesThinsWithoutLosingThePeak() {
        let now = (Date().timeIntervalSince1970 / 60).rounded(.down) * 60
        var records = (0..<1000).map { index in
            MinuteRecord(timestamp: now - Double(1000 - index) * 60, values: [Float](repeating: 0.2, count: MinuteRecord.fieldCount))
        }
        // One minute far above the rest, in the middle of a long stretch.
        records[517] = MinuteRecord(timestamp: records[517].timestamp, values: [Float](repeating: 0.9, count: MinuteRecord.fieldCount))
        let since = Date(timeIntervalSince1970: now - 1000 * 60)
        let series = HistoryStore.series(records, key: .cpu, since: since, maxPoints: 100)
        #expect(series.count <= 101)
        #expect(series.count >= 90)
        // The spike survives thinning, at the minute it happened, and is what `peak` reports.
        let top = series.max { $0.value < $1.value }
        #expect(abs((top?.value ?? 0) - 0.9) < 0.0001)
        #expect(top?.date == Date(timeIntervalSince1970: records[517].timestamp + 30))
        #expect(HistoryStore.peak(records, key: .cpu, since: since) == top)
        #expect(HistoryStore.series(records, key: .cpu, since: Date(timeIntervalSince1970: now + 60)).isEmpty)
        #expect(HistoryStore.peak(records, key: .cpu, since: Date(timeIntervalSince1970: now + 60)) == nil)
    }

    @Test func aWindowIsFoundWithoutReadingTheWholeHistory() {
        let records = (0..<10).map { MinuteRecord(timestamp: Double($0) * 60 + 600, values: []) }
        #expect(HistoryStore.firstIndex(in: records, atOrAfter: 0) == 0)
        #expect(HistoryStore.firstIndex(in: records, atOrAfter: 600) == 0)
        #expect(HistoryStore.firstIndex(in: records, atOrAfter: 601) == 1)
        #expect(HistoryStore.firstIndex(in: records, atOrAfter: 1140) == 9)
        #expect(HistoryStore.firstIndex(in: records, atOrAfter: 5000) == 10)
        #expect(HistoryStore.firstIndex(in: [], atOrAfter: 5) == 0)
    }

    @Test func aFileFromBeforeAMetricWasAddedStillReads() throws {
        // A file whose records hold three readings each: what an older build, tracking fewer
        // metrics, would have written.
        let url = temporaryFile()
        defer { remove(url) }
        let timestamp = (Date().timeIntervalSince1970 / 60).rounded(.down) * 60 - 600
        var data = HistoryStore.header(fieldCount: 3)
        withUnsafeBytes(of: timestamp.bitPattern.littleEndian) { data.append(contentsOf: $0) }
        for value in [Float(0.25), 0.5, 0.75] {
            withUnsafeBytes(of: value.bitPattern.littleEndian) { data.append(contentsOf: $0) }
        }
        try data.write(to: url)

        let store = HistoryStore(fileURL: url, retentionDays: 30)
        let record = try #require(store.snapshot().first)
        #expect(record.timestamp == timestamp)
        #expect(abs(record.value(.cpu) - 0.25) < 0.0001)
        #expect(abs(record.value(.cpuSystem) - 0.75) < 0.0001)
        // Readings the old file never had are missing, not zero.
        #expect(record.value(.fan).isNaN)

        // The file was brought up to date, so the next record can be appended to it.
        let rewritten = try Data(contentsOf: url)
        #expect(rewritten.count == HistoryStore.headerSize + MinuteRecord.byteSize)
        #expect(HistoryStore.parse(rewritten)?.current == true)
    }

    @Test func theFirstFileFormatIsStillRead() throws {
        let timestamp = (Date().timeIntervalSince1970 / 60).rounded(.down) * 60 - 600
        var data = HistoryStore.legacyMagic
        withUnsafeBytes(of: timestamp.bitPattern.littleEndian) { data.append(contentsOf: $0) }
        for index in 0..<HistoryStore.legacyFieldCount {
            withUnsafeBytes(of: Float(index).bitPattern.littleEndian) { data.append(contentsOf: $0) }
        }
        let parsed = try #require(HistoryStore.parse(data))
        #expect(parsed.current == false)
        #expect(parsed.records.count == 1)
        #expect(parsed.records.first?.value(.memory) == 3)
        #expect(HistoryStore.parse(Data("not a history file".utf8)) == nil)
    }

    @Test func onlyOneStoreWritesAFile() throws {
        let url = temporaryFile()
        defer { remove(url) }
        let start = Date(timeIntervalSince1970: (Date().timeIntervalSince1970 / 60).rounded(.down) * 60 - 600)
        let first = HistoryStore(fileURL: url, retentionDays: 30)
        #expect(first.isWritable)
        first.add(date: start, values: [.cpu: 0.5])
        first.flush()

        // A second copy of Basalt reads the history but leaves the file to the first.
        let second = HistoryStore(fileURL: url, retentionDays: 30)
        #expect(!second.isWritable)
        #expect(second.snapshot().count == 1)
        second.add(date: start.addingTimeInterval(120), values: [.cpu: 0.9])
        second.flush()
        #expect(second.snapshot().count == 2)
        #expect(try Data(contentsOf: url).count == HistoryStore.headerSize + MinuteRecord.byteSize)
        #expect(!HistoryStore(fileURL: nil).isWritable)
    }

    @Test func aTornTailIsRepaired() throws {
        let url = temporaryFile()
        defer { remove(url) }
        let start = Date(timeIntervalSince1970: (Date().timeIntervalSince1970 / 60).rounded(.down) * 60 - 600)
        var data = HistoryStore.header()
        data.append(MinuteRecord(timestamp: start.timeIntervalSince1970, values: [0.5]).encoded())
        // Ten stray bytes, as a write cut short would leave.
        data.append(contentsOf: [UInt8](repeating: 7, count: 10))
        try data.write(to: url)

        let store = HistoryStore(fileURL: url, retentionDays: 30)
        #expect(store.snapshot().count == 1)
        store.add(date: start.addingTimeInterval(120), values: [.cpu: 0.9])
        store.flush()
        // The file is whole records again, and reads back exactly.
        let reread = try #require(HistoryStore.parse(try Data(contentsOf: url)))
        #expect(reread.current)
        #expect(reread.records.count == 2)
        #expect(abs((reread.records.last?.value(.cpu) ?? 0) - 0.9) < 0.0001)
    }

    @Test func everyMetricFitsInARecord() {
        #expect(MetricKey.allCases.count <= MinuteRecord.capacity)
        // Missing readings compare equal, so two records read from the same file are equal.
        #expect(MinuteRecord(timestamp: 60, values: [.nan, 1]) == MinuteRecord(timestamp: 60, values: [.nan, 1]))
        #expect(MinuteRecord(timestamp: 60, values: [0, 1]) != MinuteRecord(timestamp: 60, values: [.nan, 1]))
    }
}
