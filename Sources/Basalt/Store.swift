import AppKit
import BasaltCore
import Observation
import SwiftUI
import UserNotifications

/// The same pages, in the same order, as `PageID` in the core.
typealias Page = PageID

extension PageID {

    var title: String {
        switch self {
        case .overview: return "Overview"
        case .apps: return "Apps"
        case .cpu: return "CPU"
        case .memory: return "Memory"
        case .gpu: return "GPU"
        case .disk: return "Disk"
        case .network: return "Network"
        case .battery: return "Battery"
        case .sensors: return "Sensors"
        case .developer: return "Developer"
        case .history: return "History"
        case .settings: return "Settings"
        }
    }

    var symbol: String {
        switch self {
        case .overview: return "square.grid.2x2"
        case .apps: return "square.stack.3d.up"
        case .cpu: return "cpu"
        case .memory: return "memorychip"
        case .gpu: return "cube"
        case .disk: return "internaldrive"
        case .network: return "arrow.up.arrow.down"
        case .battery: return "battery.100percent"
        case .sensors: return "thermometer.medium"
        case .developer: return "terminal"
        case .history: return "clock.arrow.circlepath"
        case .settings: return "gearshape"
        }
    }
}

enum ChartRange: String, CaseIterable, Identifiable {
    case minute = "1m", five = "5m", fifteen = "15m", hour = "1h"
    case sixHours = "6h", day = "24h", week = "7d", month = "30d", quarter = "90d", year = "1y"

    var id: String { rawValue }

    var seconds: TimeInterval {
        switch self {
        case .minute: return 60
        case .five: return 300
        case .fifteen: return 900
        case .hour: return 3600
        case .sixHours: return 6 * 3600
        case .day: return 86400
        case .week: return 7 * 86400
        case .month: return 30 * 86400
        case .quarter: return 90 * 86400
        case .year: return 365 * 86400
        }
    }

    /// Ranges up to an hour come from live samples; longer ones from the per-minute history file.
    var isLive: Bool { seconds <= 3600 }

    static let live: [ChartRange] = [.minute, .five, .fifteen, .hour]
    static let longTerm: [ChartRange] = [.hour, .sixHours, .day, .week, .month, .quarter, .year]
}

/// What the sampling thread should collect on its next pass.
final class SamplerConfig: @unchecked Sendable {
    private let lock = NSLock()
    private var _options = SamplerOptions()
    private var _thresholds = InsightThresholds()

    var options: SamplerOptions {
        get { lock.withLock { _options } }
        set { lock.withLock { _options = newValue } }
    }

    var thresholds: InsightThresholds {
        get { lock.withLock { _thresholds } }
        set { lock.withLock { _thresholds = newValue } }
    }
}

struct InsightEvent: Identifiable, Equatable, Codable {
    var id = UUID()
    let date: Date
    var insight: Insight
    var resolved: Date?
    /// True when the alert was still going on when Basalt quit: it did not clear, Basalt stopped
    /// watching.
    var endedByQuit: Bool? = nil
}

enum Selection: Hashable {
    case app(String)
    case process(pid_t)
}

/// The single source of truth for the interface. Lives on the main thread.
@MainActor
@Observable
final class Store {
    private(set) var snapshot = Snapshot()
    private(set) var health = Health()
    private(set) var insights: [Insight] = []
    private(set) var events: [InsightEvent] = []
    private(set) var minuteRecords: [MinuteRecord] = []
    /// Bumped on every sample so charts know to redraw.
    private(set) var tick = 0
    private(set) var hasData = false
    /// True once per-app traffic has had time to be measured on the page that asks for it.
    private(set) var perAppNetworkReady = false
    @ObservationIgnored private var perAppNetworkTicks = 0

    private(set) var page: Page = .overview {
        didSet {
            // Per-app traffic keeps being measured for a little while after its pages are left,
            // so going back and forth does not start the measurement again each time.
            if oldValue == .network || oldValue == .apps { perAppNetworkLinger = Date().addingTimeInterval(30) }
            updateOptions()
        }
    }
    @ObservationIgnored private var perAppNetworkLinger = Date.distantPast
    /// A page asked for before the first reading said whether this Mac has it.
    @ObservationIgnored private var pendingPage: Page?
    /// False when a link, not a click, asked Apps to show a row: everything is then simply there.
    @ObservationIgnored var revealAnimated = true
    /// True when the request was to inspect something, so its details should open as well.
    @ObservationIgnored var revealWantsDetails = false
    /// Where the menu bar panel grows from: the menu bar item's position across the panel's width.
    var panelAnchor: CGFloat = 0.5
    /// How many apps the panel lists. Fewer on a display too short for all five.
    var panelRows = 5
    var panelMetric: AppMetric = .cpu
    /// Whether the Apps page is showing its filter examples.
    var showFilterHelp = false
    /// Bumped to send the keyboard to the Apps filter.
    /// Set to send the keyboard to the Apps filter; the field clears it when it takes it.
    var searchFocusPending = false
    /// True when the current page was reached by walking the sidebar with the arrow keys.
    @ObservationIgnored var arrivedBySidebarKeys = false
    var selection: Selection?
    var search = ""

    // What each page was last set to. Kept here so leaving a page and coming back changes nothing.
    var appsSort: AppSort = .cpu
    var appsAscending = false
    var appsExpanded: Set<String> = []
    /// Parts of the Apps table that are folded away. macOS's own processes start that way.
    var appsCollapsed: Set<AppSection> = [.system]
    var appsDetailsShown = true
    var ranges: [Page: ChartRange] = [:]
    var powerRange: ChartRange = .five

    /// Set when something elsewhere asks Apps to show a particular row; Apps clears it once shown.
    var pendingReveal = false
    /// True when macOS has refused Basalt permission to send notifications.
    private(set) var notificationsDenied = false
    var windowVisible = false { didSet { updateOptions(); reschedule() } }
    var popoverVisible = false { didSet { updateOptions(); reschedule() } }
    /// Told when pausing changes, so the menu bar item can say so at once.
    @ObservationIgnored var onPauseChange: (() -> Void)?
    var paused = false {
        didSet {
            reschedule()
            if paused != oldValue { onPauseChange?() }
        }
    }

    let system: SystemInfo
    let settings: Settings

    @ObservationIgnored private let sampler: Sampler
    @ObservationIgnored private let config = SamplerConfig()
    @ObservationIgnored private let engine = InsightEngine()
    @ObservationIgnored private let history: HistoryStore
    @ObservationIgnored private let queue = DispatchQueue(label: "app.basalt.sampler", qos: .utility)
    @ObservationIgnored private var timer: DispatchSourceTimer?
    @ObservationIgnored private var live: [MetricKey: RingBuffer<TimedValue>] = [:]
    @ObservationIgnored private var coreTrails: [RingBuffer<Double>] = []
    @ObservationIgnored private var notified: [String: Date] = [:]
    @ObservationIgnored private var eventsDirty = false
    /// Alerts that were open, or had just closed, when Basalt last quit.
    @ObservationIgnored private var carriedOver: Set<String> = []
    @ObservationIgnored private var firstReading: Date?
    /// The worst severity each alert has been notified at, so getting worse is said too.
    @ObservationIgnored private var notifiedSeverity: [String: Severity] = [:]
    @ObservationIgnored private var processTrail = RingBuffer<Double>(capacity: 120)
    @ObservationIgnored private var appTrails: [String: RingBuffer<(cpu: Double, memory: Double)>] = [:]

    @ObservationIgnored private var pidTrails: [pid_t: RingBuffer<(cpu: Double, memory: Double)>] = [:]
    @ObservationIgnored private var trailDates = RingBuffer<Date>(capacity: 60)

    /// The last readings of one app: its processor use and its memory.
    func trail(app id: String) -> [(cpu: Double, memory: Double)] {
        _ = tick
        return appTrails[id]?.elements ?? []
    }

    /// The same for one process, kept for every process so a trend is there the moment one is picked.
    func trail(pid: pid_t) -> [(cpu: Double, memory: Double)] {
        _ = tick
        return pidTrails[pid]?.elements ?? []
    }

    /// How a figure worked out over a range is labelled: "last 5m", or "since launch" while
    /// the readings do not yet reach back that far.
    func spanLabel(_ range: ChartRange) -> String {
        guard range.seconds < 300, let firstReading, snapshot.date.timeIntervalSince(firstReading) < range.seconds - 5 else { return "last \(range.rawValue)" }
        return "since launch"
    }

    /// How long a trail of this many readings covers.
    func trailSpan(readings count: Int) -> TimeInterval {
        let dates = trailDates.elements
        guard count > 1, let last = dates.last else { return 0 }
        return last.timeIntervalSince(dates[max(0, dates.count - count)])
    }
    @ObservationIgnored var onSample: (() -> Void)?

    init(settings: Settings) {
        self.settings = settings
        let sampler = Sampler()
        self.sampler = sampler
        system = sampler.system
        // A build run straight from the terminal, with no bundle, reads the history and leaves it be.
        history = HistoryStore(fileURL: HistoryStore.defaultURL(), retentionDays: settings.historyDays,
                               readOnly: Bundle.main.bundleIdentifier == nil)
        minuteRecords = history.snapshot()
        historyRetentionDays = history.retentionDays
        for key in MetricKey.allCases {
            live[key] = RingBuffer(capacity: 3700)
        }
        coreTrails = Array(repeating: RingBuffer(capacity: 60), count: system.coreCount)
        loadEvents()
        config.thresholds = settings.thresholds
    }

    // MARK: Sampling

    func start() {
        updateOptions()
        // Prime the delta-based readings so the first visible sample already has rates.
        let sampler = sampler
        let config = config
        queue.async { @Sendable in _ = sampler.sample(config.options) }
        reschedule()
    }

    func stop() {
        timer?.cancel()
        timer = nil
        // Whatever is still going on ends, as far as the log can know, now.
        let now = Date()
        for index in events.indices where events[index].resolved == nil {
            events[index].resolved = now
            events[index].endedByQuit = true
        }
        saveEvents()
        // After any reading already under way, on the queue that owns the sampler.
        let history = history, sampler = sampler
        queue.sync {
            history.flush()
            sampler.shutdown()
        }
    }

    var isVisible: Bool { windowVisible || popoverVisible }

    private var interval: TimeInterval {
        let base = max(1, settings.updateInterval)
        // The menu bar item is always on show, so its readings keep the chosen pace. With no
        // readings in the menu bar and nothing open, history and alerts need far less.
        return isVisible || !settings.menuBarReadings.isEmpty ? base : max(base, 5)
    }

    func reschedule() {
        timer?.cancel()
        timer = nil
        guard !paused else { return }
        let source = DispatchSource.makeTimerSource(queue: queue)
        let period = interval
        source.schedule(deadline: .now() + (hasData ? period : 0.7), repeating: period, leeway: .milliseconds(100))
        let sampler = sampler
        let config = config
        let engine = engine
        let history = history
        source.setEventHandler { @Sendable [weak self] in
            let snapshot = sampler.sample(config.options)
            engine.thresholds = config.thresholds
            let (health, insights) = engine.evaluate(snapshot)
            let finished = history.add(date: snapshot.date, values: snapshot.metricValues)
            DispatchQueue.main.async {
                // Readings change every tick; animating each one would keep the display server
                // drawing continuously, so periodic updates are applied without animation.
                var transaction = Transaction(animation: nil)
                transaction.disablesAnimations = true
                withTransaction(transaction) {
                    self?.ingest(snapshot, health: health, insights: insights, finished: finished)
                }
            }
        }
        source.resume()
        timer = source
    }

    func settingsChanged() {
        config.thresholds = settings.thresholds
        updateOptions()
        reschedule()
    }

    private func updateOptions() {
        var options = SamplerOptions()
        options.processes = true
        options.developer = isVisible && (page == .developer || page == .apps || popoverVisible)
        options.perAppNetwork = windowVisible && (page == .network || page == .apps || Date() < perAppNetworkLinger)
        // With only the menu bar item on show, the list of every process is read less often.
        options.processInterval = isVisible ? 0 : 5
        config.options = options
    }

    private func ingest(_ snapshot: Snapshot, health: Health, insights: [Insight], finished: MinuteRecord?) {
        self.snapshot = snapshot
        self.health = health
        for (key, value) in snapshot.metricValues {
            live[key]?.append(TimedValue(date: snapshot.date, value: value))
        }
        for core in snapshot.cpu.cores where core.id < coreTrails.count {
            coreTrails[core.id].append(core.total)
        }
        // The history's own array; it is copied at most once a minute.
        if finished != nil { minuteRecords = history.snapshot() }
        processTrail.append(Double(snapshot.processes.processes.count))
        // A short trail for every app, so the details show a trend the moment one is selected.
        var alive = Set<String>()
        for app in snapshot.processes.apps {
            alive.insert(app.id)
            appTrails[app.id, default: RingBuffer(capacity: 60)].append((app.cpu, Double(app.memory)))
        }
        if appTrails.count > alive.count + 64 { appTrails = appTrails.filter { alive.contains($0.key) } }
        var alivePids = Set<pid_t>()
        for process in snapshot.processes.processes {
            alivePids.insert(process.pid)
            pidTrails[process.pid, default: RingBuffer(capacity: 60)].append((process.cpu, Double(process.memory)))
        }
        if pidTrails.count > alivePids.count + 64 { pidTrails = pidTrails.filter { alivePids.contains($0.key) } }
        trailDates.append(snapshot.date)
        track(insights, at: snapshot.date)
        self.insights = insights
        // Per-app traffic needs two polls a few seconds apart before it means anything.
        perAppNetworkTicks = config.options.perAppNetwork ? perAppNetworkTicks + 1 : 0
        perAppNetworkReady = perAppNetworkTicks >= 4
        if config.options.perAppNetwork, page != .network, page != .apps, snapshot.date >= perAppNetworkLinger { updateOptions() }
        hasData = true
        if let pendingPage {
            self.pendingPage = nil
            go(to: pendingPage, animated: false)
        }
        // A page can stop existing while it is open, as when a display with its own battery goes.
        if !isAvailable(page) { page = .overview }
        tick &+= 1
        onSample?()
    }


    private func track(_ all: [Insight], at date: Date) {
        // The log is for things that needed attention. A standing note, such as a worn
        // battery, is said on its own page and would only sit here for ever.
        let current = all.filter { $0.severity >= .warning }
        let previousIDs = Set(insights.filter { $0.severity >= .warning }.map(\.id))
        for insight in current where !previousIDs.contains(insight.id) {
            // Still true from before the relaunch: the old entry carries on, and nobody is
            // notified a second time. After more than half an hour closed it is a new event:
            // nothing was watching in between.
            if carriedOver.contains(insight.id), let index = events.firstIndex(where: { $0.insight.id == insight.id && $0.endedByQuit == true }),
               date.timeIntervalSince(events[index].resolved ?? date) < 1800 {
                events[index].resolved = nil
                events[index].endedByQuit = nil
                events[index].insight = insight
                eventsDirty = true
                carriedOver.remove(insight.id)
                continue
            }
            events.insert(InsightEvent(date: date, insight: insight), at: 0)
            eventsDirty = true
            notify(insight, at: date)
        }
        let byID = Dictionary(current.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        for index in events.indices where events[index].resolved == nil {
            if let latest = byID[events[index].insight.id] {
                // Getting worse is news in its own right.
                if latest.severity > events[index].insight.severity, latest.severity >= .serious {
                    notified[latest.id] = nil
                    notify(latest, at: date)
                }
                // The log keeps the wording from when the alert was raised, or from when it
                // last got worse: never the eased-off figures from just before it cleared.
                if latest.severity > events[index].insight.severity {
                    events[index].insight = latest
                    eventsDirty = true
                }
            } else {
                events[index].resolved = date
                eventsDirty = true
                // A notification about something that is over is withdrawn.
                if Bundle.main.bundleIdentifier != nil {
                    UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [events[index].insight.id])
                }
            }
        }
        if events.count > 1000 { events.removeLast(events.count - 1000) }
        // Written when an alert starts or ends, not each time its wording moves.
        if eventsDirty { saveEvents() }
        // Half an hour of quiet per alert; a carried-over one stays quiet while it is being
        // given the chance to show it never stopped.
        notified = notified.filter { date.timeIntervalSince($0.value) < 1800 || carriedOver.contains($0.key) }
        // An alert needs up to two minutes of readings before it can be raised again, so what
        // was going on last time is given that long, and a little more, to show it still is.
        if let firstReading {
            if date.timeIntervalSince(firstReading) > 150 { carriedOver = [] }
        } else {
            firstReading = date
        }
    }

    /// One notification per alert. An alert that clears and comes straight back stays quiet for
    /// half an hour, so a reading wavering at its limit cannot send a stream of them.
    private func notify(_ insight: Insight, at date: Date) {
        guard settings.notifications, insight.severity >= .warning, notified[insight.id] == nil,
              Bundle.main.bundleIdentifier != nil
        else { return }
        notified[insight.id] = date
        UserDefaults.standard.set(notified.mapValues(\.timeIntervalSince1970), forKey: "notifiedAlerts")
        let content = UNMutableNotificationContent()
        content.title = insight.title
        content.body = insight.detail
        content.threadIdentifier = insight.id
        content.userInfo = ["insight": insight.id, "app": insight.appID ?? ""]
        let request = UNNotificationRequest(identifier: insight.id, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request)
    }

    /// Asks macOS for permission. If it is refused, the setting is turned back off so the switch
    /// never claims something that isn't happening.
    func requestNotificationPermission() {
        guard Bundle.main.bundleIdentifier != nil else { return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { @Sendable [weak self] granted, _ in
            DispatchQueue.main.async {
                guard let self else { return }
                self.notificationsDenied = !granted
                if !granted { self.settings.notifications = false }
            }
        }
    }

    /// Reads what System Settings currently allows, which can change behind Basalt's back.
    func refreshNotificationStatus() {
        guard Bundle.main.bundleIdentifier != nil else { return }
        UNUserNotificationCenter.current().getNotificationSettings { @Sendable [weak self] current in
            let denied = current.authorizationStatus == .denied
            DispatchQueue.main.async {
                guard let self, self.notificationsDenied != denied else { return }
                self.notificationsDenied = denied
            }
        }
    }

    // MARK: Alert log

    /// The alert log is kept beside the history, for as long as the history is.
    private static var eventsURL: URL? {
        Bundle.main.bundleIdentifier == nil ? nil : HistoryStore.defaultURL()?.deletingLastPathComponent().appendingPathComponent("alerts.json")
    }

    private func loadEvents() {
        guard let url = Self.eventsURL, let data = try? Data(contentsOf: url),
              var loaded = try? JSONDecoder().decode([InsightEvent].self, from: data) else { return }
        let cutoff = Date().addingTimeInterval(-Double(history.retentionDays) * 86400)
        loaded.removeAll { $0.date < cutoff || $0.insight.severity < .warning }
        // Whatever was going on when Basalt last closed may still be. Those entries (marked at
        // quit, or left open by a crash) can be picked up again, so one lasting condition is one
        // entry, not one a launch.
        // An entry left open by a crash ended, as far as anyone can know, when the log was last
        // written.
        let written = ((try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date) ?? Date()
        for index in loaded.indices where loaded[index].resolved == nil {
            loaded[index].resolved = max(loaded[index].date, written)
            loaded[index].endedByQuit = true
        }
        // Only what was going on at the last quit, and only if that was minutes ago: an alert
        // from weeks back must never swallow a new one.
        if let lastQuit = loaded.filter({ $0.endedByQuit == true }).compactMap(\.resolved).max(), Date().timeIntervalSince(lastQuit) < 600 {
            for event in loaded where event.endedByQuit == true && event.resolved == lastQuit { carriedOver.insert(event.insight.id) }
        }
        events = loaded
        if let saved = UserDefaults.standard.dictionary(forKey: "notifiedAlerts") as? [String: Double] {
            notified = saved.mapValues { Date(timeIntervalSince1970: $0) }.filter { Date().timeIntervalSince($0.value) < 86400 }
        }
    }

    private func saveEvents() {
        eventsDirty = false
        guard let url = Self.eventsURL, let data = try? JSONEncoder().encode(events) else { return }
        try? data.write(to: url, options: .atomic)
    }

    // MARK: Series

    /// Chart-ready points for one metric over a live range (up to an hour), oldest first.
    ///
    /// When there are more samples than the chart can show, each stretch of time keeps its highest
    /// real sample, at the moment it was taken: a spike is never averaged away, and the tallest
    /// point drawn is the same figure `peak` reports. Series drawn stacked name each other in
    /// `stackedWith`, so they keep the same samples and still add up.
    func series(_ key: MetricKey, range: ChartRange, maxPoints: Int = 360, stackedWith group: [MetricKey] = []) -> [TimedValue] {
        _ = tick
        guard range.isLive else {
            // A long range ends on the reading of this moment, not on the last saved minute.
            var points = history(key, range: range, maxPoints: maxPoints)
            if let last = live[key]?.last, last.date > (points.last?.date ?? .distantPast) { points.append(last) }
            return points
        }
        let cutoff = snapshot.date.addingTimeInterval(-range.seconds)

        let all = live[key]?.elements ?? []
        let first = all.firstIndex { $0.date >= cutoff } ?? all.count
        var points = Array(all[first...])
        var weights = points.map(\.value)
        for other in group where other != key {
            let others = live[other]?.elements ?? []
            // Readings taken on every sample line up one for one.
            guard others.count == all.count else { continue }
            for index in weights.indices { weights[index] += others[first + index].value }
        }
        if points.count > maxPoints, maxPoints > 0 {
            // Stretches are anchored to the clock, so a point does not change as time moves on.
            let step = range.seconds / Double(maxPoints)
            var kept: [TimedValue] = []
            kept.reserveCapacity(maxPoints + 2)
            var bucket = -Double.infinity
            var best = -1
            for index in points.indices {
                let current = (points[index].date.timeIntervalSince1970 / step).rounded(.down)
                if current != bucket {
                    if best >= 0 { kept.append(points[best]) }
                    bucket = current
                    best = index
                } else if weights[index] > weights[best] {
                    best = index
                }
            }
            if best >= 0 { kept.append(points[best]) }
            // The line always ends on the newest reading.
            if let last = points.last, kept.last != last { kept.append(last) }
            points = kept
        }
        // Live samples only reach back to when Basalt opened. For the longer live ranges the
        // saved minutes fill in whatever came before; from the first live sample on, every
        // reading counts, so a spike is the same height whichever range it is seen at.
        let liveStart = points.first?.date ?? snapshot.date
        if range.seconds >= 300, liveStart.timeIntervalSince(cutoff) > 90 {
            var earlier: [TimedValue] = []
            var index = HistoryStore.firstIndex(in: minuteRecords, atOrAfter: cutoff.timeIntervalSince1970 - 30)
            while index < minuteRecords.count, minuteRecords[index].timestamp + 60 <= liveStart.timeIntervalSince1970 {
                let value = minuteRecords[index].value(key)
                if value.isFinite { earlier.append(TimedValue(date: Date(timeIntervalSince1970: minuteRecords[index].timestamp + 30), value: value)) }
                index += 1
            }
            points = earlier + points
        }
        return points
    }

    /// What a view of the saved history was last worked out to be. Pointing along the History
    /// timeline asks for the same answer many times a second; the saved minutes change once a
    /// minute.
    @ObservationIgnored private var historyCache: [String: (stamp: Double, points: [TimedValue], peak: TimedValue?, low: TimedValue?, mean: Double?)] = [:]

    private func cachedHistory(_ key: MetricKey, range: ChartRange, maxPoints: Int) -> (points: [TimedValue], peak: TimedValue?, low: TimedValue?, mean: Double?) {
        let stamp = (minuteRecords.last?.timestamp ?? 0) + Double(minuteRecords.count) + (snapshot.date.timeIntervalSince1970 / 60).rounded(.down)
        let name = "\(key.rawValue)-\(range.rawValue)-\(maxPoints)"
        if let cached = historyCache[name], cached.stamp == stamp { return (cached.points, cached.peak, cached.low, cached.mean) }
        // The same window the plot shows: back from now, not from the last saved minute.
        let since = snapshot.date.addingTimeInterval(-range.seconds)
        // A battery's level is thinned by its lowest minute, so a drain is never hidden behind
        // the full charge that came before it; everything else keeps its peaks.
        let points = HistoryStore.series(minuteRecords, key: key, since: since, maxPoints: maxPoints, keepLowest: key == .battery)
        let peak = HistoryStore.peak(minuteRecords, key: key, since: since)
        var low: TimedValue?
        var sum = 0.0, count = 0.0
        for index in HistoryStore.firstIndex(in: minuteRecords, atOrAfter: since.timeIntervalSince1970)..<minuteRecords.count {
            let value = minuteRecords[index].value(key)
            guard value.isFinite else { continue }
            sum += value
            count += 1
            if low == nil || value < low!.value { low = TimedValue(date: Date(timeIntervalSince1970: minuteRecords[index].timestamp + 30), value: value) }
        }
        let mean = count > 0 ? sum / count : nil
        historyCache[name] = (stamp, points, peak, low, mean)
        return (points, peak, low, mean)
    }

    /// One metric from the saved per-minute history, for any range.
    func history(_ key: MetricKey, range: ChartRange, maxPoints: Int = 400) -> [TimedValue] {
        cachedHistory(key, range: range, maxPoints: maxPoints).points
    }

    /// The highest minute of a metric in the saved history, with when it happened. Every range is
    /// measured the same way, so a longer range can never show a lower peak than a shorter one.
    func historyPeak(_ key: MetricKey, range: ChartRange) -> TimedValue? {
        cachedHistory(key, range: range, maxPoints: 240).peak
    }

    @ObservationIgnored private var pairPeakCache: [String: (stamp: Double, peak: TimedValue?)] = [:]

    /// The highest minute of two readings added together: the peak that goes with an average
    /// of the same sum.
    func historyPeak(sumOf first: MetricKey, _ second: MetricKey, range: ChartRange) -> TimedValue? {
        let stamp = (minuteRecords.last?.timestamp ?? 0) + Double(minuteRecords.count) + (snapshot.date.timeIntervalSince1970 / 60).rounded(.down)
        let name = "\(first.rawValue)+\(second.rawValue)-\(range.rawValue)"
        if let cached = pairPeakCache[name], cached.stamp == stamp { return cached.peak }
        let since = snapshot.date.addingTimeInterval(-range.seconds).timeIntervalSince1970
        var peak: TimedValue?
        for index in HistoryStore.firstIndex(in: minuteRecords, atOrAfter: since)..<minuteRecords.count {
            let value = minuteRecords[index].value(first) + minuteRecords[index].value(second)
            guard value.isFinite else { continue }
            if peak == nil || value > peak!.value { peak = TimedValue(date: Date(timeIntervalSince1970: minuteRecords[index].timestamp + 30), value: value) }
        }
        pairPeakCache[name] = (stamp, peak)
        return peak
    }

    /// The average over the range.
    func historyMean(_ key: MetricKey, range: ChartRange) -> Double? {
        cachedHistory(key, range: range, maxPoints: 240).mean
    }

    /// The lowest minute: for a battery, the figure that matters.
    func historyLow(_ key: MetricKey, range: ChartRange) -> TimedValue? {
        cachedHistory(key, range: range, maxPoints: 240).low
    }

    /// The most recent `count` live values, for sparklines.
    func recent(_ key: MetricKey, count: Int = 60) -> [Double] {
        _ = tick
        return (live[key]?.suffix(count) ?? []).map(\.value)
    }

    /// How many processes were running at each of the last `count` readings.
    func recentProcessCounts(count: Int = 60) -> [Double] {
        _ = tick
        return processTrail.suffix(count)
    }

    func coreTrail(_ core: Int) -> [Double] {
        _ = tick
        guard core < coreTrails.count else { return [] }
        return coreTrails[core].elements
    }

    /// Highest reading in a live range, with when it happened: the tallest point its chart draws.
    func peak(_ key: MetricKey, range: ChartRange) -> TimedValue? {
        series(key, range: range, maxPoints: .max).max { $0.value < $1.value }
    }

    // MARK: Lookups

    func app(_ id: String) -> AppGroup? {
        snapshot.processes.apps.first { $0.id == id }
    }

    func processes(in app: AppGroup) -> [ProcessSample] {
        let pids = Set(app.pids)
        return snapshot.processes.processes.filter { pids.contains($0.pid) }
    }

    /// Switches page. From a click the new page fades in; from the keyboard, a menu or a link it
    /// is simply there.
    func go(to destination: Page, animated: Bool = true) {
        guard hasData else {
            // Nothing is known about this Mac yet; decide once the first reading is in.
            pendingPage = destination
            return
        }
        guard destination != page, isAvailable(destination) else { return }
        // Only the sidebar's own arrow keys set this, after calling here.
        arrivedBySidebarKeys = false
        if animated, !Motion.isKeyboardDriven {
            withAnimation(Motion.page) { page = destination }
        } else {
            page = destination
        }
    }

    /// Where an alert leads: the app it is about, or the page that explains it.
    func open(alert id: String, app: String?, animated: Bool = true) {
        if id.hasPrefix("cpu.") || id.hasPrefix("growth."), id != "cpu.saturated", let app, self.app(app) != nil {
            reveal(app: app, animated: animated)
        } else if id.hasPrefix("growth.") || id.hasPrefix("memory") || id == "swap" {
            // (An app that has since quit leads to the page its alert was about.)
            go(to: .memory, animated: animated)
        } else if id == "thermal" {
            go(to: .sensors, animated: animated)
        } else if id == "disk.low" {
            go(to: .disk, animated: animated)
        } else if id.hasPrefix("battery") {
            go(to: .battery, animated: animated)
        } else if id.hasPrefix("cpu.") {
            go(to: .cpu, animated: animated)
        } else {
            go(to: .history, animated: animated)
        }
    }

    /// False for a page this Mac has nothing to show on: GPU with no readable graphics processor,
    /// Battery with no battery. Such pages have no sidebar row, menu item or way in.
    func isAvailable(_ page: Page) -> Bool {
        switch page {
        case .gpu: return snapshot.gpu.available
        // Without a battery the page is still worth having: it becomes "Power".
        case .battery: return snapshot.battery.present || snapshot.battery.systemPower != nil
        default: return true
        }
    }

    /// A page's name on this Mac. Battery is "Power" on a Mac that has no battery to show.
    func title(_ page: Page) -> String {
        page == .battery && hasData && !snapshot.battery.present ? "Power" : page.title
    }

    /// The pages this Mac has, in sidebar order.
    var availablePages: [Page] { Page.allCases.filter(isAvailable) }

    func reveal(app id: String, animated: Bool = true) {
        selection = .app(id)
        pendingReveal = true
        revealAnimated = animated
        revealWantsDetails = false
        go(to: .apps, animated: animated)
    }

    func reveal(process pid: pid_t, animated: Bool = true) {
        selection = .process(pid)
        pendingReveal = true
        revealAnimated = animated
        revealWantsDetails = true
        go(to: .apps, animated: animated)
    }

    /// The range a page's chart was last set to.
    func range(for page: Page, default fallback: ChartRange) -> Binding<ChartRange> {
        Binding(get: { self.ranges[page] ?? fallback }, set: { self.ranges[page] = $0 })
    }

    /// How many days of history are being kept.
    private(set) var historyRetentionDays = 30

    /// Keeps history for a different length of time, from now. Shortening it deletes the older
    /// readings, which is why Settings asks first.
    func setHistoryRetention(days: Int) {
        history.setRetention(days: days)
        historyRetentionDays = history.retentionDays
        minuteRecords = history.snapshot()
        historyCache = [:]
        let cutoff = Date().addingTimeInterval(-Double(historyRetentionDays) * 86400)
        events.removeAll { $0.date < cutoff }
        saveEvents()
    }

    /// The long ranges that the kept history can fill.
    var historyRanges: [ChartRange] {
        ChartRange.longTerm.filter { $0.seconds <= Double(historyRetentionDays) * 86400 }
    }
}
