import Foundation

/// Human-readable formatting for every reading Basalt shows.
public enum Fmt {
    /// Memory-style sizes (binary, 1024-based), with Activity Monitor's precision: whole kilobytes,
    /// one decimal for megabytes, two for gigabytes. Each unit always shows the same number of
    /// decimals, so a live figure never changes width or jumps between formats.
    public static func bytes(_ value: UInt64) -> String { bytes(Double(value)) }

    public static func bytes(_ value: Double) -> String {
        scaled(value, base: 1024, units: ["B", "KB", "MB", "GB", "TB", "PB"], decimals: [0, 0, 1, 2, 2, 2])
    }

    /// A fixed capacity such as installed memory: a round number is shown round ("24 GB").
    public static func capacity(_ value: UInt64) -> String {
        var v = Double(value)
        var i = 0
        let units = ["B", "KB", "MB", "GB", "TB", "PB"]
        while v >= 1000 && i < units.count - 1 {
            v /= 1024
            i += 1
        }
        return "\(trimmed(v)) \(units[i])"
    }

    /// Storage-style sizes (decimal, 1000-based) the way Finder reports them.
    public static func storage(_ value: UInt64) -> String {
        var v = Double(value)
        var i = 0
        let units = ["B", "KB", "MB", "GB", "TB", "PB"]
        while v >= 1000 && i < units.count - 1 {
            v /= 1000
            i += 1
        }
        if i >= 4 { return String(format: "%.2f %@", v, units[i]) }
        return "\(Int(v.rounded())) \(units[i])"
    }

    /// Transfer rate in bytes per second.
    public static func rate(_ bytesPerSecond: Double) -> String {
        // Never bytes: under a kilobyte a second is said as that, so one row never mixes units.
        if bytesPerSecond.isFinite, bytesPerSecond > 0, bytesPerSecond < 1024 { return "<1 KB/s" }
        return scaled(max(0, bytesPerSecond), base: 1024, units: ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"], decimals: [0, 0, 1, 2, 2])
    }

    /// Compact rate for tight spaces such as the menu bar: "0K", "340K", "1.2M", "48M", "1.3G".
    /// Never more than three digits, so it always fits the room set aside for it.
    public static func compactRate(_ bytesPerSecond: Double) -> String {
        var v = max(0, bytesPerSecond.isFinite ? bytesPerSecond : 0) / 1024
        if v.rounded() < 1000 { return "\(Int(v.rounded()))K" }
        for unit in ["M", "G", "T"] {
            v /= 1024
            if v < 9.95 { return String(format: "%.1f%@", v, unit) }
            if v.rounded() < 1000 { return "\(Int(v.rounded()))\(unit)" }
        }
        return "999T"
    }

    /// Two rates and their total, rounded so that the total shown is exactly the sum of the two
    /// parts shown beside it. All three share the unit the total calls for.
    public static func rateParts(_ first: Double, _ second: Double) -> (total: String, first: String, second: String) {
        let units = ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"]
        let decimals = [0, 0, 1, 2, 2]
        let a = max(0, first.isFinite ? first : 0), b = max(0, second.isFinite ? second : 0)
        var divisor = 1.0
        var i = 0
        while i < units.count - 1 {
            let scale = pow(10.0, Double(decimals[i]))
            let shown = ((a / divisor) * scale).rounded() / scale + ((b / divisor) * scale).rounded() / scale
            if shown < 1000 { break }
            divisor *= 1024
            i += 1
        }
        let scale = pow(10.0, Double(decimals[i]))
        let ra = ((a / divisor) * scale).rounded() / scale
        let rb = ((b / divisor) * scale).rounded() / scale
        func text(_ value: Double) -> String { String(format: "%.\(decimals[i])f %@", value, units[i]) }
        return (text(ra + rb), text(ra), text(rb))
    }

    private static func scaled(_ value: Double, base: Double, units: [String], decimals: [Int]) -> String {
        var v = max(0, value.isFinite ? value : 0)
        var i = 0
        // Step up a unit before a figure needs four digits: 0.99 GB reads better than 1010 MB. The
        // test is on the figure as it will be printed, so 999.96 MB never comes out as "1000.0 MB".
        while i < units.count - 1 {
            let scale = pow(10.0, Double(decimals[min(i, decimals.count - 1)]))
            if (v * scale).rounded() / scale < 1000 { break }
            v /= base
            i += 1
        }
        return String(format: "%.\(decimals[min(i, decimals.count - 1)])f %@", v, units[i])
    }

    /// Up to three significant figures with no trailing zeros: 24, 9.5, 1.37.
    static func trimmed(_ value: Double) -> String {
        var text: String
        if value >= 100 {
            text = String(format: "%.0f", value)
        } else if value >= 10 {
            text = String(format: "%.1f", value)
        } else {
            text = String(format: "%.2f", value)
        }
        if text.contains(".") {
            while text.hasSuffix("0") { text.removeLast() }
            if text.hasSuffix(".") { text.removeLast() }
        }
        return text
    }

    /// A 0...1 fraction as a whole percentage.
    public static func percent(_ fraction: Double) -> String {
        guard fraction.isFinite else { return "—" }
        return "\(Int((fraction * 100).rounded()))%"
    }

    /// Shares of a whole as whole percentages that always add up to `total` (largest remainders
    /// get the spare points), so a breakdown never reads 101%.
    public static func shares(_ values: [Double], total: Int = 100) -> [Int] {
        let clean = values.map { $0.isFinite ? max(0, $0) : 0 }
        let sum = clean.reduce(0, +)
        guard sum > 0, total > 0 else { return clean.map { _ in 0 } }
        let exact = clean.map { $0 / sum * Double(total) }
        var result = exact.map { Int($0.rounded(.down)) }
        let spare = total - result.reduce(0, +)
        let order = exact.indices.sorted { (exact[$0] - exact[$0].rounded(.down), -Double($0)) > (exact[$1] - exact[$1].rounded(.down), -Double($1)) }
        for index in order.prefix(max(0, spare)) { result[index] += 1 }
        return result
    }

    /// CPU usage where 100 means one full core.
    public static func cpu(_ percentOfCore: Double) -> String {
        guard percentOfCore.isFinite else { return "—" }
        if percentOfCore < 0.05 { return "0.0%" }
        if percentOfCore < 100 { return String(format: "%.1f%%", percentOfCore) }
        return String(format: "%.0f%%", percentOfCore)
    }

    /// When something happened, the same way everywhere: a time today, "Yesterday 20:31",
    /// "Sun 20:31" within the week, and a date beyond that.
    public static func when(_ date: Date, now: Date = Date(), inSentence: Bool = false) -> String {
        let time = date.formatted(.dateTime.hour().minute())
        let calendar = Calendar.current
        if calendar.isDate(date, inSameDayAs: now) { return time }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return "\(inSentence ? "yesterday" : "Yesterday") \(time)"
        }
        if abs(now.timeIntervalSince(date)) < 6 * 86400 { return date.formatted(.dateTime.weekday(.abbreviated)) + " \(time)" }
        return date.formatted(.dateTime.day().month(.abbreviated))
    }

    public static func duration(_ seconds: TimeInterval) -> String {
        guard seconds.isFinite else { return "—" }
        let s = Int(max(0, min(seconds, 1e12)))
        let d = s / 86400, h = (s % 86400) / 3600, m = (s % 3600) / 60
        if d > 0 { return "\(d)d \(h)h" }
        if h > 0 { return "\(h)h \(m)m" }
        if m > 0 { return "\(m)m" }
        return "\(s)s"
    }

    /// CPU time the way `ps` shows it: 1:02:03 or 2:03.45.
    public static func cpuTime(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0, seconds < 1e12 else { return "—" }
        let total = Int(seconds)
        let h = total / 3600, m = (total % 3600) / 60
        let s = seconds - Double(h * 3600 + m * 60)
        if h > 0 { return String(format: "%d:%02d:%02d", h, m, Int(s)) }
        return String(format: "%d:%05.2f", m, s)
    }

    public static func temperature(_ celsius: Double, fahrenheit: Bool = false) -> String {
        guard celsius.isFinite else { return "—" }
        if fahrenheit { return "\(Int((celsius * 9 / 5 + 32).rounded()))°F" }
        return "\(Int(celsius.rounded()))°C"
    }

    /// Power in watts: two decimals below ten, one above. People compare these with the charger's
    /// wattage, so milliwatts are never used.
    public static func power(_ watts: Double) -> String {
        guard watts.isFinite else { return "—" }
        let w = max(0, watts)
        // 9.996 W prints as "10.0 W", never as "10.00 W".
        return String(format: (w * 100).rounded() / 100 < 10 ? "%.2f W" : "%.1f W", w)
    }

    /// A whole number of revolutions per minute, or of anything else that arrives as a Double.
    public static func whole(_ value: Double) -> Int {
        value.isFinite ? Int(max(-1e15, min(1e15, value)).rounded()) : 0
    }

    public static func count(_ value: Int) -> String {
        value.formatted(.number.grouping(.automatic))
    }
}
