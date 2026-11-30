import BasaltCore
import SwiftUI

struct ChartSeries: Identifiable {
    let id: String
    let name: String
    let color: Tone
    let points: [TimedValue]
    /// An unfilled series is drawn as a line only.
    var filled = true
}

/// The key beside a series' name: a dot for one drawn filled, a short stroke for one drawn as a
/// bare line, so two close shades are still told apart by how they are drawn.
struct SeriesKey: View {
    let color: Tone
    var filled = true

    var body: some View {
        if filled {
            Circle().fill(color).frame(width: 6, height: 6)
        } else {
            Capsule().fill(color).frame(width: 10, height: 2)
        }
    }
}

/// The temperature axis: room temperature at the bottom and round numbers in whichever unit is
/// in use, growing in steps of 20 °C or 40 °F (20 / 40 / 60 °C, or 60 / 100 / 140 °F, at rest).
enum TemperatureAxis {
    /// The axis fits what was actually read: 20 to 60 °C on a cool Mac, taller only when the
    /// readings are. `peak` is the highest reading on the chart, in Celsius.
    static func bounds(fahrenheit: Bool, peak: Double?) -> (baseline: Double, top: Double) {
        if fahrenheit {
            let high = (peak ?? 0) * 9 / 5 + 32
            let top = min(260, max(100, ((high + 10) / 20).rounded(.up) * 20))
            return ((60.0 - 32) * 5 / 9, (top - 32) * 5 / 9)
        }
        return (20, min(120, max(40, (((peak ?? 0) + 5) / 10).rounded(.up) * 10)))
    }
}

enum ChartScale {
    /// A fixed top, e.g. 1 for a percentage that should always read against 100%.
    case fixed(Double)
    /// Grows to fit the data: never below `floor`, never above `cap`, rounded up to a tidy number.
    case auto(floor: Double, cap: Double = .infinity)
}

/// Rounds up to 1, 2 or 5 times a power of `base` so axis labels read cleanly.
func niceCeiling(_ value: Double, base: Double = 10) -> Double {
    guard value > 0, value.isFinite else { return 1 }
    let exponent = floor(log(value) / log(base))
    let magnitude = pow(base, exponent)
    let fraction = value / magnitude
    // Finer than powers of two, so a line is never squeezed into the bottom half of its plot.
    let steps: [Double] = base == 1024 ? [1, 1.5, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024] : [1, 1.5, 2, 3, 4, 5, 6, 8, 10]
    let nice = steps.first { fraction <= $0 } ?? base
    return nice * magnitude
}

/// A time-series chart: thin smooth lines over a faint fill, one axis, and a readout on hover.
struct TimeChart: View {
    let series: [ChartSeries]
    /// Seconds of history the plot spans, ending at `end`.
    let window: TimeInterval
    let end: Date
    var scale: ChartScale = .auto(floor: 0.2, cap: 1)
    /// The value at the bottom of the plot. Zero unless a reading never gets near it.
    var baseline: Double = 0
    var stacked = false
    /// Two series drawn either side of a centre line: the first above it, the second below.
    /// Direction is then read from position, so traffic in and out can never be confused.
    var mirrored = false
    /// Byte-style quantities pick axis steps on powers of 1024.
    var binary = false
    var format: (Double) -> String = { Fmt.percent($0) }
    /// Values to show in the legend instead of each series' own latest, when they must add up.
    var legendValues: [String]?
    /// Keep the legend's row even for one series, so charts in a grid start at the same height.
    var reserveLegend = false
    /// What to say in place of a line when there is nothing to draw.
    var emptyText = "No readings yet"
    var height: CGFloat = 170
    /// True when the plot may grow past `height` to fill a card that is taller for other reasons.
    var fillsHeight = false

    @State private var hover: CGPoint?
    /// What is under the pointer, for the row above the plot.
    @State private var hoverReading: Reading?
    /// The moment the chart ended at when the pointer arrived. While hovering, the plot holds
    /// still, so the reading under a resting pointer does not change beneath it.
    @State private var heldEnd: Date?
    /// The lines as they were when the pointer arrived; drawn instead of the live ones until it
    /// leaves, so nothing slides off the left edge or rescales under it.
    @State private var heldSeries: [ChartSeries]?
    @State private var heldTop: Double?
    /// The legend's figures from the same moment, so they describe the lines that are drawn.
    @State private var heldLegend: [String]?

    /// One gutter for every chart, so plots in a column end at the same x.
    private let gutter: CGFloat = 58
    private let footer: CGFloat = 18

    var body: some View {
        let series = heldSeries ?? self.series
        VStack(alignment: .leading, spacing: 10) {
            // One line gets a key too when it has a figure to show beside it.
            // One row above every plot. At rest it is the key; while pointing it is the reading
            // under the pointer. Nothing floats over the line being read, and nothing moves.
            if let hoverReading {
                readout(hoverReading)
            } else if !mirrored, series.count > 1 || legendValues != nil {
                legend
            } else {
                Color.clear.frame(height: 14)
            }
            GeometryReader { proxy in
                let size = proxy.size
                let plot = CGRect(x: 0, y: 4, width: max(1, size.width - gutter), height: max(1, size.height - footer - 4))
                let top = heldTop ?? topValue
                ZStack(alignment: .topLeading) {
                    Canvas { context, _ in
                        draw(&context, plot: plot, top: top, width: size.width)
                    }
                    if series.allSatisfy(\.points.isEmpty) {
                        // Bare gridlines say nothing; a chart with no line says why.
                        Text(emptyText)
                            .font(Typo.body)
                            .foregroundStyle(Shade.text3)
                            .multilineTextAlignment(.center)
                            .frame(width: plot.width, height: plot.height)
                            .offset(x: plot.minX, y: plot.minY)
                            .allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let point):
                        // Held only where there is something to read out: over the labels or an
                        // empty stretch the chart carries on.
                        if heldEnd == nil, self.reading(at: point.x, plot: plot) != nil {
                            heldEnd = end
                            heldSeries = self.series
                            heldTop = top
                            heldLegend = legendValues
                        }
                        hover = point
                        hoverReading = self.reading(at: point.x, plot: plot)
                    case .ended:
                        hover = nil
                        hoverReading = nil
                        heldEnd = nil
                        heldSeries = nil
                        heldTop = nil
                        heldLegend = nil
                    }
                }
                // The readout fades in once, then follows the pointer with no animation.
                // A window that is closed or hidden under a resting pointer never says the pointer
                // left, so the readout is cleared for it.
                .onReceive(NotificationCenter.default.publisher(for: Tip.dismissAll)) { _ in
                    hover = nil
                    hoverReading = nil
                    heldEnd = nil
                    heldSeries = nil
                    heldTop = nil
                    heldLegend = nil
                }
                // A different range is a different chart: nothing held carries over.
                .onChange(of: window) { _, _ in
                    heldEnd = nil
                    heldSeries = nil
                    heldTop = nil
                    heldLegend = nil
                }
            }
            .frame(minHeight: height, maxHeight: fillsHeight ? .infinity : height)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilitySummary)
    }

    // MARK: Layout

    private var topValue: Double {
        let series = heldSeries ?? self.series
        switch scale {
        case .fixed(let top):
            return top
        case .auto(let floor, let cap):
            var maximum = floor
            if stacked {
                let count = series.map(\.points.count).min() ?? 0
                for index in 0..<count {
                    maximum = max(maximum, series.reduce(0) { $0 + $1.points[index].value })
                }
            } else {
                for line in series {
                    maximum = max(maximum, line.points.map(\.value).max() ?? 0)
                }
            }
            return min(cap, niceCeiling(maximum, base: binary ? 1024 : 10))
        }
    }

    private var start: Date { (heldEnd ?? end).addingTimeInterval(-window) }

    private func x(_ date: Date, _ plot: CGRect) -> CGFloat {
        plot.minX + CGFloat(date.timeIntervalSince(start) / window) * plot.width
    }

    private func y(_ value: Double, _ plot: CGRect, _ top: Double, series index: Int = 0) -> CGFloat {
        let span = max(top - baseline, .leastNonzeroMagnitude)
        let fraction = CGFloat(min(1, max(0, (value - baseline) / span)))
        guard mirrored else { return plot.maxY - fraction * plot.height }
        return index == 0 ? plot.midY - fraction * plot.height / 2 : plot.midY + fraction * plot.height / 2
    }

    /// A gap longer than this means the Mac slept or sampling paused; the line breaks there.
    private var gapThreshold: TimeInterval {
        let series = heldSeries ?? self.series
        let spacings = series.first.map { line -> [TimeInterval] in
            zip(line.points.dropFirst(), line.points).map { $0.date.timeIntervalSince($1.date) }
        } ?? []
        let median = spacings.sorted().dropFirst(spacings.count / 2).first ?? 2
        // Minute-by-minute history can sit beside live samples, so a minute apart is never a gap.
        return max(median * 3.5, window / 40, window >= 300 ? 150 : 0)
    }

    // MARK: Drawing

    private func draw(_ context: inout GraphicsContext, plot: CGRect, top: Double, width: CGFloat) {
        let series = heldSeries ?? self.series
        // Three rules, each labelled: the floor, the middle and the top. Mirrored, the middle is
        // zero and both edges carry the same figure.
        for step in 0...2 {
            let fraction = Double(step) / 2
            let lineY = (plot.maxY - CGFloat(fraction) * plot.height).rounded() + 0.5
            var line = Path()
            line.move(to: CGPoint(x: plot.minX, y: lineY))
            line.addLine(to: CGPoint(x: plot.maxX, y: lineY))
            let isBase = mirrored ? step == 1 : step == 0
            context.stroke(line, with: .color(isBase ? Shade.lineStrong : Shade.line), style: StrokeStyle(lineWidth: 1, dash: isBase ? [] : [2, 3]))
            let value = mirrored ? (step == 1 ? 0 : top) : baseline + (top - baseline) * fraction
            let label = Self.axisLabel(format(value), isZero: value == 0)
            context.draw(Text(label).font(Typo.caption).foregroundStyle(Shade.text3), at: CGPoint(x: width, y: lineY), anchor: .trailing)
        }

        // Time labels on divisions that land on round times.
        let divisions = Self.divisions(for: window)
        for step in 0...divisions {
            let fraction = Double(step) / Double(divisions)
            // Held under the pointer, the right edge is a moment that has passed, and says which.
            let label = step == divisions ? (heldEnd.map { $0.formatted(.dateTime.hour().minute().second()) } ?? "now") : "−" + Self.span(window * (1 - fraction), of: window)
            let anchor: UnitPoint = step == 0 ? .topLeading : (step == divisions ? .topTrailing : .top)
            context.draw(Text(label).font(Typo.caption).foregroundStyle(Shade.text3), at: CGPoint(x: plot.minX + CGFloat(fraction) * plot.width, y: plot.maxY + 5), anchor: anchor)
        }

        var clipped = context
        clipped.clip(to: Path(plot.insetBy(dx: 0, dy: -2)))
        let threshold = gapThreshold

        if stacked {
            drawStacked(&clipped, plot: plot, top: top, threshold: threshold)
        } else {
            for (index, line) in series.enumerated() {
                let floorY = mirrored ? plot.midY : plot.maxY
                for segment in segments(line.points, threshold: threshold) {
                    let points = segment.map { CGPoint(x: x($0.date, plot), y: y($0.value, plot, top, series: index)) }
                    drawLine(&clipped, points: points, baseline: Array(repeating: floorY, count: points.count), color: line.color.a, filled: line.filled || mirrored, plot: plot,
                             fade: mirrored ? (index == 0 ? (plot.minY, plot.midY) : (plot.maxY, plot.midY)) : nil)
                }
                // The newest reading is marked, tying the end of the line to the figure above it.
                if heldEnd == nil, let last = line.points.last, end.timeIntervalSince(last.date) < threshold {
                    let center = CGPoint(x: x(last.date, plot), y: y(last.value, plot, top, series: index))
                    context.fill(Path(ellipseIn: CGRect(x: center.x - 4, y: center.y - 4, width: 8, height: 8)), with: .color(Shade.card))
                    context.fill(Path(ellipseIn: CGRect(x: center.x - 2.5, y: center.y - 2.5, width: 5, height: 5)), with: .color(line.color.a))
                }
            }
        }

        if mirrored, series.count == 2 {
            // Which half is which, said on the plot itself, over whatever the lines have drawn.
            // Each half is named once, here, with its figure: the legend row above stays blank.
            let figures = heldSeries == nil ? legendValues : heldLegend
            func caption(_ index: Int) -> String {
                let figure = figures.flatMap { index < $0.count ? $0[index] : nil } ?? series[index].points.last.map { format($0.value) }
                return figure.map { "\(series[index].name) \($0)" } ?? series[index].name
            }
            for (name, point, anchor) in [(caption(0), CGPoint(x: plot.minX + 4, y: plot.minY + 3), UnitPoint.topLeading),
                                          (caption(1), CGPoint(x: plot.minX + 4, y: plot.maxY - 3), UnitPoint.bottomLeading)] {
                let text = context.resolve(Text(name).font(Typo.caption).monospacedDigit().foregroundStyle(Shade.text2))
                let size = text.measure(in: plot.size)
                let origin = CGPoint(x: point.x - 3, y: anchor == .topLeading ? point.y - 1 : point.y - size.height - 1)
                context.fill(Path(roundedRect: CGRect(origin: origin, size: CGSize(width: size.width + 6, height: size.height + 2)), cornerRadius: 3), with: .color(Shade.card))
                context.draw(text, at: point, anchor: anchor)
            }
        }

        if let hover, let reading = reading(at: hover.x, plot: plot) {
            var rule = Path()
            rule.move(to: CGPoint(x: reading.x, y: plot.minY))
            rule.addLine(to: CGPoint(x: reading.x, y: plot.maxY))
            context.stroke(rule, with: .color(Shade.lineStrong), lineWidth: 1)
            var running = 0.0
            for (index, line) in series.enumerated() {
                let value = reading.values[index]
                let position = stacked ? running + value : value
                running += value
                let center = CGPoint(x: reading.x, y: y(position, plot, top, series: index))
                context.fill(Path(ellipseIn: CGRect(x: center.x - 4.5, y: center.y - 4.5, width: 9, height: 9)), with: .color(Shade.card))
                context.fill(Path(ellipseIn: CGRect(x: center.x - 3, y: center.y - 3, width: 6, height: 6)), with: .color(line.color.a))
            }
        }
    }

    private func drawStacked(_ context: inout GraphicsContext, plot: CGRect, top: Double, threshold: TimeInterval) {
        let series = heldSeries ?? self.series
        guard let first = series.first else { return }
        let count = series.map(\.points.count).min() ?? 0
        guard count > 0 else { return }
        let base = Array(first.points.prefix(count))
        var ranges: [Range<Int>] = []
        var rangeStart = 0
        for index in 1..<max(1, count) where base[index].date.timeIntervalSince(base[index - 1].date) > threshold {
            ranges.append(rangeStart..<index)
            rangeStart = index
        }
        ranges.append(rangeStart..<count)

        for range in ranges {
            var lower = [Double](repeating: 0, count: range.count)
            for line in series {
                let values = range.map { line.points[$0].value }
                let upper = zip(lower, values).map { $0 + $1 }
                let points = range.enumerated().map { offset, index in
                    CGPoint(x: x(base[index].date, plot), y: y(upper[offset], plot, top))
                }
                let floorLine = lower.map { y($0, plot, top) }
                drawLine(&context, points: points, baseline: floorLine, color: line.color.a, filled: true, plot: plot)
                lower = upper
                // The newest reading is marked on the top of the stack, as on every other chart.
                if heldEnd == nil, line.id == series.last?.id, range.upperBound == count, let last = points.last,
                   end.timeIntervalSince(base[count - 1].date) < threshold {
                    context.fill(Path(ellipseIn: CGRect(x: last.x - 4, y: last.y - 4, width: 8, height: 8)), with: .color(Shade.card))
                    context.fill(Path(ellipseIn: CGRect(x: last.x - 2.5, y: last.y - 2.5, width: 5, height: 5)), with: .color(line.color.a))
                }
            }
        }
    }

    /// `fade` is where the fill is densest and where it runs out; by default top to bottom.
    private func drawLine(_ context: inout GraphicsContext, points: [CGPoint], baseline: [CGFloat], color: Color, filled: Bool, plot: CGRect, fade: (from: CGFloat, to: CGFloat)? = nil) {
        guard let first = points.first else { return }
        if points.count == 1 {
            // A lone reading is a dot big enough to find.
            context.fill(Path(ellipseIn: CGRect(x: first.x - 4, y: first.y - 4, width: 8, height: 8)), with: .color(Shade.card))
            context.fill(Path(ellipseIn: CGRect(x: first.x - 2.5, y: first.y - 2.5, width: 5, height: 5)), with: .color(color))
            return
        }
        let line = Self.smoothPath(points)
        if filled {
            var area = line
            let flat = baseline.allSatisfy { abs($0 - baseline[0]) < 0.5 }
            if flat {
                area.addLine(to: CGPoint(x: points[points.count - 1].x, y: baseline[0]))
                area.addLine(to: CGPoint(x: points[0].x, y: baseline[0]))
            } else {
                for point in zip(points, baseline).map({ CGPoint(x: $0.x, y: $1) }).reversed() { area.addLine(to: point) }
            }
            area.closeSubpath()
            let gradient = Gradient(colors: [color.opacity(0.24), color.opacity(0.03)])
            context.fill(area, with: .linearGradient(gradient, startPoint: CGPoint(x: 0, y: fade?.from ?? plot.minY), endPoint: CGPoint(x: 0, y: fade?.to ?? plot.maxY)))
        }
        context.stroke(line, with: .color(color), style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))
    }

    /// A monotone cubic curve through the points: smooth, but it never overshoots a reading.
    nonisolated static func smoothPath(_ points: [CGPoint]) -> Path {
        var path = Path()
        guard let first = points.first else { return path }
        path.move(to: first)
        guard points.count > 2 else {
            for point in points.dropFirst() { path.addLine(to: point) }
            return path
        }
        let n = points.count
        var slopes = [CGFloat](repeating: 0, count: n - 1)
        for i in 0..<n - 1 {
            let dx = points[i + 1].x - points[i].x
            slopes[i] = dx == 0 ? 0 : (points[i + 1].y - points[i].y) / dx
        }
        var tangents = [CGFloat](repeating: 0, count: n)
        tangents[0] = slopes[0]
        tangents[n - 1] = slopes[n - 2]
        for i in 1..<n - 1 {
            tangents[i] = slopes[i - 1] * slopes[i] <= 0 ? 0 : (slopes[i - 1] + slopes[i]) / 2
        }
        for i in 0..<n - 1 {
            if slopes[i] == 0 {
                tangents[i] = 0
                tangents[i + 1] = 0
                continue
            }
            let a = tangents[i] / slopes[i]
            let b = tangents[i + 1] / slopes[i]
            let sum = a * a + b * b
            if sum > 9 {
                let t = 3 / sum.squareRoot()
                tangents[i] = t * a * slopes[i]
                tangents[i + 1] = t * b * slopes[i]
            }
        }
        for i in 0..<n - 1 {
            let dx = (points[i + 1].x - points[i].x) / 3
            path.addCurve(
                to: points[i + 1],
                control1: CGPoint(x: points[i].x + dx, y: points[i].y + tangents[i] * dx),
                control2: CGPoint(x: points[i + 1].x - dx, y: points[i + 1].y - tangents[i + 1] * dx)
            )
        }
        return path
    }

    private func segments(_ points: [TimedValue], threshold: TimeInterval) -> [[TimedValue]] {
        var result: [[TimedValue]] = []
        var current: [TimedValue] = []
        for point in points {
            if let last = current.last, point.date.timeIntervalSince(last.date) > threshold {
                result.append(current)
                current = []
            }
            current.append(point)
        }
        if !current.isEmpty { result.append(current) }
        return result
    }

    /// Axis ticks are round numbers, so they are written round: a plain "0" at the baseline, and
    /// "2 MB/s" or "50 W" rather than the "2.0 MB/s" and "50.0 W" a live figure would show.
    static func axisLabel(_ text: String, isZero: Bool) -> String {
        if isZero { return "0" }
        let end = text.firstIndex(where: { !($0.isNumber || $0 == "." || $0 == "−" || $0 == "-") }) ?? text.endIndex
        var number = String(text[..<end])
        guard number.contains(".") else { return text }
        while number.hasSuffix("0") { number.removeLast() }
        if number.hasSuffix(".") { number.removeLast() }
        return number + text[end...]
    }

    /// How many equal parts to split the time axis into so every label is a round number.
    static func divisions(for window: TimeInterval) -> Int {
        // A year is split into quarters, labelled in months.
        if window >= 360 * 86400 { return 4 }
        let round: Set<TimeInterval> = [5, 10, 15, 20, 30, 60, 120, 180, 300, 600, 900, 1200, 1800, 3600, 7200, 10800,
                                        14400, 21600, 43200, 86400, 2 * 86400, 5 * 86400, 10 * 86400, 30 * 86400]
        for count in [4, 5, 3, 6, 7] where round.contains(window / Double(count)) {
            return count
        }
        return 2
    }

    /// A length of time as an axis label, in the unit its whole axis is counted in: a 24-hour
    /// axis reads in hours all the way across, and a year's in months.
    static func span(_ raw: TimeInterval, of window: TimeInterval = 0) -> String {
        let seconds = raw.rounded()
        if window >= 360 * 86400 {
            return "\(Int((seconds / (window / 12)).rounded()))mo"
        }
        // One unit for the whole axis, taken from its smallest step: "−60s … −15s", "−60m … −15m".
        if window > 0 {
            let step = window / Double(divisions(for: window))
            if step < 60 { return "\(Int(seconds))s" }
            if step < 3600 { return "\(Int((seconds / 60).rounded()))m" }
            if step < 86400 { return "\(Int((seconds / 3600).rounded()))h" }
            return "\(Int((seconds / 86400).rounded()))d"
        }
        if seconds >= 86400, window > 2 * 86400 || window == 0 {
            let days = seconds / 86400
            return days == days.rounded() ? "\(Int(days))d" : String(format: "%.1fd", days)
        }
        if seconds >= 3600 {
            let hours = seconds / 3600
            return hours == hours.rounded() ? "\(Int(hours))h" : String(format: "%.1fh", hours)
        }
        if seconds >= 60 {
            let minutes = seconds / 60
            return minutes == minutes.rounded() ? "\(Int(minutes))m" : String(format: "%.1fm", minutes)
        }
        return "\(Int(seconds))s"
    }

    // MARK: Hover

    private struct Reading {
        let x: CGFloat
        let date: Date
        let values: [Double]
    }

    private func reading(at pointerX: CGFloat, plot: CGRect) -> Reading? {
        let series = heldSeries ?? self.series
        guard let reference = series.first?.points, !reference.isEmpty, pointerX <= plot.maxX + 6 else { return nil }
        let target = start.addingTimeInterval(Double((pointerX - plot.minX) / plot.width) * window)
        var best = 0
        var bestDistance = Double.infinity
        for (index, point) in reference.enumerated() {
            let distance = abs(point.date.timeIntervalSince(target))
            if distance < bestDistance {
                bestDistance = distance
                best = index
            }
        }
        // Over a stretch with no readings there is nothing to read out.
        guard bestDistance <= gapThreshold else { return nil }
        let date = reference[best].date
        let values = series.map { line -> Double in
            if best < line.points.count, line.points[best].date == date { return line.points[best].value }
            return line.points.min { abs($0.date.timeIntervalSince(date)) < abs($1.date.timeIntervalSince(date)) }?.value ?? 0
        }
        return Reading(x: x(date, plot), date: date, values: values)
    }

    /// The reading under the pointer, in the legend's place and in its form.
    private func readout(_ reading: Reading) -> some View {
        let series = heldSeries ?? self.series
        return HStack(spacing: 14) {
            Text(Self.timeLabel(reading.date, window: window))
                .font(Typo.caption)
                .monospacedDigit()
                .foregroundStyle(Shade.text2)
            ForEach(Array(series.enumerated()), id: \.element.id) { index, line in
                HStack(spacing: 6) {
                    SeriesKey(color: line.color, filled: line.filled || mirrored)
                    Text(line.name).font(Typo.caption).foregroundStyle(Shade.text2)
                    Text(format(reading.values[index])).font(Typo.captionStrong).monospacedDigit()
                }
            }
            if stacked, series.count > 1 {
                HStack(spacing: 6) {
                    Text("Total").font(Typo.caption).foregroundStyle(Shade.text2)
                    Text(format(reading.values.reduce(0, +))).font(Typo.captionStrong).monospacedDigit()
                }
            }
        }
        .lineLimit(1)
        .frame(height: 14)
    }

    /// When a reading was taken. Seconds on the short ranges; the day as well whenever it was
    /// not today, so 23:10 last night is never mistaken for tonight.
    static func timeLabel(_ date: Date, window: TimeInterval) -> String {
        let time = window > 3600 ? date.formatted(.dateTime.hour().minute()) : date.formatted(.dateTime.hour().minute().second())
        let calendar = Calendar.current
        if calendar.isDateInToday(date) { return time }
        if calendar.isDateInYesterday(date) { return "Yesterday \(time)" }
        return date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated)) + " " + time
    }

    private var legend: some View {
        let series = heldSeries ?? self.series
        let legendValues = heldSeries == nil ? self.legendValues : heldLegend
        return HStack(spacing: 14) {
            ForEach(Array(series.enumerated()), id: \.element.id) { index, line in
                HStack(spacing: 6) {
                    SeriesKey(color: line.color, filled: line.filled || mirrored)
                    Text(line.name).font(Typo.caption).foregroundStyle(Shade.text2)
                    if let legendValues, index < legendValues.count {
                        Text(legendValues[index]).font(Typo.captionStrong).monospacedDigit()
                    } else if let last = line.points.last {
                        Text(format(last.value)).font(Typo.captionStrong).monospacedDigit()
                    }
                }
            }
        }
        .frame(height: 14)
    }

    private var accessibilitySummary: String {
        let series = heldSeries ?? self.series
        let legendValues = heldSeries == nil ? self.legendValues : heldLegend
        // The same figures the legend shows, and which half each is in when mirrored.
        return series.enumerated().map { index, line in
            let value = legendValues.flatMap { index < $0.count ? $0[index] : nil } ?? line.points.last.map { format($0.value) } ?? "no data"
            return "\(line.name)\(mirrored ? (index == 0 ? ", above the line" : ", below the line") : ""): \(value)"
        }.joined(separator: ", ")
    }
}

/// The average of a line over time, and the area under it. Each stretch between two readings
/// counts for as long as it lasted, and a stretch with no readings (the Mac asleep, sampling
/// paused) counts for nothing rather than being bridged.
func timeWeighted(_ points: [TimedValue]) -> (mean: Double, area: Double)? {
    guard points.count > 1 else { return points.first.map { ($0.value, 0) } }
    let spacings = zip(points.dropFirst(), points).map { $0.date.timeIntervalSince($1.date) }
    let median = spacings.sorted()[spacings.count / 2]
    let gap = max(median * 3.5, 150)
    var area = 0.0, covered = 0.0
    for (previous, next) in zip(points, points.dropFirst()) {
        let seconds = next.date.timeIntervalSince(previous.date)
        guard seconds > 0, seconds <= gap else { continue }
        area += (previous.value + next.value) / 2 * seconds
        covered += seconds
    }
    guard covered > 0 else { return nil }
    return (area / covered, area)
}

/// A tiny trend line with no axes. It is scaled to its own range with headroom, so a steady
/// reading sits mid-height rather than on the floor or the ceiling.
struct Sparkline: View {
    let values: [Double]
    let color: Tone
    /// The smallest range the line is stretched over, so noise isn't blown up into drama.
    var minSpan: Double = 0.1
    /// How many readings fill the width. With fewer, the line starts part-way across and grows
    /// in from the right, as the charts do, instead of a few seconds being stretched into a trend.
    var slots: Int?

    var body: some View {
        Canvas { context, size in
            let values = slots.map { Array(self.values.suffix($0)) } ?? self.values
            guard values.count > 1, let low = values.min(), let high = values.max() else {
                // Nothing to trace yet: a quiet floor line keeps the slot from looking broken.
                var floor = Path()
                floor.move(to: CGPoint(x: 0, y: size.height - 1))
                floor.addLine(to: CGPoint(x: size.width, y: size.height - 1))
                context.stroke(floor, with: .color(Shade.track), lineWidth: 1)
                return
            }
            let span = max(high - low, minSpan)
            let middle = (high + low) / 2
            let bottom = max(0, middle - span * 0.7)
            let top = bottom + span * 1.4
            let step = size.width / CGFloat(max(slots ?? values.count, values.count) - 1)
            let origin = size.width - CGFloat(values.count - 1) * step
            let points = values.enumerated().map { index, value in
                CGPoint(x: origin + CGFloat(index) * step, y: size.height - 1 - CGFloat((value - bottom) / (top - bottom)) * (size.height - 2))
            }
            let line = TimeChart.smoothPath(points)
            var area = line
            area.addLine(to: CGPoint(x: size.width, y: size.height))
            area.addLine(to: CGPoint(x: origin, y: size.height))
            area.closeSubpath()
            context.fill(area, with: .linearGradient(Gradient(colors: [color.a.opacity(0.18), color.a.opacity(0)]), startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
            context.stroke(line, with: .color(color.a), style: StrokeStyle(lineWidth: 1.3, lineCap: .round, lineJoin: .round))
        }
        .accessibilityHidden(true)
    }
}

/// A thin rounded meter.
struct MeterBar: View {
    let fraction: Double
    let color: Tone
    var height: CGFloat = 4

    var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(Shade.track)
                Capsule()
                    .fill(color)
                    .frame(width: fraction > 0.002 ? max(height, proxy.size.width * CGFloat(min(1, max(0, fraction)))) : 0)
            }
        }
        .frame(height: height)
        .accessibilityHidden(true)
    }
}

struct BarSegment: Identifiable {
    let id: String
    let label: String
    let value: Double
    let color: Color
    /// Drawn as a ring in the key, for a segment whose own colour is too dark to see as a dot.
    var outlined = false
}

/// One stacked bar of rounded segments with small gaps, and the share of each beneath it.
struct SegmentedBar: View {
    let segments: [BarSegment]
    let total: Double
    var height: CGFloat = 6
    /// The percentage under each segment, when the caller needs them to agree with a figure
    /// shown elsewhere. Otherwise they are worked out here, and always add up to 100.
    var shares: [Int]?
    var format: (Double) -> String

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            GeometryReader { proxy in
                let visible = segments.filter { $0.value > 0 }
                let rest = max(0, total - visible.reduce(0) { $0 + $1.value })
                let count = visible.count + (rest > 0 ? 1 : 0)
                let usable = max(0, proxy.size.width - CGFloat(max(0, count - 1)) * 3)
                HStack(spacing: 3) {
                    ForEach(visible) { segment in
                        Capsule()
                            .fill(segment.color)
                            .frame(width: max(height, usable * CGFloat(segment.value / max(total, 1))))
                    }
                    if rest > 0 {
                        Capsule().fill(Shade.track)
                    }
                }
            }
            .frame(height: height)
            .accessibilityHidden(true)

            let percentages = shares ?? Fmt.shares(segments.map(\.value))
            HStack(alignment: .top, spacing: 0) {
                ForEach(Array(segments.enumerated()), id: \.element.id) { index, segment in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 5) {
                            if segment.outlined {
                                Circle().strokeBorder(Shade.text3, lineWidth: 1).frame(width: 6, height: 6)
                            } else {
                                Circle().fill(segment.color).frame(width: 6, height: 6)
                            }
                            Text(segment.label).label().lineLimit(1)
                        }
                        Text("\(index < percentages.count ? percentages[index] : 0)%")
                            .font(Typo.value)
                            .monospacedDigit()
                        Text(format(segment.value)).font(Typo.caption).foregroundStyle(Shade.text3).monospacedDigit()
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, index == 0 ? 0 : 14)
                    .overlay(alignment: .leading) {
                        if index > 0 { Rectangle().fill(Shade.line).frame(width: 1) }
                    }
                }
            }
        }
    }
}

/// One bar per core, grouped by core type, fastest first. The bars share the full width of
/// their card, with a wider gap between groups.
struct CoreBars: View {
    /// A core's name as the bars group them: its kind and its place within that kind.
    static func name(of core: CoreLoad, among cores: [CoreLoad]) -> String {
        let place = cores.filter { $0.kind == core.kind }.firstIndex { $0.id == core.id } ?? 0
        return "\(core.kind.label) core \(place + 1)"
    }

    let cores: [CoreLoad]
    var height: CGFloat = 84

    private let barGap: CGFloat = 4
    private let groupGap: CGFloat = 20

    private var groups: [(kind: CoreKind, cores: [CoreLoad])] {
        let kinds = Array(Set(cores.map(\.kind))).sorted { $0.rank > $1.rank }
        return kinds.map { kind in (kind, cores.filter { $0.kind == kind }) }
    }

    var body: some View {
        let groups = groups
        GeometryReader { proxy in
            let height = max(self.height, proxy.size.height - 24)
            let gaps = groupGap * CGFloat(max(0, groups.count - 1)) + barGap * CGFloat(max(0, cores.count - groups.count))
            let bar = max(4, min(56, (proxy.size.width - gaps) / CGFloat(max(1, cores.count))))
            HStack(alignment: .top, spacing: groupGap) {
                ForEach(groups, id: \.kind) { group in
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(alignment: .bottom, spacing: barGap) {
                            ForEach(Array(group.cores.enumerated()), id: \.element.id) { index, core in
                                CoreColumn(core: core, name: "\(group.kind.label) core \(index + 1)", height: height)
                                    .frame(width: bar)
                            }
                        }
                        HStack(spacing: 5) {
                            Text(group.kind.label).label()
                            let average = group.cores.reduce(0) { $0 + $1.total } / Double(max(1, group.cores.count))
                            Text(Fmt.percent(average)).font(Typo.captionStrong).monospacedDigit()
                        }
                        .fixedSize()
                    }
                }
            }
        }
        .frame(minHeight: height + 24, maxHeight: .infinity)
    }
}

private struct CoreColumn: View {
    let core: CoreLoad
    /// Its place within its own kind, which is how the bars are grouped: "Performance core 2".
    let name: String
    let height: CGFloat

    var body: some View {
        let description = "\(name): \(Fmt.percent(core.total))"
        ZStack(alignment: .bottom) {
            // The track is quieter than the data it holds.
            RoundedRectangle(cornerRadius: 3, style: .continuous).fill(Shade.raised)
            // One column, system stacked on user, clipped to a single rounded shape: at low
            // load it is a short bar, never two floating slivers.
            let total = max(2, height * CGFloat(min(1, core.total)))
            VStack(spacing: 0) {
                Rectangle().fill(Hue.cpu.second).frame(height: total * CGFloat(core.total > 0 ? core.system / core.total : 0))
                Rectangle().fill(Hue.cpu)
            }
            .frame(height: total)
            .clipShape(RoundedRectangle(cornerRadius: min(3, total / 2), style: .continuous))
        }
        .frame(height: height)
        .tip(description, above: true)
        .accessibilityElement()
        .accessibilityLabel(description)
    }
}
