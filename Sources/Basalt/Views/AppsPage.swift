import AppKit
import BasaltCore
import SwiftUI

/// A request to act on a process, held until the person confirms it.
struct PendingAction: Identifiable {
    let id = UUID()
    let title: String
    let message: String
    let confirm: String
    let destructive: Bool
    let perform: @MainActor () -> Bool
}

@MainActor
enum ProcessControl {
    /// Said before stopping anything macOS itself runs.
    private static func systemWarning(_ name: String, _ isSystem: Bool) -> String {
        isSystem ? "\(name) is part of macOS. Stopping it can log you out or restart parts of the system. " : ""
    }

    /// True while the process is still the one the confirmation was shown for. A dialog can sit
    /// open for minutes; by then the process may have exited and its number gone to another.
    static func stillRunning(_ process: ProcessSample) -> Bool {
        ProcessAction.isStillRunning(pid: process.pid, startTime: process.startTime)
    }

    /// Sends a signal to each process that is still the one meant. True if any took it, or if
    /// there was nothing left to do because they had all already gone.
    static func send(_ action: ProcessAction, to processes: [ProcessSample]) -> Bool {
        let current = processes.filter(stillRunning)
        guard !current.isEmpty else { return true }
        var succeeded = false
        for process in current {
            succeeded = action.send(to: process.pid) || succeeded
            // A suspended process cannot act on a request to quit until it runs again.
            if action == .terminate, process.isSuspended { ProcessAction.resume.send(to: process.pid) }
        }
        return succeeded
    }

    /// The processes Basalt is allowed to signal: the person's own.
    static func owned(_ members: [ProcessSample]) -> [ProcessSample] {
        members.filter { !$0.isRestricted && $0.pid != getpid() }
    }

    /// Things an app started that are not part of it: a shell in its terminal, an agent, Basalt.
    /// Stopping the app's group stops these too, so the confirmation names them.
    private static func alsoStops(_ app: AppGroup, _ members: [ProcessSample]) -> String {
        guard let bundle = app.bundlePath else { return "" }
        let outside = Array(Set(owned(members).filter { !$0.path.hasPrefix(bundle + "/") }.map(\.name))).sorted()
        guard !outside.isEmpty else { return "" }
        let named = outside.prefix(3).joined(separator: ", ")
        return " This includes what it started: \(named)" + (outside.count > 3 ? " and \(outside.count - 3) more." : ".")
    }

    /// How many of a group's processes will be left alone, in words.
    private static func leftAlone(_ members: [ProcessSample]) -> String {
        let others = members.count - owned(members).count
        return others > 0 ? " \(others) belong\(others == 1 ? "s" : "") to macOS or another user and \(others == 1 ? "is" : "are") left alone." : ""
    }

    static func quit(_ app: AppGroup, members: [ProcessSample]) -> PendingAction {
        let mine = owned(members)
        if app.bundlePath != nil {
            // A real app is asked to quit the way the Dock would ask it.
            return PendingAction(
                title: "Quit \(app.name)?",
                message: systemWarning(app.name, app.isSystem) + (app.isSuspended ? "\(app.name) is suspended. Basalt resumes it so it can quit. " : "")
                    + (app.processCount > 1 ? "Its \(app.processCount) processes will close. " : "")
                    + "Unsaved changes may be lost if the app doesn't ask to save them.",
                confirm: "Quit", destructive: false
            ) {
                // Only if the app is still the one this was asked about.
                guard let leader = members.first(where: { $0.pid == app.leaderPid }) ?? members.first, stillRunning(leader) else { return true }
                let asked = NSRunningApplication(processIdentifier: leader.pid)?.terminate() == true || ProcessAction.terminate.send(to: leader.pid)
                // Suspended, it would never hear the request.
                for member in mine where member.isSuspended && stillRunning(member) { ProcessAction.resume.send(to: member.pid) }
                return asked
            }
        }
        // A row of background processes that only share a name: each one is asked in turn.
        return PendingAction(
            title: members.count > 1 ? "Quit \(mine.count) \(app.name) process\(mine.count == 1 ? "" : "es")?" : "Quit \(app.name)?",
            message: systemWarning(app.name, app.isSystem)
                + (members.count > 1 ? "Basalt asks the \(mine.count) you own to exit." + leftAlone(members) : "The process is asked to exit."),
            confirm: "Quit", destructive: false
        ) {
            send(.terminate, to: mine)
        }
    }

    static func forceQuit(_ app: AppGroup, members: [ProcessSample]) -> PendingAction {
        let mine = owned(members)
        return PendingAction(
            title: "Force quit \(app.name)?",
            message: systemWarning(app.name, app.isSystem)
                + (mine.count > 1 ? "\(mine.count) processes stop immediately." : "It stops immediately.") + alsoStops(app, members) + leftAlone(members) + " Anything unsaved is lost.",
            confirm: "Force Quit", destructive: true
        ) {
            send(.kill, to: mine)
        }
    }

    static func setSuspended(_ suspended: Bool, app: AppGroup, members: [ProcessSample]) -> PendingAction {
        let mine = owned(members)
        let isApp = app.bundlePath != nil
        let freeze = isApp
            ? "The app freezes and stops using the CPU until you resume it. Its windows won't respond while it is suspended."
            : (mine.count > 1 ? "Its \(mine.count) processes freeze and stop using the CPU until you resume them." : "The process freezes and stops using the CPU until you resume it.")
        return PendingAction(
            title: suspended ? "Suspend \(app.name)?" : "Resume \(app.name)?",
            message: suspended ? systemWarning(app.name, app.isSystem) + freeze + alsoStops(app, members) + leftAlone(members) : (isApp ? "The app picks up where it left off." : "It picks up where it left off."),
            confirm: suspended ? "Suspend" : "Resume", destructive: false
        ) {
            send(suspended ? .suspend : .resume, to: mine)
        }
    }

    static func quit(_ process: ProcessSample, force: Bool) -> PendingAction {
        PendingAction(
            title: force ? "Force quit \(process.name)?" : "Quit \(process.name)?",
            message: systemWarning(process.name, process.isSystem) + "Process \(process.pid)" + (force ? " stops immediately. Anything unsaved is lost." : " is asked to exit."),
            confirm: force ? "Force Quit" : "Quit", destructive: force
        ) {
            send(force ? .kill : .terminate, to: [process])
        }
    }

    static func setSuspended(_ suspended: Bool, process: ProcessSample) -> PendingAction {
        PendingAction(
            title: suspended ? "Suspend \(process.name)?" : "Resume \(process.name)?",
            message: suspended ? systemWarning(process.name, process.isSystem) + "Process \(process.pid) freezes until you resume it." : "Process \(process.pid) continues.",
            confirm: suspended ? "Suspend" : "Resume", destructive: false
        ) {
            send(suspended ? .suspend : .resume, to: [process])
        }
    }

    static func reveal(_ path: String) {
        guard !path.isEmpty else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
    }

    static func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}

enum Column {
    static let cpu: CGFloat = 56
    static let memory: CGFloat = 80
    static let power: CGFloat = 64
    static let disk: CGFloat = 70
    static let network: CGFloat = 70
}

enum AppSort: String, CaseIterable {
    case name, cpu, memory, power, disk, network

    var title: String { self == .cpu ? "CPU" : rawValue.capitalized }
}

/// One line of the table: an app, one of its processes, or a note that some are not shown.
enum TableRow: Identifiable {
    case app(AppGroup)
    case process(ProcessSample, parent: String)
    case others(parent: String, count: Int)
    case section(AppSection, count: Int)

    enum ID: Hashable {
        case row(Selection)
        case others(String)
        case section(AppSection)
    }

    var id: ID {
        switch self {
        case .section(let section, _): return .section(section)
        case .app(let app): return .row(.app(app.id))
        case .process(let process, _): return .row(.process(process.pid))
        case .others(let parent, _): return .others(parent)
        }
    }

    var selection: Selection? {
        if case .row(let selection) = id { return selection }
        return nil
    }
}

/// The table's three parts: what you opened, what runs for you unseen, and macOS itself.
enum AppSection: String, CaseIterable {
    case apps = "Apps", background = "Background", system = "macOS"

    /// "Open" rather than a third "Apps" under the page's title and count.
    var title: String { self == .apps ? "Open" : rawValue }

    static func of(_ app: AppGroup) -> AppSection {
        app.isSystem ? .system : (app.bundlePath != nil ? .apps : .background)
    }
}

/// What the table shows for the current filter and sort.
struct Listing {
    var apps: [AppGroup] = []
    var rows: [TableRow] = []
    var unrecognised: [String] = []
    /// True when a filter is narrowing the table, which opens every section.
    var filtering = false
}

struct AppsPage: View {
    @Environment(Store.self) private var store
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    // Sort, scope and open groups live in the store, so they are still set on the next visit.
    private var sortKey: AppSort {
        get { store.appsSort }
        nonmutating set { store.appsSort = newValue }
    }
    private var ascending: Bool {
        get { store.appsAscending }
        nonmutating set { store.appsAscending = newValue }
    }
    private var expanded: Set<String> {
        get { store.appsExpanded }
        nonmutating set { store.appsExpanded = newValue }
    }

    @State private var pending: PendingAction?
    @State private var failure: String?
    @State private var inspectorInLayout = false
    @State private var inspectorShown = false
    /// The pending removal of the details after their fade; a reopening cancels it.
    @State private var inspectorRemoval: DispatchWorkItem?
    /// True when the window is wide enough for the table and the details to sit side by side.
    @State private var sideBySide = true
    /// Bumped to hand the keyboard to the table.
    @State private var focusTable = 0
    /// A row to bring into view: `centred` when another page asked to see it.
    @State private var scrollTarget: (id: TableRow.ID, centred: Bool, token: Int)?
    @State private var scrollToken = 0
    /// The order of the apps when the pointer came to rest over the rows. While it stays there
    /// the rows keep their places, so the one under the pointer is the one a click lands on.
    @State private var frozenOrder: [String]?
    /// The same for the processes inside each open app.
    @State private var frozenChildren: [String: [pid_t]] = [:]
    /// True while the pointer or the keyboard is on the rows.
    @State private var isHolding = false
    /// The filter as it stood when the typing last paused. A word still being typed is not
    /// called "not understood" until then.
    @State private var settledSearch = ""
    /// Room for an always-visible scroll bar, so the header's columns stay over the rows'.
    @State private var scrollerInset = AppsPage.currentScrollerInset

    private let inspectorWidth: CGFloat = 320

    private static var currentScrollerInset: CGFloat {
        NSScroller.preferredScrollerStyle == .legacy ? NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy) : 0
    }

    var body: some View {
        @Bindable var store = store
        let byPid = Dictionary(store.snapshot.processes.processes.map { ($0.pid, $0) }, uniquingKeysWith: { first, _ in first })
        let listing = listing(byPid: byPid)

        VStack(spacing: Metrics.gap) {
            // A filter word that could not be read is said in the subtitle's place, so nothing
            // on the page moves while it is being typed.
            let unread = unrecognised(listing)
            PageHeader(title: "Apps", subtitle: unread.isEmpty ? PageSubtitle.text(store)
                : "Not understood: \(unread.joined(separator: ", "))") {
                controls(search: $store.search, listing: listing)
            }
            GeometryReader { proxy in
                // The table always keeps all five columns. When the window is too narrow for both,
                // the details sit over the table's trailing edge instead of squeezing it.
                let wide = proxy.size.width >= 900
                ZStack(alignment: .topTrailing) {
                    HStack(alignment: .top, spacing: Metrics.gap) {
                        table(listing: listing, byPid: byPid)
                        if inspectorInLayout, wide {
                            inspectorPanel
                        }
                    }
                    // The space is taken and given back at once; only the panel itself fades.
                    .animation(nil, value: inspectorInLayout)
                    if inspectorInLayout, !wide {
                        // Over the table it is a drawer: it comes in from its own edge.
                        inspectorPanel
                            .shadow(color: .black.opacity(0.6), radius: 18, x: -6, y: 0)
                            .offset(x: inspectorShown || reduceMotion ? 0 : 12)
                    }
                }
                .onChange(of: wide, initial: true) { _, isWide in
                    sideBySide = isWide
                    // Beside the table the details follow the last choice; over it they start closed,
                    // so the columns are what you see first.
                    let show = isWide ? store.appsDetailsShown : false
                    inspectorInLayout = show
                    inspectorShown = show
                }
            }
        }
        // The filter's vocabulary grows from the "?" that asked for it; the table never moves.
        .overlay(alignment: .topTrailing) {
            if store.showFilterHelp {
                Color.clear.contentShape(Rectangle()).onTapGesture { setHelp(false) }
                filterHelp
                    .padding(.top, 40)
                    .padding(.trailing, 36)
                    .transition(Motion.pop(from: .topTrailing))
            }
        }
        .onExitCommand { if store.showFilterHelp { setHelp(false) } }
        .padding(.horizontal, Metrics.pageMargin)
        .padding(.top, 26)
        .padding(.bottom, Metrics.pageMargin)
        // The same width and leading edge as every other page.
        .frame(maxWidth: 1180, alignment: .leading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .modifier(ConfirmAction(pending: $pending, failure: $failure))
        .onChange(of: store.pendingReveal, initial: true) { _, asked in
            if asked { reveal() }
        }
        // A selection made in the details' own list is brought into view.
        .onChange(of: store.selection) { _, selection in
            if let selection { scroll(to: rowID(selection)) }
        }
        .onChange(of: store.search) { _, search in
            refreeze()
            // With the filter gone the table is long again: the selection is brought back into view.
            if search.isEmpty, let selection = store.selection { scroll(to: rowID(selection), centred: true) }
        }
        .task(id: store.search) {
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { settledSearch = store.search }
        }
        .onChange(of: store.appsSort) { _, _ in refreeze() }
        .onChange(of: store.appsAscending) { _, _ in refreeze() }
        .onChange(of: store.tick) { _, _ in
            // A group that is down to one process has nothing left to show under it.
            let single = Set(store.snapshot.processes.apps.filter { $0.processCount <= 1 }.map(\.id))
            if !expanded.isDisjoint(with: single) { expanded.subtract(single) }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSScroller.preferredScrollerStyleDidChangeNotification)) { _ in
            scrollerInset = Self.currentScrollerInset
        }
        .onAppear {
            // The arrow keys work on the list from the start, unless a filter is being typed or
            // the page was reached with the sidebar's own arrow keys, which carry on there.
            if store.search.isEmpty, !store.arrivedBySidebarKeys { DispatchQueue.main.async { focusTable &+= 1 } }
        }
    }

    /// The row that stands for a selection. An app with a single process has one row for both.
    private func rowID(_ selection: Selection) -> TableRow.ID {
        if case .process(let pid) = selection,
           let parent = store.snapshot.processes.apps.first(where: { $0.pids.contains(pid) }), parent.processCount == 1 {
            return .row(.app(parent.id))
        }
        return .row(selection)
    }

    /// The filter words to report as unreadable. The last word is left out while it is still
    /// being typed: "is:susp" is on its way to meaning something.
    private func unrecognised(_ listing: Listing) -> [String] {
        var unread = listing.unrecognised
        if settledSearch != store.search, !store.search.hasSuffix(" "), !unread.isEmpty { unread.removeLast() }
        return unread
    }

    /// Holds the rows in the order they are in right now.
    private func freeze() {
        frozenOrder = nil
        frozenChildren = [:]
        let byPid = Dictionary(store.snapshot.processes.processes.map { ($0.pid, $0) }, uniquingKeysWith: { first, _ in first })
        let listing = listing(byPid: byPid)
        frozenOrder = listing.apps.map(\.id)
        var children: [String: [pid_t]] = [:]
        for row in listing.rows {
            if case .process(let process, let parent) = row { children[parent, default: []].append(process.pid) }
        }
        frozenChildren = children
    }

    /// A new sort or filter is applied at once, and then held if the pointer is still on the rows.
    private func refreeze() {
        frozenOrder = nil
        frozenChildren = [:]
        if isHolding { DispatchQueue.main.async { if isHolding { freeze() } } }
    }

    private func scroll(to id: TableRow.ID, centred: Bool = false) {
        scrollToken += 1
        scrollTarget = (id, centred, scrollToken)
    }

    /// Makes the selected row visible when another page asked to see it: clears anything that
    /// could be hiding it, opens its group, and centres it.
    private func reveal() {
        store.search = ""
        frozenOrder = nil
        let target: AppGroup?
        switch store.selection {
        case .process(let pid): target = store.snapshot.processes.apps.first { $0.pids.contains(pid) }
        case .app(let id): target = store.app(id)
        case nil: target = nil
        }
        if let target {
            store.appsCollapsed.remove(AppSection.of(target))
            if case .process = store.selection, target.processCount > 1 {
                expanded.insert(target.id)
            }
        }
        store.pendingReveal = false
        // On the next pass, once the layout is known and the list holds the row.
        DispatchQueue.main.async {
            // "Inspect" asks for the details outright. Any other link leaves them as they were
            // left: shown beside the table unless they were hidden on purpose.
            if !inspectorShown, store.revealWantsDetails || (sideBySide && store.appsDetailsShown) {
                setInspector(true, animated: store.revealAnimated, remember: false)
            }
            focusTable &+= 1
            if let selection = store.selection { scroll(to: rowID(selection), centred: true) }
        }
    }

    // MARK: Inspector

    private var inspectorPanel: some View {
        InspectorView(pending: $pending)
            .frame(width: inspectorWidth)
            .cardSurface()
            .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous))
            .opacity(inspectorShown ? 1 : 0)
    }

    /// Opening reserves the space at once and fades the panel in; closing fades it out and only
    /// then gives the space back. The table never slides.
    private func setInspector(_ show: Bool, animated: Bool = true, remember: Bool = true) {
        if sideBySide, remember { store.appsDetailsShown = show }
        inspectorRemoval?.cancel()
        inspectorRemoval = nil
        let instant = !animated || Motion.isKeyboardDriven
        if show {
            inspectorInLayout = true
            if instant {
                inspectorShown = true
            } else {
                withAnimation(Motion.enter) { inspectorShown = true }
            }
        } else if instant {
            inspectorShown = false
            inspectorInLayout = false
        } else {
            withAnimation(Motion.exit) { inspectorShown = false }
            // Only the latest close takes the panel out of the layout.
            let work = DispatchWorkItem {
                if !inspectorShown { inspectorInLayout = false }
            }
            inspectorRemoval = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15, execute: work)
        }
    }

    private func select(_ selection: Selection) {
        if store.selection != selection { store.selection = selection }
        // Beside the table the details follow the selection, unless they were hidden on purpose.
        // Over the table they only open when asked for: Return, a double-click or the button.
        if sideBySide, !inspectorShown, store.appsDetailsShown { setInspector(true) }
    }

    // MARK: Table

    private func table(listing: Listing, byPid: [pid_t: ProcessSample]) -> some View {
        VStack(spacing: 0) {
            header
            Rule().padding(.horizontal, 8)
            // The table stays in place under the empty state, so its scroll position, its keyboard
            // focus and its hold on the order all outlive a filter that matches nothing.
            ZStack(alignment: .top) {
                AppsOutline(
                    rows: listing.rows, sortKey: sortKey, selection: store.selection, scroll: scrollTarget, focusToken: focusTable,
                    onSelect: { selection in
                        if let selection { select(selection) } else { store.selection = nil }
                    },
                    onOpen: { if store.selection != nil { setInspector(true) } },
                    onExpand: { id, open in setExpanded(id, open) },
                    // Rows hold their order while the pointer is over them or the keyboard is
                    // walking them, so a click or an arrow key lands on the row it was aimed at.
                    onHold: { hold in
                        isHolding = hold
                        if hold {
                            freeze()
                        } else {
                            frozenOrder = nil
                            frozenChildren = [:]
                        }
                    },
                    onEscape: {
                        guard !sideBySide, inspectorShown else { return false }
                        setInspector(false)
                        return true
                    },
                    onLeaveTop: { store.searchFocusPending = true },
                    menu: { menu(for: $0, byPid: byPid) }
                )
                if listing.apps.isEmpty, listing.filtering {
                    emptyState
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                        .background(Shade.card)
                }
            }
        }
        .cardSurface()
        .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous))
    }

    /// Opening or closing a row, from the table.
    private func setExpanded(_ id: TableRow.ID, _ open: Bool) {
        switch id {
        case .section(let section):
            // A filter opens every section; there is nothing to fold while one is on.
            if !ProcessQuery(store.search).isEmpty { return }
            if open {
                store.appsCollapsed.remove(section)
            } else {
                // A selection inside a section that closes is let go, as it is when an app closes.
                let inside: AppGroup?
                switch store.selection {
                case .app(let id): inside = store.app(id)
                case .process(let pid): inside = store.snapshot.processes.apps.first { $0.pids.contains(pid) }
                case nil: inside = nil
                }
                if let inside, AppSection.of(inside) == section { store.selection = nil }
                store.appsCollapsed.insert(section)
            }
        case .row(.app(let app)):
            if open {
                expanded.insert(app)
            } else {
                // A selected process inside hands the selection to its app, so the selection
                // is never left on a row that is no longer there.
                if case .process(let pid) = store.selection, store.app(app)?.pids.contains(pid) == true {
                    store.selection = .app(app)
                }
                expanded.remove(app)
            }
        default:
            break
        }
    }

    /// What a right-click offers. Nothing that macOS is certain to refuse.
    private func menu(for row: TableRow, byPid: [pid_t: ProcessSample]) -> [OutlineMenuEntry] {
        switch row {
        case .app(let app):
            let members = app.pids.compactMap { byPid[$0] }
            var entries: [OutlineMenuEntry] = []
            if app.isRestricted {
                entries.append(OutlineMenuEntry(title: "Belongs to macOS or another user", isEnabled: false))
            } else {
                entries.append(OutlineMenuEntry(title: "Quit \(app.name)…") { pending = ProcessControl.quit(app, members: members) })
                entries.append(OutlineMenuEntry(title: "Force Quit…") { pending = ProcessControl.forceQuit(app, members: members) })
                entries.append(.separator)
                entries.append(OutlineMenuEntry(title: app.isSuspended ? "Resume…" : "Suspend…") { pending = ProcessControl.setSuspended(!app.isSuspended, app: app, members: members) })
            }
            entries.append(.separator)
            if let bundle = app.bundlePath {
                entries.append(OutlineMenuEntry(title: "Show in Finder") { ProcessControl.reveal(bundle) })
            }
            entries.append(OutlineMenuEntry(title: "Copy Name") { ProcessControl.copy(app.name) })
            return entries
        case .process(let process, _):
            var entries: [OutlineMenuEntry] = []
            if process.isRestricted {
                entries.append(OutlineMenuEntry(title: "Belongs to macOS or another user", isEnabled: false))
            } else {
                entries.append(OutlineMenuEntry(title: "Quit Process…") { pending = ProcessControl.quit(process, force: false) })
                entries.append(OutlineMenuEntry(title: "Force Quit Process…") { pending = ProcessControl.quit(process, force: true) })
                entries.append(.separator)
                entries.append(OutlineMenuEntry(title: process.isSuspended ? "Resume…" : "Suspend…") { pending = ProcessControl.setSuspended(!process.isSuspended, process: process) })
            }
            entries.append(.separator)
            entries.append(OutlineMenuEntry(title: "Show in Finder") { ProcessControl.reveal(process.path) })
            entries.append(OutlineMenuEntry(title: "Copy PID") { ProcessControl.copy(String(process.pid)) })
            return entries
        default:
            return []
        }
    }

    // MARK: Listing

    /// The figure a column sorts by, rounded to what the column shows: rows that read the same
    /// are a tie, and ties are settled by name, so nothing trades places on invisible digits.
    private static func shownBytes(_ bytes: Double) -> Double {
        let megabyte = 1024.0 * 1024
        let step = bytes < 1000 * 1024 ? 1024 : (bytes < 1000 * megabyte ? megabyte / 10 : megabyte * 1024 / 100)
        return (bytes / step).rounded() * step
    }

    private func sortValue(_ app: AppGroup) -> Double {
        let shown = Self.shownBytes
        switch sortKey {
        case .name: return 0
        case .cpu: return (app.cpu * 10).rounded()
        case .memory: return shown(Double(app.memory))
        // Apps macOS will not let Basalt measure have no figure, and sort after every app that has.
        case .power: return app.isRestricted || app.power < 0.005 ? -1 : (app.power * 100).rounded()
        case .disk: return app.isRestricted || app.diskRate < 1 ? -1 : shown(app.diskRate)
        case .network: return app.netRate < 1 ? -1 : shown(app.netRate)
        }
    }

    private func inOrder(_ lhs: AppGroup, _ rhs: AppGroup) -> Bool {
        if sortKey == .name {
            let order = lhs.name.localizedStandardCompare(rhs.name)
            if order != .orderedSame { return (order == .orderedAscending) == ascending }
            return lhs.id < rhs.id
        }
        let left = sortValue(lhs), right = sortValue(rhs)
        // Rows with no figure come after every row that has one, whichever way the sort runs.
        if (left < 0) != (right < 0) { return right < 0 }
        if left != right { return ascending ? left < right : left > right }
        // Ties: the busier app first, then by name.
        let leftCPU = (lhs.cpu * 10).rounded(), rightCPU = (rhs.cpu * 10).rounded()
        if leftCPU != rightCPU { return leftCPU > rightCPU }
        let order = lhs.name.localizedStandardCompare(rhs.name)
        return order == .orderedSame ? lhs.id < rhs.id : order == .orderedAscending
    }

    private func listing(byPid: [pid_t: ProcessSample]) -> Listing {
        let query = ProcessQuery(store.search)
        var portsByPid: [pid_t: [Int]] = [:]
        if !query.isEmpty {
            for port in store.snapshot.developer.ports { portsByPid[port.pid, default: []].append(port.port) }
        }
        // For a group listed only because some of its processes match: which ones.
        var partial: [String: Set<pid_t>] = [:]
        let filtered = store.snapshot.processes.apps.filter { app in
            guard !query.isEmpty else { return true }
            let members = app.pids.compactMap { byPid[$0] }
            var subject = QuerySubject(
                name: app.name, path: app.bundlePath ?? members.first?.path ?? "",
                cpu: app.cpu, memory: app.memory, power: app.power, network: app.netRate, disk: app.diskRate,
                pids: app.pids, users: Array(Set(members.map(\.user))),
                isSuspended: app.isSuspended, isSystem: app.isSystem, isApp: app.bundlePath != nil && !app.isSystem,
                ports: app.pids.flatMap { portsByPid[$0] ?? [] }
            )
            subject.isRestricted = app.isRestricted
            // A filter that names one process (its number, port or owner) shows that process,
            // even though the app as a whole matches too.
            if query.matches(subject), !query.targetsMembers { return true }
            // A helper's name, number or port is a reasonable thing to search for. Figures and
            // states describe the app as a whole, so they are not tested helper by helper.
            guard query.hasIdentityTerms else { return false }
            let matching = members.filter { member in
                query.matches(QuerySubject(
                    name: member.name, path: member.path, cpu: member.cpu, memory: member.memory, power: member.power,
                    network: member.netInRate + member.netOutRate, disk: member.diskReadRate + member.diskWriteRate,
                    pids: [member.pid], users: [member.user], isSuspended: member.isSuspended, isSystem: member.isSystem,
                    isApp: false, ports: portsByPid[member.pid] ?? []
                ), identityOnly: true)
            }
            // The app's own figures and state still have to satisfy the rest of the filter.
            guard !matching.isEmpty, query.matches(subject, figuresOnly: true) else { return query.matches(subject) }
            if matching.count < members.count { partial[app.id] = Set(matching.map(\.pid)) }
            return true
        }

        var sorted = filtered.sorted(by: inOrder)
        if let frozenOrder {
            // The order from when the pointer arrived; anything new since goes after it.
            let place = Dictionary(frozenOrder.enumerated().map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
            let known = sorted.filter { place[$0.id] != nil }.sorted { (place[$0.id] ?? 0) < (place[$1.id] ?? 0) }
            sorted = known + sorted.filter { place[$0.id] == nil }
        }

        var rows: [TableRow] = []
        rows.reserveCapacity(sorted.count + 3)
        var shownApps: [AppGroup] = []
        for section in AppSection.allCases {
            let members = sorted.filter { AppSection.of($0) == section }
            guard !members.isEmpty else { continue }
            rows.append(.section(section, count: members.count))
            // A filter looks everywhere, so nothing it finds is left folded away.
            if store.appsCollapsed.contains(section), query.isEmpty { continue }
            shownApps.append(contentsOf: members)
          for app in members {
            rows.append(.app(app))
            guard app.processCount > 1 else { continue }
            if expanded.contains(app.id) {
                rows.append(contentsOf: children(of: app, byPid: byPid).map { .process($0, parent: app.id) })
            } else if let matching = partial[app.id] {
                // Listed for a helper: show the helper, so it is clear why the app is here.
                let shown = children(of: app, byPid: byPid).filter { matching.contains($0.pid) }
                rows.append(contentsOf: shown.map { .process($0, parent: app.id) })
                if app.processCount > shown.count { rows.append(.others(parent: app.id, count: app.processCount - shown.count)) }
            }
          }
        }
        return Listing(apps: shownApps, rows: rows, unrecognised: query.unrecognised, filtering: !query.isEmpty)
    }

    /// A group's processes, busiest first, in an order that holds still between readings.
    private func children(of app: AppGroup, byPid: [pid_t: ProcessSample]) -> [ProcessSample] {
        // In the table's own order: sorted by the same column, the same way round.
        func value(_ process: ProcessSample) -> Double {
            switch sortKey {
            case .name: return 0
            case .cpu: return (process.cpu * 10).rounded()
            // Rounded to what the column shows, as the apps are, so equal-looking rows are a tie.
            case .memory: return Self.shownBytes(Double(process.memory))
            case .power: return process.isRestricted ? -1 : (process.power * 100).rounded()
            case .disk: return process.isRestricted ? -1 : Self.shownBytes(process.diskReadRate + process.diskWriteRate)
            case .network: return Self.shownBytes(process.netInRate + process.netOutRate)
            }
        }
        let ranked = app.pids.compactMap { byPid[$0] }.sorted {
            if sortKey == .name {
                let order = $0.name.localizedStandardCompare($1.name)
                if order != .orderedSame { return (order == .orderedAscending) == ascending }
                return $0.pid < $1.pid
            }
            let left = value($0), right = value($1)
            if (left < 0) != (right < 0) { return right < 0 }
            return left != right ? (ascending ? left < right : left > right) : $0.pid < $1.pid
        }
        // Held in the order they had when the pointer or the keyboard arrived.
        guard let held = frozenChildren[app.id] else { return ranked }
        let place = Dictionary(held.enumerated().map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
        return ranked.filter { place[$0.pid] != nil }.sorted { (place[$0.pid] ?? 0) < (place[$1.pid] ?? 0) } + ranked.filter { place[$0.pid] == nil }
    }

    private var emptyState: some View {
        VStack(spacing: 6) {
            Text("Nothing matches “\(store.search)”")
                .font(Typo.bodyStrong)
                .lineLimit(1)
                .truncationMode(.middle)
            Text("Try a broader filter, or show everything.")
                .font(Typo.body)
                .foregroundStyle(Shade.text2)
            Button("Show All") { store.search = "" }
            .buttonStyle(.pill)
            .padding(.top, 6)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
    }

    // MARK: Header

    private func controls(search: Binding<String>, listing: Listing) -> some View {
        HStack(spacing: 8) {
            SearchField(text: search, prompt: "Filter", focusPending: Binding(get: { store.searchFocusPending }, set: { store.searchFocusPending = $0 })) {
                // Return or the down arrow moves on to the results.
                focusTable &+= 1
                let visible = listing.rows.compactMap(\.selection)
                if store.selection.map({ !visible.contains($0) }) ?? true, let first = visible.first {
                    store.selection = first
                }
            }
            .frame(width: 200)
            Button {
                setHelp(!store.showFilterHelp)
            } label: {
                Image(systemName: "questionmark")
                    .font(.system(size: 11, weight: .medium))
                    .frame(width: 4)
            }
            .buttonStyle(PillButtonStyle(active: store.showFilterHelp))
            .tip(store.showFilterHelp ? "Hide filter examples" : "Show filter examples")
            .accessibilityLabel(store.showFilterHelp ? "Hide filter examples" : "Show filter examples")
            Button {
                setInspector(!inspectorShown)
            } label: {
                Image(systemName: "sidebar.trailing")
                    .font(.system(size: 12))
                    .frame(width: 4)
            }
            .buttonStyle(PillButtonStyle(active: inspectorShown))
            .tip(inspectorShown ? "Hide details" : "Show details", alignment: .trailing)
            .accessibilityLabel(inspectorShown ? "Hide details" : "Show details")
        }
    }

    private func setHelp(_ shown: Bool) {
        Motion.animate(Motion.overlay) { store.showFilterHelp = shown }
    }

    /// Adds a term to the filter, in place of any term of the same kind already there, and hands
    /// the keyboard to the field so the term can be edited.
    private func addTerm(_ term: String) {
        let key = term.prefix { $0 != ">" && $0 != ":" }
        var words = ProcessQuery.words(store.search)
        if term.contains(">") || term.contains(":") {
            words.removeAll { $0.lowercased().hasPrefix(key.lowercased() + ">") || $0.lowercased().hasPrefix(key.lowercased() + "<") || $0.lowercased().hasPrefix(key.lowercased() + ":") }
        }
        words.append(term)
        store.search = words.joined(separator: " ")
        store.searchFocusPending = true
    }

    /// The filter's whole vocabulary, as examples that can be clicked rather than a syntax to
    /// memorise.
    private var filterHelp: some View {
        let rows: [([String], String)] = [
            (["cpu>10"], "Above 10% of one core"),
            (["mem>1GB"], "Memory in use"),
            (["disk>1MB/s", "net>100KB/s"], "Rates"),
            (["power>1"], "Watts"),
            (["port:3000", "pid:123", "user:root"], "One process"),
            (["is:app", "is:background", "is:macos"], "Which section"),
            (["is:suspended", "not:macos"], "State, or its opposite"),
            (["\"two words\"", "/regex/"], "Names"),
        ]
        return VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(spacing: 6) {
                    ForEach(row.0, id: \.self) { example in
                        Button(example) { addTerm(example) }
                            .buttonStyle(.pill)
                            .controlSize(.small)
                    }
                    Spacer(minLength: 10)
                    Text(row.1).font(Typo.caption).foregroundStyle(Shade.text2).lineLimit(1)
                }
            }
            Rule()
            Text("Words combine: chrome mem>1GB. Also >= and <=.").font(Typo.caption).foregroundStyle(Shade.text3)
        }
        .padding(12)
        .frame(width: 380)
        .background(RoundedRectangle(cornerRadius: Metrics.innerRadius, style: .continuous).fill(Shade.card).strokeBorder(Shade.lineStrong, lineWidth: 1))
        .shadow(color: .black.opacity(0.5), radius: 12, y: 4)
    }

    private var header: some View {
        HStack(spacing: 0) {
            sortButton("Name", key: .name)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 47)
            sortButton("CPU", key: .cpu).frame(width: Column.cpu, alignment: .trailing)
            sortButton("Memory", key: .memory).frame(width: Column.memory, alignment: .trailing)
            sortButton("Power", key: .power).frame(width: Column.power, alignment: .trailing)
            sortButton("Disk", key: .disk).frame(width: Column.disk, alignment: .trailing)
            sortButton("Network", key: .network).frame(width: Column.network, alignment: .trailing)
        }
        .padding(.horizontal, 18)
        // With scroll bars always shown, the rows give up this much on the right; so does the header.
        .padding(.trailing, scrollerInset)
        .frame(height: 36)
    }

    private func sortButton(_ title: String, key: AppSort) -> some View {
        Button {
            if sortKey == key {
                ascending.toggle()
            } else {
                sortKey = key
                ascending = key == .name
            }
        } label: {
            // The arrow hangs outside the title, so a right-aligned title ends exactly where its
            // column's figures do.
            Text(title)
                .font(Typo.captionStrong)
                .hoverInk(sortKey == key ? Shade.text : Shade.text2)
                .overlay(alignment: key == .name ? .trailing : .leading) {
                    Image(systemName: ascending ? "chevron.up" : "chevron.down")
                        .font(.system(size: 7, weight: .bold))
                        .foregroundStyle(Shade.text2)
                        .opacity(sortKey == key ? 1 : 0)
                        .offset(x: key == .name ? 11 : -11)
                }
                .contentShape(Rectangle().inset(by: -8))
        }
        .buttonStyle(.pressable)
        .focusable(false)
        .accessibilityLabel("Sort by \(title)")
        .accessibilityValue(sortKey == key ? (ascending ? "Ascending" : "Descending") : "")
    }
}
