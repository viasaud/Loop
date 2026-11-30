import Foundation
import Testing
@testable import BasaltCore

// MARK: - Formatting

@Suite struct FormatTests {
    @Test func memorySizesKeepOnePrecisionPerUnit() {
        #expect(Fmt.bytes(UInt64(0)) == "0 B")
        #expect(Fmt.bytes(UInt64(999)) == "999 B")
        #expect(Fmt.bytes(UInt64(1024)) == "1 KB")
        #expect(Fmt.bytes(UInt64(250) * 1024 * 1024) == "250.0 MB")
        #expect(Fmt.bytes(UInt64(1536) * 1024 * 1024) == "1.50 GB")
        #expect(Fmt.bytes(UInt64(24) * 1024 * 1024 * 1024) == "24.00 GB")
        // Never four digits: the next unit takes over.
        #expect(Fmt.bytes(UInt64(1010) * 1024 * 1024) == "0.99 GB")
    }

    @Test func capacitiesAreShownRound() {
        #expect(Fmt.capacity(UInt64(24) * 1024 * 1024 * 1024) == "24 GB")
        #expect(Fmt.capacity(UInt64(2) * 1024 * 1024 * 1024) == "2 GB")
        #expect(Fmt.capacity(UInt64(1536) * 1024 * 1024) == "1.5 GB")
    }

    @Test func storageSizesUseDecimalUnits() {
        #expect(Fmt.storage(995_000_000_000) == "995 GB")
        #expect(Fmt.storage(1_500_000) == "2 MB")
        #expect(Fmt.storage(2_000_000_000_000) == "2.00 TB")
    }

    @Test func ratesNeverGoNegative() {
        #expect(Fmt.rate(-50) == "0 B/s")
        #expect(Fmt.rate(2048) == "2 KB/s")
        #expect(Fmt.rate(1024 * 1024 * 3.44) == "3.4 MB/s")
        #expect(Fmt.compactRate(500) == "0K")
        #expect(Fmt.compactRate(1024 * 340) == "340K")
        #expect(Fmt.compactRate(1024 * 1024 * 1.25) == "1.2M")
    }

    @Test func compactRatesNeverNeedAFourthDigit() {
        // The menu bar sets aside room for three digits and a unit.
        #expect(Fmt.compactRate(1024 * 999.4) == "999K")
        #expect(Fmt.compactRate(1024 * 999.6) == "1.0M")
        #expect(Fmt.compactRate(1024 * 1023) == "1.0M")
        #expect(Fmt.compactRate(1024 * 1024 * 9.96) == "10M")
        #expect(Fmt.compactRate(1024 * 1024 * 999.7) == "1.0G")
        #expect(Fmt.compactRate(.nan) == "0K")
        for exponent in 0..<50 {
            #expect(Fmt.compactRate(pow(2, Double(exponent)) * 1.37).count <= 4)
        }
    }

    @Test func aFigureIsNeverPrintedWithFourDigits() {
        // 999.96 MB rounds to 1000.0 at one decimal, so the next unit takes over first.
        #expect(Fmt.bytes(999.96 * 1024 * 1024) == "0.98 GB")
        #expect(Fmt.bytes(999.94 * 1024 * 1024) == "999.9 MB")
        #expect(Fmt.rate(999.6 * 1024) == "1.0 MB/s")
        #expect(Fmt.power(9.996) == "10.0 W")
        #expect(Fmt.power(9.994) == "9.99 W")
    }

    @Test func aTotalIsTheSumOfThePartsShownBesideIt() {
        // 2.6 and 5.6 KB/s each round up; their total must read 9, not 8.
        let parts = Fmt.rateParts(2.6 * 1024, 5.6 * 1024)
        #expect(parts.first == "3 KB/s")
        #expect(parts.second == "6 KB/s")
        #expect(parts.total == "9 KB/s")
        // All three share the total's unit.
        let mixed = Fmt.rateParts(1.26 * 1024 * 1024, 300 * 1024)
        #expect(mixed.total == "1.6 MB/s")
        #expect(mixed.first == "1.3 MB/s")
        #expect(mixed.second == "0.3 MB/s")
    }

    @Test func sharesAlwaysAddUp() {
        #expect(Fmt.shares([29.4, 13.6, 7.6, 29.6, 19.8]).reduce(0, +) == 100)
        #expect(Fmt.shares([1, 1, 1]) == [34, 33, 33])
        #expect(Fmt.shares([5, 3, 2], total: 51).reduce(0, +) == 51)
        #expect(Fmt.shares([0, 0]) == [0, 0])
        #expect(Fmt.shares([.nan, 4]) == [0, 100])
    }

    @Test func readingsThatAreNotNumbersDoNotCrash() {
        #expect(Fmt.percent(.nan) == "—")
        #expect(Fmt.percent(.infinity) == "—")
        #expect(Fmt.temperature(.nan) == "—")
        #expect(Fmt.cpu(.infinity) == "—")
        #expect(Fmt.power(.nan) == "—")
        #expect(Fmt.duration(.infinity) == "—")
        #expect(Fmt.whole(.nan) == 0)
        #expect(Fmt.bytes(Double.nan) == "0 B")
    }

    @Test func percentAndCPU() {
        #expect(Fmt.percent(0.126) == "13%")
        #expect(Fmt.percent(1) == "100%")
        #expect(Fmt.cpu(0.01) == "0.0%")
        #expect(Fmt.cpu(12.34) == "12.3%")
        #expect(Fmt.cpu(250.4) == "250%")
    }

    @Test func durations() {
        #expect(Fmt.duration(45) == "45s")
        #expect(Fmt.duration(600) == "10m")
        #expect(Fmt.duration(3 * 3600 + 120) == "3h 2m")
        #expect(Fmt.duration(2 * 86400 + 5 * 3600) == "2d 5h")
        #expect(Fmt.cpuTime(125.5) == "2:05.50")
        #expect(Fmt.cpuTime(3723) == "1:02:03")
    }

    @Test func temperatureAndPower() {
        #expect(Fmt.temperature(40) == "40°C")
        #expect(Fmt.temperature(100, fahrenheit: true) == "212°F")
        #expect(Fmt.power(0) == "0.00 W")
        #expect(Fmt.power(0.25) == "0.25 W")
        #expect(Fmt.power(5.5) == "5.50 W")
        #expect(Fmt.power(31.52) == "31.5 W")
    }
}

// MARK: - History

@Suite struct HistoryTests {
    @Test func ringBufferKeepsNewestInOrder() {
        var buffer = RingBuffer<Int>(capacity: 3)
        #expect(buffer.isEmpty)
        for value in 1...5 { buffer.append(value) }
        #expect(buffer.count == 3)
        #expect(buffer.elements == [3, 4, 5])
        #expect(buffer.last == 5)
        #expect(buffer.suffix(2) == [4, 5])
        #expect(buffer.suffix(10) == [3, 4, 5])
    }

    @Test func ringBufferBeforeItWraps() {
        var buffer = RingBuffer<Int>(capacity: 4)
        buffer.append(7)
        buffer.append(8)
        #expect(buffer.elements == [7, 8])
        #expect(buffer.last == 8)
    }

    @Test func minuteRecordsRoundTrip() {
        let values = (0..<MinuteRecord.fieldCount).map { Float($0) * 1.5 }
        let records = [MinuteRecord(timestamp: 1_800_000_000, values: values), MinuteRecord(timestamp: 1_800_000_060, values: values.reversed())]
        var data = Data()
        for record in records { data.append(record.encoded()) }
        #expect(data.count == MinuteRecord.byteSize * 2)
        #expect(MinuteRecord.decode(data) == records)
    }

    @Test func decodingIgnoresATruncatedTail() {
        let record = MinuteRecord(timestamp: 1_800_000_000, values: [Float](repeating: 1, count: MinuteRecord.fieldCount))
        var data = record.encoded()
        data.append(contentsOf: [1, 2, 3])
        #expect(MinuteRecord.decode(data) == [record])
    }

    @Test func storeAveragesEachMinuteAndPersists() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("basalt-test-\(UUID().uuidString).basalt")
        defer { try? FileManager.default.removeItem(at: url) }
        let start = Date(timeIntervalSince1970: (Date().timeIntervalSince1970 / 60).rounded(.down) * 60 - 600)

        let store = HistoryStore(fileURL: url, retentionDays: 30)
        #expect(store.add(date: start.addingTimeInterval(1), values: [.cpu: 0.2]) == nil)
        #expect(store.add(date: start.addingTimeInterval(30), values: [.cpu: 0.4]) == nil)
        let finished = store.add(date: start.addingTimeInterval(61), values: [.cpu: 0.9])
        #expect(finished != nil)
        #expect(abs((finished?.value(.cpu) ?? 0) - 0.3) < 0.0001)
        store.flush()
        #expect(store.snapshot().count == 2)

        // A fresh store reads back what the first one wrote.
        let reopened = HistoryStore(fileURL: url, retentionDays: 30)
        #expect(reopened.snapshot().count == 2)
        #expect(abs(reopened.snapshot()[1].value(.cpu) - 0.9) < 0.0001)
    }

    @Test func aReadingThatWasMissingStaysMissing() {
        let store = HistoryStore(fileURL: nil, retentionDays: 30)
        let start = Date(timeIntervalSince1970: (Date().timeIntervalSince1970 / 60).rounded(.down) * 60 - 600)
        // Power is reported in only one of the two samples, and GPU in neither.
        store.add(date: start.addingTimeInterval(1), values: [.cpu: 0.2, .power: 12])
        store.add(date: start.addingTimeInterval(30), values: [.cpu: 0.4])
        let record = store.add(date: start.addingTimeInterval(61), values: [.cpu: 0.9])
        #expect(abs((record?.value(.power) ?? 0) - 12) < 0.001)
        #expect(record?.value(.gpu).isNaN == true)

        // A missing minute leaves a gap in the series instead of a zero.
        let series = HistoryStore.series(store.snapshot(), key: .gpu, since: start.addingTimeInterval(-60))
        #expect(series.isEmpty)
    }
}

// MARK: - Filters

@Suite struct QueryTests {
    @Test func comparisonsCanIncludeTheirLimitAndSkipUnknownFigures() {
        var subject = subject()
        subject.cpu = 10
        #expect(!ProcessQuery("cpu>10").matches(subject))
        #expect(ProcessQuery("cpu>=10").matches(subject))
        #expect(ProcessQuery("cpu<=10").matches(subject))
        // A figure macOS keeps to itself is not "low".
        subject.isRestricted = true
        subject.power = 0
        #expect(!ProcessQuery("power<1").matches(subject))
        #expect(!ProcessQuery("disk<1").matches(subject))
        #expect(ProcessQuery("cpu<50").matches(subject))
        // A phrase still being typed is the phrase so far.
        #expect(ProcessQuery("\"google chr").matches(self.subject()))
    }

    @Test func aFilterCanNameOneProcessOrASection() {
        #expect(ProcessQuery("pid:42").targetsMembers)
        #expect(ProcessQuery("port:3000 chrome").targetsMembers)
        #expect(!ProcessQuery("chrome cpu>1").targetsMembers)
        #expect(ProcessQuery("is:background").unrecognised.isEmpty)
        // A pattern is looked for in the file's own name, like a plain word.
        #expect(!ProcessQuery("/applic/").matches(subject()))
        #expect(ProcessQuery("/chr.me/").matches(subject()))
    }

    @Test func wordsThatCannotBeReadAreReported() {
        #expect(ProcessQuery("chrome mem>1gig").unrecognised == ["mem>1gig"])
        #expect(ProcessQuery("cpu>abc").unrecognised == ["cpu>abc"])
        #expect(ProcessQuery("is:asleep").unrecognised == ["is:asleep"])
        #expect(ProcessQuery("pid:abc port:x").unrecognised == ["pid:abc", "port:x"])
        #expect(ProcessQuery("chrome cpu>10 is:suspended").unrecognised.isEmpty)
        // What could be read still filters.
        #expect(!ProcessQuery("chrome mem>1gig").isEmpty)
        #expect(ProcessQuery("mem>1gig").isEmpty)
    }

    private func subject(name: String = "Google Chrome", path: String = "/Applications/Google Chrome.app", cpu: Double = 42,
                         memory: UInt64 = 2 << 30, pids: [pid_t] = [100, 101], users: [String] = ["saud"],
                         suspended: Bool = false, system: Bool = false, ports: [Int] = []) -> QuerySubject {
        QuerySubject(name: name, path: path, cpu: cpu, memory: memory, power: 1.5, network: 4096, disk: 0,
                     pids: pids, users: users, isSuspended: suspended, isSystem: system, isApp: !system, ports: ports)
    }

    @Test func emptyQueryMatchesEverything() {
        #expect(ProcessQuery("").isEmpty)
        #expect(ProcessQuery("   ").matches(subject()))
    }

    @Test func textMatchesNameOrPathIgnoringCase() {
        #expect(ProcessQuery("chrome").matches(subject()))
        // A plain word is not looked for in the folders above the file; a path is.
        #expect(!ProcessQuery("applications").matches(subject()))
        #expect(ProcessQuery("/applications").matches(subject()))
        #expect(ProcessQuery("name:chrome").matches(subject()))
        #expect(ProcessQuery("type:app cpu=10").unrecognised == ["type:app", "cpu=10"])
        // Figures and states are skipped when asking which process a filter is about.
        #expect(ProcessQuery("chrome cpu>999").matches(subject(), identityOnly: true))
        #expect(!ProcessQuery("cpu>999").hasIdentityTerms)
        #expect(!ProcessQuery("safari").matches(subject()))
        #expect(ProcessQuery("\"google chrome\"").matches(subject()))
    }

    @Test func comparisons() {
        #expect(ProcessQuery("cpu>10").matches(subject()))
        #expect(!ProcessQuery("cpu>50").matches(subject()))
        #expect(ProcessQuery("cpu<50").matches(subject()))
        #expect(ProcessQuery("mem>1GB").matches(subject()))
        #expect(!ProcessQuery("memory>4gb").matches(subject()))
        #expect(ProcessQuery("power>1").matches(subject()))
        #expect(!ProcessQuery("power>2w").matches(subject()))
        #expect(ProcessQuery("power>500mw").matches(subject()))
        #expect(ProcessQuery("net>1k").matches(subject()))
    }

    @Test func termsCombineWithAnd() {
        #expect(ProcessQuery("chrome cpu>10 mem>1GB").matches(subject()))
        #expect(!ProcessQuery("chrome cpu>90").matches(subject()))
    }

    @Test func keyedTerms() {
        #expect(ProcessQuery("pid:101").matches(subject()))
        #expect(!ProcessQuery("pid:7").matches(subject()))
        #expect(ProcessQuery("user:SAUD").matches(subject()))
        #expect(!ProcessQuery("user:root").matches(subject()))
        #expect(ProcessQuery("port:3000").matches(subject(ports: [3000, 8080])))
        #expect(!ProcessQuery("port:3000").matches(subject()))
        #expect(ProcessQuery("is:suspended").matches(subject(suspended: true)))
        #expect(!ProcessQuery("is:suspended").matches(subject()))
        #expect(ProcessQuery("not:system").matches(subject()))
        #expect(ProcessQuery("is:app").matches(subject()))
    }

    @Test func regularExpressions() {
        #expect(ProcessQuery("/helper|chrome/").matches(subject()))
        #expect(!ProcessQuery("/^safari$/").matches(subject()))
        // A malformed pattern falls back to plain text rather than matching everything.
        #expect(!ProcessQuery("/[unclosed/").matches(subject()))
    }

    @Test func sizeParsing() {
        #expect(ProcessQuery.parseSize("1GB") == Double(1024 * 1024 * 1024))
        #expect(ProcessQuery.parseSize("500mb") == Double(500 * 1024 * 1024))
        #expect(ProcessQuery.parseSize("1.5g") == 1.5 * 1024 * 1024 * 1024)
        #expect(ProcessQuery.parseSize("200") == Double(200 * 1024 * 1024))
        #expect(ProcessQuery.parseSize("64k") == Double(64 * 1024))
        #expect(ProcessQuery.parseSize("abc") == nil)
        #expect(ProcessQuery.parseSize("5parsecs") == nil)
    }

    @Test func tokenizerKeepsRegexAndQuotesWhole() {
        #expect(ProcessQuery.tokenize("chrome /a b/ \"c d\" cpu>1") == ["chrome", "/a b/", "\"c d\"", "cpu>1"])
    }
}

// MARK: - Parsers

@Suite struct ParserTests {
    @Test func psCPUTimeFormats() {
        #expect(ProcessSampler.parseCPUTime("0:02.11") == 2.11)
        #expect(ProcessSampler.parseCPUTime("45:39.70") == Double(45 * 60) + 39.70)
        #expect(ProcessSampler.parseCPUTime("1:02:03.00") == Double(3723))
        #expect(ProcessSampler.parseCPUTime("2-01:00:00.00") == Double(2 * 86400 + 3600))
        #expect(ProcessSampler.parseCPUTime("garbage") == nil)
    }

    @Test func psRows() {
        let row = ProcessSampler.parsePS(line: "  341     27:22.72  64336")
        #expect(row?.pid == 341)
        #expect(row?.memory == 64336 * 1024)
        #expect(abs((row?.cpuTime ?? 0) - 1642.72) < 0.001)
        #expect(ProcessSampler.parsePS(line: "not a row") == nil)
    }

    @Test func nettopRows() {
        let row = NetTopMonitor.parse(line: "mDNSResponder.487,88799705,45556453,")
        #expect(row?.pid == 487)
        #expect(row?.bytesIn == 88_799_705)
        #expect(row?.bytesOut == 45_556_453)
        // Process names can contain dots and spaces; the pid is always after the last dot.
        #expect(NetTopMonitor.parse(line: "Google Chrome H.1234,10,20,")?.pid == 1234)
        #expect(NetTopMonitor.parse(line: "com.apple.WebKit.555,1,2,")?.pid == 555)
        #expect(NetTopMonitor.parse(line: ",bytes_in,bytes_out,") == nil)
    }

    @Test func batteryHealthFromProfiler() {
        let json = """
        {"SPPowerDataType":[{"_name":"spbattery_information","sppower_battery_health_info":{"sppower_battery_cycle_count":54,"sppower_battery_health":"Good","sppower_battery_health_maximum_capacity":"98%"}}]}
        """
        let parsed = BatterySampler.parseProfiler(Data(json.utf8))
        #expect(parsed.health == 98)
        #expect(parsed.condition == "Good")
        #expect(BatterySampler.parseProfiler(Data("{}".utf8)).health == nil)
    }

    @Test func sensorNames() {
        #expect(SensorSampler.describe("PMU tdie6")?.name == "Chip die 6")
        #expect(SensorSampler.describe("PMU tdie6")?.group == .cpu)
        #expect(SensorSampler.describe("NAND CH0 temp")?.group == .storage)
        #expect(SensorSampler.describe("gas gauge battery")?.name == "Battery")
        // Calibration channels are not real temperatures.
        #expect(SensorSampler.describe("PMU tcal") == nil)
        // Vendor names become something a person can read, and keep their number.
        #expect(SensorSampler.describe("GPU MTR Temp Sensor1")?.name == "Graphics 1")
        #expect(SensorSampler.describe("GPU MTR Temp Sensor1")?.group == .gpu)
        #expect(SensorSampler.describe("SOC MTR Temp Sensor2")?.name == "Chip 2")
        #expect(SensorSampler.plain("Ambient MTR Temp Sensor3") == "Ambient 3")
        #expect(SensorSampler.plain("AIRFLOW") == "Airflow")
        #expect(SensorSampler.plain("sensor") == "Sensor")
    }

    @Test func loopbackAddresses() {
        // 127.0.0.1 and 127.5.6.7, in network byte order as the kernel stores them.
        #expect(ProcKit.isLoopback(ipv4: UInt32(0x0100_007f)))
        #expect(ProcKit.isLoopback(ipv4: UInt32(0x0706_057f)))
        // 0.0.0.0 (every interface) and 192.168.1.20 can be reached from the network.
        #expect(!ProcKit.isLoopback(ipv4: 0))
        #expect(!ProcKit.isLoopback(ipv4: UInt32(0x1401_a8c0)))
        var one = [UInt8](repeating: 0, count: 16)
        one[15] = 1
        #expect(ProcKit.isLoopback(ipv6: one))
        #expect(!ProcKit.isLoopback(ipv6: [UInt8](repeating: 0, count: 16)))
        var mapped = [UInt8](repeating: 0, count: 16)
        mapped[10] = 0xff
        mapped[11] = 0xff
        mapped[12] = 127
        mapped[15] = 1
        #expect(ProcKit.isLoopback(ipv6: mapped))
        #expect(!ProcKit.isLoopback(ipv6: [1, 2, 3]))
    }

    @Test func batteryProfilerOutputThatIsNotWhatWeExpect() {
        #expect(BatterySampler.parseProfiler(Data()).health == nil)
        #expect(BatterySampler.parseProfiler(Data("[1,2,3]".utf8)).condition == nil)
    }

    @Test func versionedBinariesAreNamedAfterTheTool() {
        #expect(ProcKit.displayName(forPath: "/Users/me/.local/share/claude/versions/2.1.332") == "claude")
        #expect(ProcKit.displayName(forPath: "/opt/tool/releases/3.2/bin/1.0") == "tool")
        #expect(ProcKit.displayName(forPath: "/usr/bin/ssh") == "ssh")
        #expect(ProcKit.displayName(forPath: "/Applications/Safari.app/Contents/MacOS/Safari") == "Safari")
        #expect(ProcKit.displayName(forPath: "/7") == "7")
        #expect(ProcKit.displayName(forPath: "/System/Library/Frameworks/QuickLook.framework/com.apple.quicklook.ThumbnailsAgent") == "ThumbnailsAgent")
        #expect(ProcKit.displayName(forPath: "/usr/bin/a.b.c") == "a.b.c")
    }

    @Test func bundleAndSystemPaths() {
        #expect(ProcKit.bundlePath(for: "/Applications/Safari.app/Contents/MacOS/Safari") == "/Applications/Safari.app")
        #expect(ProcKit.bundlePath(for: "/Applications/A.app/Contents/Frameworks/B.app/Contents/MacOS/B") == "/Applications/A.app")
        #expect(ProcKit.bundlePath(for: "/usr/bin/ssh") == nil)
        #expect(ProcKit.isSystemPath("/usr/libexec/logd"))
        #expect(ProcKit.isSystemPath("/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock"))
        #expect(!ProcKit.isSystemPath("/System/Applications/Mail.app/Contents/MacOS/Mail"))
        #expect(!ProcKit.isSystemPath("/Applications/Xcode.app/Contents/MacOS/Xcode"))
        #expect(!ProcKit.isSystemPath("/opt/homebrew/bin/node"))
    }
}

// MARK: - Grouping and insights

func process(pid: pid_t, responsible: pid_t? = nil, name: String, path: String, cpu: Double = 0, memory: UInt64 = 0) -> ProcessSample {
    ProcessSample(
        pid: pid, ppid: 1, responsiblePid: responsible ?? pid, uid: 501, user: "saud", name: name, path: path,
        startTime: Date(timeIntervalSince1970: 1_800_000_000), cpu: cpu, memory: memory, cpuTime: 0,
        diskReadRate: 0, diskWriteRate: 0, diskRead: 0, diskWritten: 0, power: 0, wakeups: 0,
        netInRate: 0, netOutRate: 0, peakMemory: memory, isSuspended: false, isTranslated: false,
        isRestricted: false, isSystem: ProcKit.isSystemPath(path)
    )
}

@Suite struct GroupingTests {
    @Test func helpersRollUpIntoTheResponsibleApp() {
        let groups = ProcessSampler.group([
            process(pid: 10, name: "Safari", path: "/Applications/Safari.app/Contents/MacOS/Safari", cpu: 5, memory: 100),
            process(pid: 11, responsible: 10, name: "com.apple.WebKit.WebContent", path: "/System/Library/Frameworks/WebKit.framework/WebContent", cpu: 20, memory: 300),
            process(pid: 12, responsible: 10, name: "com.apple.WebKit.Networking", path: "/System/Library/Frameworks/WebKit.framework/Networking", cpu: 1, memory: 50),
            process(pid: 20, name: "logd", path: "/usr/libexec/logd", cpu: 2, memory: 10),
        ])
        #expect(groups.count == 2)
        let safari = groups.first { $0.name == "Safari" }
        #expect(safari?.pids.sorted() == [10, 11, 12])
        #expect(safari?.cpu == 26)
        #expect(safari?.memory == 450)
        #expect(safari?.bundlePath == "/Applications/Safari.app")
        #expect(safari?.isSystem == false)
        #expect(groups.first { $0.name == "logd" }?.isSystem == true)
    }

    @Test func copiesOfOneDaemonShareARow() {
        let groups = ProcessSampler.group([
            process(pid: 30, name: "mdworker_shared", path: "/System/Library/mdworker_shared", cpu: 1),
            process(pid: 31, name: "mdworker_shared", path: "/System/Library/mdworker_shared", cpu: 2),
        ])
        #expect(groups.count == 1)
        #expect(groups[0].processCount == 2)
        #expect(groups[0].cpu == 3)
    }
}

@Suite struct InsightTests {
    private func snapshot(at date: Date, apps: [ProcessSample] = [], pressure: MemoryPressure = .normal, cpu: Double = 0.1) -> Snapshot {
        var snapshot = Snapshot()
        snapshot.date = date
        snapshot.cpu.user = cpu
        snapshot.memory.total = 16 << 30
        snapshot.memory.app = 6 << 30
        snapshot.memory.pressure = pressure
        snapshot.processes.processes = apps
        snapshot.processes.apps = ProcessSampler.group(apps)
        return snapshot
    }

    @Test func aQuietMacIsHealthy() {
        let (health, insights) = InsightEngine().evaluate(snapshot(at: Date()))
        #expect(insights.isEmpty)
        #expect(health.score == 100)
        #expect(health.severity == .good)
    }

    @Test func memoryPressureIsReported() {
        let (health, insights) = InsightEngine().evaluate(snapshot(at: Date(), pressure: .critical))
        #expect(insights.first?.id == "memory.pressure")
        #expect(insights.first?.severity == .critical)
        #expect(health.score <= 60)
        #expect(health.severity == .critical)
    }

    @Test func aBusyAppIsOnlyFlaggedOnceItPersists() {
        let engine = InsightEngine()
        let start = Date()
        let hog = [process(pid: 40, name: "Renderer", path: "/Applications/Render.app/Contents/MacOS/Render", cpu: 180, memory: 1 << 30)]
        #expect(engine.evaluate(snapshot(at: start, apps: hog)).insights.isEmpty)
        #expect(engine.evaluate(snapshot(at: start.addingTimeInterval(60), apps: hog)).insights.isEmpty)
        let later = engine.evaluate(snapshot(at: start.addingTimeInterval(125), apps: hog)).insights
        #expect(later.count == 1)
        #expect(later.first?.title == "Render is working hard")

        // One quiet reading does not clear it; ten quiet seconds do, and the clock restarts.
        let calm = [process(pid: 40, name: "Renderer", path: "/Applications/Render.app/Contents/MacOS/Render", cpu: 3, memory: 1 << 30)]
        #expect(engine.evaluate(snapshot(at: start.addingTimeInterval(130), apps: calm)).insights.count == 1)
        #expect(engine.evaluate(snapshot(at: start.addingTimeInterval(141), apps: calm)).insights.isEmpty)
        #expect(engine.evaluate(snapshot(at: start.addingTimeInterval(145), apps: hog)).insights.isEmpty)
    }

    @Test func fastMemoryGrowthIsFlagged() {
        let engine = InsightEngine()
        let start = Date()
        func app(_ memory: UInt64) -> [ProcessSample] {
            [process(pid: 50, name: "Leaky", path: "/Applications/Leaky.app/Contents/MacOS/Leaky", cpu: 1, memory: memory)]
        }
        _ = engine.evaluate(snapshot(at: start, apps: app(1 << 30)))
        _ = engine.evaluate(snapshot(at: start.addingTimeInterval(61), apps: app(UInt64(1.2 * Double(1 << 30)))))
        // A moment of it is not an alert; a minute of it is.
        #expect(engine.evaluate(snapshot(at: start.addingTimeInterval(300), apps: app(3 << 30))).insights.isEmpty)
        let result = engine.evaluate(snapshot(at: start.addingTimeInterval(361), apps: app(3 << 30))).insights
        #expect(result.contains { $0.id.hasPrefix("growth.") })
        // Given back, it clears.
        #expect(engine.evaluate(snapshot(at: start.addingTimeInterval(370), apps: app(1 << 30))).insights.isEmpty)
    }

    @Test func heatHasToLastAndHasToClearProperly() {
        let engine = InsightEngine()
        let start = Date()
        func hot(_ celsius: Double, after seconds: TimeInterval) -> [Insight] {
            var snapshot = snapshot(at: start.addingTimeInterval(seconds))
            snapshot.sensors.temperatures = [TemperatureReading(name: "Chip die 1", group: .cpu, celsius: celsius)]
            return engine.evaluate(snapshot).insights
        }
        // One hot reading is not an alert; half a minute of them is.
        #expect(hot(107, after: 0).isEmpty)
        #expect(hot(107, after: 10).isEmpty)
        #expect(hot(107, after: 31).first?.id == "thermal")
        // Dipping just under the limit does not clear it, so it cannot flap.
        #expect(hot(103, after: 35).first?.id == "thermal")
        #expect(hot(106, after: 40).first?.id == "thermal")
        // Well below, it clears, and has to last again before it returns.
        #expect(hot(80, after: 45).isEmpty)
        #expect(hot(107, after: 50).isEmpty)
    }

    @Test func alertsUseTheChosenTemperatureUnit() {
        let engine = InsightEngine()
        engine.thresholds.hotSeconds = 0
        engine.thresholds.fahrenheit = true
        var snapshot = snapshot(at: Date())
        snapshot.sensors.temperatures = [TemperatureReading(name: "Chip die 1", group: .cpu, celsius: 110)]
        #expect(engine.evaluate(snapshot).insights.first?.detail.contains("230°F") == true)
    }

    @Test func alertTextDoesNotGoStale() {
        // The wording carries no duration, so a logged alert never reads "for 2m" an hour on.
        let engine = InsightEngine()
        let start = Date()
        let hog = [process(pid: 40, name: "Renderer", path: "/Applications/Render.app/Contents/MacOS/Render", cpu: 180, memory: 1 << 30)]
        _ = engine.evaluate(snapshot(at: start, apps: hog))
        let detail = engine.evaluate(snapshot(at: start.addingTimeInterval(3600), apps: hog)).insights.first?.detail
        #expect(detail == "Using 180% of one core.")
    }

    @Test func aGroupIsSuspendedWhenAnyOfItsProcessesIs() {
        var stopped = process(pid: 61, name: "worker", path: "/usr/local/bin/worker")
        stopped.isSuspended = true
        let groups = ProcessSampler.group([process(pid: 60, name: "worker", path: "/usr/local/bin/worker"), stopped])
        #expect(groups.count == 1)
        #expect(groups[0].isSuspended)
    }

    @Test func lowDiskSpaceIsFlagged() {
        var snapshot = snapshot(at: Date())
        snapshot.disk.volumes = [VolumeInfo(path: "/", name: "Macintosh HD", total: 500_000_000_000, available: 20_000_000_000,
                                            isInternal: true, isRemovable: false, isBoot: true, fileSystem: "APFS")]
        let insights = InsightEngine().evaluate(snapshot).insights
        #expect(insights.first?.id == "disk.low")
        #expect(insights.first?.severity == .serious)
    }
}

// MARK: - Live system

/// These read the real machine, so they check shape and sanity rather than exact values. A
/// sandbox that hides other processes cannot run them; set BASALT_SKIP_LIVE_TESTS there.
@Suite(.enabled(if: ProcessInfo.processInfo.environment["BASALT_SKIP_LIVE_TESTS"] == nil))
struct LiveSamplerTests {
    @Test func aSampleLooksLikeAMac() {
        let sampler = Sampler()
        _ = sampler.sample()
        Thread.sleep(forTimeInterval: 0.3)
        let snapshot = sampler.sample()

        #expect(sampler.system.coreCount > 0)
        #expect(snapshot.cpu.cores.count == sampler.system.coreCount)
        #expect(snapshot.cpu.total >= 0 && snapshot.cpu.total <= 1.0001)
        #expect(abs(snapshot.cpu.user + snapshot.cpu.system + snapshot.cpu.idle - 1) < 0.01)

        #expect(snapshot.memory.total == ProcessInfo.processInfo.physicalMemory)
        #expect(snapshot.memory.used > 0 && snapshot.memory.used <= snapshot.memory.total)

        #expect(snapshot.disk.boot?.isBoot == true)
        #expect((snapshot.disk.boot?.total ?? 0) > 0)

        #expect(snapshot.processes.processes.count > 20)
        #expect(snapshot.processes.apps.count <= snapshot.processes.processes.count)
        // Every process belongs to exactly one group.
        #expect(snapshot.processes.apps.reduce(0) { $0 + $1.pids.count } == snapshot.processes.processes.count)
        #expect(snapshot.processes.process(getpid()) != nil)
    }
}

@Suite struct QuerySpacingTests {
    private func subject(cpu: Double = 0, memory: UInt64 = 0, suspended: Bool = false) -> QuerySubject {
        QuerySubject(name: "Thing", path: "/bin/thing", cpu: cpu, memory: memory, power: 0, network: 0, disk: 0,
                     pids: [1], users: ["me"], isSuspended: suspended, isSystem: false, isApp: true, ports: [])
    }

    @Test func spacesAroundAComparisonAreIgnored() {
        let query = ProcessQuery("cpu > 10 mem >= 1 GB")
        #expect(query.unrecognised.isEmpty)
        #expect(query.matches(subject(cpu: 20, memory: 2 << 30)))
        #expect(!query.matches(subject(cpu: 20, memory: 1 << 20)))
        #expect(!query.matches(subject(cpu: 5, memory: 2 << 30)))
    }

    @Test func aNameAfterAFigureIsStillAName() {
        let query = ProcessQuery("cpu>10 thing")
        #expect(query.unrecognised.isEmpty)
        #expect(query.matches(subject(cpu: 20)))
    }

    @Test func theStartOfAStateIsEnough() {
        #expect(ProcessQuery("is:susp").matches(subject(suspended: true)))
        #expect(!ProcessQuery("is:susp").matches(subject()))
        #expect(ProcessQuery("is:s").unrecognised == ["is:s"])
        #expect(ProcessQuery("is: suspended").unrecognised.isEmpty)
    }
}

@Suite struct QueryRateTests {
    @Test func ratesMayBeWrittenAsTheTableShowsThem() {
        for text in ["net > 1 MB/s", "disk>20 KB/s", "net>100KB/s"] {
            #expect(ProcessQuery(text).unrecognised.isEmpty)
            #expect(ProcessQuery.words(text).count == 1)
        }
    }
}
