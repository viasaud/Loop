import AppKit
import BasaltCore
import SwiftUI

// MARK: - Developer

struct DeveloperPage: View {
    @Environment(Store.self) private var store
    @State private var pending: PendingAction?
    @State private var failure: String?

    var body: some View {
        let developer = store.snapshot.developer
        PageScroll {
            TitledCard(title: "Coding agents", note: developer.agents.isEmpty ? nil : "\(developer.agents.count) running") {
                if developer.agents.isEmpty {
                    empty("No coding agents are running.", "Claude Code, Codex, Gemini CLI, Cursor Agent, Copilot CLI, Aider and others appear here with the processor and memory each session is using.")
                } else {
                    // The same table as the ports below: one header, then a row a session.
                    AgentRow.header
                    Rule()
                    VStack(spacing: 0) {
                        ForEach(Array(developer.agents.enumerated()), id: \.element.id) { index, session in
                            if index > 0 { Rule() }
                            AgentRow(session: session) { pending = $0 }
                        }
                    }
                }
            }

            TitledCard(title: "Listening ports") {
                if developer.ports.isEmpty {
                    empty("Nothing you started is listening.", "Dev servers and other processes that open a network port show up here.")
                } else {
                    // The folder column only earns its place when something was started from a project.
                    let showFolder = developer.ports.contains { $0.project != nil }
                    HStack(spacing: 0) {
                        Text("Port").frame(width: PortRow.portWidth, alignment: .leading)
                        Text("Process").frame(minWidth: PortRow.processWidth, maxWidth: .infinity, alignment: .leading)
                        if showFolder {
                            Text("Folder").frame(minWidth: PortRow.folderWidth, maxWidth: .infinity, alignment: .leading)
                        }
                        Text("Reachable from").frame(width: PortRow.reachWidth, alignment: .leading)
                        Spacer().frame(width: PortRow.actionWidth)
                    }
                    .font(Typo.captionStrong)
                    .foregroundStyle(Shade.text2)
                    .frame(height: 24)
                    Rule()
                    VStack(spacing: 0) {
                        // What you started comes first; macOS's own listeners follow.
                        let ordered = developer.ports.filter { !$0.isSystem } + developer.ports.filter(\.isSystem)
                        ForEach(Array(ordered.enumerated()), id: \.element.id) { index, port in
                            if index > 0 { Rule() }
                            PortRow(port: port, showFolder: showFolder) { pending = $0 }
                        }
                    }
                }
            }
        }
        .modifier(ConfirmAction(pending: $pending, failure: $failure))
    }

    private func empty(_ title: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(Typo.bodyStrong)
            Text(detail)
                .font(Typo.body)
                .foregroundStyle(Shade.text2)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 560, alignment: .leading)
        }
    }
}

/// The confirmation every quit, stop and suspend goes through, and the note shown when macOS refuses.
struct ConfirmAction: ViewModifier {
    @Binding var pending: PendingAction?
    @Binding var failure: String?

    func body(content: Content) -> some View {
        content
            .alert(pending?.title ?? "", isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }), presenting: pending) { action in
                Button(action.confirm, role: action.destructive ? .destructive : nil) {
                    if !action.perform() {
                        failure = "macOS didn't allow that. Processes that belong to the system or another user can't be controlled without administrator rights."
                    }
                }
                Button("Cancel", role: .cancel) {}
            } message: { action in
                Text(action.message)
            }
            .alert("Couldn't do that", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(failure ?? "")
            }
    }
}

private struct AgentRow: View {
    @Environment(Store.self) private var store
    let session: AgentSession
    let act: (PendingAction) -> Void

    static let agentWidth: CGFloat = 140
    static let figureWidths: [CGFloat] = [60, 84, 60, 84]
    static let actionWidth: CGFloat = 104

    static var header: some View {
        HStack(spacing: 0) {
            Text("Agent").frame(width: agentWidth, alignment: .leading)
            Text("Folder").frame(maxWidth: .infinity, alignment: .leading)
            ForEach(Array(["CPU", "Memory", "Helpers", "Running for"].enumerated()), id: \.offset) { index, title in
                Text(title).frame(width: figureWidths[index], alignment: .trailing)
            }
            Spacer().frame(width: actionWidth)
        }
        .font(Typo.captionStrong)
        .foregroundStyle(Shade.text2)
        .frame(height: 24)
    }

    var body: some View {
        let figures = [Fmt.cpu(session.cpu), Fmt.bytes(session.memory), "\(session.childCount)", Fmt.duration(store.snapshot.date.timeIntervalSince(session.startTime))]
        HStack(spacing: 0) {
            HStack(spacing: 7) {
                Circle().fill(session.isWorking ? Hue.good : Shade.text3).frame(width: 6, height: 6)
                Text(session.agent).font(Typo.bodyStrong).lineLimit(1)
            }
            .frame(width: Self.agentWidth, alignment: .leading)
            .help(session.isWorking ? "Working" : "Idle")
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(session.agent), \(session.isWorking ? "working" : "idle")")
            // The folder is what tells two sessions apart.
            Text(session.project.isEmpty || session.project == "—" ? "Home folder" : session.project)
                .font(Typo.body)
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
                .help((session.cwd as NSString).abbreviatingWithTildeInPath)
            ForEach(Array(figures.enumerated()), id: \.offset) { index, figure in
                Text(figure).font(Typo.body).monospacedDigit().frame(width: Self.figureWidths[index], alignment: .trailing)
            }
            actions.frame(width: Self.actionWidth, alignment: .trailing)
        }
        .frame(height: 36)
    }

    private var actions: some View {
        HStack(spacing: 6) {
            Button("Inspect") { store.reveal(process: session.pid) }
                .buttonStyle(.pill)
            Menu {
                Button("Show Folder") { ProcessControl.reveal(session.cwd) }
                Button("End Session…", role: .destructive, action: end)
            } label: {
                Image(systemName: "ellipsis").font(.system(size: 11, weight: .medium)).frame(width: 6)
            }
            .menuStyle(.button)
            .buttonStyle(.pill)
            .menuIndicator(.hidden)
            .fixedSize()
            .accessibilityLabel("More")
        }
        .controlSize(.small)
    }

    private func end() {
        act(PendingAction(
            title: "End this \(session.agent) session?",
            message: "\(session.agent) in \(session.project) is asked to exit."
                + (session.childCount > 0 ? " It normally stops its \(session.childCount) subprocess\(session.childCount == 1 ? "" : "es") too." : ""),
            confirm: "End Session", destructive: true
        ) {
            // Only if the session is still the one this was asked about.
            guard ProcessAction.isStillRunning(pid: session.pid, startTime: session.startTime) else { return true }
            return ProcessAction.terminate.send(to: session.pid)
        })
    }
}

private struct PortRow: View {
    // Fixed columns add up to 364 pt, which leaves the two flexible ones room at the
    // narrowest window (652 pt inside the card).
    static let portWidth: CGFloat = 64
    static let processWidth: CGFloat = 150
    static let folderWidth: CGFloat = 90
    static let reachWidth: CGFloat = 124
    static let actionWidth: CGFloat = 176

    @Environment(Store.self) private var store
    let port: ListeningPort
    let showFolder: Bool
    let act: (PendingAction) -> Void

    /// AirPlay's listener is named for what it is, since it is the one people trip over.
    private var displayName: String {
        if port.processName == "ControlCenter", port.port == 5000 || port.port == 7000 { return "AirPlay Receiver" }
        // The daemon behind Handoff, Universal Clipboard and the rest.
        if port.processName == "rapportd" { return "Handoff & Continuity" }
        return port.processName
    }

    /// Whether the port is likely to answer a browser.
    private var looksLikeWeb: Bool {
        let name = port.processName.lowercased()
        if ["node", "bun", "deno", "python", "python3", "ruby", "vite", "php", "caddy", "nginx"].contains(where: name.contains) { return true }
        // Databases and remote desktops sit in the same ranges and are not pages.
        if [3306, 3307, 3389, 8086, 8125].contains(port.port) { return false }
        return [80, 443, 1313, 4200, 5173].contains(port.port) || (3000...3999).contains(port.port) || (8000...8999).contains(port.port)
    }

    var body: some View {
        HStack(spacing: 0) {
            Text(verbatim: String(port.port))
                .font(Typo.bodyStrong)
                .monospacedDigit()
                .frame(width: Self.portWidth, alignment: .leading)
            // The process is a way in: it opens in Apps with its details.
            Button {
                store.reveal(process: port.pid)
            } label: {
                HStack(spacing: 6) {
                    Text(displayName).font(Typo.body).lineLimit(1).truncationMode(.middle).hoverInk(port.isSystem ? Shade.text2 : Shade.text)
                    Text(verbatim: String(port.pid)).font(Typo.caption).monospacedDigit().foregroundStyle(Shade.text3)
                    Image(systemName: "chevron.right").font(.system(size: 8, weight: .semibold)).hoverInk(Shade.text3)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.pressable)
            .accessibilityHint("Shows it in Apps")
            .help(displayName == port.processName ? "" : port.processName)
            .frame(minWidth: Self.processWidth, maxWidth: .infinity, alignment: .leading)
            if showFolder {
                Text(port.project ?? "—")
                    .font(Typo.body)
                    .foregroundStyle(port.project == nil ? Shade.text3 : Shade.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .frame(minWidth: Self.folderWidth, maxWidth: .infinity, alignment: .leading)
                    .help(port.cwd ?? port.project ?? "")
            }
            // Something you started that other devices can reach is the one case worth a
            // warning: a dot and the warning colour, in the same two words.
            let exposed = !port.isLocalOnly && !port.isSystem
            HStack(spacing: 6) {
                if exposed { Circle().fill(Hue.warning).frame(width: 6, height: 6) }
                Text(port.isLocalOnly ? "This Mac" : "Your network")
                    .font(Typo.body)
                    .foregroundStyle(exposed ? Hue.warning : Shade.text2)
                    .lineLimit(1)
            }
            .frame(width: Self.reachWidth, alignment: .leading)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(port.isLocalOnly ? "Reachable from this Mac only" : (exposed ? "Exposed: reachable from devices on your network" : "Reachable from devices on your network"))

            HStack(spacing: 6) {
                // macOS's own services are listed for completeness, but they are not yours to stop.
                if !port.isSystem {
                    if looksLikeWeb {
                        Button("Open in Browser") {
                            if let url = URL(string: "http://localhost:\(port.port)") { NSWorkspace.shared.open(url) }
                        }
                        .buttonStyle(.pill)
                    }
                    Button("Stop…") {
                        // One process is stopped, not the app it may belong to; the wording says so.
                        // Its start time is noted now, so a number reused later is left alone.
                        let started = store.snapshot.processes.process(port.pid)?.startTime
                        let owner = port.appName.flatMap { $0 == port.processName ? nil : $0 }
                        act(PendingAction(
                            title: "Stop the process on port \(port.port)?",
                            message: "\(port.processName) (process \(port.pid)) is asked to exit."
                                + (owner.map { " It is part of \($0), which may stop working." } ?? (port.appName == nil ? "" : " The app may stop working.")),
                            confirm: "Stop Process", destructive: true
                        ) {
                            // Known to have been replaced by another process: nothing left to stop.
                            if let started, !ProcessAction.isStillRunning(pid: port.pid, startTime: started) { return true }
                            return ProcessAction.terminate.send(to: port.pid)
                        })
                    }
                    // Quiet at rest: the confirmation carries the warning, and the page's one
                    // loud colour is kept for a port your network can reach.
                    .buttonStyle(.pill)
                } else {
                    if displayName == "AirPlay Receiver" {
                        Button("Turn Off…") {
                            if let url = URL(string: "x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension") { NSWorkspace.shared.open(url) }
                        }
                        .buttonStyle(.pill)
                        .accessibilityHint("Opens AirDrop and Handoff in System Settings")
                    } else {
                        Text("Part of macOS").font(Typo.caption).foregroundStyle(Shade.text3).lineLimit(1)
                    }
                }
            }
            .controlSize(.small)
            .frame(width: Self.actionWidth, alignment: .trailing)
        }
        .frame(height: 36)
    }
}

// MARK: - History

struct HistoryPage: View {
    @Environment(Store.self) private var store
    @State private var showAllEvents = false
    /// A moment an alert row asks the timeline to point at.
    @State private var marked: Date?

    /// History is for the long view; the last hour is on every other page.
    private var ranges: [ChartRange] { store.historyRanges.filter { $0 != .hour } }

    private var range: ChartRange {
        // Until a range is chosen, the shortest one that holds everything recorded so far, so
        // the page is never mostly empty plot.
        let recorded = store.minuteRecords.first.map { store.snapshot.date.timeIntervalSince1970 - $0.timestamp } ?? 0
        let chosen = store.ranges[.history] ?? (ranges.first { $0.seconds >= recorded } ?? ranges.last ?? .day)
        if ranges.contains(chosen) { return chosen }
        // The longest range on offer that is no longer than the one that was chosen.
        return ranges.last { $0.seconds <= chosen.seconds } ?? ranges.first ?? .sixHours
    }

    var body: some View {
        let end = store.snapshot.date
        let start = end.addingTimeInterval(-range.seconds)
        PageScroll {
            // The range belongs to the whole page, so it sits with the page title.
            RangePicker(range: Binding(get: { range }, set: { store.ranges[.history] = $0 }), options: ranges)
        } content: {
            HistoryTimeline(range: range, marked: marked)
                .resetsHover { marked = nil }
            alerts(since: start)
        }
    }

    private func alerts(since start: Date) -> some View {
        // The same events as the lane above: anything still going on inside the range.
        let events = store.events.filter { ($0.resolved ?? store.snapshot.date) >= start }
            .sorted { ($0.resolved == nil ? 1 : 0, $0.date) > ($1.resolved == nil ? 1 : 0, $1.date) }
        let shown = showAllEvents ? events : Array(events.prefix(30))
        return TitledCard(title: "Alerts", note: events.isEmpty ? nil : "Last \(range.words)") {
            if events.isEmpty {
                Text("Nothing needed attention in the last \(range.words). Busy or fast-growing apps, memory pressure, heat, storage and battery problems are logged here as they happen.")
                    .font(Typo.body)
                    .foregroundStyle(Shade.text2)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 560, alignment: .leading)
            } else {
                LazyVStack(spacing: 0) {
                    ForEach(Array(shown.enumerated()), id: \.element.id) { index, event in
                        if index > 0 { Rule() }
                        // Each opens what it was about; pointing at one marks its moment above.
                        Button {
                            store.open(alert: event.insight.id, app: event.insight.appID)
                        } label: {
                            HStack(alignment: .top, spacing: 10) {
                                Image(systemName: event.insight.severity.symbol)
                                    .foregroundStyle(event.resolved == nil ? event.insight.severity.color : Shade.text3)
                                    .font(Typo.body)
                                    .frame(width: 16)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(event.insight.title).font(Typo.bodyStrong)
                                    Text(event.insight.detail).font(Typo.body).foregroundStyle(Shade.text2).multilineTextAlignment(.leading)
                                }
                                Spacer(minLength: 8)
                                VStack(alignment: .trailing, spacing: 2) {
                                    Text(Fmt.when(event.date, now: store.snapshot.date)).font(Typo.body).monospacedDigit()
                                    Text(event.resolved.map { end in
                                        let length = end.timeIntervalSince(event.date)
                                        if event.endedByQuit == true { return length < 60 ? "Until Basalt quit" : "\(Fmt.duration(length)), until Basalt quit" }
                                        return "Lasted \(Fmt.duration(length))"
                                    }
                                        ?? "Ongoing for \(Fmt.duration(store.snapshot.date.timeIntervalSince(event.date)))")
                                        .font(Typo.caption)
                                        .foregroundStyle(Shade.text3)
                                        .monospacedDigit()
                                }
                            }
                            .padding(.vertical, 8)
                            .padding(.horizontal, 6)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
                        .padding(.horizontal, -6)
                        .onHover { marked = $0 ? event.date : (marked == event.date ? nil : marked) }
                        .accessibilityElement(children: .combine)
                    }
                    if events.count > 30 {
                        Rule()
                        HStack {
                            Text(showAllEvents ? "Showing all \(events.count)" : "\(events.count - 30) earlier not shown")
                                .font(Typo.caption)
                                .foregroundStyle(Shade.text3)
                            Spacer()
                            Button(showAllEvents ? "Show Fewer" : "Show All") { showAllEvents.toggle() }
                                .buttonStyle(.pill)
                                .controlSize(.small)
                        }
                        .padding(.top, 10)
                    }
                }
            }
        }
    }
}

extension ChartRange {
    /// The range in words, for sentences: "the last 7 days".
    var words: String {
        switch self {
        case .minute: return "minute"
        case .five: return "5 minutes"
        case .fifteen: return "15 minutes"
        case .hour: return "hour"
        case .sixHours: return "6 hours"
        case .day: return "24 hours"
        case .week: return "7 days"
        case .month: return "30 days"
        case .quarter: return "90 days"
        case .year: return "year"
        }
    }
}

/// Every saved reading on one shared time axis. It owns the pointer, so pointing along it
/// redraws this card and nothing else on the page.
private struct HistoryTimeline: View {
    @Environment(Store.self) private var store
    let range: ChartRange
    /// A moment to point at when the pointer is elsewhere (an alert row being hovered).
    let marked: Date?
    /// Where the pointer is across the timeline, 0 at the start of the range and 1 at its end.
    @State private var hover: CGFloat?
    /// The end of the range as it was when the pointer arrived, so the moment under a resting
    /// pointer does not creep.
    @State private var heldEnd: Date?

    private let labelWidth: CGFloat = 236
    private let rowHeight: CGFloat = 52

    /// One row: a reading, or a pair drawn either side of a centre line.
    private struct Track: Identifiable {
        let id: String
        let key: MetricKey
        var second: MetricKey?
        let color: Tone
        let now: String
        let format: (Double) -> String
        /// The top of the row's scale is never below this.
        var floor: Double = 0.2
        var fixedTop: Double?
        var baseline: Double = 0
        var binary = false
        /// A battery's news is how low it went, not how high.
        var reportsLow = false
        /// What the two halves of a pair are called: above the centre line, and below it.
        var names: (String, String)?
    }

    /// A mark on the time axis: where its line falls, what it says, and where the words sit.
    private struct Tick {
        let at: Date
        let label: String
        let labelAt: Date
    }

    /// Marks on moments a calendar or a clock would name: the quarter hours, midnights, Mondays,
    /// the first of the month.
    private func ticks(start: Date) -> [Tick] {
        let end = start.addingTimeInterval(range.seconds)
        let calendar = Calendar.current
        var result: [Tick] = []
        func walk(_ matching: DateComponents, centre: TimeInterval = 0, keep: (Date) -> Bool = { _ in true }, label: (Date) -> String) {
            var date = start
            while let next = calendar.nextDate(after: date, matching: matching, matchingPolicy: .nextTime), next < end {
                if keep(next) { result.append(Tick(at: next, label: label(next), labelAt: next.addingTimeInterval(centre))) }
                date = next
            }
        }
        let day: (Date) -> String = { $0.formatted(.dateTime.day().month(.abbreviated)) }
        // Midnight is where the day changes, and says which day begins.
        let clock: (Date) -> String = { calendar.component(.hour, from: $0) == 0 && calendar.component(.minute, from: $0) == 0 ? day($0) : $0.formatted(.dateTime.hour().minute()) }
        switch range {
        case .sixHours:
            walk(DateComponents(minute: 0), label: clock)
        case .day:
            walk(DateComponents(minute: 0), keep: { calendar.component(.hour, from: $0) % 6 == 0 }, label: clock)
        case .week:
            // A weekday's name sits in the middle of its day, not on the midnight before it.
            walk(DateComponents(hour: 0, minute: 0), centre: 43200) { $0.formatted(.dateTime.weekday(.abbreviated)) }
        case .month:
            walk(DateComponents(hour: 0, minute: 0, weekday: 2), label: day)
        case .quarter:
            walk(DateComponents(day: 1, hour: 0, minute: 0), label: day)
        case .year:
            walk(DateComponents(day: 1, hour: 0, minute: 0), keep: { calendar.component(.month, from: $0) % 2 == 1 }) { $0.formatted(.dateTime.month(.abbreviated)) }
        default:
            walk(DateComponents(second: 0), keep: { calendar.component(.minute, from: $0) % 15 == 0 }, label: clock)
        }
        return result
    }

    var body: some View {
        let s = store.snapshot
        let end = heldEnd ?? s.date
        let start = end.addingTimeInterval(-range.seconds)
        let fraction = hover ?? marked.flatMap { date -> CGFloat? in
            let value = CGFloat(date.timeIntervalSince(start) / range.seconds)
            return value >= 0 && value <= 1 ? value : nil
        }
        let moment = fraction.map { start.addingTimeInterval(Double($0) * range.seconds) }
        let tracks = tracks(s)
        let ticks = ticks(start: start)
        Card(padding: 0) {
            // The lane is there when there is something in it; the log below says so otherwise.
            if store.events.contains(where: { ($0.resolved ?? end) >= start }) {
                alertLane(start: start, moment: moment)
                Rule()
            }
            VStack(spacing: 0) {
                ForEach(Array(tracks.enumerated()), id: \.element.id) { index, track in
                    if index > 0 { Rule() }
                    row(track, start: start, moment: moment, guides: ticks.map(\.at), first: index == 0)
                }
            }
            .overlay(alignment: .leading) {
                // One pointer for every row.
                GeometryReader { proxy in
                    let plotWidth = max(1, proxy.size.width - labelWidth - Metrics.cardPadding)
                    Color.clear
                        .contentShape(Rectangle())
                        .onContinuousHover { phase in
                            switch phase {
                            case .active(let point):
                                if heldEnd == nil { heldEnd = store.snapshot.date }
                                hover = min(1, max(0, point.x / plotWidth))
                            case .ended:
                                hover = nil
                                heldEnd = nil
                            }
                        }
                        .frame(width: plotWidth)
                        .offset(x: labelWidth)
                        .overlay(alignment: .topLeading) {
                            if let fraction {
                                Rectangle().fill(Shade.cursor).frame(width: 1)
                                    .offset(x: labelWidth + fraction * plotWidth)
                                    .allowsHitTesting(false)
                            }
                        }
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: Tip.dismissAll)) { _ in
                hover = nil
                heldEnd = nil
            }
            Rule()
            axis(start: start, fraction: fraction, moment: moment, ticks: ticks)
        }
    }

    /// What needed attention, on the same time axis as the readings: each alert a bar from
    /// when it began to when it ended, in its severity's colour.
    private func alertLane(start: Date, moment: Date?) -> some View {
        let range = range
        let end = start.addingTimeInterval(range.seconds)
        let events = store.events.filter { ($0.resolved ?? end) >= start && $0.date <= end }
        let ongoing = events.filter { $0.resolved == nil }.count
        return HStack(spacing: 0) {
            HStack(spacing: 6) {
                Text("Alerts").font(Typo.bodyStrong)
                Text(events.isEmpty ? "None" : (ongoing > 0 ? "\(events.count), \(ongoing) ongoing" : "\(events.count)"))
                    .font(Typo.caption).monospacedDigit().foregroundStyle(Shade.text2)
            }
            .padding(.leading, Metrics.cardPadding)
            .frame(width: labelWidth, alignment: .leading)
            .accessibilityElement(children: .combine)
            Canvas { context, size in
                for event in events.reversed() {
                    let from = max(0, CGFloat(event.date.timeIntervalSince(start) / range.seconds)) * size.width
                    let to = min(1, CGFloat((event.resolved ?? end).timeIntervalSince(start) / range.seconds)) * size.width
                    // The one being pointed at stands taller.
                    let pointed = moment.map { $0 >= event.date.addingTimeInterval(-range.seconds / 200) && $0 <= (event.resolved ?? end).addingTimeInterval(range.seconds / 200) } ?? false
                    let height: CGFloat = pointed ? 10 : 6
                    let bar = CGRect(x: from, y: (size.height - height) / 2, width: max(6, to - from), height: height)
                    context.fill(Path(roundedRect: bar, cornerRadius: height / 2), with: .color(event.insight.severity.color))
                }
            }
            .padding(.trailing, Metrics.cardPadding)
            .accessibilityHidden(true)
        }
        .frame(height: 30)
    }

    private func has(_ key: MetricKey, _ live: Bool) -> Bool {
        // A reading that comes and goes keeps its row for as long as the range holds any of it.
        live || !store.history(key, range: range, maxPoints: 240).isEmpty
    }

    private func tracks(_ s: Snapshot) -> [Track] {
        let fahrenheit = store.settings.fahrenheit
        var tracks = [
            Track(id: "CPU", key: .cpu, color: Hue.cpu, now: Fmt.percent(s.cpu.total), format: { Fmt.percent($0) }),
            Track(id: "Memory", key: .memory, color: Hue.memory, now: Fmt.percent(s.memory.usedFraction), format: { Fmt.percent($0) }, fixedTop: 1),
        ]
        if has(.gpu, s.gpu.available) {
            tracks.append(Track(id: "GPU", key: .gpu, color: Hue.gpu, now: Fmt.percent(s.gpu.utilization), format: { Fmt.percent($0) }))
        }
        if has(.temperature, s.sensors.hottest != nil) {
            let peak = store.historyPeak(.temperature, range: range)?.value
            tracks.append(Track(id: "Temperature", key: .temperature, color: Hue.sensors, now: s.sensors.hottest.map { Fmt.temperature($0.celsius, fahrenheit: fahrenheit) } ?? "—",
                                format: { Fmt.temperature($0, fahrenheit: fahrenheit) }, fixedTop: TemperatureAxis.bounds(fahrenheit: fahrenheit, peak: peak).top,
                                baseline: TemperatureAxis.bounds(fahrenheit: fahrenheit, peak: peak).baseline))
        }
        if has(.power, s.battery.systemPower != nil) {
            tracks.append(Track(id: "Power", key: .power, color: Hue.power, now: s.battery.systemPower.map { Fmt.power($0) } ?? "—", format: { Fmt.power($0) }, floor: 10))
        }
        if has(.battery, s.battery.present) {
            tracks.append(Track(id: "Battery", key: .battery, color: Hue.battery, now: "\(s.battery.percent)%", format: { Fmt.percent($0) }, fixedTop: 1, reportsLow: true))
        }
        tracks.append(Track(id: "Network", key: .netDown, second: .netUp, color: Hue.network, now: FlowText.total(s.network.downRate, s.network.upRate), format: { Fmt.rate($0) }, floor: 16 * 1024, binary: true, names: ("Down", "Up")))
        tracks.append(Track(id: "Disk", key: .diskRead, second: .diskWrite, color: Hue.disk, now: FlowText.total(s.disk.readRate, s.disk.writeRate), format: { Fmt.rate($0) }, floor: 256 * 1024, binary: true, names: ("Read", "Write")))
        return tracks
    }

    /// A date short enough for the label column, as precise as the range warrants.
    /// A date short enough for the label column, written the one way the app writes them.
    private func shortDate(_ date: Date, long: Bool = false, inSentence: Bool = false) -> String {
        Fmt.when(date, now: store.snapshot.date, inSentence: inSentence)
    }

    private func nearest(_ points: [TimedValue], to moment: Date) -> TimedValue? {
        // A stretch either side counts as "at this moment".
        let reach = max(90, range.seconds / 240 * 1.5)
        return points.min { abs($0.date.timeIntervalSince(moment)) < abs($1.date.timeIntervalSince(moment)) }.flatMap { abs($0.date.timeIntervalSince(moment)) <= reach ? $0 : nil }
    }

    private func row(_ track: Track, start: Date, moment: Date?, guides: [Date], first isFirstRow: Bool) -> some View {
        let range = range
        let first = store.history(track.key, range: range, maxPoints: 240)
        let second = track.second.map { store.history($0, range: range, maxPoints: 240) } ?? []
        let highest = max(first.map(\.value).max() ?? 0, second.map(\.value).max() ?? 0)
        let top = track.fixedTop ?? niceCeiling(max(track.floor, highest), base: track.binary ? 1024 : 10)
        let under = moment.flatMap { nearest(first, to: $0) }
        let underSecond = moment.flatMap { nearest(second, to: $0) }
        let mean: Double? = {
            guard let one = store.historyMean(track.key, range: range) else { return nil }
            guard let other = track.second else { return one }
            return one + (store.historyMean(other, range: range) ?? 0)
        }()

        // At rest: the average over the range (a page about the past leads with the past), or
        // for a battery its level now. While pointing: the reading at that moment, the same
        // size in the same place, with a pair's two halves told apart on the line below.
        let value: String
        let prefix: String
        var caption: String
        if moment == nil {
            if track.reportsLow {
                prefix = "Now"
                value = track.now
            } else {
                prefix = "Avg"
                value = mean.map(track.format) ?? "—"
            }
            if track.reportsLow {
                let low = store.historyLow(track.key, range: range)
                caption = low.map { $0.value >= 0.995 ? "Stayed full" : "Low \(track.format($0.value)) · \(shortDate($0.date))" } ?? "No readings yet"
            } else {
                // For a pair, the peak of the two together: the same sum the average is of.
                let peak = track.second.map { store.historyPeak(sumOf: track.key, $0, range: range) } ?? store.historyPeak(track.key, range: range)
                caption = peak.map { "Peak \(track.format($0.value)) · \(shortDate($0.date))" } ?? "No readings yet"
            }
        } else if let names = track.names {
            prefix = "At"
            value = under == nil && underSecond == nil ? "—" : track.format((under?.value ?? 0) + (underSecond?.value ?? 0))
            let parts = Fmt.rateParts(under?.value ?? 0, underSecond?.value ?? 0)
            caption = under == nil && underSecond == nil ? "No reading here" : "\(names.0) \(parts.first) · \(names.1) \(parts.second)"
        } else {
            prefix = "At"
            value = under.map { track.format($0.value) } ?? "—"
            caption = under.map { shortDate($0.date) } ?? "No reading here"
        }

        return HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 3) {
                // One line: which reading, and its figure.
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    Circle().fill(track.color).frame(width: 6, height: 6).alignmentGuide(.firstTextBaseline) { $0[.bottom] + 3 }
                    Text(track.id).font(Typo.bodyStrong)
                    // One slot for "Avg", "Now" and "At", so the figure never shifts sideways.
                    Text(prefix).font(Typo.caption).foregroundStyle(Shade.text2).frame(width: 24, alignment: .trailing)
                    Text(value).font(Typo.heading).monospacedDigit().lineLimit(1)
                }
                Text(caption)
                    .font(Typo.caption)
                    .foregroundStyle(Shade.text3)
                    .monospacedDigit()
                    .lineLimit(1)
                    .help(caption)
            }
            .padding(.leading, Metrics.cardPadding)
            .frame(width: labelWidth, alignment: .leading)
            .frame(maxHeight: .infinity)
            // The row's scale, beside the plot it measures and clear of its line.
            .overlay(alignment: .topTrailing) {
                // A pair's scale runs both ways from its centre line, and says which way is which.
                Text((track.names.map { "\($0.0) " } ?? "") + TimeChart.axisLabel(track.format(top), isZero: false))
                    .font(Typo.caption)
                    .monospacedDigit()
                    .foregroundStyle(Shade.text3)
                    .padding(.top, 1)
                    .padding(.trailing, 8)
            }
            .overlay(alignment: .bottomTrailing) {
                // A scale that does not start at nothing says where it starts.
                if track.baseline != 0 || track.names != nil {
                    Text(track.names?.1 ?? TimeChart.axisLabel(track.format(track.baseline), isZero: false))
                        .font(Typo.caption).monospacedDigit().foregroundStyle(Shade.text3)
                        .padding(.bottom, 1).padding(.trailing, 8)
                }
            }
            .accessibilityElement(children: .combine)

            let mirroredRow = track.second != nil
            Canvas { context, size in
                if !mirroredRow {
                    // The top of the scale, as a rule the label beside it sits on.
                    var cap = Path()
                    cap.move(to: CGPoint(x: 0, y: 8.5))
                    cap.addLine(to: CGPoint(x: size.width, y: 8.5))
                    context.stroke(cap, with: .color(Shade.line.opacity(0.6)), lineWidth: 1)
                }
                // The axis's marks run up through every row.
                for guide in guides {
                    let x = (CGFloat(guide.timeIntervalSince(start) / range.seconds) * size.width).rounded() + 0.5
                    var rule = Path()
                    rule.move(to: CGPoint(x: x, y: 0))
                    rule.addLine(to: CGPoint(x: x, y: size.height))
                    context.stroke(rule, with: .color(Shade.line.opacity(0.6)), lineWidth: 1)
                }
                let span = max(top - track.baseline, .leastNonzeroMagnitude)
                let mirrored = track.second != nil
                let middle = size.height / 2
                func place(_ point: TimedValue, lower: Bool = false) -> CGPoint {
                    let x = CGFloat(point.date.timeIntervalSince(start) / range.seconds) * size.width
                    let share = CGFloat(min(1, max(0, (point.value - track.baseline) / span)))
                    if mirrored { return CGPoint(x: x, y: lower ? middle + share * (middle - 6) : middle - share * (middle - 6)) }
                    return CGPoint(x: x, y: size.height - 8 - share * (size.height - 16))
                }
                // A stretch with no readings (the Mac asleep, Basalt closed) is left empty.
                let gap = max(180, range.seconds / 240 * 3)
                func draw(_ points: [TimedValue], lower: Bool, color: Color) {
                    var runs: [[TimedValue]] = []
                    for point in points {
                        if let last = runs.last?.last, point.date.timeIntervalSince(last.date) <= gap {
                            runs[runs.count - 1].append(point)
                        } else {
                            runs.append([point])
                        }
                    }
                    let floorY = mirrored ? middle : size.height
                    // Between two stretches of readings nothing was recording: a quiet band says
                    // so, where an empty plot could be taken for "zero".
                    if !lower {
                        // The same before the first reading in the range, and it is said once.
                        if let head = runs.first?.first, case let x = CGFloat(head.date.timeIntervalSince(start) / range.seconds) * size.width, x > 12 {
                            context.fill(Path(CGRect(x: 0, y: 0, width: x - 3, height: size.height)), with: .color(Shade.raised.opacity(0.6)))
                            if isFirstRow, x > 170 {
                                context.draw(Text("Basalt wasn't recording").font(Typo.caption).foregroundStyle(Shade.text3), at: CGPoint(x: (x - 3) / 2, y: size.height / 2), anchor: .center)
                            }
                        }
                        for (before, after) in zip(runs, runs.dropFirst()) {
                            guard let from = before.last, let to = after.first else { continue }
                            let x0 = CGFloat(from.date.timeIntervalSince(start) / range.seconds) * size.width
                            let x1 = CGFloat(to.date.timeIntervalSince(start) / range.seconds) * size.width
                            context.fill(Path(CGRect(x: x0 + 3, y: 0, width: max(0, x1 - x0 - 6), height: size.height)), with: .color(Shade.raised.opacity(0.6)))
                        }
                    }
                    for run in runs {
                        let placed = run.map { place($0, lower: lower) }
                        guard let head = placed.first, let tail = placed.last else { continue }
                        if placed.count == 1 {
                            context.fill(Path(ellipseIn: CGRect(x: head.x - 2.5, y: head.y - 2.5, width: 5, height: 5)), with: .color(color))
                            continue
                        }
                        let line = TimeChart.smoothPath(placed)
                        var area = line
                        area.addLine(to: CGPoint(x: tail.x, y: floorY))
                        area.addLine(to: CGPoint(x: head.x, y: floorY))
                        area.closeSubpath()
                        // Densest at the line, gone by the floor: a wash, never a slab.
                        let edge = mirrored ? (lower ? size.height : 0) : 0
                        context.fill(area, with: .linearGradient(Gradient(colors: [color.opacity(0.18), color.opacity(0)]), startPoint: CGPoint(x: 0, y: edge), endPoint: CGPoint(x: 0, y: floorY)))
                        context.stroke(line, with: .color(color), style: StrokeStyle(lineWidth: 1.4, lineCap: .round, lineJoin: .round))
                    }
                }
                if mirrored {
                    // The centre line only where there are readings: an unrecorded stretch is
                    // empty, as in every other row, not "zero".
                    if let from = (first + second).map(\.date).min(), let to = (first + second).map(\.date).max() {
                        var zero = Path()
                        zero.move(to: CGPoint(x: CGFloat(from.timeIntervalSince(start) / range.seconds) * size.width, y: middle))
                        zero.addLine(to: CGPoint(x: CGFloat(to.timeIntervalSince(start) / range.seconds) * size.width, y: middle))
                        context.stroke(zero, with: .color(Shade.line), lineWidth: 1)
                    }
                } else if !track.reportsLow, let mean, moment == nil, first.count > 1 {
                    // The average the row leads with, as a level on its plot.
                    let share = CGFloat(min(1, max(0, (mean - track.baseline) / span)))
                    let y = (size.height - 8 - share * (size.height - 16)).rounded() + 0.5
                    // Only across the time there are readings for.
                    let from = CGFloat((first.first?.date ?? start).timeIntervalSince(start) / range.seconds) * size.width
                    let to = CGFloat((first.last?.date ?? start).timeIntervalSince(start) / range.seconds) * size.width
                    var level = Path()
                    level.move(to: CGPoint(x: from, y: y))
                    level.addLine(to: CGPoint(x: to, y: y))
                    context.stroke(level, with: .color(Shade.text3.opacity(0.7)), style: StrokeStyle(lineWidth: 1, dash: [2, 3]))
                }
                draw(first, lower: false, color: track.color.a)
                if mirrored { draw(second, lower: true, color: track.color.soft) }
                for (point, lower, color) in [(under, false, track.color.a), (underSecond, true, track.color.soft)] {
                    guard let point else { continue }
                    let center = place(point, lower: lower)
                    context.fill(Path(ellipseIn: CGRect(x: center.x - 4, y: center.y - 4, width: 8, height: 8)), with: .color(Shade.card))
                    context.fill(Path(ellipseIn: CGRect(x: center.x - 2.5, y: center.y - 2.5, width: 5, height: 5)), with: .color(color))
                }
            }
            .padding(.trailing, Metrics.cardPadding)
            .accessibilityHidden(true)
        }
        .frame(height: rowHeight)
    }

    /// The one time axis: marks on round clock and calendar times, a mark for each alert, and,
    /// while pointing, the time under the pointer.
    private func axis(start: Date, fraction: CGFloat?, moment: Date?, ticks: [Tick]) -> some View {
        let range = range
        return Canvas { context, size in
            let ink = Shade.text3
            // While pointing, the time under the pointer is drawn; only the marks it would
            // cover step aside, so the rest of the axis stays readable.
            var pointer: (x: CGFloat, width: CGFloat, text: GraphicsContext.ResolvedText)?
            if let fraction, let moment {
                let resolved = context.resolve(Text(TimeChart.timeLabel(moment, window: 7200)).font(Typo.captionStrong).foregroundStyle(Shade.text))
                let width = resolved.measure(in: size).width + 12
                pointer = (min(max(width / 2, fraction * size.width), size.width - width / 2), width, resolved)
            }
            func clear(_ x: CGFloat, _ half: CGFloat) -> Bool {
                guard let pointer else { return true }
                return abs(x - pointer.x) > pointer.width / 2 + half + 4
            }
            var lastEdge: CGFloat = 0
            for tick in ticks {
                let x = CGFloat(tick.labelAt.timeIntervalSince(start) / range.seconds) * size.width
                let text = context.resolve(Text(tick.label).font(Typo.caption).foregroundStyle(ink))
                let half = text.measure(in: size).width / 2
                // Never over the last mark, off the edge, or on top of "now".
                guard x - half > lastEdge + 8, x + half < size.width - 34, clear(x, half) else { continue }
                context.draw(text, at: CGPoint(x: x, y: size.height / 2 + 3), anchor: .center)
                lastEdge = x + half
            }
            if clear(size.width - 12, 12) {
                context.draw(Text("now").font(Typo.caption).foregroundStyle(ink), at: CGPoint(x: size.width, y: size.height / 2 + 3), anchor: .trailing)
            }
            if let pointer {
                context.fill(Path(roundedRect: CGRect(x: pointer.x - pointer.width / 2, y: 8, width: pointer.width, height: 18), cornerRadius: 4), with: .color(Shade.selected))
                context.draw(pointer.text, at: CGPoint(x: pointer.x, y: 17), anchor: .center)
            }
        }
        .frame(height: 32)
        .padding(.leading, labelWidth)
        .padding(.trailing, Metrics.cardPadding)
        .accessibilityHidden(true)
    }
}

// MARK: - Settings

struct SettingsPage: View {
    @Environment(Store.self) private var store
    @Environment(Settings.self) private var settings
    @State private var launchAtLogin: Bool
    @State private var loginNote: String?
    @State private var loginNeedsApproval = false
    @State private var copied = false
    /// A shorter history period waiting for the person to confirm it.
    @State private var shorterRetention: Int?
    @State private var copyReset: Task<Void, Never>?

    init() {
        // The real value from the first frame, so the switch never slides into place on its own.
        _launchAtLogin = State(initialValue: SMAppServiceStatus.isEnabled)
    }

    var body: some View {
        @Bindable var settings = settings
        PageScroll {
            // One column, read top to bottom.
            VStack(spacing: Metrics.gap) {
                TitledCard(title: "General") {
                    row("Update every", "Faster updates use a little more energy.") {
                        SegmentPicker(options: [(1.0, "1s"), (2.0, "2s"), (3.0, "3s"), (5.0, "5s")], selection: $settings.updateInterval, label: "Update every")
                    }
                    Rule()
                    // Pending approval is on, with a note; only a refusal from macOS is an error.
                    row("Open at login", loginNote ?? (loginNeedsApproval ? "Waiting for you to allow Basalt in System Settings." : "Basalt starts when you log in."),
                        tone: loginNote != nil ? Hue.serious : (loginNeedsApproval ? Hue.warning : Shade.text2)) {
                        if loginNeedsApproval {
                            Button("Open Login Items") { SMAppServiceStatus.openSettings() }
                                .buttonStyle(.pill)
                                .controlSize(.small)
                        }
                        Toggle("Open at login", isOn: $launchAtLogin)
                            .toggleStyle(BlockToggleStyle())
                            .onChange(of: launchAtLogin) { _, value in
                                guard value != SMAppServiceStatus.isEnabled else { return }
                                // If macOS refuses, the switch goes back and the row says why.
                                let failure = settings.setLaunchAtLogin(value)
                                refreshPermissions()
                                loginNote = failure
                                if SMAppServiceStatus.needsApproval, value { SMAppServiceStatus.openSettings() }
                            }
                    }
                    Rule()
                    row("Show the window when Basalt opens", "Turn off to start in the menu bar only.") {
                        Toggle("Show the window when Basalt opens", isOn: $settings.openWindowAtLaunch).toggleStyle(BlockToggleStyle())
                    }
                    Rule()
                    row("Hide the Dock icon when the window is closed", "Basalt keeps running next to the clock.") {
                        Toggle("Hide the Dock icon", isOn: $settings.hideDockIcon).toggleStyle(BlockToggleStyle())
                    }
                    Rule()
                    row("Temperature unit") {
                        SegmentPicker(options: [(false, "°C"), (true, "°F")], selection: $settings.fahrenheit, label: "Temperature unit")
                    }
                }

                TitledCard(title: "Menu bar", note: "Shown next to the clock") {
                    // The item itself, where it would sit: in a strip of menu bar, left of the
                    // things that are always there.
                    HStack(spacing: 12) {
                        Spacer(minLength: 12)
                        Image(nsImage: StatusRenderer.image(store: store, sticky: false))
                            .renderingMode(.template)
                            .foregroundStyle(Shade.text)
                        Image(systemName: "switch.2").font(.system(size: 12)).foregroundStyle(Shade.text2)
                        Text(store.snapshot.date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated).hour().minute()))
                            .font(.system(size: 13)).monospacedDigit().foregroundStyle(Shade.text2)
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 26)
                    .background(Shade.raised, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .accessibilityHidden(true)
                    if StatusRenderer.width(store: store) > 240 {
                        Text("Wide. On a MacBook with a notch, macOS may hide it.")
                            .font(Typo.caption)
                            .foregroundStyle(Hue.warning)
                            .padding(.top, 6)
                    }
                    Color.clear.frame(height: 12)
                    // Only the readings this Mac has, in an even grid of chips: lit and ticked
                    // when shown.
                    // Rows of equal length wherever the count allows: five or fewer in one row,
                    // six as three and three, more as rows of four.
                    // Related readings sit together: the processors, then what flows and what powers.
                    let offered = MenuBarReading.allCases.filter { available($0) }
                    let across = offered.count <= 5 ? max(1, offered.count) : (offered.count == 6 ? 3 : 4)
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: across), spacing: 8) {
                        ForEach(offered) { reading in
                            MenuBarChip(reading: reading, isOn: settings.menuBarReadings.contains(reading),
                                        symbol: reading == .battery ? (settings.menuBarReadings.contains(.battery) ? BatteryGlyph.name(percent: store.snapshot.battery.percent) : "battery.100percent") : reading.symbol) {
                                settings.toggle(reading)
                            }
                        }
                    }
                    .padding(.bottom, 8)
                    Rule()
                    let cpuShown = settings.menuBarReadings.contains(.cpu)
                    row("CPU shows as", cpuShown ? "A chip symbol, or recent readings as bars." : "Turn on the CPU reading to use this.") {
                        SegmentPicker(options: [(false, "Symbol"), (true, "Graph")], selection: $settings.menuBarGraph, label: "CPU shows as")
                            .disabled(!cpuShown)
                            .opacity(cpuShown ? 1 : 0.45)
                    }
                }

                TitledCard(title: "Alerts") {
                    row("Send notifications", store.notificationsDenied ? "Turned off for Basalt in System Settings." : "One notification when an alert starts.",
                        tone: store.notificationsDenied ? Hue.warning : Shade.text2) {
                        if store.notificationsDenied {
                            Button("Open System Settings") {
                                if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(Bundle.main.bundleIdentifier ?? "")") { NSWorkspace.shared.open(url) }
                            }
                            .buttonStyle(.pill)
                            .controlSize(.small)
                        }
                        // Off, and saying so, whenever macOS would not deliver them.
                        Toggle("Send notifications", isOn: Binding(
                            get: { settings.notifications && !store.notificationsDenied },
                            set: { enabled in
                                settings.notifications = enabled
                                if enabled { store.requestNotificationPermission() }
                            }
                        ))
                        .toggleStyle(BlockToggleStyle())
                        .disabled(store.notificationsDenied)
                    }
                    Rule()
                    row("Alert when an app stays above", "Measured against one core, held for two minutes.") {
                        SegmentPicker(options: [(50.0, "50%"), (90.0, "90%"), (150.0, "150%"), (300.0, "300%")], selection: $settings.cpuAlertPercent, label: "CPU alert threshold")
                    }
                    Rule()
                    row("Alert when the Mac is hotter than", "For half a minute or more.") {
                        SegmentPicker(options: [85.0, 95.0, 105.0].map { ($0, Fmt.temperature($0, fahrenheit: settings.fahrenheit)) }, selection: $settings.hotAlertCelsius, label: "Temperature alert threshold")
                    }
                }

                TitledCard(title: "History") {
                    // Choosing a shorter period throws readings away, and the row says so beforehand.
                    // A longer period applies at once. A shorter one deletes readings, so it asks.
                    row("Keep history for", "One reading a minute, kept on this Mac.") {
                        SegmentPicker(options: [(7, "7d"), (30, "30d"), (90, "90d"), (365, "1y")], selection: Binding(
                            get: { store.historyRetentionDays },
                            set: { days in
                                // Only asked when there are readings old enough to lose.
                                let oldest = store.minuteRecords.first.map { Date(timeIntervalSince1970: $0.timestamp) }
                                let loses = oldest.map { $0 < Date().addingTimeInterval(-Double(days) * 86400) } ?? false
                                if days < store.historyRetentionDays, loses {
                                    shorterRetention = days
                                } else {
                                    settings.historyDays = days
                                    store.setHistoryRetention(days: days)
                                }
                            }
                        ), label: "Keep history for")
                    }
                }

                TitledCard(title: "About") {
                    Text("Basalt makes no network connections, and asks before quitting or suspending anything.")
                        .font(Typo.body)
                        .foregroundStyle(Shade.text2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.bottom, 10)
                    Rule()
                    let translocated = (Bundle.main.executablePath ?? "").contains("/AppTranslocation/")
                    row("Command line", translocated ? "Move Basalt to the Applications folder to use it from a terminal." : "The same readings in a terminal.") {
                        Button {
                            ProcessControl.copy("\"\(Bundle.main.executablePath ?? "Basalt")\" status")
                            copied = true
                            // Each click restarts the wait, so a second one never cuts the first short.
                            copyReset?.cancel()
                            copyReset = Task {
                                try? await Task.sleep(for: .seconds(1.5))
                                if !Task.isCancelled { copied = false }
                            }
                        } label: {
                            // Sized for the longer label, so the button never changes width.
                            Text("Copy Command").hidden().overlay { Text(copied ? "Copied" : "Copy Command") }
                        }
                        .buttonStyle(.pill)
                        .disabled(translocated)
                    }
                }
            }
            .frame(maxWidth: 640, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .alert("Delete readings older than \(shorterRetention ?? 0) days?", isPresented: Binding(get: { shorterRetention != nil }, set: { if !$0 { shorterRetention = nil } })) {
            Button("Delete", role: .destructive) {
                if let days = shorterRetention {
                    settings.historyDays = days
                    store.setHistoryRetention(days: days)
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("History and alerts from before then are removed now and can't be brought back.")
        }
        .onAppear { refreshPermissions() }
        // Coming back from System Settings, the page shows what was decided there.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in refreshPermissions() }
        .onChange(of: settings.updateInterval) { _, _ in notifyChanged() }
        .onChange(of: settings.menuBarReadings) { _, _ in notifyChanged() }
        .onChange(of: settings.menuBarGraph) { _, _ in notifyChanged() }
        .onChange(of: settings.fahrenheit) { _, _ in notifyChanged() }
        .onChange(of: settings.cpuAlertPercent) { _, _ in notifyChanged() }
        .onChange(of: settings.hotAlertCelsius) { _, _ in notifyChanged() }
    }

    /// Reads what macOS currently allows, without animating the switches into place.
    private func refreshPermissions() {
        var transaction = Transaction(animation: nil)
        transaction.disablesAnimations = true
        withTransaction(transaction) {
            loginNeedsApproval = SMAppServiceStatus.needsApproval
            // An error stays only while what it describes is still true.
            if SMAppServiceStatus.isEnabled == launchAtLogin || loginNeedsApproval { loginNote = nil }
            if launchAtLogin != SMAppServiceStatus.isEnabled { launchAtLogin = SMAppServiceStatus.isEnabled }
        }
        store.refreshNotificationStatus()
    }

    private func notifyChanged() {
        (NSApp.delegate as? AppDelegate)?.settingsChanged()
    }

    /// Whether this Mac has the reading at all.
    private func available(_ reading: MenuBarReading) -> Bool {
        let s = store.snapshot
        switch reading {
        case .gpu: return s.gpu.available
        case .battery: return s.battery.present
        case .power: return s.battery.systemPower != nil
        case .temperature: return s.sensors.hottest != nil
        default: return true
        }
    }

    /// A setting: what it is on the left, its control on the right. The text wraps in the room
    /// the control leaves; the control never moves, whatever the text says.
    private func row<Control: View>(_ title: String, _ detail: String? = nil, tone: Color = Shade.text2, @ViewBuilder control: () -> Control) -> some View {
        HStack(alignment: .center, spacing: 16) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(Typo.row)
                if let detail {
                    Text(detail)
                        .font(Typo.caption)
                        .foregroundStyle(tone)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 8) { control() }
                .fixedSize()
        }
        .padding(.vertical, 6)
        .frame(minHeight: 44)
    }
}

/// Lays chips out in rows, wrapping to the next when one is full.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(subviews, width: proposal.width ?? .infinity)
        return CGSize(width: proposal.width ?? rows.width, height: rows.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (index, origin) in arrange(subviews, width: bounds.width).origins.enumerated() {
            subviews[index].place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y), proposal: .unspecified)
        }
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> (origins: [CGPoint], width: CGFloat, height: CGFloat) {
        var origins: [CGPoint] = []
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, widest: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0
                y += rowHeight + spacing
                rowHeight = 0
            }
            origins.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            widest = max(widest, x - spacing)
        }
        return (origins, widest, y + rowHeight)
    }
}

/// One menu bar reading in Settings: lit and ticked when shown.
private struct MenuBarChip: View {
    let reading: MenuBarReading
    let isOn: Bool
    let symbol: String
    let toggle: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                Image(systemName: symbol).font(.system(size: 11)).symbolRenderingMode(.monochrome).frame(width: 16)
                    .foregroundStyle(isOn ? Shade.text : Shade.text3)
                Text(reading.label).font(Typo.bodyStrong).lineLimit(1)
                Spacer(minLength: 2)
                Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).opacity(isOn ? 1 : 0)
            }
            .foregroundStyle(isOn || hovering ? Shade.text : Shade.text2)
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background {
                let shape = RoundedRectangle(cornerRadius: Metrics.controlRadius, style: .continuous)
                Group {
                    if isOn {
                        shape.fill(hovering ? Shade.keyHover : Shade.selected).strokeBorder(Shade.lineStrong, lineWidth: 1)
                    } else {
                        shape.fill(hovering ? Shade.hover : .clear).strokeBorder(Shade.line, lineWidth: 1)
                    }
                }
                .animation(hovering ? nil : Motion.hoverOut, value: hovering)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.pressable)
        .onHover { hovering = $0 }
        .resetsHover { hovering = false }
        .accessibilityLabel(reading.label)
        .accessibilityValue(isOn ? "Shown" : "Hidden")
        .accessibilityAddTraits(.isToggle)
    }
}
