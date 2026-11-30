import AppKit
import BasaltCore
import SwiftUI

/// Everything Basalt knows about the selected app or process.
struct InspectorView: View {
    @Environment(Store.self) private var store
    @Binding var pending: PendingAction?

    var body: some View {
        Group {
            switch store.selection {
            case .app(let id):
                if let app = store.app(id) {
                    // An app that is one process is shown as that process, with everything
                    // known about it, not as a list of one.
                    if app.processCount == 1, let only = store.snapshot.processes.process(app.leaderPid) {
                        ProcessInspectorView(process: only, pending: $pending)
                    } else {
                        AppInspector(app: app, pending: $pending)
                    }
                } else {
                    ended
                }
            case .process(let pid):
                if let process = store.snapshot.processes.process(pid) {
                    ProcessInspectorView(process: process, pending: $pending)
                } else {
                    ended
                }
            case nil:
                placeholder("Nothing selected", "Pick an app to see its processes, or a process to see its signature, ports and open files.")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    private var ended: some View {
        placeholder("No longer running", "That app or process has ended.")
    }

    private func placeholder(_ title: String, _ detail: String) -> some View {
        VStack(spacing: 6) {
            Text(title).font(Typo.heading)
            Text(detail)
                .font(Typo.body)
                .foregroundStyle(Shade.text2)
                .multilineTextAlignment(.center)
        }
        .padding(28)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A group in the inspector: a quiet heading over its content, separated by a hairline, with
/// no box of its own.
private struct InspectorSection<Content: View>: View {
    let title: String
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Rule()
            Text(title)
                .font(Typo.captionStrong)
                .foregroundStyle(Shade.text2)
                .padding(.top, 14)
                .padding(.bottom, 4)
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// How the selection has been doing: its processor use and its memory, each a figure, a line
/// over the last readings, and the peak and average of that line. The table has the figures of
/// this second; the shape over time is what this adds.
private struct TrendCard: View {
    let cpu: Double
    let memory: UInt64
    let cpuTrail: [Double]
    let memoryTrail: [Double]
    /// How long the trails cover, in seconds.
    let span: TimeInterval

    private var period: String {
        if span < 3 { return "Watching since just now" }
        if span < 90 { return "Last \(Int(span.rounded())) seconds" }
        let minutes = Int((span / 60).rounded())
        return "Last \(minutes) minutes"
    }

    private func summary(_ values: [Double], _ format: (Double) -> String) -> String {
        guard values.count > 1, let peak = values.max() else { return "" }
        return "Peak \(format(peak)) · Avg \(format(values.reduce(0, +) / Double(values.count)))"
    }

    var body: some View {
        let cpuSummary = summary(cpuTrail) { Fmt.cpu($0) }
        let memorySummary = summary(memoryTrail) { Fmt.bytes(UInt64(max(0, $0))) }
        VStack(alignment: .leading, spacing: 10) {
            row("CPU", Fmt.cpu(cpu), cpuSummary, cpuTrail, Hue.cpu, minSpan: 20)
            Rule()
            row("Memory", Fmt.bytes(memory), memorySummary, memoryTrail, Hue.memory, minSpan: 64 * 1024 * 1024)
            Text(period)
                .font(Typo.caption)
                .foregroundStyle(Shade.text3)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .padding(12)
        .background(Shade.raised, in: RoundedRectangle(cornerRadius: Metrics.innerRadius, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("CPU \(Fmt.cpu(cpu)) of one core. \(cpuSummary). Memory \(Fmt.bytes(memory)). \(memorySummary). \(period).")
    }

    private func row(_ label: String, _ value: String, _ summary: String, _ trail: [Double], _ hue: Tone, minSpan: Double) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(label).label()
                Spacer(minLength: 8)
                Text(summary).font(Typo.caption).monospacedDigit().foregroundStyle(Shade.text3).lineLimit(1)
            }
            HStack(alignment: .bottom, spacing: 12) {
                Text(value).font(Typo.title).monospacedDigit().lineLimit(1).frame(width: 106, alignment: .leading)
                Sparkline(values: trail, color: hue, minSpan: minSpan, slots: 60).frame(height: 26)
            }
        }
    }
}

/// Quit, and everything else behind one menu, at the end of the header.
private struct InspectorActions<MenuItems: View>: View {
    /// False for something that belongs to macOS or another user, which Basalt cannot stop.
    var canControl = true
    let quit: () -> Void
    @ViewBuilder var menu: MenuItems

    var body: some View {
        // Quit is offered, not pushed: a modest button beside a small menu for the rest.
        HStack(spacing: 6) {
            if canControl {
                Button("Quit…", action: quit)
                    .buttonStyle(.pill)
                    .controlSize(.small)
            }
            Menu {
                menu
            } label: {
                Image(systemName: "ellipsis").font(.system(size: 12, weight: .medium)).frame(width: 6)
            }
            .menuStyle(.button)
            .buttonStyle(.pill)
            .controlSize(.small)
            .menuIndicator(.hidden)
            .fixedSize()
            .accessibilityLabel("More actions")
        }
        .fixedSize()
    }
}

private struct AppInspector: View {
    @Environment(Store.self) private var store
    let app: AppGroup
    @Binding var pending: PendingAction?
    /// The order of the process list when the pointer came over it; held while it stays.
    @State private var heldOrder: [pid_t]?
    /// The signature of the app's main process: who made it.
    @State private var signing: SigningInfo?

    var body: some View {
        let ranked = store.processes(in: app).sorted {
            let left = ($0.cpu * 10).rounded(), right = ($1.cpu * 10).rounded()
            return left != right ? left > right : $0.pid < $1.pid
        }
        let members: [ProcessSample] = heldOrder.map { order in
            let place = Dictionary(order.enumerated().map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
            return ranked.sorted { (place[$0.pid] ?? .max, $0.pid) < (place[$1.pid] ?? .max, $1.pid) }
        } ?? ranked
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 12) {
                    AppIcon(bundlePath: app.bundlePath, size: 36)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.name).font(Typo.value).lineLimit(2)
                        // What the table cannot say at a glance.
                        Text("Running for \(Fmt.duration(store.snapshot.date.timeIntervalSince(app.startTime)))" + (app.isSuspended ? " · Suspended" : ""))
                            .font(Typo.caption)
                            .foregroundStyle(Shade.text3)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    InspectorActions(canControl: !app.isRestricted, quit: { pending = ProcessControl.quit(app, members: members) }) {
                        if !app.isRestricted {
                            Button("Force Quit…", role: .destructive) { pending = ProcessControl.forceQuit(app, members: members) }
                            Button(app.isSuspended ? "Resume…" : "Suspend…") { pending = ProcessControl.setSuspended(!app.isSuspended, app: app, members: members) }
                            Divider()
                        }
                        if let bundle = app.bundlePath {
                            Button("Show in Finder") { ProcessControl.reveal(bundle) }
                        }
                        Button("Copy Summary") { ProcessControl.copy(summary(members)) }
                    }
                }

                let trail = store.trail(app: app.id)
                TrendCard(cpu: app.cpu, memory: app.memory, cpuTrail: trail.map(\.cpu), memoryTrail: trail.map(\.memory),
                          span: store.trailSpan(readings: trail.count))

                if app.isRestricted {
                    Text("This belongs to macOS or another user. Basalt shows its CPU and memory use; macOS keeps the rest private, and it can't be quit from here.")
                        .font(Typo.body)
                        .foregroundStyle(Shade.text2)
                        .fixedSize(horizontal: false, vertical: true)
                }

                InspectorSection(title: "About") {
                    FactList(facts: aboutFacts(members))
                }
                .onChange(of: app.id) { _, _ in heldOrder = nil }
                .task(id: app.leaderPid) {
                    signing = nil
                    let pid = app.leaderPid
                    let translated = store.snapshot.processes.process(pid)?.isTranslated ?? false
                    guard !app.isRestricted else { return }
                    let details = await Task.detached(priority: .userInitiated) { ProcessInspector.inspect(pid: pid, translated: translated) }.value
                    if !Task.isCancelled { signing = details.signing }
                }

                if let signing {
                    InspectorSection(title: "Code signature") {
                        FactList(facts: [("Signed by", signing.summary)] + (signing.teamID.map { [("Team", $0)] } ?? []) + [("Sandboxed", signing.isSandboxed ? "Yes" : "No")])
                    }
                }

                InspectorSection(title: members.count == 1 ? "1 process" : "\(members.count) processes") {
                    VStack(spacing: 0) {
                        ForEach(Array(members.prefix(60).enumerated()), id: \.element.pid) { index, process in
                            if index > 0 { Rule() }
                            Button {
                                // Its group and section open in the table, so the selection is there to see.
                                store.appsCollapsed.remove(AppSection.of(app))
                                store.appsExpanded.insert(app.id)
                                store.selection = .process(process.pid)
                            } label: {
                                HStack(spacing: 6) {
                                    // A helper named after its app is told apart by the rest of
                                    // its name, so that is what is shown.
                                    Text(shortName(process))
                                        .font(Typo.body)
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                        .help(process.name)
                                    // Helpers often share a name; the number tells them apart.
                                    Text(verbatim: String(process.pid))
                                        .font(Typo.caption)
                                        .monospacedDigit()
                                        .foregroundStyle(Shade.text3)
                                        .fixedSize()
                                    Spacer(minLength: 6)
                                    // Ranked by CPU, so CPU is the figure in full white, as in the table.
                                    Text(process.cpu < 0.05 ? "0" : Fmt.cpu(process.cpu)).font(Typo.body).monospacedDigit()
                                        .foregroundStyle(process.cpu < 0.05 ? Shade.text3 : Shade.text).frame(width: 46, alignment: .trailing)
                                    Text(Fmt.bytes(process.memory)).font(Typo.body).monospacedDigit().foregroundStyle(Shade.text2).frame(width: 62, alignment: .trailing)
                                }
                                .frame(height: 28)
                                .padding(.horizontal, 6)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(RowButtonStyle(radius: Metrics.chipRadius))
                            .padding(.horizontal, -6)
                            .accessibilityHint("Inspects process \(process.pid)")
                        }
                        if members.count > 60 {
                            Text("and \(members.count - 60) more")
                                .font(Typo.caption)
                                .foregroundStyle(Shade.text3)
                                .padding(.top, 6)
                        }
                    }
                    .onHover { inside in heldOrder = inside ? members.map(\.pid) : nil }
                    .resetsHover { heldOrder = nil }
                }
            }
            .padding(Metrics.cardPadding)
        }
    }

    private func shortName(_ process: ProcessSample) -> String {
        guard process.name.hasPrefix(app.name), process.name.count > app.name.count else { return process.name }
        let rest = process.name.dropFirst(app.name.count).trimmingCharacters(in: .whitespaces)
        return rest.isEmpty ? process.name : rest
    }

    /// What the app is, as opposed to what it is doing: the table beside it cannot say this.
    private func aboutFacts(_ members: [ProcessSample]) -> [(String, String)] {
        var facts: [(String, String)] = []
        if let bundle = app.bundlePath, let info = Bundle(path: bundle)?.infoDictionary {
            if let version = info["CFBundleShortVersionString"] as? String { facts.append(("Version", version)) }
            if let identifier = info["CFBundleIdentifier"] as? String { facts.append(("Identifier", identifier)) }
        }
        // Only what the table's own columns do not carry.
        if !app.isRestricted {
        }
        facts.append(("Location", subtitle(members)))
        let users = Array(Set(members.map(\.user))).sorted()
        if !users.isEmpty { facts.append((users.count == 1 ? "User" : "Users", users.prefix(3).joined(separator: ", "))) }
        let ports = store.snapshot.developer.ports.filter { app.pids.contains($0.pid) }.map(\.port)
        if !ports.isEmpty { facts.append(("Listening on", Array(Set(ports)).sorted().prefix(6).map(String.init).joined(separator: ", "))) }
        return facts
    }

    private func subtitle(_ members: [ProcessSample]) -> String {
        if let bundle = app.bundlePath { return (bundle as NSString).abbreviatingWithTildeInPath }
        return members.first.map { ($0.path as NSString).abbreviatingWithTildeInPath } ?? "Process \(app.leaderPid)"
    }

    private func summary(_ members: [ProcessSample]) -> String {
        var lines = [
            "\(app.name)",
            "CPU: \(Fmt.cpu(app.cpu))",
            "Memory: \(Fmt.bytes(app.memory))",
            "Power: \(app.isRestricted ? "not shared by macOS" : Fmt.power(app.power))",
            "Processes: \(members.count)",
        ]
        for process in members.prefix(40) {
            lines.append("  \(process.pid)  \(process.name)  \(Fmt.cpu(process.cpu))  \(Fmt.bytes(process.memory))")
        }
        return lines.joined(separator: "\n")
    }
}

private struct ProcessInspectorView: View {
    @Environment(Store.self) private var store
    let process: ProcessSample
    @Binding var pending: PendingAction?
    @State private var details: ProcessDetails?
    @State private var showAllFiles = false

    /// The loaded details, only if they are this process's. While the next process's load, the
    /// last one's must not be shown under the new name.
    private var current: ProcessDetails? { details?.pid == process.pid ? details : nil }
    /// True while the details on show are the last process's, standing in as grey shapes so the
    /// panel keeps its height until this one's arrive.
    private var isStale: Bool { details != nil && current == nil }

    private var parentApp: AppGroup? {
        store.snapshot.processes.apps.first { $0.pids.contains(process.pid) }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let parentApp, parentApp.processCount > 1 {
                    Button {
                        store.selection = .app(parentApp.id)
                    } label: {
                        Label(parentApp.name, systemImage: "chevron.left")
                            .font(Typo.bodyStrong)
                            .hoverInk()
                            .frame(height: 28)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.pressable)
                    .accessibilityLabel("Back to \(parentApp.name)")
                }

                HStack(spacing: 12) {
                    AppIcon(bundlePath: process.bundlePath, size: 36)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(process.name).font(Typo.value).lineLimit(2)
                        HStack(spacing: 6) {
                            Text(verbatim: "Process \(process.pid)").font(Typo.caption).monospacedDigit().foregroundStyle(Shade.text3)
                            if process.isSuspended { Chip(text: "Suspended", dot: Hue.warning) }
                        }
                    }
                    Spacer(minLength: 4)
                    InspectorActions(canControl: !process.isRestricted, quit: { pending = ProcessControl.quit(process, force: false) }) {
                        if !process.isRestricted {
                            Button("Force Quit…", role: .destructive) { pending = ProcessControl.quit(process, force: true) }
                            Button(process.isSuspended ? "Resume…" : "Suspend…") { pending = ProcessControl.setSuspended(!process.isSuspended, process: process) }
                            Divider()
                        }
                        Button("Show in Finder") { ProcessControl.reveal(process.path) }
                        Button("Copy Details") { ProcessControl.copy(report) }
                    }
                }

                let trail = store.trail(pid: process.pid)
                TrendCard(cpu: process.cpu, memory: process.memory, cpuTrail: trail.map(\.cpu), memoryTrail: trail.map(\.memory),
                          span: store.trailSpan(readings: trail.count))

                if process.isRestricted {
                    Text("This process belongs to macOS or another user. Basalt shows its CPU and memory use; macOS keeps the finer details private, and it can't be quit from here.")
                        .font(Typo.body)
                        .foregroundStyle(Shade.text2)
                        .fixedSize(horizontal: false, vertical: true)
                }

                InspectorSection(title: "Activity") {
                    FactList(facts: activityFacts)
                }

                InspectorSection(title: "Identity") {
                    FactList(facts: identityFacts)
                }

                Group {
                    if let signing = details?.signing {
                        InspectorSection(title: "Code signature") {
                            FactList(facts: signingFacts(signing))
                        }
                    }

                    if !process.path.isEmpty {
                        InspectorSection(title: "Location") {
                            codeText((process.path as NSString).abbreviatingWithTildeInPath)
                                .padding(.top, 4)
                            if let cwd = details?.workingDirectory {
                                Text("Working folder").label().padding(.top, 10)
                                codeText((cwd as NSString).abbreviatingWithTildeInPath).padding(.top, 2)
                            }
                        }
                    }

                    if let arguments = details?.arguments, arguments.count > 1 {
                        InspectorSection(title: "Command") {
                            codeText(arguments.joined(separator: " "), limit: 12).padding(.top, 4)
                        }
                    }

                    if let ports = details?.ports, !ports.isEmpty {
                        InspectorSection(title: "Listening ports") {
                            HStack(spacing: 6) {
                                ForEach(ports, id: \.self) { port in
                                    Button {
                                        if let url = URL(string: "http://localhost:\(port)") { NSWorkspace.shared.open(url) }
                                    } label: {
                                        Text(verbatim: String(port)).monospacedDigit()
                                    }
                                    .buttonStyle(.pill)
                                    .controlSize(.small)
                                    .accessibilityHint("Opens it in your browser")
                                }
                            }
                            .padding(.top, 6)
                        }
                    }

                    if let files = details?.openFiles, !files.isEmpty {
                        InspectorSection(title: files.count == 1 ? "1 open file" : "\(files.count) open files") {
                            VStack(alignment: .leading, spacing: 5) {
                                ForEach(Array((showAllFiles ? files : Array(files.prefix(8))).enumerated()), id: \.offset) { _, file in
                                    Text((file as NSString).abbreviatingWithTildeInPath)
                                        .font(Typo.caption)
                                        .foregroundStyle(Shade.text2)
                                        .lineLimit(1)
                                        .truncationMode(.head)
                                        .help(file)
                                }
                                if files.count > 8 {
                                    Button(showAllFiles ? "Show Fewer" : "Show All \(files.count)") { showAllFiles.toggle() }
                                        .buttonStyle(.pill)
                                        .controlSize(.small)
                                        .padding(.top, 4)
                                }
                            }
                            .padding(.top, 6)
                        }
                    }
                }
                .redacted(reason: isStale ? .placeholder : [])
                .allowsHitTesting(!isStale)
                .accessibilityHidden(isStale)
            }
            .padding(Metrics.cardPadding)
        }
        .task(id: process.pid) {
            // The last process's details stay until this one's arrive, so stepping through rows
            // does not make the panel flicker short and tall; then they are kept fresh.
            showAllFiles = false
            let pid = process.pid
            let translated = process.isTranslated
            while !Task.isCancelled {
                let fresh = await Task.detached(priority: .userInitiated) {
                    ProcessInspector.inspect(pid: pid, translated: translated)
                }.value
                if Task.isCancelled { break }
                details = fresh
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    /// Paths and commands: plain text, selectable, wrapping rather than cut off.
    private func codeText(_ text: String, limit: Int = 4) -> some View {
        Text(text)
            .font(Typo.caption)
            .foregroundStyle(Shade.text2)
            .lineLimit(limit)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var activityFacts: [(String, String)] {
        var facts: [(String, String)] = [("CPU time", Fmt.cpuTime(process.cpuTime))]
        if !process.isRestricted {
            facts.append(("Highest memory ever", Fmt.bytes(process.peakMemory)))
            facts.append(("Power", process.power < 0.005 ? "0 W" : Fmt.power(process.power)))
            facts.append(("Read from disk", Fmt.bytes(process.diskRead)))
            facts.append(("Written to disk", Fmt.bytes(process.diskWritten)))
        }
        if let threads = current?.threads { facts.append(("Threads", "\(threads)")) }
        return facts
    }

    private var identityFacts: [(String, String)] {
        var facts: [(String, String)] = []
        // For an app that is this one process, what the app is.
        if parentApp?.processCount == 1, let bundle = parentApp?.bundlePath, let info = Bundle(path: bundle)?.infoDictionary {
            if let version = info["CFBundleShortVersionString"] as? String { facts.append(("Version", version)) }
            if let identifier = info["CFBundleIdentifier"] as? String { facts.append(("Identifier", identifier)) }
        }
        facts += [
            ("User", process.user),
            ("Started", process.startTime.formatted(date: .abbreviated, time: .shortened)),
        ]
        if let parent = store.snapshot.processes.process(process.ppid) {
            facts.append(("Started by", parent.name))
        }
        if process.responsiblePid != process.pid, let responsible = store.snapshot.processes.process(process.responsiblePid) {
            facts.append(("Belongs to", responsible.name))
        }
        if let current, !current.architecture.isEmpty { facts.append(("Built for", current.architecture)) }
        return facts
    }

    private func signingFacts(_ signing: SigningInfo) -> [(String, String)] {
        var facts: [(String, String)] = [("Signed by", signing.summary)]
        if let identifier = signing.identifier { facts.append(("Identifier", identifier)) }
        if let team = signing.teamID { facts.append(("Team", team)) }
        facts.append(("Sandboxed", signing.isSandboxed ? "Yes" : "No"))
        facts.append(("Hardened runtime", signing.hardenedRuntime ? "Yes" : "No"))
        return facts
    }

    private var report: String {
        var lines = ["\(process.name) (process \(process.pid))", "Path: \(process.path)"]
        for fact in activityFacts + identityFacts { lines.append("\(fact.0): \(fact.1)") }
        if let signing = current?.signing {
            for fact in signingFacts(signing) { lines.append("\(fact.0): \(fact.1)") }
        }
        if let arguments = current?.arguments, !arguments.isEmpty {
            lines.append("Command: \(arguments.joined(separator: " "))")
        }
        if let ports = current?.ports, !ports.isEmpty {
            lines.append("Ports: \(ports.map(String.init).joined(separator: ", "))")
        }
        return lines.joined(separator: "\n")
    }
}
