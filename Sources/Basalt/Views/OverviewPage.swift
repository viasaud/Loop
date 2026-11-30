import BasaltCore
import SwiftUI

struct OverviewPage: View {
    @Environment(Store.self) private var store

    var body: some View {
        PageScroll {
            // The page leads with the answer to "is my Mac all right?", in words, beside a chart
            // of whichever reading is of interest. Then the figures, then who is using them.
            NowCard()
            // Eight readings in one card, every tile the same; order, not size, says which
            // matter most.
            let first = firstRow
            StatGrid(rows: [first, secondRow(avoiding: Set(first.map(\.label)))])
            CardColumns {
                TitledCard(title: "Top apps by CPU", note: "% of one core") {
                    TopAppsList(metric: .cpu, count: 5)
                }
            } trailing: {
                TitledCard(title: "Top apps by memory", note: "of \(Fmt.capacity(store.snapshot.memory.total))") {
                    TopAppsList(metric: .memory, count: 5)
                }
            }
        }
    }

    private var firstRow: [StatCell] {
        let s = store.snapshot
        var cells = [
            StatCell(page: .cpu, label: "CPU", value: Fmt.percent(s.cpu.total), note: s.processes.apps.max { $0.cpu < $1.cpu }.map { "Busiest: \($0.name)" } ?? "No apps yet",
                     trend: store.recent(.cpu), tone: Hue.cpu, minSpan: 0.2),
            StatCell(page: .memory, label: "Memory", value: Fmt.bytes(s.memory.used), note: "\(Fmt.percent(s.memory.usedFraction)) of \(Fmt.capacity(s.memory.total))",
                     trend: store.recent(.memory), tone: Hue.memory, minSpan: 0.1),
        ]
        if s.gpu.available {
            cells.append(StatCell(page: .gpu, label: "GPU", value: Fmt.percent(s.gpu.utilization), note: "\(Fmt.bytes(s.gpu.memoryInUse)) memory in use",
                                  trend: store.recent(.gpu), tone: Hue.gpu, minSpan: 0.2))
        }
        // The same figure, worded the same way, as the sidebar, the Network page and the panel.
        let network = FlowText.network(s.network)
        cells.append(StatCell(page: .network, label: "Network", value: network.total, note: network.note,
                              trend: zip(store.recent(.netDown), store.recent(.netUp)).map { $0 + $1 }, tone: Hue.network, minSpan: 8 * 1024))
        return Array((cells + spares).prefix(4))
    }

    /// Readings that stand in when this Mac lacks one of the usual eight (no battery, say, or no
    /// readable graphics processor), so both rows always hold four cells and their dividers line
    /// up. Each has a trend of its own and opens the page that explains it.
    private var spares: [StatCell] {
        let s = store.snapshot
        return [
            StatCell(page: .apps, label: "Processes", value: Fmt.count(s.processes.processes.count), note: "Running now",
                     trend: store.recentProcessCounts(), tone: Hue.neutral, minSpan: 20),
            StatCell(page: .memory, label: "Swap", value: Fmt.bytes(s.memory.swapUsed),
                     note: s.memory.swapTotal == 0 ? "None set aside" : "Of \(Fmt.capacity(s.memory.swapTotal))",
                     trend: store.recent(.swap), tone: Hue.memory, minSpan: 64 * 1024 * 1024),
            StatCell(page: .memory, label: "Memory pressure", value: s.memory.pressure.label, note: "\(s.memory.availablePercent)% of memory available",
                     trend: store.recent(.memoryPressure), tone: Hue.memory, minSpan: 0.1),
        ]
    }

    private func secondRow(avoiding used: Set<String>) -> [StatCell] {
        let s = store.snapshot
        var cells: [StatCell] = []
        if let boot = s.disk.boot {
            // The line under it plots activity, so activity is the headline; free space is the note.
            cells.append(StatCell(page: .disk, label: "Disk", value: FlowText.total(s.disk.readRate, s.disk.writeRate), note: "\(Fmt.storage(boot.available)) free of \(Fmt.storage(boot.total))",
                                  trend: zip(store.recent(.diskRead), store.recent(.diskWrite)).map { $0 + $1 }, tone: Hue.disk, minSpan: 1024 * 1024))
        }
        if s.battery.present {
            cells.append(StatCell(page: .battery, label: "Battery", value: "\(s.battery.percent)%", note: BatteryText.short(s.battery),
                                  trend: store.recent(.battery), tone: Hue.battery, minSpan: 0.05))
        }
        if let hottest = s.sensors.hottest {
            cells.append(StatCell(page: .sensors, label: "Temperature", value: Fmt.temperature(hottest.celsius, fahrenheit: store.settings.fahrenheit),
                                  note: SensorText.fans(s.sensors), trend: store.recent(.temperature), tone: Hue.sensors, minSpan: 10))
        }
        if let power = s.battery.systemPower {
            // Power draw is charted on the Battery page; a Mac without a battery has it in History.
            cells.append(StatCell(page: .battery, label: "Power", value: Fmt.power(power),
                                  note: s.battery.present ? (s.battery.onAC ? "From the adapter" : "From the battery") : "Whole Mac",
                                  trend: store.recent(.power), tone: Hue.power, minSpan: 10))
        }
        // Whatever the first row did not need.
        return Array((cells + spares.filter { !used.contains($0.label) }).prefix(4))
    }
}

struct StatCell: Identifiable {
    var id: String { label }
    let page: Page
    let label: String
    let value: String
    let note: String
    let trend: [Double]
    let tone: Tone
    let minSpan: Double
}

/// One card of readings in rows of equal tiles, split by hairlines. Each tile opens its page.
struct StatGrid: View {
    let rows: [[StatCell]]

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { index, cells in
                if index > 0 { Rule() }
                HStack(spacing: 0) {
                    ForEach(Array(cells.enumerated()), id: \.element.id) { column, cell in
                        if column > 0 {
                            Rectangle().fill(Shade.line).frame(width: 1)
                        }
                        StatCellView(cell: cell)
                    }
                }
            }
        }
        .cardSurface()
        .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous))
    }
}

private struct StatCellView: View {
    @Environment(Store.self) private var store
    let cell: StatCell
    @State private var hovering = false

    var body: some View {
        Button {
            store.go(to: cell.page)
        } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 4) {
                    Text(cell.label).label()
                    Spacer(minLength: 0)
                    // Says "this opens something" without adding a permanent arrow to every cell.
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8, weight: .semibold))
                        .foregroundStyle(Shade.text3)
                        .opacity(hovering ? 1 : 0)
                        // Leaves with the tint, not ahead of it.
                        .animation(hovering ? nil : Motion.hoverOut, value: hovering)
                }
                Text(cell.value)
                    .font(Typo.tile)
                    .monospacedDigit()
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .padding(.top, 5)
                Text(cell.note)
                    .font(Typo.caption)
                    .foregroundStyle(Shade.text2)
                    .lineLimit(1)
                    .monospacedDigit()
                    .padding(.top, 2)
            }
            .padding(.horizontal, Metrics.cardPadding)
            .padding(.top, 14)
            .padding(.bottom, 40)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(alignment: .bottom) {
                // The trend runs edge to edge along the bottom of the tile.
                Sparkline(values: cell.trend, color: cell.tone, minSpan: cell.minSpan, slots: 60)
                    .frame(height: 34)
            }
            .contentShape(Rectangle())
        }
        // A tint, not a shrink: the cell sits flush against its dividers.
        .buttonStyle(RowButtonStyle(radius: 0))
        .onHover { hovering = $0 }
        .resetsHover { hovering = false }
        .accessibilityLabel("\(cell.label): \(cell.value), \(cell.note)")
        .accessibilityHint("Opens \(store.title(cell.page))")
    }
}

/// The state of the Mac in words, what that verdict rests on, and a chart of any main reading.
private struct NowCard: View {
    @Environment(Store.self) private var store
    /// The least the plot is given; it grows to match the column of words beside it.
    static let chartHeight: CGFloat = 132

    var body: some View {
        let health = store.health
        let s = store.snapshot
        let range = ChartRange.five
        Card(padding: 0) {
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 0) {
                    let warnings = store.insights.filter { $0.severity >= .warning }
                    HStack(spacing: 8) {
                        Circle().fill(health.severity.color).frame(width: 8, height: 8)
                        // With warnings the headline counts them; the list below names each.
                        Text(warnings.isEmpty ? health.headline : (warnings.count == 1 ? "1 thing needs attention" : "\(warnings.count) things need attention"))
                            .font(Typo.headline)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if warnings.isEmpty {
                        Text(lastAlert)
                            .font(Typo.body)
                            .foregroundStyle(Shade.text2)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.top, 5)
                    } else {
                        // Each warning by name; it opens what it is about, and says more on hover.
                        VStack(spacing: 0) {
                            ForEach(warnings.prefix(warnings.count > 2 ? 1 : 2)) { insight in
                                Button {
                                    store.open(alert: insight.id, app: insight.appID)
                                } label: {
                                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                                        Image(systemName: insight.severity.symbol).font(Typo.caption).foregroundStyle(insight.severity.color).frame(width: 6)
                                        VStack(alignment: .leading, spacing: 1) {
                                            Text(insight.title).font(Typo.bodyStrong).lineLimit(1)
                                            Text(insight.detail).font(Typo.caption).foregroundStyle(Shade.text2).lineLimit(2).multilineTextAlignment(.leading)
                                        }
                                        Spacer(minLength: 0)
                                    }
                                    .padding(.vertical, 5)
                                    .padding(.horizontal, 6)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
                                .padding(.horizontal, -6)
                                .accessibilityLabel("\(insight.severity.label): \(insight.title). \(insight.detail)")
                            }
                            if warnings.count > 2 {
                                Button {
                                    store.go(to: .history)
                                } label: {
                                    HStack(spacing: 8) {
                                        Color.clear.frame(width: 6, height: 1)
                                        Text("and \(warnings.count - 1) more, in History").font(Typo.body).foregroundStyle(Shade.text2)
                                        Spacer(minLength: 0)
                                    }
                                    .frame(height: 26)
                                    .padding(.horizontal, 6)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
                                .padding(.horizontal, -6)
                            }
                        }
                        .padding(.top, 4)
                    }
                    // What the verdict rests on, in either state; each opens the page behind it.
                    VStack(spacing: 0) {
                        factor("Memory pressure", s.memory.pressure.label, s.memory.pressure.severity, .memory)
                        Rule()
                        // The same judgement the alerts make, so the dot never disagrees with them.
                        factor("Swap in use", Fmt.bytes(s.memory.swapUsed), store.insights.first { $0.id == "swap" }?.severity ?? .good, .memory)
                        Rule()
                        factor("Thermal state", s.sensors.thermal.label, s.sensors.thermal.severity, .sensors)
                        if let boot = s.disk.boot {
                            Rule()
                            factor("Startup disk", "\(Fmt.storage(boot.available)) free", store.insights.first { $0.id == "disk.low" }?.severity ?? .good, .disk)
                        }
                    }
                    .padding(.top, 12)
                }
                .padding(Metrics.cardPadding)
                .frame(width: 264, alignment: .leading)
                .frame(maxHeight: .infinity, alignment: .top)

                Rectangle().fill(Shade.line).frame(width: 1)

                // What the Mac has been doing: its three percentages on one scale. Network and
                // the rest have their tiles below.
                TimeChart(
                    series: [ChartSeries(id: "cpu", name: "CPU", color: Hue.cpu, points: store.series(.cpu, range: range), filled: false),
                             ChartSeries(id: "memory", name: "Memory", color: Hue.memory, points: store.series(.memory, range: range), filled: false)]
                        + (s.gpu.available ? [ChartSeries(id: "gpu", name: "GPU", color: Hue.gpu, points: store.series(.gpu, range: range), filled: false)] : []),
                    window: range.seconds, end: s.date, scale: .fixed(1),
                    legendValues: [Fmt.percent(s.cpu.total), Fmt.percent(s.memory.usedFraction)] + (s.gpu.available ? [Fmt.percent(s.gpu.utilization)] : []),
                    height: NowCard.chartHeight, fillsHeight: true
                )
                .padding(Metrics.cardPadding)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// The one thing the rows below cannot say: when something last needed attention.
    private var lastAlert: String {
        let day = store.snapshot.date.addingTimeInterval(-86400)
        guard let last = store.events.first(where: { $0.insight.severity >= .warning }), last.date >= day else { return "No alerts in the last 24 hours." }
        return "Last alert: \(last.insight.title), \(Fmt.duration(store.snapshot.date.timeIntervalSince(last.date))) ago."
    }

    /// One thing the verdict depends on, with its state in a word.
    private func factor(_ label: String, _ value: String, _ severity: Severity, _ page: Page) -> some View {
        Button {
            store.go(to: page)
        } label: {
            // The dot leads, so the dots form a column whatever the figures' widths.
            HStack(spacing: 8) {
                Circle().fill(severity.color).frame(width: 6, height: 6)
                Text(label).font(Typo.body).foregroundStyle(Shade.text2)
                Spacer(minLength: 8)
                Text(value).font(Typo.body).monospacedDigit()
            }
            .frame(height: Metrics.rowHeight)
            .padding(.horizontal, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
        .padding(.horizontal, -6)
        .accessibilityLabel("\(label): \(value)")
        .accessibilityHint("Opens \(store.title(page))")
    }
}

enum CPUText {
    /// User and system shares rounded so that they add up to the rounded total shown beside them.
    static func legend(_ cpu: CPUSnapshot) -> [String] {
        let total = Int((cpu.total * 100).rounded())
        let user = min(total, Int((cpu.user * 100).rounded()))
        return ["\(user)%", "\(total - user)%"]
    }
}

enum BatteryText {
    /// The same, short enough for a tile.
    static func short(_ battery: BatterySnapshot) -> String {
        if battery.isCharging { return battery.minutesRemaining.map { "\(Fmt.duration(Double($0) * 60)) to full" } ?? "Charging" }
        return status(battery)
    }

    static func status(_ battery: BatterySnapshot) -> String {
        if battery.isCharging {
            return battery.minutesRemaining.map { "Charging, \(Fmt.duration(Double($0) * 60)) to full" } ?? "Charging"
        }
        if battery.onAC {
            return battery.fullyCharged ? "Fully charged" : "On the power adapter"
        }
        return battery.minutesRemaining.map { "\(Fmt.duration(Double($0) * 60)) remaining" } ?? "On battery"
    }
}

enum SensorText {
    static func fans(_ sensors: SensorSnapshot) -> String {
        guard !sensors.fans.isEmpty else { return "Thermal state \(sensors.thermal.label.lowercased())" }
        let fastest = sensors.fans.map(\.rpm).max() ?? 0
        return fastest < 1 ? "Fans off" : "Fans at \(Fmt.count(Fmt.whole(fastest))) rpm"
    }
}
