import BasaltCore
import SwiftUI

/// A coloured dot and a name, for charts and bars that need a key.
private struct LegendDot: View {
    let label: String
    let color: Tone

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 6, height: 6)
            Text(label).label()
        }
    }
}

// MARK: - CPU

struct CPUPage: View {
    @Environment(Store.self) private var store
    private var range: ChartRange { store.ranges[.cpu] ?? .five }

    var body: some View {
        let cpu = store.snapshot.cpu
        PageScroll {
            HeroCard(
                value: Fmt.percent(cpu.total),
                caption: "Across all \(store.system.coreCount) cores",
                range: store.range(for: .cpu, default: .five)
            ) {
                TimeChart(
                    series: [
                        ChartSeries(id: "user", name: "User", color: Hue.cpu, points: store.series(.cpuUser, range: range, stackedWith: [.cpuSystem])),
                        ChartSeries(id: "system", name: "System", color: Hue.cpu.second, points: store.series(.cpuSystem, range: range, stackedWith: [.cpuUser])),
                    ],
                    window: range.seconds, end: store.snapshot.date, stacked: true, legendValues: CPUText.legend(cpu)
                )
            } stats: {
                StatBlock(label: "Peak, \(store.spanLabel(range))", value: store.peak(.cpu, range: range).map { Fmt.percent($0.value) } ?? "—")
                StatBlock(label: "Load, 1 · 5 · 15 min, of \(store.system.coreCount) cores", value: String(format: "%.2f · %.2f · %.2f", cpu.load1, cpu.load5, cpu.load15))
                StatBlock(label: "Busiest core", value: cpu.cores.max { $0.total < $1.total }.map { "\(CoreBars.name(of: $0, among: cpu.cores)), \(Fmt.percent($0.total))" } ?? "—")
                StatBlock(label: "Processes", value: Fmt.count(store.snapshot.processes.processes.count))
            }

            CardColumns {
                TitledCard(title: "Cores", note: store.system.coreSummary) {
                    // At least this tall; it grows to end level with the list beside it.
                    CoreBars(cores: cpu.cores, height: 96)
                }
            } trailing: {
                // Here 100% is one whole core, which is how every process monitor counts.
                TitledCard(title: "Top apps by CPU", note: "% of one core") {
                    TopAppsList(metric: .cpu, count: 5)
                }
            }
        }
    }
}

// MARK: - Memory

enum MemoryHue {
    // One hue in three steps for memory that is truly in use; grey for what can be handed back.
    static let app = Color(hex: 0x8b7bf7)
    static let wired = Color(hex: 0xb1a7fa)
    static let compressed = Color(hex: 0xd5cffc)
    static let cached = Color(hex: 0x666666)
    static let free = Color(hex: 0x2c2c2c)
}

struct MemoryPage: View {
    @Environment(Store.self) private var store
    private var range: ChartRange { store.ranges[.memory] ?? .five }

    var body: some View {
        let memory = store.snapshot.memory
        PageScroll {
            HeroCard(
                value: Fmt.bytes(memory.used),
                caption: "\(Fmt.percent(memory.usedFraction)) in use",
                badge: (memory.pressure.severity, "Pressure \(memory.pressure.label.lowercased())"),
                range: store.range(for: .memory, default: .five)
            ) {
                // Always against the full 100%: how close to the ceiling is the whole point.
                TimeChart(
                    series: [ChartSeries(id: "used", name: "In use", color: Hue.memory, points: store.series(.memory, range: range))],
                    window: range.seconds, end: store.snapshot.date, scale: .fixed(1), reserveLegend: true
                )
            } stats: {
                // What the figure above is made of, in place of a row of figures that repeat it.
                // The three in-use shares add up to the "in use" figure, and all five to 100.
                let inUse = min(100, max(0, Int((memory.usedFraction * 100).rounded())))
                SegmentedBar(
                    segments: [
                        BarSegment(id: "app", label: "Apps", value: Double(memory.app), color: MemoryHue.app),
                        BarSegment(id: "wired", label: "System (wired)", value: Double(memory.wired), color: MemoryHue.wired),
                        BarSegment(id: "compressed", label: "Compressed", value: Double(memory.compressed), color: MemoryHue.compressed),
                        BarSegment(id: "cached", label: "Cached", value: Double(memory.cached), color: MemoryHue.cached),
                        BarSegment(id: "free", label: "Free", value: Double(memory.free), color: MemoryHue.free, outlined: true),
                    ],
                    total: Double(memory.total),
                    shares: Fmt.shares([Double(memory.app), Double(memory.wired), Double(memory.compressed)], total: inUse)
                        + Fmt.shares([Double(memory.cached), Double(memory.free)], total: 100 - inUse),
                    format: { Fmt.bytes($0) }
                )
            }

            CardColumns {
                TitledCard(title: "Top apps by memory", note: "of \(Fmt.capacity(memory.total))") {
                    TopAppsList(metric: .memory, count: 5)
                }
            } trailing: {
                // How much room macOS says it has left: the early sign of running short. The
                // chip above gives the verdict; this is the figure behind it.
                TitledCard(title: "Available to apps") {
                    TimeChart(
                        series: [ChartSeries(id: "available", name: "Available", color: Hue.memory.second,
                                             points: store.series(.memoryPressure, range: range).map { TimedValue(date: $0.date, value: 1 - $0.value) })],
                        window: range.seconds, end: store.snapshot.date, scale: .fixed(1),
                        legendValues: ["\(memory.availablePercent)%"], reserveLegend: true,
                        height: 100, fillsHeight: true
                    )
                    Rule().padding(.top, 0)
                    Fact(label: "Swap in use", value: memory.swapTotal == 0 ? "None" : "\(Fmt.bytes(memory.swapUsed)) of \(Fmt.capacity(memory.swapTotal))")
                }
            }
        }
    }
}

// MARK: - GPU

struct GPUPage: View {
    @Environment(Store.self) private var store
    private var range: ChartRange { store.ranges[.gpu] ?? .five }

    var body: some View {
        let gpu = store.snapshot.gpu
        let total = store.snapshot.memory.total
        // Every reading in the range, for the average; the chart draws a thinned copy.
        let all = store.series(.gpu, range: range, maxPoints: .max)
        PageScroll {
            HeroCard(
                value: Fmt.percent(gpu.utilization),
                caption: "Graphics processor in use",
                range: store.range(for: .gpu, default: .five)
            ) {
                TimeChart(
                    series: [ChartSeries(id: "gpu", name: "GPU", color: Hue.gpu, points: store.series(.gpu, range: range))],
                    window: range.seconds, end: store.snapshot.date, reserveLegend: true
                )
            } stats: {
                StatBlock(label: "Peak, \(store.spanLabel(range))", value: all.map(\.value).max().map { Fmt.percent($0) } ?? "—")
                StatBlock(label: "Average, \(store.spanLabel(range))", value: timeWeighted(all).map { Fmt.percent($0.mean) } ?? "—")
                // The two halves of the work: drawing pixels, and preparing geometry.
                StatBlock(label: "Rendering", value: Fmt.percent(gpu.renderer))
                StatBlock(label: "Geometry", value: Fmt.percent(gpu.tiler))
            }

            CardColumns {
                TitledCard(title: "Graphics memory", note: "Shared with main memory") {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(Fmt.bytes(gpu.memoryInUse)).font(Typo.value).monospacedDigit()
                        Text("in use, of \(Fmt.bytes(gpu.memoryAllocated)) set aside").font(Typo.caption).foregroundStyle(Shade.text2).monospacedDigit()
                    }
                    MeterBar(fraction: gpu.memoryAllocated > 0 ? Double(gpu.memoryInUse) / Double(gpu.memoryAllocated) : 0, color: Hue.gpu, height: 6)
                        .padding(.top, 12)
                        .padding(.bottom, 6)
                    FactList(facts: [
                        ("Set aside, idle", Fmt.bytes(gpu.memoryAllocated > gpu.memoryInUse ? gpu.memoryAllocated - gpu.memoryInUse : 0)),
                    ])
                }
            } trailing: {
                // What the graphics processor is drawing to.
                TitledCard(title: NSScreen.screens.count == 1 ? "Display" : "Displays") {
                    VStack(spacing: 0) {
                        ForEach(Array(NSScreen.screens.enumerated()), id: \.offset) { index, screen in
                            if index > 0 { Rule() }
                            let scale = screen.backingScaleFactor
                            let pixels = "\(Int(screen.frame.width * scale)) × \(Int(screen.frame.height * scale))"
                            let hdr = screen.maximumPotentialExtendedDynamicRangeColorComponentValue > 1
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text(screen.localizedName).font(Typo.body).lineLimit(1)
                                Spacer(minLength: 12)
                                Text("\(pixels) · \(screen.maximumFramesPerSecond) Hz\(hdr ? " · HDR" : "")")
                                    .font(Typo.body)
                                    .monospacedDigit()
                                    .foregroundStyle(Shade.text2)
                                    .lineLimit(1)
                            }
                            .frame(minHeight: Metrics.rowHeight)
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
            }
        }
    }
}

// MARK: - Disk

struct DiskPage: View {
    @Environment(Store.self) private var store
    private var range: ChartRange { store.ranges[.disk] ?? .five }

    var body: some View {
        let disk = store.snapshot.disk
        let parts = FlowText.parts(disk.readRate, disk.writeRate)
        PageScroll {
            HeroCard(
                value: FlowText.total(disk.readRate, disk.writeRate),
                caption: FlowText.isIdle(disk.readRate, disk.writeRate) ? "Under 1 KB/s in total" : "Reads and writes combined",
                range: store.range(for: .disk, default: .five)
            ) {
                // Reads above the line, writes below it.
                TimeChart(
                    series: [
                        ChartSeries(id: "read", name: "Read", color: Hue.disk, points: store.series(.diskRead, range: range)),
                        ChartSeries(id: "write", name: "Write", color: Hue.disk.second, points: store.series(.diskWrite, range: range)),
                    ],
                    window: range.seconds, end: store.snapshot.date, scale: .auto(floor: 256 * 1024), mirrored: true, binary: true,
                    format: { Fmt.rate($0) }, legendValues: [parts.first, parts.second]
                )
            } stats: {
                StatBlock(label: "Peak read, \(store.spanLabel(range))", value: store.peak(.diskRead, range: range).map { Fmt.rate($0.value) } ?? "—")
                StatBlock(label: "Peak write, \(store.spanLabel(range))", value: store.peak(.diskWrite, range: range).map { Fmt.rate($0.value) } ?? "—")
                StatBlock(label: "Read since launch", value: Fmt.bytes(disk.totalRead))
                StatBlock(label: "Written since launch", value: Fmt.bytes(disk.totalWritten))
            }

            CardColumns {
                TitledCard(title: "Storage") {
                    VStack(spacing: 14) {
                        ForEach(disk.volumes) { volume in
                            VStack(alignment: .leading, spacing: 7) {
                                HStack(alignment: .firstTextBaseline, spacing: 8) {
                                    Text(volume.name).font(Typo.row).lineLimit(1)
                                    Spacer(minLength: 8)
                                    Text("\(Fmt.storage(volume.available)) free").font(Typo.value).monospacedDigit()
                                }
                                MeterBar(fraction: volume.usedFraction, color: Hue.disk, height: 6)
                                Text((volume.isBoot ? "Startup disk · " : "") + "\(Fmt.storage(volume.used)) used of \(Fmt.storage(volume.total)) · \(volume.fileSystem)")
                                    .font(Typo.caption)
                                    .foregroundStyle(Shade.text3)
                                    .monospacedDigit()
                            }
                        }
                    }
                }
            } trailing: {
                TitledCard(title: "Top apps by disk activity") {
                    TopAppsList(metric: .disk, count: 5)
                }
            }
        }
    }
}

// MARK: - Network

struct NetworkPage: View {
    @Environment(Store.self) private var store
    private var range: ChartRange { store.ranges[.network] ?? .five }

    var body: some View {
        let network = store.snapshot.network
        let parts = FlowText.parts(network.downRate, network.upRate)
        let idle = FlowText.isIdle(network.downRate, network.upRate)
        PageScroll {
            HeroCard(
                value: network.primaryInterface == nil ? "Offline" : FlowText.total(network.downRate, network.upRate),
                caption: network.primaryInterface == nil ? "No network connection" : (idle ? "Under 1 KB/s in total" : "Download and upload combined"),
                range: store.range(for: .network, default: .five)
            ) {
                // Download above the line, upload below it.
                TimeChart(
                    series: [
                        ChartSeries(id: "down", name: "Download", color: Hue.network, points: store.series(.netDown, range: range)),
                        ChartSeries(id: "up", name: "Upload", color: Hue.network.second, points: store.series(.netUp, range: range)),
                    ],
                    window: range.seconds, end: store.snapshot.date, scale: .auto(floor: 16 * 1024), mirrored: true, binary: true,
                    format: { Fmt.rate($0) }, legendValues: [parts.first, parts.second],
                    emptyText: network.primaryInterface == nil ? "Not connected" : "No readings yet"
                )
            } stats: {
                StatBlock(label: "Peak download, \(store.spanLabel(range))", value: store.peak(.netDown, range: range).map { Fmt.rate($0.value) } ?? "—")
                StatBlock(label: "Peak upload, \(store.spanLabel(range))", value: store.peak(.netUp, range: range).map { Fmt.rate($0.value) } ?? "—")
                StatBlock(label: "Received since launch", value: Fmt.bytes(network.sessionIn))
                StatBlock(label: "Sent since launch", value: Fmt.bytes(network.sessionOut))
            }

            // The same two columns as Disk. Offline, there is no connection to describe.
            if network.primaryInterface == nil {
                TitledCard(title: "Top apps by traffic") {
                    TopAppsList(metric: .network, count: 5)
                }
            } else {
                CardColumns {
                    TitledCard(title: "Connection") {
                        FactList(facts: connectionFacts(network))
                    }
                } trailing: {
                    TitledCard(title: "Top apps by traffic") {
                        TopAppsList(metric: .network, count: 5)
                    }
                }
            }
        }
    }

    private func connectionFacts(_ network: NetworkSnapshot) -> [(String, String)] {
        var facts: [(String, String)] = [("Interface", network.primaryInterface ?? "—")]
        if let ipv4 = network.primary?.ipv4 { facts.append(("IP address", ipv4)) }
        if let router = network.router { facts.append(("Router", router)) }
        // Addresses a person would recognise first.
        let dns = network.dns.sorted { !$0.contains(":") && $1.contains(":") }
        if !dns.isEmpty { facts.append(("DNS", dns.prefix(2).joined(separator: ", "))) }
        return facts
    }
}

// MARK: - Battery and power

struct BatteryPage: View {
    @Environment(Store.self) private var store

    /// Charge moves over hours, so the page looks back hours and days. One range for the page.
    private var chargeRanges: [ChartRange] {
        [.hour, .sixHours, .day, .week].filter { $0 == .hour || store.historyRanges.contains($0) }
    }

    private var chargeRange: ChartRange {
        // The last day once there is a day's worth to show; the last hour until then.
        let recorded = store.minuteRecords.first.map { store.snapshot.date.timeIntervalSince1970 - $0.timestamp } ?? 0
        let chosen = store.ranges[.battery] ?? (recorded > 3600 ? .day : .hour)
        return chargeRanges.contains(chosen) ? chosen : (chargeRanges.last ?? .hour)
    }

    var body: some View {
        let battery = store.snapshot.battery
        PageScroll {
            if battery.present {
                let range = chargeRange
                HeroCard(
                    value: "\(battery.percent)%",
                    caption: BatteryText.status(battery),
                    badge: battery.condition.map { ($0.lowercased().contains("normal") || $0.lowercased().contains("good") ? .good : .warning, "Condition: \($0)") },
                    rangeOptions: chargeRanges,
                    range: Binding(get: { chargeRange }, set: { store.ranges[.battery] = $0 })
                ) {
                    // A line, not a filled area: charge sits flat for hours and should not read as a slab.
                    TimeChart(
                        series: [ChartSeries(id: "charge", name: "Charge", color: Hue.battery, points: store.series(.battery, range: range), filled: false)],
                        window: range.seconds, end: store.snapshot.date, scale: .fixed(1), reserveLegend: true
                    )
                } stats: {
                    StatBlock(label: "Maximum capacity", value: battery.healthPercent.map { "\($0)%" } ?? "—")
                    StatBlock(label: "Charge cycles", value: cycleText(battery))
                    StatBlock(label: "Temperature", value: battery.temperature.map { Fmt.temperature($0, fahrenheit: store.settings.fahrenheit) } ?? "—")
                    // What the battery itself is doing.
                    StatBlock(label: "Battery", value: battery.isCharging ? "Charging, \(Fmt.power(abs(battery.batteryPower)))"
                        : (!battery.onAC ? "Supplying \(Fmt.power(abs(battery.batteryPower)))" : "Not in use"))
                }
                // The same two columns as every other page, on the page's one range.
                CardColumns {
                    TitledCard(title: "Power draw", note: "Whole Mac, last \(range.rawValue)") {
                        Text(battery.systemPower.map { Fmt.power($0) } ?? "—").font(Typo.value).monospacedDigit()
                        powerChart(battery, range: range, height: 120, reserveLegend: false, fills: true)
                            .padding(.top, 10)
                    }
                } trailing: {
                    topApps(battery)
                }
            } else {
                // Without a battery the page is about the one figure there is: what the Mac draws.
                let range = store.powerRange
                let power = store.series(.power, range: range, maxPoints: .max)
                HeroCard(
                    value: battery.systemPower.map { Fmt.power($0) } ?? "—",
                    caption: "From the mains, right now",
                    range: Binding(get: { store.powerRange }, set: { store.powerRange = $0 })
                ) {
                    powerChart(battery, range: range, height: 170, reserveLegend: true, fills: false)
                } stats: {
                    StatBlock(label: "Peak, \(store.spanLabel(range))", value: power.map(\.value).max().map { Fmt.power($0) } ?? "—")
                    StatBlock(label: "Average, \(store.spanLabel(range))", value: timeWeighted(power).map { Fmt.power($0.mean) } ?? "—")
                    StatBlock(label: "Lowest, \(store.spanLabel(range))", value: power.map(\.value).min().map { Fmt.power($0) } ?? "—")
                    StatBlock(label: "Energy, \(store.spanLabel(range))", value: energy(power))
                }
                topApps(battery)
            }
        }
    }

    /// The apps' estimated shares, and a last line for everything that is not an app, so the
    /// list accounts for the whole figure in its title.
    private func topApps(_ battery: BatterySnapshot) -> some View {
        TitledCard(title: "Top apps by power", note: battery.systemPower.map { "Estimated, of \(Fmt.power($0)) in all" }) {
            TopAppsList(metric: .power, count: 5)
            if let whole = battery.systemPower {
                let apps = store.snapshot.processes.apps.reduce(0) { $0 + $1.power }
                if whole - apps > 0.05 {
                    Rule()
                    HStack {
                        Text("Display, chip and system").font(Typo.body).foregroundStyle(Shade.text3)
                        Spacer(minLength: 8)
                        Text("about \(Fmt.power(whole - apps))").font(Typo.body).monospacedDigit().foregroundStyle(Shade.text3)
                    }
                    .frame(height: Metrics.rowHeight)
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    /// Watt-hours under the line, counting only the time there were readings for.
    private func energy(_ points: [TimedValue]) -> String {
        guard let joules = timeWeighted(points)?.area, points.count > 1 else { return "—" }
        return String(format: joules / 3600 < 10 ? "%.2f Wh" : "%.1f Wh", joules / 3600)
    }

    private func powerChart(_ battery: BatterySnapshot, range: ChartRange, height: CGFloat, reserveLegend: Bool, fills: Bool) -> some View {
        TimeChart(
            series: [ChartSeries(id: "power", name: "Whole Mac", color: Hue.power, points: store.series(.power, range: range))],
            window: range.seconds, end: store.snapshot.date, scale: .auto(floor: 10),
            format: { Fmt.power($0) }, reserveLegend: reserveLegend,
            emptyText: store.hasData && battery.systemPower == nil ? "This Mac doesn't report its power draw" : "No readings yet",
            height: height, fillsHeight: fills
        )
    }

    private func cycleText(_ battery: BatterySnapshot) -> String {
        guard let cycles = battery.cycleCount else { return "—" }
        return battery.designCycles.map { "\(Fmt.count(cycles)) of \(Fmt.count($0))" } ?? Fmt.count(cycles)
    }
}

// MARK: - Sensors

struct SensorsPage: View {
    @Environment(Store.self) private var store
    private var range: ChartRange { store.ranges[.sensors] ?? .fifteen }
    @State private var showAllChip = false
    @State private var showAllOther = false

    var body: some View {
        let sensors = store.snapshot.sensors
        let fahrenheit = store.settings.fahrenheit
        let points = store.series(.temperature, range: range)
        let axis = TemperatureAxis.bounds(fahrenheit: fahrenheit, peak: points.map(\.value).max())
        PageScroll {
            if let hottest = sensors.hottest {
                HeroCard(
                    value: Fmt.temperature(hottest.celsius, fahrenheit: fahrenheit),
                    caption: "Hottest sensor: \(hottest.name)",
                    badge: (sensors.thermal.severity, "Thermal state \(sensors.thermal.label.lowercased())"),
                    range: store.range(for: .sensors, default: .fifteen)
                ) {
                    // From room temperature up to just above what was read, so idle movement shows.
                    TimeChart(
                        series: [ChartSeries(id: "temp", name: "Hottest sensor", color: Hue.sensors, points: points, filled: false)],
                        window: range.seconds, end: store.snapshot.date, scale: .fixed(axis.top), baseline: axis.baseline,
                        format: { Fmt.temperature($0, fahrenheit: fahrenheit) }, reserveLegend: true
                    )
                } stats: {
                    // The first four readings this Mac actually has; never a row of dashes.
                    ForEach(Array(stats(sensors, fahrenheit).prefix(4).enumerated()), id: \.offset) { _, stat in
                        StatBlock(label: stat.0, value: stat.1)
                    }
                }
            } else {
                // No temperatures to chart: the same lead card, about the one thing macOS does report.
                HeroCard(
                    value: sensors.thermal.label,
                    caption: "Thermal state. This Mac doesn't share temperature readings.",
                    badge: nil, showsStats: false, rangeOptions: [],
                    range: store.range(for: .sensors, default: .fifteen)
                ) {
                    EmptyView()
                } stats: {
                    EmptyView()
                }
            }

            if !sensors.temperatures.isEmpty, !sensors.fans.isEmpty {
                CardColumns {
                    temperaturesCard(sensors, fahrenheit, axis: axis)
                } trailing: {
                    fansCard(sensors)
                }
            } else if !sensors.temperatures.isEmpty {
                temperaturesCard(sensors, fahrenheit, axis: axis)
            } else if !sensors.fans.isEmpty {
                fansCard(sensors)
            }
        }
    }

    private func stats(_ sensors: SensorSnapshot, _ fahrenheit: Bool) -> [(String, String)] {
        var stats: [(String, String)] = []
        if let peak = store.peak(.temperature, range: range) { stats.append(("Peak, \(store.spanLabel(range))", Fmt.temperature(peak.value, fahrenheit: fahrenheit))) }
        if let average = sensors.cpuAverage { stats.append(("Chip average", Fmt.temperature(average, fahrenheit: fahrenheit))) }
        // The list below has the rest; these fill the row only where a reading above is missing.
        for (label, group) in [("Graphics", SensorGroup.gpu), ("SSD", .storage), ("Battery", .battery)] {
            if let value = sensors.temperatures.filter({ $0.group == group }).map(\.celsius).max() { stats.append((label, Fmt.temperature(value, fahrenheit: fahrenheit))) }
        }
        // Always four across, like every other page: these are true of any Mac with a sensor.
        if let coolest = sensors.temperatures.map(\.celsius).min() { stats.append(("Coolest sensor", Fmt.temperature(coolest, fahrenheit: fahrenheit))) }
        stats.append(("Sensors", Fmt.count(sensors.temperatures.count)))
        stats.append(("Thermal state", sensors.thermal.label))
        return stats
    }

    /// Everything the Mac reports, in one list with one pattern: a name, a figure, and for a
    /// group of sensors a way to see each of them.
    private func fansCard(_ sensors: SensorSnapshot) -> some View {
        TitledCard(title: "Fans") {
            VStack(spacing: 0) {
                ForEach(Array(sensors.fans.enumerated()), id: \.element.id) { index, fan in
                    if index > 0 { Rule() }
                    HStack(spacing: 10) {
                        Text("Fan \(fan.id + 1)").font(Typo.body).foregroundStyle(Shade.text2)
                        Spacer(minLength: 12)
                        // The meter keeps its place whether the fan is turning or not.
                        // A fan that is off has no speed to measure.
                        MeterBar(fraction: max(0.03, fan.fraction), color: Hue.sensors, height: 3).frame(width: 72).opacity(fan.rpm < 1 ? 0 : 1)
                        Text(fan.rpm < 1 ? "Off" : "\(Fmt.count(Fmt.whole(fan.rpm))) rpm")
                            .font(Typo.body)
                            .monospacedDigit()
                            .frame(width: 70, alignment: .trailing)
                    }
                    .frame(minHeight: Metrics.rowHeight)
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    private func temperaturesCard(_ sensors: SensorSnapshot, _ fahrenheit: Bool, axis: (baseline: Double, top: Double)) -> some View {
        let chip = sensors.temperatures.filter { $0.group == .cpu }
        let others = sensors.temperatures.filter { $0.group == .other }
        let singles = sensors.temperatures.filter { $0.group == .gpu || $0.group == .storage || $0.group == .battery }
        func span(_ readings: [TemperatureReading]) -> String {
            let low = readings.map(\.celsius).min() ?? 0, high = readings.map(\.celsius).max() ?? 0
            return Fmt.temperature(low, fahrenheit: fahrenheit) == Fmt.temperature(high, fahrenheit: fahrenheit) ? Fmt.temperature(high, fahrenheit: fahrenheit)
                : "\(Fmt.temperature(low, fahrenheit: fahrenheit)) to \(Fmt.temperature(high, fahrenheit: fahrenheit))"
        }
        return TitledCard(title: "Temperatures") {
            VStack(spacing: 0) {
                if !chip.isEmpty {
                    group("Chip", chip, span(chip), expanded: $showAllChip, fahrenheit, axis)
                }
                ForEach(Array(singles.enumerated()), id: \.element.id) { index, reading in
                    if index > 0 || !chip.isEmpty { Rule() }
                    Fact(label: reading.name, value: Fmt.temperature(reading.celsius, fahrenheit: fahrenheit))
                        .help(reading.rawName)
                }
                if !others.isEmpty {
                    if !chip.isEmpty || !singles.isEmpty { Rule() }
                    group("Other", others, span(others), expanded: $showAllOther, fahrenheit, axis)
                }
            }
        }
    }

    /// A row that stands for several sensors: their range, and a click to list each one.
    @ViewBuilder
    private func group(_ name: String, _ readings: [TemperatureReading], _ summary: String, expanded: Binding<Bool>, _ fahrenheit: Bool, _ axis: (baseline: Double, top: Double)) -> some View {
        Button {
            expanded.wrappedValue.toggle()
        } label: {
            HStack(spacing: 8) {
                Text(readings.count == 1 ? name : "\(name) · \(readings.count) sensors").font(Typo.body).foregroundStyle(Shade.text2)
                Spacer(minLength: 12)
                Text(summary).font(Typo.body).monospacedDigit()
                if readings.count > 1 {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8, weight: .bold))
                        .foregroundStyle(Shade.text3)
                        .rotationEffect(.degrees(expanded.wrappedValue ? 90 : 0))
                        .animation(Motion.isKeyboardDriven ? nil : .spring(duration: 0.25, bounce: 0), value: expanded.wrappedValue)
                }
            }
            .frame(minHeight: Metrics.rowHeight)
            .padding(.horizontal, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
        .padding(.horizontal, -6)
        .disabled(readings.count < 2)
        .accessibilityValue(readings.count > 1 ? (expanded.wrappedValue ? "Expanded" : "Collapsed") : "")
        if expanded.wrappedValue, readings.count > 1 {
            grid(readings, fahrenheit, axis).padding(.bottom, 6)
        }
    }

    private func grid(_ readings: [TemperatureReading], _ fahrenheit: Bool, _ axis: (baseline: Double, top: Double)) -> some View {
        // Each meter is on the same scale as the chart above, so two degrees look like two degrees.
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 240), spacing: 36)], spacing: 0) {
            ForEach(readings) { reading in
                HStack(spacing: 10) {
                    Text(reading.name)
                        .font(Typo.body)
                        .foregroundStyle(Shade.text2)
                        .lineLimit(1)
                        .frame(minWidth: 96, maxWidth: .infinity, alignment: .leading)
                        // The hardware's own name for the sensor, for anyone looking it up.
                        .help(reading.rawName.isEmpty ? reading.name : reading.rawName)
                    MeterBar(fraction: (reading.celsius - axis.baseline) / max(1, axis.top - axis.baseline), color: Hue.sensors, height: 3)
                        .frame(width: 72)
                    Text(Fmt.temperature(reading.celsius, fahrenheit: fahrenheit))
                        .font(Typo.body)
                        .monospacedDigit()
                        .frame(width: 44, alignment: .trailing)
                }
                .frame(height: 26)
            }
        }
    }
}
