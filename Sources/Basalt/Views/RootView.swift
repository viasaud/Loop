import BasaltCore
import SwiftUI

/// The whole window: the sidebar beside the current page.
struct RootView: View {
    @Environment(Store.self) private var store

    var body: some View {
        HStack(spacing: 0) {
            Sidebar()
                .frame(width: 208)
                .overlay(alignment: .trailing) { Rectangle().fill(Shade.line).frame(width: 1) }
            ZStack {
                if store.hasData {
                    pageView
                        .id(store.page)
                        // The new page fades in; the old one is simply gone. No crossfade, no movement.
                        .transition(.asymmetric(insertion: .opacity, removal: .identity))
                } else {
                    MeasuringView()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Shade.base)
        .ignoresSafeArea()
        .basaltType()
        .foregroundStyle(Shade.text)
        .frame(minWidth: 940, minHeight: 620)
    }

    @ViewBuilder
    private var pageView: some View {
        switch store.page {
        case .overview: OverviewPage()
        case .apps: AppsPage()
        case .cpu: CPUPage()
        case .memory: MemoryPage()
        case .gpu: GPUPage()
        case .disk: DiskPage()
        case .network: NetworkPage()
        case .battery: BatteryPage()
        case .sensors: SensorsPage()
        case .developer: DeveloperPage()
        case .history: HistoryPage()
        case .settings: SettingsPage()
        }
    }
}

private struct Sidebar: View {
    @Environment(Store.self) private var store
    @Namespace private var highlight
    @FocusState private var focused: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// True once the arrow keys have been used here, until the next click. The ring around the
    /// selection is a keyboard cue, so it shows only while the keyboard is driving.
    @State private var keyboardActive = false

    var body: some View {
        let s = store.snapshot
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 1) {
                    header("Monitor", first: true)
                    row(.overview)
                    row(.apps)

                    header("Hardware")
                    row(.cpu, value: Fmt.percent(s.cpu.total))
                    row(.memory, value: Fmt.percent(s.memory.usedFraction))
                    if s.gpu.available {
                        row(.gpu, value: Fmt.percent(s.gpu.utilization))
                    }
                    row(.disk, value: s.disk.boot.map { "\(Fmt.storage($0.available)) free" } ?? "")
                    row(.network, value: FlowText.network(s.network).total)
                    if s.battery.present {
                        // An outline like its neighbours; the figure beside it carries the level.
                        row(.battery, value: "\(s.battery.percent)%", symbol: "minus.plus.batteryblock")
                    } else if let power = s.battery.systemPower {
                        row(.battery, value: Fmt.power(power), symbol: "powermeter")
                    }
                    row(.sensors, value: s.sensors.hottest.map { Fmt.temperature($0.celsius, fahrenheit: store.settings.fahrenheit) } ?? "")

                    header("Tools")
                    row(.developer)
                    // Says so while something needs attention.
                    let ongoing = store.events.filter { $0.resolved == nil }.count
                    row(.history, value: ongoing > 0 ? "\(ongoing) alert\(ongoing == 1 ? "" : "s")" : "", spoken: ongoing > 0 ? "\(ongoing) ongoing alert\(ongoing == 1 ? "" : "s")" : nil)
                    row(.settings)
                }
                .padding(.horizontal, 8)
                // Clear of the window's close, minimise and zoom buttons.
                .padding(.top, 44)
            }
            // Up and down walk the pages from the keyboard, instantly. Only the list takes this
            // focus and draws its own cue; the footer's button below keeps the system's ring.
            .focusable()
            .focusEffectDisabled()
            .focused($focused)
            .onKeyPress(.downArrow) { step(1); return .handled }
            .onKeyPress(.upArrow) { step(-1); return .handled }
            // Arriving by Tab shows the cue at once; leaving clears it.
            .onChange(of: focused) { _, isFocused in keyboardActive = isFocused && Motion.isKeyboardDriven }
            .defaultFocus($focused, true)
            // A page reached by a menu shortcut can take the keyboard's home with it (the Apps
            // table, the filter). If nothing on the new page claims it, the list does, so the
            // arrow keys never go dead.
            .onChange(of: store.page) { _, _ in
                DispatchQueue.main.async {
                    DispatchQueue.main.async {
                        if let window = NSApp.keyWindow, window.firstResponder === window || window.firstResponder == nil { focused = true }
                    }
                }
            }

            Rule()
            footer
        }
    }

    private func step(_ offset: Int) {
        keyboardActive = true
        defer { store.arrivedBySidebarKeys = true }
        let pages = store.availablePages
        // The arrow keys never go dead: from a page with no row of its own they start at the top.
        guard let index = pages.firstIndex(of: store.page) else {
            if let first = pages.first { store.go(to: first, animated: false) }
            return
        }
        store.go(to: pages[min(pages.count - 1, max(0, index + offset))], animated: false)
    }

    /// The Mac's state in one line, always in view.
    private var footer: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(store.paused ? Shade.text3 : store.health.severity.color)
                .frame(width: 6, height: 6)
            // The whole of a long verdict is a hover away; a click goes to what it is about.
            Button {
                if let worst = store.insights.filter({ $0.severity >= .warning }).max(by: { $0.severity < $1.severity }) {
                    store.open(alert: worst.id, app: worst.appID)
                } else {
                    store.go(to: .overview)
                }
            } label: {
                Text(store.paused ? "Readings paused" : store.health.headline)
                    .font(Typo.bodyStrong)
                    .lineLimit(1)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.pressable)
            .focusable(false)
            .help(store.paused ? "" : store.health.detail)
            Spacer(minLength: 4)
            Button {
                store.paused.toggle()
            } label: {
                Image(systemName: store.paused ? "play.fill" : "pause.fill")
                    .font(.system(size: 9, weight: .semibold))
                    .hoverInk()
                    .frame(width: 22, height: 22)
                    .background(RoundedRectangle(cornerRadius: Metrics.chipRadius, style: .continuous).fill(Shade.raised).strokeBorder(Shade.line, lineWidth: 1))
                    // A larger target than the glyph.
                    .padding(4)
                    .contentShape(Rectangle())
                    .padding(-4)
            }
            .buttonStyle(.pressable)
            .tip(store.paused ? "Resume readings" : "Pause readings", above: true, alignment: .trailing)
            .accessibilityLabel(store.paused ? "Resume readings" : "Pause readings")
        }
        .padding(.horizontal, 17)
        .frame(height: 44)
    }

    /// Three small group labels, in the same case as everything else.
    private func header(_ title: String, first: Bool = false) -> some View {
        Text(title.prefix(1).uppercased() + title.dropFirst().lowercased())
            .font(Typo.captionStrong)
            .foregroundStyle(Shade.text3)
            .padding(.horizontal, 9)
            .padding(.top, first ? 0 : 16)
            .padding(.bottom, 5)
    }

    private func row(_ page: Page, value: String = "", symbol: String? = nil, spoken: String? = nil) -> some View {
        let selected = store.page == page
        return Button {
            // A click fades the new page in; keyboard shortcuts switch pages instantly. The list
            // takes the keyboard with it, so the arrow keys carry on from the row just clicked.
            keyboardActive = false
            focused = true
            store.arrivedBySidebarKeys = false
            store.go(to: page)
        } label: {
            HStack(spacing: 8) {
                Image(systemName: symbol ?? page.symbol)
                    .font(.system(size: 12))
                    .symbolRenderingMode(.monochrome)
                    .foregroundStyle(selected ? Shade.text : Shade.text2)
                    .frame(width: 16)
                Text(store.title(page))
                    // One weight for both states, so selecting never nudges the row.
                    .font(Typo.row)
                    .foregroundStyle(Shade.text)
                Spacer(minLength: 6)
                Text(value)
                    .font(Typo.caption)
                    .monospacedDigit()
                    .foregroundStyle(Shade.text2)
            }
            .padding(.horizontal, 9)
            .frame(height: 28)
            .background {
                if selected {
                    RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous)
                        .fill(Shade.selected)
                        // The highlight travels on its own spring whatever the page fade uses. With
                        // Reduce Motion it does not travel: it fades out of one row and into the next.
                        .matchedGeometryEffect(id: reduceMotion ? "selection-\(page.rawValue)" : "selection", in: highlight)
                        .transition(.opacity)
                        .transaction { transaction in
                            if transaction.animation != nil {
                                transaction.animation = reduceMotion ? Motion.crossfade : Motion.move
                            }
                        }
                        .overlay {
                            // Shows where the arrow keys are, while they are in use.
                            if focused, keyboardActive {
                                RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous).strokeBorder(Shade.text3, lineWidth: 1)
                            }
                        }
                }
            }
            .contentShape(Rectangle())
        }
        // A row as wide as its column tints under the pointer and under a press; it does not scale.
        .buttonStyle(RowButtonStyle(pressed: Shade.rowPressed))
        // The list is the one keyboard stop; the arrow keys move within it.
        .focusable(false)
        .accessibilityLabel(store.title(page))
        .accessibilityValue(spoken ?? value)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
