import AppKit
import BasaltCore
import SwiftUI

/// Finder icons, fetched once per bundle.
@MainActor
enum IconCache {
    private static var cache: [String: NSImage?] = [:]

    /// The bundle's own icon, or nil when it has none and Finder would show a blank placeholder.
    static func icon(bundlePath: String) -> NSImage? {
        if let cached = cache[bundlePath] { return cached }
        var image: NSImage?
        if let info = Bundle(path: bundlePath)?.infoDictionary,
           info["CFBundleIconFile"] != nil || info["CFBundleIconName"] != nil || info["CFBundleIcons"] != nil {
            let found = NSWorkspace.shared.icon(forFile: bundlePath)
            found.size = NSSize(width: 32, height: 32)
            image = found
        }
        cache[bundlePath] = image
        return image
    }
}

struct AppIcon: View {
    let bundlePath: String?
    var size: CGFloat = 18

    var body: some View {
        if let bundlePath, let image = IconCache.icon(bundlePath: bundlePath) {
            Image(nsImage: image)
                .resizable()
                .interpolation(.high)
                .frame(width: size, height: size)
                .accessibilityHidden(true)
        } else {
            // Background services and icon-less helpers get a quiet glyph, never a blank square.
            RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                .fill(Shade.raised)
                .strokeBorder(Shade.line, lineWidth: 1)
                .frame(width: size * 0.9, height: size * 0.9)
                .overlay {
                    Image(systemName: "gearshape.fill")
                        .font(.system(size: size * 0.44))
                        .foregroundStyle(Shade.text3)
                }
                .frame(width: size, height: size)
                .accessibilityHidden(true)
        }
    }
}

/// A label and value pair for the detail lists on each page.
struct Fact: View {
    let label: String
    let value: String

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            Text(label)
                .font(Typo.body)
                .foregroundStyle(Shade.text2)
            Spacer(minLength: 12)
            Text(value)
                .font(Typo.body)
                .monospacedDigit()
                .multilineTextAlignment(.trailing)
                .lineLimit(2)
                .textSelection(.enabled)
        }
        .frame(minHeight: Metrics.rowHeight)
    }
}

struct FactList: View {
    let facts: [(String, String)]

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(facts.enumerated()), id: \.offset) { index, fact in
                if index > 0 { Rule() }
                Fact(label: fact.0, value: fact.1)
            }
        }
    }
}

/// A supporting figure with its label above. The one style for every such figure in the app.
struct StatBlock: View {
    let label: String
    let value: String
    var hue: Tone?

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                if let hue {
                    Circle().fill(hue).frame(width: 6, height: 6)
                }
                Text(label).label().lineLimit(1)
            }
            Text(value)
                .font(Typo.value)
                .monospacedDigit()
                .lineLimit(1)
                .minimumScaleFactor(0.7)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

struct RangePicker: View {
    @Binding var range: ChartRange
    var options: [ChartRange] = ChartRange.live

    var body: some View {
        SegmentPicker(options: options.map { ($0, $0.rawValue) }, selection: $range)
    }
}

enum AppMetric: String, CaseIterable, Identifiable {
    case cpu, memory, power, disk, network
    var id: String { rawValue }

    var label: String {
        switch self {
        case .cpu: return "CPU"
        case .memory: return "memory"
        case .power: return "power"
        case .disk: return "disk activity"
        case .network: return "traffic"
        }
    }

    var hue: Tone {
        switch self {
        case .cpu: return Hue.cpu
        case .memory: return Hue.memory
        case .power: return Hue.power
        case .disk: return Hue.disk
        case .network: return Hue.network
        }
    }

    /// The smallest value worth listing: anything below it would display as zero.
    var floor: Double {
        switch self {
        case .cpu: return 0.05
        case .memory: return 1
        case .power: return 0.005
        case .disk, .network: return 1024
        }
    }

    var emptyText: String {
        switch self {
        case .cpu: return "No app is using the CPU right now."
        case .memory: return "No memory figures yet."
        case .power: return "No app is drawing measurable power right now."
        case .disk: return "No app is reading or writing more than 1 KB/s."
        case .network: return "No app is moving more than 1 KB/s."
        }
    }

    func value(_ app: AppGroup) -> Double {
        switch self {
        case .cpu: return app.cpu
        case .memory: return Double(app.memory)
        case .power: return app.power
        case .disk: return app.diskRate
        case .network: return app.netRate
        }
    }

    func text(_ app: AppGroup) -> String {
        switch self {
        case .cpu: return Fmt.cpu(app.cpu)
        case .memory: return Fmt.bytes(app.memory)
        case .power: return Fmt.power(app.power)
        case .disk: return Fmt.rate(app.diskRate)
        case .network: return Fmt.rate(app.netRate)
        }
    }

}

/// The apps using the most of one thing: a compact table with a bar in each row.
struct TopAppsList: View {
    @Environment(Store.self) private var store
    let metric: AppMetric
    var count = 6
    /// Where a click leads. The window opens first when the list is shown in the menu bar panel.
    var opensWindow = false
    var meterWidth: CGFloat = 72
    /// The ranking as it was when the pointer came over the list. While it stays, the rows keep
    /// their places (their figures still update), so a click lands on the app it was aimed at.
    @State private var heldOrder: [String]?

    private var apps: [AppGroup] {
        // Ranked by the figure as it is shown, then by name, so rows that read the same do not
        // trade places on digits nobody can see.
        let shown = store.snapshot.processes.apps.filter { metric.value($0) >= metric.floor }
        let sorted = shown.sorted { first, second in
            let firstText = metric.text(first), secondText = metric.text(second)
            if firstText != secondText { return metric.value(first) > metric.value(second) }
            let order = first.name.localizedStandardCompare(second.name)
            return order == .orderedSame ? first.id < second.id : order == .orderedAscending
        }
        let ranked = Array(sorted.prefix(count))
        guard let heldOrder else { return ranked }
        let byID = Dictionary(store.snapshot.processes.apps.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let held = heldOrder.compactMap { byID[$0] }
        return held.isEmpty ? ranked : held
    }

    /// What a full bar stands for: a share of the whole wherever the whole is known, so one
    /// app alone in a list is not drawn as if it had maxed something out.
    private func scale(top: Double) -> Double {
        let s = store.snapshot
        switch metric {
        case .cpu: return max(50, top)
        case .memory: return max(top, Double(s.memory.total) * 0.15)
        // Per-app power is a small estimate beside the whole Mac's draw, so the bars compare
        // the apps with each other.
        case .power: return max(top, 0.02)
        case .disk: return max(top, s.disk.readRate + s.disk.writeRate, 64 * 1024)
        case .network: return max(top, s.network.downRate + s.network.upRate, 16 * 1024)
        }
    }

    var body: some View {
        let apps = apps
        // The longest bar is the largest figure on show, whatever order the rows are held in.
        let full = scale(top: apps.map(metric.value).max() ?? 0)
        VStack(spacing: 0) {
            if apps.isEmpty {
                Text(store.hasData && (metric != .network || store.perAppNetworkReady) ? metric.emptyText : "Measuring…")
                    .font(Typo.body)
                    .foregroundStyle(Shade.text2)
                    .frame(maxWidth: .infinity, minHeight: Metrics.rowHeight, alignment: .leading)
            }
            ForEach(Array(apps.enumerated()), id: \.element.id) { index, app in
                if index > 0 { Rule() }
                Button {
                    store.reveal(app: app.id, animated: !opensWindow)
                    if opensWindow { NSApp.sendAction(#selector(AppDelegate.showMainWindow(_:)), to: nil, from: nil) }
                } label: {
                    HStack(spacing: 9) {
                        AppIcon(bundlePath: app.bundlePath)
                        Text(app.name)
                            .font(Typo.row)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .help(app.name)
                        MeterBar(fraction: metric.value(app) / full, color: metric.hue, height: 3)
                            .frame(width: meterWidth)
                        Text(metric.text(app))
                            .font(Typo.body)
                            .monospacedDigit()
                            .frame(width: 70, alignment: .trailing)
                    }
                    .frame(height: Metrics.rowHeight)
                    // The tint bleeds past the text so the columns stay aligned with the card's title.
                    .padding(.horizontal, 6)
                    .contentShape(Rectangle())
                }
                .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
                .padding(.horizontal, -6)
                .accessibilityLabel("\(app.name), \(metric.text(app))")
                .accessibilityHint("Shows it in Apps")
            }
        }
        .onHover { inside in heldOrder = inside ? apps.map(\.id) : nil }
        .onChange(of: metric) { _, _ in heldOrder = nil }
        .resetsHover { heldOrder = nil }
    }
}

/// Shown while the first two samples arrive.
struct MeasuringView: View {
    var body: some View {
        VStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text("Taking the first readings…")
                .font(Typo.body)
                .foregroundStyle(Shade.text2)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The title block at the top of every page.
struct PageHeader<Trailing: View>: View {
    let title: String
    let subtitle: String
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(alignment: .bottom, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(Typo.title)
                Text(subtitle)
                    .font(Typo.body)
                    .foregroundStyle(Shade.text2)
                    .lineLimit(1)
                    .monospacedDigit()
            }
            Spacer(minLength: 12)
            trailing
        }
        .padding(.bottom, 6)
        // Above the cards that follow, so a tooltip opening downward from a header control is
        // never cut off by the first card.
        .zIndex(1)
    }
}

/// What sits under each page title: what the page is about, never a figure the page shows below.
@MainActor
enum PageSubtitle {
    static func text(_ store: Store) -> String {
        let s = store.snapshot
        switch store.page {
        case .overview:
            return "\(store.system.modelName) · \(store.system.osVersion) · up \(Fmt.duration(s.date.timeIntervalSince(store.system.bootTime)))"
        case .apps:
            let apps = s.processes.apps.filter { $0.bundlePath != nil && !$0.isSystem }.count
            return "\(apps) apps · \(Fmt.count(s.processes.processes.count)) processes"
        case .cpu:
            return store.system.chip
        case .memory:
            return "\(Fmt.capacity(s.memory.total)) installed"
        case .gpu:
            return s.gpu.name.isEmpty ? "Graphics processor" : s.gpu.name
        case .disk:
            guard let boot = s.disk.boot else { return "No startup disk found" }
            return "\(boot.name) · \(boot.fileSystem) · \(Fmt.storage(boot.total))"
        case .network:
            guard s.network.primaryInterface != nil else { return "Not connected" }
            return [s.network.primaryKind ?? s.network.primaryInterface, s.network.primary?.ipv4, s.network.vpnActive ? "VPN on" : nil].compactMap { $0 }.joined(separator: " · ")
        case .battery:
            return s.battery.present ? (s.battery.onAC ? (s.battery.adapterWatts.map { "On a \($0) W adapter" } ?? "On the adapter") : "On battery") : "Whole Mac"
        case .sensors:
            let fans = s.sensors.fans.count
            let count = s.sensors.temperatures.count
            let sensors = count == 0 ? "No temperature sensors" : "\(count) temperature sensor\(count == 1 ? "" : "s")"
            return sensors + (fans > 0 ? " · \(fans) fan\(fans == 1 ? "" : "s")" : "")
        case .developer:
            let d = store.snapshot.developer
            let exposed = d.ports.filter { !$0.isLocalOnly && !$0.isSystem }.count
            let agents = d.agents.count == 1 ? "1 agent session" : "\(d.agents.count) agent sessions"
            let ports = d.ports.count == 1 ? "1 listening port" : "\(d.ports.count) listening ports"
            return "\(agents) · \(ports), " + (exposed == 0 ? "none of yours reachable from your network" : "\(exposed) of yours reachable from your network")
        case .history:
            let days = store.historyRetentionDays
            let kept = days >= 365 ? "a year" : "\(days) days"
            // While there is less recorded than a range could show, when recording began.
            if let first = store.minuteRecords.first, store.snapshot.date.timeIntervalSince1970 - first.timestamp < Double(days) * 86400 - 3600 {
                let date = Date(timeIntervalSince1970: first.timestamp)
                let time = date.formatted(.dateTime.hour().minute())
                let calendar = Calendar.current
                let when = calendar.isDateInToday(date) ? time : (calendar.isDateInYesterday(date) ? "yesterday \(time)" : date.formatted(.dateTime.day().month(.abbreviated)))
                return "Recording since \(when) · one reading a minute, kept for \(kept)"
            }
            return "One reading a minute, kept on this Mac for \(kept)"
        case .settings:
            return "Basalt \(CLI.version) · nothing leaves this Mac"
        }
    }
}

extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
}

/// The scrolling body shared by every page, with its title block.
struct PageScroll<Accessory: View, Content: View>: View {
    @Environment(Store.self) private var store
    @ViewBuilder var accessory: Accessory
    @ViewBuilder var content: Content

    var body: some View {
        ScrollView {
            VStack(spacing: Metrics.gap) {
                PageHeader(title: store.title(store.page), subtitle: PageSubtitle.text(store)) { accessory }
                content
            }
            .padding(.horizontal, Metrics.pageMargin)
            .padding(.top, 26)
            .padding(.bottom, Metrics.pageMargin)
            // Every page keeps the same leading edge, however wide the window.
            .frame(maxWidth: 1180, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        // Pages always open at their first card.
        .defaultScrollAnchor(.top)
    }
}

extension PageScroll where Accessory == EmptyView {
    init(@ViewBuilder content: () -> Content) {
        self.init(accessory: { EmptyView() }, content: content)
    }
}

/// A filter field.
struct SearchField: View {
    @Binding var text: String
    let prompt: String
    /// Called for Return or the down arrow: the results are where the keyboard goes next.
    /// Set when something asks for the field to take the keyboard; cleared once it has.
    var focusPending: Binding<Bool> = .constant(false)
    var onCommit: () -> Void = {}
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass")
                .font(Typo.caption)
                .foregroundStyle(Shade.text3)
            TextField("", text: $text, prompt: Text(prompt).foregroundStyle(Shade.text3))
                .textFieldStyle(.plain)
                .font(Typo.body)
                .focused($focused)
                .accessibilityLabel(prompt)
                .onSubmit(onCommit)
                .onKeyPress(.downArrow) { onCommit(); return .handled }
                // Escape clears the filter, as in any search field; with nothing to clear it is
                // left for whatever else on the page wants it.
                .onKeyPress(.escape) {
                    guard !text.isEmpty else { return .ignored }
                    text = ""
                    return .handled
                }
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").hoverInk(Shade.text3)
                        .frame(width: 20, height: 20)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.pressable)
                .accessibilityLabel("Clear filter")
            }
        }
        .padding(.horizontal, 9)
        .frame(height: Metrics.controlHeight)
        .background(RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous).fill(Shade.raised).strokeBorder(focused ? Shade.text2 : Shade.line, lineWidth: 1))
        // Edit › Find (⌘F) sends the keyboard here, including when the page is only now appearing.
        .onChange(of: focusPending.wrappedValue, initial: true) { _, pending in
            guard pending else { return }
            focusPending.wrappedValue = false
            DispatchQueue.main.async { focused = true }
        }
    }
}

/// The lead card of a hardware page: the headline figure, the chart of that same figure, and
/// the supporting numbers.
struct HeroCard<Chart: View, Stats: View>: View {
    let value: String
    var caption: String?
    var badge: (Severity, String)?
    /// False when there is nothing to put in the row of figures under the chart.
    var showsStats = true
    var rangeOptions: [ChartRange] = ChartRange.live
    @Binding var range: ChartRange
    @ViewBuilder var chart: Chart
    @ViewBuilder var stats: Stats

    var body: some View {
        Card(padding: 0) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(alignment: .top, spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Text(value)
                                .font(Typo.hero)
                                .monospacedDigit()
                            if let badge {
                                Chip(text: badge.1, dot: badge.0.color)
                            }
                        }
                        if let caption {
                            Text(caption)
                                .font(Typo.body)
                                .foregroundStyle(Shade.text2)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 12)
                    if !rangeOptions.isEmpty { RangePicker(range: $range, options: rangeOptions) }
                }
                chart
            }
            .padding(Metrics.cardPadding)
            if showsStats {
                Rule()
                HStack(alignment: .top, spacing: 16) {
                    stats
                }
                .padding(.horizontal, Metrics.cardPadding)
                .padding(.vertical, 14)
            }
        }
    }
}

/// Two cards side by side, the same height, falling back to a column when the window is narrow.
struct CardColumns<Leading: View, Trailing: View>: View {
    @ViewBuilder var leading: Leading
    @ViewBuilder var trailing: Trailing

    var body: some View {
        ViewThatFits(in: .horizontal) {
            // The ideal width is pinned so a long line of text inside a card can't force the
            // stacked layout when there is room for two columns.
            HStack(alignment: .top, spacing: Metrics.gap) {
                leading.frame(minWidth: 300, idealWidth: 300, maxWidth: .infinity)
                trailing.frame(minWidth: 300, idealWidth: 300, maxWidth: .infinity)
            }
            .fixedSize(horizontal: false, vertical: true)
            VStack(spacing: Metrics.gap) {
                leading
                trailing
            }
        }
    }
}

/// How traffic and disk activity are worded, in one place, so the sidebar, the Overview, the menu
/// bar panel and the pages always show the same figures. The total is the sum of the two parts
/// as displayed, so "8 KB/s" never sits above "3 KB/s" and "6 KB/s".
enum FlowText {
    /// Below this, a pair of rates is noise rather than activity.
    static let idleBelow = 1024.0

    static func isIdle(_ first: Double, _ second: Double) -> Bool { first + second < idleBelow }

    /// The headline: "Idle", or the combined rate.
    static func total(_ first: Double, _ second: Double) -> String {
        isIdle(first, second) ? "Idle" : Fmt.rateParts(first, second).total
    }

    /// Both directions, in the total's unit.
    static func parts(_ first: Double, _ second: Double) -> (first: String, second: String) {
        if isIdle(first, second) { return (first > 0 ? "<1 KB/s" : "0 KB/s", second > 0 ? "<1 KB/s" : "0 KB/s") }
        let parts = Fmt.rateParts(first, second)
        return (parts.first, parts.second)
    }

    static func network(_ network: NetworkSnapshot) -> (total: String, note: String) {
        if isIdle(network.downRate, network.upRate) { return ("Idle", "Under 1 KB/s") }
        let parts = Fmt.rateParts(network.downRate, network.upRate)
        return (parts.total, "↓ \(parts.first) · ↑ \(parts.second)")
    }
}
