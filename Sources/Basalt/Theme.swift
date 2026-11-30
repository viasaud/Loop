import AppKit
import BasaltCore
import SwiftUI

extension NSColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1) {
        self.init(
            srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
            green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255,
            alpha: alpha
        )
    }
}

extension Color {
    init(hex: UInt32) {
        self.init(nsColor: NSColor(hex: hex))
    }
}

// MARK: - Colour

/// The shades of black the interface is built from. All opaque, each step clearly apart from the
/// next. Hierarchy comes from these steps and from hairlines; colour is kept for data.
enum Shade {
    /// The window and the sidebar.
    static let base = Color(hex: 0x0c0c0c)
    /// Cards and panels.
    static let card = Color(hex: 0x161616)
    /// Control tracks and hovered rows.
    static let raised = Color(hex: 0x1e1e1e)
    /// Under the pointer: a step up from a card that can actually be seen.
    static let hover = Color(hex: 0x232323)
    /// Selected rows, the active segment, buttons.
    static let selected = Color(hex: 0x2a2a2a)
    static let pressed = Color(hex: 0x333333)
    /// A key (a pill button) under the pointer, and held down. Its border lifts with it, so the
    /// key never loses its edge.
    static let keyHover = Color(hex: 0x323232)
    static let keyPressed = Color(hex: 0x3a3a3a)
    static let keyEdge = Color(hex: 0x424242)
    /// A sidebar row held down: between the hover tint and the selection.
    static let rowPressed = Color(hex: 0x262626)
    /// The selected table row while the table has the keyboard.
    static let rowFocused = Color(hex: 0x333333)
    /// Where the keyboard is: one ring, the same everywhere. 3.6:1 on a selected row.
    static let focus = Color(hex: 0x868686)
    /// The line under the pointer on the History timeline.
    static let cursor = Color(hex: 0x5a5a5a)
    /// A switch's empty track and its edge.
    static let switchTrack = Color(hex: 0x363636)
    static let switchEdge = Color(hex: 0x4a4a4a)
    /// Lighter than the status red, so a destructive label passes contrast on a key.
    static let destructiveText = Color(hex: 0xff7a7a)
    /// Hairline borders and rules.
    static let line = Color(hex: 0x272727)
    static let lineStrong = Color(hex: 0x363636)
    /// Meter tracks.
    static let track = Color(hex: 0x2c2c2c)
    /// Primary text.
    static let text = Color(hex: 0xf2f2f2)
    /// Labels and secondary figures. 7:1 on a card.
    static let text2 = Color(hex: 0xa0a0a0)
    /// Captions and axis labels. 5:1 on a card and 4.6:1 on a raised surface: the least any text may have.
    static let text3 = Color(hex: 0x868686)
}

/// A reading's colour, with a lighter step of the same hue for a second series.
struct Tone: ShapeStyle, Equatable, Sendable {
    let a: Color
    let soft: Color

    init(_ hex: UInt32) {
        a = Color(hex: hex)
        // Halfway to white: clearly the same family, clearly a different line.
        let r = Double((hex >> 16) & 0xff), g = Double((hex >> 8) & 0xff), b = Double(hex & 0xff)
        soft = Color(.sRGB, red: (r + 255) / 510, green: (g + 255) / 510, blue: (b + 255) / 510)
    }

    init(_ color: Color) {
        a = color
        soft = color
    }

    /// The companion series: system time beside user time, upload beside download.
    var second: Tone { Tone(soft) }

    func resolve(in environment: EnvironmentValues) -> Color { a }
}

/// One hue per reading, the same wherever it appears, and none shared with a status colour.
enum Hue {
    static let cpu = Tone(0x6ea8ff)
    static let memory = Tone(0x8b7bf7)
    static let gpu = Tone(0xf07ab8)
    static let disk = Tone(0xe8c547)
    static let network = Tone(0x45c4d6)
    static let battery = Tone(0xb8d86b)
    static let sensors = Tone(0xff8a4c)
    static let power = Tone(0xcbb18f)
    static let neutral = Tone(0x5a5a5a)

    // Status colours mark state, never a series, and always sit beside a word.
    static let good = Color(hex: 0x5fd4a0)
    static let warning = Color(hex: 0xf0cf4a)
    static let serious = Color(hex: 0xf5a04a)
    static let critical = Color(hex: 0xe5484d)
}

extension Page {
    var hue: Tone {
        switch self {
        case .overview, .apps, .cpu: return Hue.cpu
        case .memory: return Hue.memory
        case .gpu: return Hue.gpu
        case .disk: return Hue.disk
        case .network, .developer: return Hue.network
        case .battery: return Hue.battery
        case .sensors: return Hue.sensors
        case .history, .settings: return Hue.neutral
        }
    }
}

extension Severity {
    var color: Color {
        switch self {
        case .good: return Hue.good
        case .info: return Shade.text2
        case .warning: return Hue.warning
        case .serious: return Hue.serious
        case .critical: return Hue.critical
        }
    }

    var symbol: String {
        switch self {
        case .good: return "checkmark.circle.fill"
        case .info: return "info.circle.fill"
        case .warning: return "exclamationmark.triangle.fill"
        case .serious: return "exclamationmark.octagon.fill"
        case .critical: return "xmark.octagon.fill"
        }
    }
}

extension MemoryPressure {
    var severity: Severity {
        switch self {
        case .normal: return .good
        case .warning: return .warning
        case .critical: return .critical
        }
    }
}

extension ThermalLevel {
    var severity: Severity {
        switch self {
        case .nominal: return .good
        case .fair: return .info
        case .serious: return .serious
        case .critical: return .critical
        }
    }
}

// MARK: - Type and measure

/// Six sizes, no half steps.
enum Typo {
    /// The one big figure on a page.
    static let hero = Font.system(size: 28, weight: .medium)
    static let title = Font.system(size: 20, weight: .semibold)
    /// A tile's figure: the title's size in the figures' weight, so the page title still leads.
    static let tile = Font.system(size: 20, weight: .medium)
    /// The one-line verdict that leads the Overview.
    static let headline = Font.system(size: 17, weight: .semibold)
    /// Every supporting figure, everywhere.
    static let value = Font.system(size: 17, weight: .medium)
    static let heading = Font.system(size: 13, weight: .semibold)
    /// Names in lists and the sidebar.
    static let row = Font.system(size: 13)
    static let body = Font.system(size: 12)
    static let bodyStrong = Font.system(size: 12, weight: .medium)
    static let caption = Font.system(size: 11)
    static let captionStrong = Font.system(size: 11, weight: .medium)
}

enum Metrics {
    static let cardRadius: CGFloat = 14
    static let innerRadius: CGFloat = 10
    static let controlRadius: CGFloat = 7
    static let chipRadius: CGFloat = 5
    static let cardPadding: CGFloat = 18
    /// Between cards.
    static let gap: CGFloat = 12
    /// Between a card's title and its content.
    static let titleGap: CGFloat = 12
    /// Every list row, in every card.
    static let rowHeight: CGFloat = 32
    static let controlHeight: CGFloat = 28
    /// The page's left and right margin, shared by titles and cards.
    static let pageMargin: CGFloat = 22
}

// MARK: - Motion

/// Basalt's motion rules, after Emil Kowalski's writing on interface animation:
///
/// - An animation needs a job. Switching pages and reading live figures are done hundreds of times
///   a day, so neither moves: a page fades in over 120 ms and readings simply change.
/// - Nothing lasts longer than 300 ms. Things entering ease out; leaving is quicker than arriving.
/// - A highlight that travels uses a spring with no bounce, so a second click mid-flight redirects
///   it. Only the highlight animates, never the content its selection changes.
/// - Nothing eases in, and nothing grows from zero: overlays start at 97% and fade.
/// - Overlays grow from the control that opened them.
/// - Only transforms and opacity are animated, plus the frame of one small shape (a control's thumb).
///   Page layout is never animated.
/// - A press shrinks a control to 97%; large surfaces give less, and full-width rows only tint.
/// - Hover tints appear at once and fade out, and only the tint animates.
/// - A tooltip waits before its first appearance, then neighbours show at once.
/// - Anything triggered from the keyboard changes instantly.
/// - With Reduce Motion on, movement and scaling are dropped and only fades remain.
enum Motion {
    static var reduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    /// True while the app is handling a key press, so keyboard-driven changes can skip animation.
    @MainActor
    static var isKeyboardDriven: Bool {
        // Only an event from this very moment counts: the last one handled may be long past.
        guard let event = NSApp.currentEvent, abs(event.timestamp - ProcessInfo.processInfo.systemUptime) < 0.25 else { return false }
        return event.type == .keyDown || event.type == .keyUp
    }

    /// A stronger ease-out than the system's: quick off the mark, long soft landing.
    /// The most-used entrances are the quickest: 150 ms in, 120 ms out.
    static var enter: Animation { .timingCurve(0.23, 1, 0.32, 1, duration: 0.15) }
    static let exitDuration = 0.12
    static var exit: Animation { .timingCurve(0.23, 1, 0.32, 1, duration: exitDuration) }
    /// A page's contents appearing.
    static var page: Animation { .timingCurve(0.23, 1, 0.32, 1, duration: 0.12) }
    /// What a moving highlight does instead of moving when Reduce Motion is on: it fades.
    static var crossfade: Animation { .easeOut(duration: 0.15) }
    /// A highlight or thumb travelling between positions. Interruptible, no overshoot.
    static var move: Animation? { reduced ? nil : .spring(duration: 0.26, bounce: 0) }
    static var press: Animation { .timingCurve(0.23, 1, 0.32, 1, duration: 0.14) }
    static var hoverOut: Animation { .easeOut(duration: 0.1) }
    static var overlay: Animation { .timingCurve(0.23, 1, 0.32, 1, duration: 0.125) }

    /// Runs a change with animation, unless it came from the keyboard.
    @MainActor
    static func animate(_ animation: Animation, _ body: () -> Void) {
        if isKeyboardDriven {
            body()
        } else {
            withAnimation(animation, body)
        }
    }

    /// A small overlay growing from the control that called it.
    static func pop(from anchor: UnitPoint) -> AnyTransition {
        reduced ? .opacity : .opacity.combined(with: .scale(scale: 0.97, anchor: anchor))
    }
}

/// Where the keyboard is: one quiet ring just outside the control's own shape, the same on
/// every control, in place of the system's accent-coloured one.
private struct FocusRing<S: InsettableShape>: ViewModifier {
    let shape: S
    let inset: CGFloat
    /// True when the modified view is itself the focusable one, not a button's label.
    let own: Bool
    @Environment(\.isFocused) private var inherited
    @FocusState private var mine: Bool

    func body(content: Content) -> some View {
        let ring = shape.inset(by: inset).strokeBorder(Shade.focus, lineWidth: 1.5).allowsHitTesting(false)
        if own {
            content.focused($mine).focusEffectDisabled().overlay { if mine { ring } }
        } else {
            content.focusEffectDisabled().overlay { if inherited { ring } }
        }
    }
}

extension View {
    func focusRing<S: InsettableShape>(_ shape: S, inset: CGFloat = -2, own: Bool = false) -> some View {
        modifier(FocusRing(shape: shape, inset: inset, own: own))
    }
}

/// Clears a hover flag when the window or panel it lives in is hidden: a hidden window is never
/// told the pointer left, and would come back with the tint still on.
private struct HoverReset: ViewModifier {
    let reset: () -> Void

    func body(content: Content) -> some View {
        content.onReceive(NotificationCenter.default.publisher(for: Tip.resetHover)) { _ in reset() }
    }
}

extension View {
    func resetsHover(_ reset: @escaping () -> Void) -> some View {
        modifier(HoverReset(reset: reset))
    }
}

/// Press feedback for a control: it gives a little under the pointer. It also tells its label
/// when the pointer is over it, so an icon can brighten (see `hoverInk`).
struct PressableStyle: ButtonStyle {
    var scale: CGFloat = 0.97

    func makeBody(configuration: Configuration) -> some View {
        PressableBody(configuration: configuration, scale: scale)
    }
}

private struct PressableBody: View {
    let configuration: ButtonStyleConfiguration
    let scale: CGFloat
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        configuration.label
            .environment(\.controlHovered, hovering)
            // A press with the pointer gives a little. One from the keyboard does not move at all.
            .scaleEffect(configuration.isPressed && !reduceMotion && !Motion.isKeyboardDriven ? scale : 1)
            // A press from the keyboard (Space on a focused control) is not animated.
            .animation(Motion.isKeyboardDriven ? nil : Motion.press, value: configuration.isPressed)
            .onHover { hovering = $0 }
            .resetsHover { hovering = false }
    }
}

private struct ControlHoveredKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// True inside a pressable control while the pointer is over it.
    var controlHovered: Bool {
        get { self[ControlHoveredKey.self] }
        set { self[ControlHoveredKey.self] = newValue }
    }
}

/// The ink of an icon-only control: quiet at rest, full strength under the pointer. On at once,
/// off over 100 ms, like every other hover in the app.
private struct HoverInk: ViewModifier {
    let rest: Color
    @Environment(\.controlHovered) private var hovered

    func body(content: Content) -> some View {
        content
            .foregroundStyle(hovered ? Shade.text : rest)
            .animation(hovered ? nil : Motion.hoverOut, value: hovered)
    }
}

/// Hover and press for a full-width row, drawn as one fill so the press is never hidden under
/// the hover: a tint under the pointer, a stronger one while pressed. Scaling something that
/// wide would lurch, so rows only tint.
struct RowButtonStyle: ButtonStyle {
    var radius: CGFloat = Metrics.controlRadius
    /// The fill while pressed. The sidebar uses a quieter one, so a press never looks like the
    /// selection it is about to become.
    var pressed: Color = Shade.selected

    func makeBody(configuration: Configuration) -> some View {
        RowButtonBody(configuration: configuration, radius: radius, pressed: pressed)
    }
}

private struct RowButtonBody: View {
    let configuration: ButtonStyleConfiguration
    let radius: CGFloat
    let pressed: Color
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        configuration.label
            .background {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    // A row that cannot be used does not answer the pointer.
                    .fill(!isEnabled ? .clear : (configuration.isPressed ? pressed : (hovering ? Shade.hover : .clear)))
                    .animation(hovering || configuration.isPressed ? nil : Motion.hoverOut, value: hovering)
                    // Let go, the press fades to the hover tint as the hover later fades to nothing.
                    .animation(configuration.isPressed ? nil : Motion.hoverOut, value: configuration.isPressed)
            }
            .contentShape(.focusEffect, RoundedRectangle(cornerRadius: radius, style: .continuous))
            .onHover { hovering = $0 }
            .resetsHover { hovering = false }
    }
}

extension ButtonStyle where Self == PressableStyle {
    /// Small controls.
    static var pressable: PressableStyle { PressableStyle() }
    /// Tiles, where 97% would read as a lurch.
    static var pressableSurface: PressableStyle { PressableStyle(scale: 0.985) }
}

extension ButtonStyle where Self == RowButtonStyle {
    static var row: RowButtonStyle { RowButtonStyle() }
}

/// Tooltips share one clock: the first waits, and while one is fresh its neighbours show at once.
@MainActor
enum TipClock {
    static var warmUntil = Date.distantPast
}

/// A short label for an icon-only control.
struct Tip: ViewModifier {
    let text: String
    var above = false
    var alignment: HorizontalAlignment = .center
    @State private var shown = false
    @State private var instant = false
    @State private var pending: Task<Void, Never>?

    /// Posted when a window that hosts tips goes away without the pointer leaving its controls.
    nonisolated static let dismissAll = Notification.Name("BasaltDismissTips")
    /// Posted when a window or the panel is hidden: it will never be told the pointer left, so
    /// hover tints are cleared for it. Not posted for a mere switch to another app, after which
    /// the pointer may still be resting where it was.
    nonisolated static let resetHover = Notification.Name("BasaltResetHover")

    private func dismiss() {
        pending?.cancel()
        shown = false
    }

    func body(content: Content) -> some View {
        content
            .onHover { inside in
                pending?.cancel()
                if inside {
                    if Date() < TipClock.warmUntil {
                        instant = true
                        shown = true
                    } else {
                        instant = false
                        pending = Task {
                            try? await Task.sleep(for: .milliseconds(400))
                            guard !Task.isCancelled else { return }
                            withAnimation(Motion.overlay) { shown = true }
                        }
                    }
                } else {
                    if shown { TipClock.warmUntil = Date().addingTimeInterval(0.5) }
                    shown = false
                }
            }
            .overlay(alignment: Alignment(horizontal: alignment, vertical: above ? .top : .bottom)) {
                if shown {
                    Text(text)
                        .font(Typo.caption)
                        .foregroundStyle(Shade.text)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 4)
                        // A sentence wraps; a label stays on its line.
                        .frame(maxWidth: 260)
                        .fixedSize(horizontal: false, vertical: true)
                        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Shade.raised).strokeBorder(Shade.lineStrong, lineWidth: 1))
                        .shadow(color: .black.opacity(0.5), radius: 8, y: 3)
                        .fixedSize()
                        .alignmentGuide(above ? .top : .bottom) { above ? $0[.bottom] + 6 : $0[.top] - 6 }
                        // It grows from the control it belongs to, whichever edge it is aligned to.
                        .transition(instant ? .identity : Motion.pop(from: UnitPoint(x: alignment == .trailing ? 1 : (alignment == .leading ? 0 : 0.5), y: above ? 1 : 0)))
                        .allowsHitTesting(false)
                        // The control already carries these words as its label.
                        .accessibilityHidden(true)
                }
            }
            .zIndex(shown ? 10 : 0)
            // A tip never outlives a press, or the panel that holds its control.
            .simultaneousGesture(TapGesture().onEnded { dismiss() })
            .onReceive(NotificationCenter.default.publisher(for: Tip.dismissAll)) { _ in dismiss() }
        // No accessibility hint: every control with a tip already carries the same words as its
        // label, and VoiceOver would read them twice.
    }
}

// MARK: - Surfaces

/// A card: a hairline-edged panel one shade lighter than the window.
struct Card<Content: View>: View {
    var padding: CGFloat = Metrics.cardPadding
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            content
        }
        .padding(padding)
        // Cards in the same row share its height, so their edges line up.
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .cardSurface()
    }
}

/// A card with a heading, the standard gap, then its content.
struct TitledCard<Content: View>: View {
    let title: String
    var note: String?
    @ViewBuilder var content: Content

    var body: some View {
        Card {
            CardTitle(title: title, trailing: note)
                .padding(.bottom, Metrics.titleGap)
            content
        }
    }
}

extension View {
    func cardSurface(radius: CGFloat = Metrics.cardRadius) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return self
            .background(Shade.card, in: shape)
            .overlay(shape.strokeBorder(Shade.line, lineWidth: 1).allowsHitTesting(false))
    }

    /// A tooltip for an icon-only control.
    func tip(_ text: String, above: Bool = false, alignment: HorizontalAlignment = .center) -> some View {
        modifier(Tip(text: text, above: above, alignment: alignment))
    }

    func basaltType() -> some View {
        self.tint(Shade.text)
    }

    /// Ink for an icon-only control inside a pressable button: brightens under the pointer.
    func hoverInk(_ rest: Color = Shade.text2) -> some View {
        modifier(HoverInk(rest: rest))
    }

    /// A quiet label above a figure or a group.
    func label() -> some View {
        self.font(Typo.caption).foregroundStyle(Shade.text2)
    }
}

/// A card's heading, with an optional quiet note on the trailing edge.
struct CardTitle: View {
    let title: String
    var trailing: String?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(title)
                .font(Typo.heading)
                .foregroundStyle(Shade.text)
            Spacer(minLength: 4)
            if let trailing {
                Text(trailing)
                    .font(Typo.caption)
                    .foregroundStyle(Shade.text2)
                    .monospacedDigit()
            }
        }
    }
}

/// The hairline divider.
struct Rule: View {
    var body: some View {
        Rectangle().fill(Shade.line).frame(height: 1)
    }
}

/// A small tag. With a dot it reports a state; without, it simply labels.
struct Chip: View {
    let text: String
    var dot: Color?

    var body: some View {
        HStack(spacing: 5) {
            if let dot {
                Circle().fill(dot).frame(width: 6, height: 6)
            }
            Text(text)
                .font(Typo.captionStrong)
                .foregroundStyle(dot == nil ? Shade.text2 : Shade.text)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(Shade.raised, in: RoundedRectangle(cornerRadius: Metrics.chipRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Controls

/// The standard button: a quiet raised key. `destructive` colours the label, nothing more.
struct PillButtonStyle: ButtonStyle {
    var destructive = false
    /// True while the thing the button opens is open, so the button reads as held down.
    var active = false
    @Environment(\.controlSize) private var controlSize
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        PillButtonBody(configuration: configuration, destructive: destructive, active: active,
                       small: controlSize == .small || controlSize == .mini, isEnabled: isEnabled)
    }
}

private struct PillButtonBody: View {
    let configuration: ButtonStyleConfiguration
    let destructive: Bool
    let active: Bool
    let small: Bool
    let isEnabled: Bool
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous)
        // Three steps of the same key: at rest, under the pointer, pressed.
        let lifted = (configuration.isPressed || active || hovering) && isEnabled
        let fill = configuration.isPressed || active ? Shade.keyPressed : (hovering && isEnabled ? Shade.keyHover : Shade.selected)
        configuration.label
            .font(small ? Typo.captionStrong : Typo.bodyStrong)
            .lineLimit(1)
            .padding(.horizontal, small ? 9 : 12)
            .frame(height: small ? 24 : Metrics.controlHeight)
            // Lighter than the status red, so the label passes contrast on the button's fill.
            .foregroundStyle(destructive ? Shade.destructiveText : Shade.text)
            .background {
                shape.fill(fill).strokeBorder(lifted ? Shade.keyEdge : Shade.lineStrong, lineWidth: 1)
                    // The fill changes at once, hover and press alike, and only fades when the
                    // pointer leaves. It is kept out of the press animation below.
                    .transaction { $0.animation = hovering || configuration.isPressed ? nil : Motion.hoverOut }
            }
            .contentShape(shape)
            .focusRing(shape)
            .opacity(isEnabled ? 1 : 0.4)
            .scaleEffect(configuration.isPressed && !reduceMotion && !Motion.isKeyboardDriven ? 0.97 : 1)
            .animation(Motion.isKeyboardDriven ? nil : Motion.press, value: configuration.isPressed)
            .onHover { hovering = $0 }
            .resetsHover { hovering = false }
    }
}

extension ButtonStyle where Self == PillButtonStyle {
    static var pill: PillButtonStyle { PillButtonStyle() }
    static var pillDestructive: PillButtonStyle { PillButtonStyle(destructive: true) }
}

/// A small segmented control. Choosing an option changes it at once; only the thumb travels.
/// A second, brighter copy of the labels is masked to the thumb, so the text
/// brightens exactly where the thumb is.
struct SegmentPicker<Value: Hashable>: View {
    let options: [(value: Value, label: String)]
    @Binding var selection: Value
    /// What the control chooses, for VoiceOver.
    var label = "Options"
    @State private var frames: [Int: CGRect] = [:]
    @State private var hovered: Int?
    @Environment(\.isEnabled) private var isEnabled
    /// The segment under a press, so both copies of its label shrink together.
    @State private var pressed: Int?

    var body: some View {
        let selected = options.firstIndex { $0.value == selection } ?? 0
        labels(bright: false)
            .background(alignment: .topLeading) { thumb(selected).foregroundStyle(Shade.selected) }
            .overlay(alignment: .topLeading) {
                labels(bright: true)
                    .mask(alignment: .topLeading) { thumb(selected) }
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
            .coordinateSpace(name: "segments")
            .onPreferenceChange(SegmentFrames.self) { frames = $0 }
            .padding(2)
            .frame(height: Metrics.controlHeight)
            .background(RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous).fill(Shade.raised).strokeBorder(Shade.line, lineWidth: 1))
            .fixedSize()
            // One stop for the keyboard, like the system's segmented control: Tab reaches the
            // control (with Full Keyboard Access) and the arrow keys move within it.
            .focusable(interactions: .activate)
            .focusRing(RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous), own: true)
            .onKeyPress(.leftArrow) { step(-1, from: selected) }
            .onKeyPress(.rightArrow) { step(1, from: selected) }
            .accessibilityRepresentation {
                Picker(label, selection: $selection) {
                    ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                        Text(option.label).tag(option.value)
                    }
                }
            }
    }

    private func step(_ offset: Int, from selected: Int) -> KeyPress.Result {
        let next = min(options.count - 1, max(0, selected + offset))
        if next != selected { selection = options[next].value }
        return .handled
    }

    /// The thumb takes the selected segment's own frame, so its corners are never stretched.
    /// It travels on a spring for a click and jumps for a key press.
    private func thumb(_ selected: Int) -> some View {
        let target = frames[selected] ?? .zero
        return RoundedRectangle(cornerRadius: Metrics.chipRadius, style: .continuous)
            .frame(width: target.width, height: target.height)
            .offset(x: target.minX, y: target.minY)
            // Not drawn until its segment has been measured, so it never grows from nothing.
            .opacity(frames[selected] == nil ? 0 : 1)
            // With Reduce Motion it does not travel; the control fades to its new state.
            .animation(Motion.isKeyboardDriven || frames.isEmpty ? nil : (Motion.reduced ? nil : Motion.move), value: selected)
            .id(Motion.reduced ? selected : -1)
            .transition(.opacity)
            .animation(Motion.reduced && !Motion.isKeyboardDriven ? Motion.crossfade : nil, value: selected)
    }

    private func labels(bright: Bool) -> some View {
        HStack(spacing: 1) {
            ForEach(Array(options.enumerated()), id: \.offset) { index, option in
                let label = Text(option.label)
                    // One weight for both states, so selecting never nudges the layout.
                    .font(Typo.captionStrong)
                    .monospacedDigit()
                    .padding(.horizontal, 10)
                    .frame(maxHeight: .infinity)
                    // An unselected segment brightens under the pointer: on at once, off over 100 ms.
                    .foregroundStyle(bright || (hovered == index && isEnabled) ? Shade.text : Shade.text2)
                    .animation(hovered == index ? nil : Motion.hoverOut, value: hovered)
                    .scaleEffect(pressed == index && !Motion.reduced ? 0.97 : 1)
                    .animation(Motion.press, value: pressed)
                if bright {
                    label
                } else {
                    Button {
                        selection = option.value
                    } label: {
                        label
                            .contentShape(Rectangle())
                            .background {
                                GeometryReader { proxy in
                                    Color.clear.preference(key: SegmentFrames.self, value: [index: proxy.frame(in: .named("segments"))])
                                }
                            }
                    }
                    .buttonStyle(PressReporter { pressed = $0 ? index : (pressed == index ? nil : pressed) })
                    .onHover { hovered = $0 ? index : (hovered == index ? nil : hovered) }
                    .resetsHover { hovered = nil }
                    .focusable(false)
                    .accessibilityLabel(option.label)
                    .accessibilityAddTraits(option.value == selection ? .isSelected : [])
                }
            }
        }
    }
}

/// Reports presses without drawing anything itself, for controls that draw their own feedback.
private struct PressReporter: ButtonStyle {
    let onChange: (Bool) -> Void

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .onChange(of: configuration.isPressed) { _, down in onChange(down) }
    }
}

private struct SegmentFrames: PreferenceKey {
    static let defaultValue: [Int: CGRect] = [:]

    static func reduce(value: inout [Int: CGRect], nextValue: () -> [Int: CGRect]) {
        value.merge(nextValue()) { $1 }
    }
}

/// An on/off switch in the app's own shades: a white track when on. The knob travels on a
/// transform; the setting itself changes at once.
struct BlockToggleStyle: ToggleStyle {
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        Button {
            configuration.isOn.toggle()
        } label: {
            ZStack(alignment: .leading) {
                // Two tracks, cross-faded while the knob travels: only opacity and the knob's
                // position ever animate. The fade stays when Reduce Motion takes the travel away.
                Capsule().fill(Shade.switchTrack).strokeBorder(Shade.switchEdge, lineWidth: 1)
                Capsule().fill(Shade.text).opacity(configuration.isOn ? 1 : 0)
                    .animation(Motion.isKeyboardDriven ? nil : Motion.crossfade, value: configuration.isOn)
                ZStack {
                    Circle().fill(Shade.text2)
                    Circle().fill(Shade.base).opacity(configuration.isOn ? 1 : 0)
                        .animation(Motion.isKeyboardDriven ? nil : Motion.crossfade, value: configuration.isOn)
                }
                .padding(3)
                .offset(x: configuration.isOn ? 13 : 0)
                .animation(Motion.isKeyboardDriven || reduceMotion ? nil : .spring(duration: 0.26, bounce: 0), value: configuration.isOn)
            }
            .frame(width: 32, height: 19)
            .focusRing(Capsule())
            // Easier to hit than it is to see: the whole of a comfortable target answers.
            .padding(.vertical, 6)
            .padding(.horizontal, 6)
            .contentShape(Rectangle())
            .padding(.vertical, -6)
            .padding(.horizontal, -6)
        }
        .buttonStyle(.pressable)
        // A switch that cannot be used looks it.
        .opacity(isEnabled ? 1 : 0.4)
        .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
    }
}
