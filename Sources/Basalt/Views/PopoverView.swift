import BasaltCore
import SwiftUI

/// The panel that drops from the menu bar item: the whole Mac at a glance.
struct PopoverView: View {
    @Environment(Store.self) private var store
    private var metric: AppMetric { store.panelMetric }
    @State private var shown = false

    var body: some View {
        let s = store.snapshot
        VStack(alignment: .leading, spacing: 12) {
            // The same status line as the window's own footer: a dot, the verdict in words,
            // pause, and the menu. Only an alert earns a card, which is the way in to what it
            // is about.
            let alerts = store.paused ? [] : store.insights.filter { $0.severity >= .warning }
            HStack(spacing: 8) {
                Circle().fill(store.paused ? Shade.text3 : store.health.severity.color).frame(width: 6, height: 6).padding(.leading, 4)
                VStack(alignment: .leading, spacing: 1) {
                    Text(store.paused ? "Readings paused" : (alerts.isEmpty ? store.health.headline : (alerts.count == 1 ? "1 thing needs attention" : "\(alerts.count) things need attention")))
                        .font(Typo.heading).lineLimit(1)
                    if store.paused {
                        Text("Figures stopped at \(store.snapshot.date.formatted(.dateTime.hour().minute()))")
                            .font(Typo.caption).foregroundStyle(Shade.text2).monospacedDigit()
                    }
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 4)
                Button {
                    store.paused.toggle()
                } label: {
                    Image(systemName: store.paused ? "play.fill" : "pause.fill").font(.system(size: 9)).frame(width: 6)
                }
                .buttonStyle(.pill)
                .controlSize(.small)
                .tip(store.paused ? "Resume readings" : "Pause readings", alignment: .trailing)
                .accessibilityLabel(store.paused ? "Resume readings" : "Pause readings")
                // The same entries as the item's right-click menu.
                Menu {
                    Button("Settings…") { NSApp.sendAction(#selector(AppDelegate.showSettings(_:)), to: nil, from: nil) }
                    Button(store.paused ? "Resume Readings" : "Pause Readings") { store.paused.toggle() }
                    Divider()
                    Button("Quit Basalt") { NSApp.terminate(nil) }
                } label: {
                    Image(systemName: "ellipsis").font(.system(size: 12, weight: .medium)).frame(width: 6)
                }
                .menuStyle(.button)
                .buttonStyle(.pill)
                .controlSize(.small)
                .menuIndicator(.hidden)
                .fixedSize()
                .accessibilityLabel("More")
            }
            .frame(height: 32)
            if let insight = alerts.first {
                Button {
                    store.open(alert: insight.id, app: insight.appID, animated: false)
                    NSApp.sendAction(#selector(AppDelegate.showMainWindow(_:)), to: nil, from: nil)
                } label: {
                    HStack(alignment: .center, spacing: 9) {
                        Image(systemName: insight.severity.symbol).font(Typo.row).foregroundStyle(insight.severity.color)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(insight.title).font(Typo.bodyStrong).lineLimit(1)
                            Text(insight.detail).font(Typo.caption).foregroundStyle(Shade.text2).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 4)
                        Image(systemName: "chevron.right").font(.system(size: 8, weight: .semibold)).foregroundStyle(Shade.text3)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 9)
                    .contentShape(Rectangle())
                }
                .buttonStyle(RowButtonStyle(radius: Metrics.innerRadius))
                .cardSurface(radius: Metrics.innerRadius)
                .accessibilityLabel("\(insight.title). \(insight.detail)")
            }

            // The same readings, in the same order, as the window's Overview. Always six tiles, so
            // the grid has no hole on a Mac without a battery or a readable graphics processor.
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
                ForEach(tiles(s)) { tile in
                    PanelTile(tile: tile)
                }
            }
            // Old figures look old.
            .opacity(store.paused ? 0.55 : 1)

            // On the shortest screens the list gives way so the panel still fits.
            if store.panelRows > 0 {
            VStack(alignment: .leading, spacing: 4) {
                HStack {
                    Text("Top apps").font(Typo.heading)
                    Spacer()
                    SegmentPicker(options: [(AppMetric.cpu, "CPU"), (.memory, "Memory"), (.power, "Power")], selection: Binding(get: { store.panelMetric }, set: { store.panelMetric = $0 }), label: "Rank top apps by")
                }
                // Said before the list it explains: here 100% is one core, not the whole processor.
                Text(metric == .cpu ? "100% is one full core; this Mac has \(store.system.coreCount)" : (metric == .memory ? "Memory each app has in use" : "Power draw as macOS estimates it"))
                    .font(Typo.caption)
                    .foregroundStyle(Shade.text3)
                    .padding(.bottom, 4)
                // Room for five rows whatever is listed, and a note for every metric, so switching
                // between them never changes the panel's height.
                TopAppsList(metric: metric, count: store.panelRows, opensWindow: true, meterWidth: 44)
                    .frame(minHeight: CGFloat(store.panelRows) * Metrics.rowHeight + CGFloat(store.panelRows - 1), alignment: .top)
            }
            // The same inset as the tiles above, so the heading and icons sit under their labels.
            .padding(10)
            .cardSurface(radius: Metrics.innerRadius)
            }

            Button {
                NSApp.sendAction(#selector(AppDelegate.showMainWindow(_:)), to: nil, from: nil)
            } label: {
                Text("Open Basalt").frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill)
        }
        .padding(14)
        .frame(width: 340)
        .foregroundStyle(Shade.text)
        .background(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous).fill(Shade.base).strokeBorder(Shade.lineStrong, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous))
        // The shadow belongs to the panel's contents, so it grows and fades with them.
        .shadow(color: .black.opacity(0.55), radius: 14, y: 8)
        .padding(.horizontal, PanelMargin.side)
        .padding(.top, PanelMargin.top)
        .padding(.bottom, PanelMargin.bottom)
        .basaltType()
        // The window follows its contents the moment they change size, not on the next reading.
        .onGeometryChange(for: CGSize.self) { $0.size } action: { _ in
            NSApp.sendAction(#selector(AppDelegate.panelContentResized(_:)), to: nil, from: nil)
        }
        // Escape dismisses it, as it would a menu.
        .onExitCommand { NSApp.sendAction(#selector(AppDelegate.dismissPanel(_:)), to: nil, from: nil) }
        // The panel grows from the menu bar item it belongs to, wherever that sits above it.
        .scaleEffect(shown || Motion.reduced ? 1 : 0.97, anchor: UnitPoint(x: store.panelAnchor, y: 0))
        .opacity(shown ? 1 : 0)
        .onChange(of: store.popoverVisible, initial: true) { _, visible in
            // It arrives easing out and leaves a little faster; from the keyboard, both are instant.
            Motion.animate(visible ? Motion.enter : Motion.exit) { shown = visible }
        }
    }

    /// Six tiles, always: the grid has no hole on a Mac without a battery or a readable graphics
    /// processor. They come in the Overview's order, and when this Mac has more than six readings
    /// the ones the Overview shows last give way.
    private func tiles(_ s: Snapshot) -> [PanelTileData] {
        // (rank, tile): the lowest six ranks are shown, in the order listed here.
        var all: [(rank: Int, tile: PanelTileData)] = [
            (0, PanelTileData(page: .cpu, label: "CPU", value: Fmt.percent(s.cpu.total), caption: "User \(Fmt.percent(s.cpu.user)) · System \(Fmt.percent(s.cpu.system))",
                              trend: store.recent(.cpu, count: 40), tone: Hue.cpu, minSpan: 0.2)),
            (1, PanelTileData(page: .memory, label: "Memory", value: Fmt.bytes(s.memory.used), caption: "\(Fmt.percent(s.memory.usedFraction)) of \(Fmt.capacity(s.memory.total))",
                              trend: store.recent(.memory, count: 40), tone: Hue.memory, minSpan: 0.1)),
        ]
        if s.gpu.available {
            all.append((2, PanelTileData(page: .gpu, label: "GPU", value: Fmt.percent(s.gpu.utilization), caption: "\(Fmt.bytes(s.gpu.memoryInUse)) in use",
                                         trend: store.recent(.gpu, count: 40), tone: Hue.gpu, minSpan: 0.2)))
        }
        let network = FlowText.network(s.network)
        all.append((3, PanelTileData(page: .network, label: "Network", value: network.total, caption: network.note,
                                     trend: zip(store.recent(.netDown, count: 40), store.recent(.netUp, count: 40)).map { $0 + $1 }, tone: Hue.network, minSpan: 64 * 1024)))
        if let boot = s.disk.boot {
            all.append((6, PanelTileData(page: .disk, label: "Disk", value: FlowText.total(s.disk.readRate, s.disk.writeRate), caption: "\(Fmt.storage(boot.available)) free",
                                         trend: zip(store.recent(.diskRead, count: 40), store.recent(.diskWrite, count: 40)).map { $0 + $1 }, tone: Hue.disk, minSpan: 4 * 1024 * 1024)))
        }
        if s.battery.present {
            all.append((4, PanelTileData(page: .battery, label: "Battery", value: "\(s.battery.percent)%", caption: BatteryText.status(s.battery),
                                         trend: store.recent(.battery, count: 40), tone: Hue.battery, minSpan: 0.05)))
        }
        if let hottest = s.sensors.hottest {
            all.append((5, PanelTileData(page: .sensors, label: "Temperature", value: Fmt.temperature(hottest.celsius, fahrenheit: store.settings.fahrenheit),
                                         caption: SensorText.fans(s.sensors), trend: store.recent(.temperature, count: 40), tone: Hue.sensors, minSpan: 10)))
        }
        if let power = s.battery.systemPower {
            all.append((7, PanelTileData(page: .battery, label: "Power", value: Fmt.power(power), caption: "Whole Mac",
                                         trend: store.recent(.power, count: 40), tone: Hue.power, minSpan: 10)))
        }
        all.append((8, PanelTileData(page: .memory, label: "Swap", value: Fmt.bytes(s.memory.swapUsed),
                                     caption: s.memory.swapTotal == 0 ? "None set aside" : "Of \(Fmt.capacity(s.memory.swapTotal))",
                                     trend: store.recent(.swap, count: 40), tone: Hue.memory, minSpan: 64 * 1024 * 1024)))
        all.append((9, PanelTileData(page: .apps, label: "Processes", value: Fmt.count(s.processes.processes.count), caption: "Running now",
                                     trend: store.recentProcessCounts(count: 40), tone: Hue.neutral, minSpan: 20)))
        let kept = Set(all.map(\.rank).sorted().prefix(6))
        return all.filter { kept.contains($0.rank) }.map(\.tile)
    }
}

struct PanelTileData: Identifiable {
    var id: String { label }
    let page: Page
    let label: String
    let value: String
    let caption: String
    let trend: [Double]
    let tone: Tone
    let minSpan: Double
}

/// One reading in the panel. Like its counterpart on the Overview, it lights under the pointer
/// and opens that reading's page.
private struct PanelTile: View {
    @Environment(Store.self) private var store
    let tile: PanelTileData
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Metrics.innerRadius, style: .continuous)
        Button {
            store.go(to: tile.page, animated: false)
            NSApp.sendAction(#selector(AppDelegate.showMainWindow(_:)), to: nil, from: nil)
        } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 4) {
                    Text(tile.label).label()
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8, weight: .semibold))
                        .foregroundStyle(Shade.text3)
                        .opacity(hovering ? 1 : 0)
                        .animation(hovering ? nil : Motion.hoverOut, value: hovering)
                }
                Text(tile.value)
                    .font(Typo.value)
                    .monospacedDigit()
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .padding(.top, 4)
                Text(tile.caption)
                    .font(Typo.caption)
                    .foregroundStyle(Shade.text3)
                    .lineLimit(1)
                    .monospacedDigit()
                    .padding(.top, 2)
                Sparkline(values: tile.trend, color: tile.tone, minSpan: tile.minSpan, slots: 40)
                    .frame(height: 18)
                    .padding(.top, 6)
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                shape
                    .fill(hovering ? Shade.hover : Shade.card)
                    .animation(hovering ? nil : Motion.hoverOut, value: hovering)
            }
            .overlay(shape.strokeBorder(Shade.line, lineWidth: 1).allowsHitTesting(false))
            .contentShape(shape)
        }
        .buttonStyle(.pressableSurface)
        .onHover { hovering = $0 }
        .resetsHover { hovering = false }
        .accessibilityLabel("\(tile.label): \(tile.value), \(tile.caption)")
        .accessibilityHint("Opens \(store.title(tile.page)) in the window")
    }
}
