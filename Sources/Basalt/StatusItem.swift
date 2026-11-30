import AppKit
import BasaltCore
import SwiftUI

/// Draws the menu bar reading as a template image so it adapts to any menu bar appearance.
@MainActor
enum StatusRenderer {
    private static let height: CGFloat = 22
    /// How many recent CPU readings the mini graph shows.
    fileprivate nonisolated static let barCount = 10
    private static let valueFont = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
    private static let smallFont = NSFont.monospacedDigitSystemFont(ofSize: 9, weight: .medium)
    /// The gap between one reading and the next.
    private static let gap: CGFloat = 10

    private enum Piece {
        case symbol(NSImage)
        case text(NSAttributedString, width: CGFloat)
        /// Download over upload: an arrow column, then figures right-aligned in their own column.
        case traffic(up: NSAttributedString, down: NSAttributedString, arrows: CGFloat, figures: CGFloat)
        case bars([Double])
        /// Basalt's own mark: the L of its icon.
        case mark
        case space(CGFloat)

        var width: CGFloat {
            switch self {
            case .symbol(let image): return image.size.width
            case .text(_, let width): return width
            case .traffic(_, _, let arrows, let figures): return arrows + figures
            case .bars: return CGFloat(StatusRenderer.barCount) * 3 - 1
            case .mark: return 14
            case .space(let width): return width
            }
        }
    }

    /// What each reading says, in the order the menu bar shows them. The image and the
    /// VoiceOver label are both built from this, so they can never disagree.
    private static func readings(_ store: Store) -> [(reading: MenuBarReading, text: String, spoken: String)] {
        let settings = store.settings
        let snapshot = store.snapshot
        var result: [(MenuBarReading, String, String)] = []
        for reading in settings.menuBarReadings {
            switch reading {
            case .cpu:
                result.append((reading, Fmt.percent(snapshot.cpu.total), "CPU \(Fmt.percent(snapshot.cpu.total))"))
            case .memory:
                result.append((reading, Fmt.percent(snapshot.memory.usedFraction), "memory \(Fmt.percent(snapshot.memory.usedFraction))"))
            case .gpu:
                guard snapshot.gpu.available else { continue }
                result.append((reading, Fmt.percent(snapshot.gpu.utilization), "GPU \(Fmt.percent(snapshot.gpu.utilization))"))
            case .network:
                result.append((reading, "", "network \(Fmt.rate(snapshot.network.downRate)) down, \(Fmt.rate(snapshot.network.upRate)) up"))
            case .temperature:
                guard let hottest = snapshot.sensors.hottest else { continue }
                let full = Fmt.temperature(hottest.celsius, fahrenheit: settings.fahrenheit)
                // The unit letter is dropped: the degree sign is enough beside a thermometer.
                result.append((reading, String(full.dropLast()), "temperature \(full)"))
            case .battery:
                guard snapshot.battery.present else { continue }
                result.append((reading, "\(snapshot.battery.percent)%", "battery \(snapshot.battery.percent)%" + (snapshot.battery.isCharging ? ", charging" : "")))
            case .power:
                guard let power = snapshot.battery.systemPower else { continue }
                // Whole watts: the menu bar has no room for the decimals the window shows.
                result.append((reading, "\(Fmt.whole(power)) W", "power \(Fmt.whole(power)) watts"))
            }
        }
        return result
    }

    /// `sticky: false` draws the item without touching the widths the real one is holding, for
    /// previews and measurements.
    static func image(store: Store, sticky: Bool = true) -> NSImage {
        var pieces: [Piece] = []
        // Until the first reading is in, the item is the app's mark, not a row of zeros.
        let shown = store.hasData ? readings(store) : []

        for (reading, text, _) in shown {
            if !pieces.isEmpty { pieces.append(.space(gap)) }
            switch reading {
            case .cpu where store.settings.menuBarGraph:
                pieces.append(.bars(store.recent(.cpu, count: barCount * MenuBarLayout.readingsPerBar(interval: store.settings.updateInterval, count: barCount))))
                pieces.append(.space(4))
                pieces.append(value(text, for: reading, at: store.snapshot.date, sticky: sticky))
            case .network:
                // "5KB", not "5K": with a unit it cannot be taken for anything but a rate.
                let up = attributed(Fmt.compactRate(store.snapshot.network.upRate) + "B", font: smallFont)
                let down = attributed(Fmt.compactRate(store.snapshot.network.downRate) + "B", font: smallFont)
                // As wide as the wider figure, held steady like the other readings.
                var slot = slots[.network] ?? MenuBarLayout.StickyWidth()
                let figures = slot.width(for: Double(ceil(max(up.size().width, down.size().width))), at: store.snapshot.date)
                if sticky { slots[.network] = slot }
                pieces.append(.traffic(up: up, down: down, arrows: width(of: "↓", font: smallFont) + 1.5, figures: CGFloat(figures)))
            case .gpu, .cpu:
                // No symbol tells the processors apart at this size; their three letters do.
                let label = attributed(reading == .gpu ? "GPU" : "CPU", font: smallFont)
                pieces.append(.text(label, width: ceil(label.size().width)))
                pieces.append(.space(3))
                pieces.append(value(text, for: reading, at: store.snapshot.date, sticky: sticky))
            default:
                if let symbol = symbol(glyph(for: reading, store: store)) {
                    pieces.append(.symbol(symbol))
                    // Charging is said beside the level, which the battery's own fill keeps showing.
                    if reading == .battery, store.snapshot.battery.isCharging, let bolt = self.symbol("bolt.fill", size: 8) {
                        pieces.append(.space(1))
                        pieces.append(.symbol(bolt))
                    }
                    pieces.append(.space(3))
                }
                pieces.append(value(text, for: reading, at: store.snapshot.date, sticky: sticky))
            }
        }

        // With no readings chosen, or none taken yet, the item is the app's mark.
        if pieces.isEmpty { pieces = [.mark] }
        // Paused, what follows is old: a pause mark leads at full strength, and the rest, the
        // app's mark included, is drawn faint.
        let paused = store.paused
        var faintFrom = 0
        if paused, let glyph = symbol("pause.fill", size: 8) {
            pieces.insert(.space(4), at: 0)
            pieces.insert(.symbol(glyph), at: 0)
            faintFrom = 2
        }

        let total = pieces.reduce(0) { $0 + $1.width }
        let draw = { (context: CGContext) in
            var cursor: CGFloat = 0
            for (index, piece) in pieces.enumerated() {
                context.setAlpha(paused && index >= faintFrom ? 0.45 : 1)
                switch piece {
                case .symbol(let symbol):
                    symbol.draw(in: NSRect(x: cursor, y: (height - symbol.size.height) / 2, width: symbol.size.width, height: symbol.size.height))
                case .text(let string, _):
                    // The value sits right beside its icon.
                    // On a whole point, so the digits are sharp on a standard display.
                    string.draw(at: NSPoint(x: cursor, y: ((height - string.size().height) / 2).rounded()))
                case .traffic(let up, let down, let arrows, let figures):
                    // Download over upload, as everywhere else in the app; the figures share a
                    // right edge, so their units line up.
                    let rowHeight = up.size().height
                    let upper = height / 2
                    let lower = (height / 2 - rowHeight).rounded()
                    attributed("↓", font: smallFont).draw(at: NSPoint(x: cursor, y: upper))
                    attributed("↑", font: smallFont).draw(at: NSPoint(x: cursor, y: lower))
                    down.draw(at: NSPoint(x: cursor + arrows + figures - down.size().width, y: upper))
                    up.draw(at: NSPoint(x: cursor + arrows + figures - up.size().width, y: lower))
                case .bars(let values):
                    // The last minute. Each bar stands in a faint full-height track, so an idle
                    // Mac reads as a quiet meter with a low fill, not as a row of dots.
                    let perBar = MenuBarLayout.readingsPerBar(interval: store.settings.updateInterval, count: barCount)
                    let padded = MenuBarLayout.bars(values, count: barCount, perBar: perBar)
                    // Bars from before the first reading are a track with nothing in it.
                    let real = Int((Double(values.count) / Double(max(1, perBar))).rounded(.up))
                    for (index, value) in padded.enumerated() {
                        let x = cursor + CGFloat(index) * 3
                        NSColor.black.withAlphaComponent(0.14).setFill()
                        NSRect(x: x, y: 4, width: 2, height: 14).fill()
                        guard index >= padded.count - real else { continue }
                        // Whole points, two at the least, so an idle Mac is a low even fill.
                        NSColor.black.setFill()
                        NSRect(x: x, y: 4, width: 2, height: max(2, MenuBarLayout.barHeight(value, full: 14).rounded())).fill()
                    }
                case .mark:
                    // The icon's L: a tall stem and a foot, on whole points so both are sharp on
                    // a standard display.
                    NSColor.black.setFill()
                    // One joined shape, so it reads as a letter and not as a bar beside a dash.
                    let glyph = NSBezierPath(roundedRect: NSRect(x: cursor + 1, y: 5, width: 4, height: 12), xRadius: 2, yRadius: 2)
                    glyph.append(NSBezierPath(roundedRect: NSRect(x: cursor + 1, y: 5, width: 11, height: 4), xRadius: 2, yRadius: 2))
                    glyph.append(NSBezierPath(rect: NSRect(x: cursor + 1, y: 5, width: 3, height: 3)))
                    glyph.windingRule = .nonZero
                    glyph.fill()
                case .space:
                    break
                }
                cursor += piece.width
            }
        }
        // Drawn here and now, on the main thread, into bitmaps for standard and Retina
        // displays. Nothing is left for AppKit to call back into later from another thread.
        let size = NSSize(width: ceil(total), height: height)
        let image = NSImage(size: size)
        for scale in [1, 2] {
            guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale,
                                             bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                             colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
                  let context = NSGraphicsContext(bitmapImageRep: rep) else { continue }
            rep.size = size
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = context
            context.cgContext.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
            draw(context.cgContext)
            NSGraphicsContext.restoreGraphicsState()
            image.addRepresentation(rep)
        }
        image.isTemplate = true
        return image
    }

    /// How wide the item is with the current choices, for Settings to warn about.
    static func width(store: Store) -> CGFloat {
        image(store: store, sticky: false).size.width
    }

    static func accessibilityLabel(store: Store) -> String {
        let spoken = store.hasData ? readings(store).map(\.spoken) : []
        guard let first = spoken.first else { return "Basalt\(store.paused ? ", paused" : ""). \(store.health.headline)." }
        // The first reading keeps its capital ("CPU", "GPU") or gains one ("Memory").
        let lead = first.prefix(1).uppercased() + first.dropFirst()
        return "Basalt\(store.paused ? ", paused" : ""). " + ([lead] + spoken.dropFirst()).joined(separator: ", ") + ". \(store.health.headline)."
    }

    /// The symbol beside a reading: the same one its page has in the sidebar.
    private static func glyph(for reading: MenuBarReading, store: Store) -> String {
        if reading == .battery {
            return BatteryGlyph.name(percent: store.snapshot.battery.percent, charging: store.snapshot.battery.isCharging)
        }
        return reading.symbol
    }

    // MARK: Width that holds still

    private static var slots: [MenuBarReading: MenuBarLayout.StickyWidth] = [:]

    /// A value in a slot exactly as wide as the text, which widens at once when a figure gains a
    /// digit and narrows only after a minute without needing the room. The item neither leaves
    /// a gap after a short figure nor twitches each time a reading crosses 9 to 10.
    private static func value(_ text: String, for reading: MenuBarReading, at date: Date, sticky: Bool) -> Piece {
        let string = attributed(text, font: valueFont)
        var slot = slots[reading] ?? MenuBarLayout.StickyWidth()
        let width = slot.width(for: Double(ceil(string.size().width)), at: date)
        if sticky { slots[reading] = slot }
        return .text(string, width: CGFloat(width))
    }

    private static func attributed(_ text: String, font: NSFont) -> NSAttributedString {
        NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor.black])
    }

    private static func width(of template: String, font: NSFont) -> CGFloat {
        ceil(attributed(template, font: font).size().width)
    }

    private static var symbolCache: [String: NSImage] = [:]

    private static func symbol(_ name: String, size: CGFloat = 11.5) -> NSImage? {
        let key = "\(name)-\(size)"
        if let cached = symbolCache[key] { return cached }
        let configuration = NSImage.SymbolConfiguration(pointSize: size, weight: .medium)
        guard let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(configuration) else { return nil }
        symbolCache[key] = image
        return image
    }
}

/// The battery symbol whose fill is nearest the real charge.
enum BatteryGlyph {
    /// Always the level: a battery charging at 12% must not be drawn full. That it is charging
    /// is said in words wherever the glyph appears.
    static func name(percent: Int, charging: Bool = false) -> String {
        switch percent {
        case 88...: return "battery.100percent"
        case 63..<88: return "battery.75percent"
        case 38..<63: return "battery.50percent"
        case 13..<38: return "battery.25percent"
        default: return "battery.0percent"
        }
    }
}
