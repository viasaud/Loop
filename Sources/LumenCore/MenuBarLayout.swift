import Foundation

/// The arithmetic behind the menu bar item, kept apart from the drawing so it can be tested.
public enum MenuBarLayout {
    /// The height of one bar in the mini CPU graph.
    ///
    /// The scale is a square root: a Mac spends most of its life under 15%, where a straight
    /// scale would draw every bar the same stub. Here 4% is a fifth of the height, 25% is half
    /// and 100% is all of it, and nothing is ever shorter than a visible point.
    public static func barHeight(_ fraction: Double, full: Double) -> Double {
        let clamped = fraction.isFinite ? min(1, max(0, fraction)) : 0
        return max(1, (clamped.squareRoot() * full).rounded())
    }

    /// The graph's bars from recent readings: `count` bars, each the busiest of `perBar`
    /// readings, newest last, with empty bars on the left until there are enough readings.
    public static func bars(_ values: [Double], count: Int, perBar: Int) -> [Double] {
        let size = max(1, perBar)
        var peaks: [Double] = []
        var index = values.count
        while index > 0, peaks.count < count {
            let from = max(0, index - size)
            peaks.insert(values[from..<index].max() ?? 0, at: 0)
            index = from
        }
        return Array(repeating: 0, count: max(0, count - peaks.count)) + peaks
    }

    /// How many readings go into each bar so the graph always spans a minute, whatever the
    /// update interval.
    public static func readingsPerBar(interval: Double, count: Int) -> Int {
        max(1, Int((60 / Double(max(1, count)) / max(0.5, interval)).rounded()))
    }

    /// A width that grows the moment more room is needed and shrinks only after it has gone
    /// unused for a while.
    public struct StickyWidth: Sendable {
        public private(set) var current: Double = 0
        private var neededUntil = Date.distantPast
        /// How long a wider width is kept after it was last needed.
        public var hold: TimeInterval

        public init(hold: TimeInterval = 60) {
            self.hold = hold
        }

        public mutating func width(for natural: Double, at date: Date) -> Double {
            let clockWentBack = date < neededUntil.addingTimeInterval(-hold - 1)
            if natural >= current {
                // In use right now: widen at once, and start the hold again.
                current = natural
                neededUntil = date.addingTimeInterval(hold)
            } else if date >= neededUntil || clockWentBack {
                current = natural
                neededUntil = date.addingTimeInterval(hold)
            }
            return current
        }
    }
}
