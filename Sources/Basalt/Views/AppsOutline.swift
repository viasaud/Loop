import AppKit
import BasaltCore
import SwiftUI

/// One entry in a row's right-click menu.
struct OutlineMenuEntry {
    var title = ""
    var isSeparator = false
    var isEnabled = true
    var action: () -> Void = {}

    static var separator: OutlineMenuEntry { OutlineMenuEntry(isSeparator: true) }
}

/// The Apps table: a native outline view, so selection, the arrow keys, type-to-select, Home
/// and End, right-click and VoiceOver all behave as they do in every other Mac table. The rows
/// are drawn in the app's own shades.
struct AppsOutline: NSViewRepresentable {
    let rows: [TableRow]
    let sortKey: AppSort
    let selection: Selection?
    /// A row to bring into view; acted on once per token.
    let scroll: (id: TableRow.ID, centred: Bool, token: Int)?
    /// Bumped to hand the keyboard to the table.
    let focusToken: Int
    /// Nil when the selection is cleared, by clicking empty space or collapsing what held it.
    var onSelect: (Selection?) -> Void
    var onOpen: () -> Void
    var onExpand: (TableRow.ID, Bool) -> Void
    /// Whether the rows should hold their order: the pointer is over them, or the keyboard is
    /// walking them.
    var onHold: (Bool) -> Void
    /// Escape. Returns true when something was closed.
    var onEscape: () -> Bool
    /// Up from the first row: back to the filter.
    var onLeaveTop: () -> Void
    var menu: (TableRow) -> [OutlineMenuEntry]

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    /// A table that goes away while holding the order lets go of it.
    static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
        let release = coordinator.parent.onHold
        DispatchQueue.main.async { release(false) }
    }

    func makeNSView(context: Context) -> NSScrollView {
        let outline = BasaltOutlineView()
        outline.coordinator = context.coordinator
        outline.headerView = nil
        outline.backgroundColor = .clear
        outline.style = .plain
        outline.rowSizeStyle = .custom
        outline.intercellSpacing = .zero
        outline.indentationPerLevel = 12
        outline.focusRingType = .none
        outline.allowsEmptySelection = true
        outline.allowsMultipleSelection = false
        outline.floatsGroupRows = false
        outline.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        outline.setAccessibilityLabel("Apps")

        let name = NSTableColumn(identifier: .init("name"))
        name.resizingMask = .autoresizingMask
        name.minWidth = 120
        outline.addTableColumn(name)
        outline.outlineTableColumn = name
        name.title = "Name"
        for (identifier, width) in [("cpu", Column.cpu), ("memory", Column.memory), ("power", Column.power), ("disk", Column.disk), ("network", Column.network)] {
            let column = NSTableColumn(identifier: .init(identifier))
            // Read by VoiceOver even with the header hidden.
            column.title = identifier == "cpu" ? "CPU" : identifier.capitalized
            column.width = width
            column.minWidth = width
            column.maxWidth = width
            column.resizingMask = []
            outline.addTableColumn(column)
        }
        // Room on the right equal to the header's padding.
        let gutter = NSTableColumn(identifier: .init("gutter"))
        gutter.width = 18
        gutter.minWidth = 18
        gutter.maxWidth = 18
        gutter.resizingMask = []
        outline.addTableColumn(gutter)

        outline.dataSource = context.coordinator
        outline.delegate = context.coordinator
        outline.target = context.coordinator
        outline.doubleAction = #selector(Coordinator.doubleClicked(_:))

        let scroll = BasaltScrollView()
        scroll.documentView = outline
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 6, left: 0, bottom: 6, right: 0)
        context.coordinator.outline = outline
        // The row under the pointer changes when the rows move beneath it, not only when it moves.
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.pointerMayHaveMoved(_:)),
                                               name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.hoverReset(_:)),
                                               name: Tip.resetHover, object: nil)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.parent = self
        context.coordinator.apply()
    }

    @MainActor
    final class Node: NSObject {
        let id: TableRow.ID
        var row: TableRow
        var children: [Node] = []

        init(_ row: TableRow) {
            id = row.id
            self.row = row
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate {
        var parent: AppsOutline
        weak var outline: BasaltOutlineView?
        private var nodes: [TableRow.ID: Node] = [:]
        private var roots: [Node] = []
        private var shape: [ShapeEntry] = []
        private struct ShapeEntry: Equatable {
            let id: TableRow.ID
            let depth: Int
            let expandable: Bool
        }
        /// When a key was last pressed in the table; the order is held for a while after.
        var lastKey = Date.distantPast
        private var pointerInside = false
        private var holding = false
        /// True while the table is being brought in line with the model, so the changes that
        /// makes are not reported back as the person's own.
        private var syncing = false
        private var lastScroll = 0
        private var lastFocus = 0
        private var lastSelection: Selection?
        /// A section header the person has moved onto with the keyboard; left alone until the
        /// selection changes somewhere else.
        /// A row with nothing for the details to show (a heading, or "Show 12 more") that the
        /// keyboard is on. It stays selected through every reload.
        private var heldRowID: TableRow.ID?

        @objc func pointerMayHaveMoved(_ note: Notification) { outline?.refreshPointer() }
        @objc func hoverReset(_ note: Notification) { outline?.refreshPointer(forceOutside: true) }

        /// A heading below another section sits low in its row, under the air that parts them.
        func isLowered(_ node: Node) -> Bool {
            if case .section = node.row { return node !== roots.first }
            return false
        }

        /// The name of the app a process row sits under.
        func parentName(of node: Node) -> String? {
            guard case .process = node.row, let parent = outline?.parent(forItem: node) as? Node, case .app(let app) = parent.row else { return nil }
            return app.name
        }

        /// What Return, Space or VoiceOver's press does on a row that is not an app or a process.
        @discardableResult
        func press(_ node: Node) -> Bool {
            switch node.row {
            case .section:
                toggle(node)
                return true
            case .others(let parentID, _):
                parent.onExpand(.row(.app(parentID)), true)
                return true
            default:
                return false
            }
        }

        /// Opening and closing are the model's to do; the table follows on its next pass.
        func toggle(_ node: Node) {
            guard let outline else { return }
            parent.onExpand(node.id, !outline.isItemExpanded(node))
        }

        init(_ parent: AppsOutline) {
            self.parent = parent
        }

        // MARK: Model

        func apply() {
            guard let outline else { return }
            // Rebuild the tree from the flat rows: a section, its apps, their processes.
            var newRoots: [Node] = []
            var newShape: [ShapeEntry] = []
            var seen = Set<TableRow.ID>()
            var section: Node?
            var app: Node?
            for row in parent.rows {
                let node = nodes[row.id] ?? Node(row)
                node.row = row
                nodes[row.id] = node
                seen.insert(row.id)
                switch row {
                case .section:
                    node.children = []
                    newRoots.append(node)
                    section = node
                    app = nil
                    newShape.append(ShapeEntry(id: row.id, depth: 0, expandable: true))
                case .app:
                    node.children = []
                    section?.children.append(node)
                    app = node
                    if case .app(let group) = row { newShape.append(ShapeEntry(id: row.id, depth: 1, expandable: group.processCount > 1)) }
                case .process, .others:
                    app?.children.append(node)
                    newShape.append(ShapeEntry(id: row.id, depth: 2, expandable: false))
                }
            }
            // Rows that have gone stay alive until the table has let go of them.
            let retired = nodes
            defer { withExtendedLifetime(retired) {} }
            nodes = nodes.filter { seen.contains($0.key) }
            roots = newRoots

            syncing = true
            defer { syncing = false }
            let shapeChanged = newShape != shape
            let selectedWasVisible = outline.selectedRow >= 0 && outline.rows(in: outline.visibleRect).contains(outline.selectedRow)
            let clip = outline.enclosingScrollView?.contentView
            let offset = clip?.bounds.origin
            // The row under the pointer (or the first one in view) is what must not move: rows
            // that come and go above it would otherwise slide a neighbour under a resting pointer.
            var anchor: (node: Node, distance: CGFloat)?
            if shapeChanged, let clip {
                let hovered = outline.hoveredRowIndex
                let index = hovered >= 0 ? hovered : outline.rows(in: outline.visibleRect).location
                if index >= 0, let node = outline.item(atRow: index) as? Node {
                    anchor = (node, outline.rect(ofRow: index).minY - clip.bounds.minY)
                }
            }
            // Rows open and close at once: the table is re-ranked every second, and a slide on
            // each pass would never settle.
            NSAnimationContext.beginGrouping()
            NSAnimationContext.current.duration = 0
            NSAnimationContext.current.allowsImplicitAnimation = false
            defer { NSAnimationContext.endGrouping() }
            if shapeChanged {
                shape = newShape
                outline.reloadData()
            } else {
                // Same rows in the same places: only the figures changed, so the cells already
                // on screen are refilled where they are. Tooltips and VoiceOver's place survive.
                outline.enumerateAvailableRowViews { rowView, row in
                    guard let node = outline.item(atRow: row) as? Node else { return }
                    for column in 0..<outline.numberOfColumns {
                        let identifier = outline.tableColumns[column].identifier.rawValue
                        if let cell = rowView.view(atColumn: column) as? NameCell {
                            cell.show(node.row, lowered: self.isLowered(node), parentName: self.parentName(of: node))
                        } else if let cell = rowView.view(atColumn: column) as? ValueCell {
                            self.fill(cell, node.row, identifier)
                        }
                    }
                }
            }
            // What is open is decided by the model, on every pass: a row with children showing
            // is open. (While a filter is on, the model opens rows the person cannot close.)
            for root in roots {
                sync(root, outline)
                for child in root.children { sync(child, outline) }
            }

            // Selection.
            if parent.selection != lastSelection {
                lastSelection = parent.selection
                if parent.selection != nil { heldRowID = nil }
            }
            var wanted = -1
            if let held = heldRowID, let node = nodes[held], outline.row(forItem: node) >= 0 {
                wanted = outline.row(forItem: node)
            } else {
                heldRowID = nil
                wanted = parent.selection.flatMap { row(for: $0) } ?? -1
            }
            if wanted != outline.selectedRow {
                if wanted >= 0 {
                    outline.selectRowIndexes(IndexSet(integer: wanted), byExtendingSelection: false)
                } else {
                    outline.deselectAll(nil)
                }
            }

            if shapeChanged {
                // The view stays where it was scrolled to; only a selected row that was in view
                // is followed when the rows are re-ranked around it.
                if let clip, var offset {
                    if let anchor, case let row = outline.row(forItem: anchor.node), row >= 0 {
                        offset.y = outline.rect(ofRow: row).minY - anchor.distance
                    }
                    let kept = clip.constrainBoundsRect(NSRect(origin: offset, size: clip.bounds.size)).origin
                    if kept != clip.bounds.origin {
                        clip.scroll(to: kept)
                        outline.enclosingScrollView?.reflectScrolledClipView(clip)
                    }
                }
                if selectedWasVisible, anchor == nil, outline.selectedRow >= 0 { outline.scrollRowToVisible(outline.selectedRow) }
                outline.forgetHover()
                outline.refreshPointer()
            }
            outline.updateFocusCue()
            updateHold()

            if let scroll = parent.scroll, scroll.token != lastScroll {
                lastScroll = scroll.token
                if let node = nodes[scroll.id] {
                    let row = outline.row(forItem: node)
                    if row >= 0 {
                        if scroll.centred, let clip = outline.enclosingScrollView?.contentView {
                            let rect = outline.rect(ofRow: row)
                            let y = max(-6, min(rect.midY - clip.bounds.height / 2, outline.bounds.height - clip.bounds.height + 6))
                            clip.scroll(to: NSPoint(x: 0, y: y))
                            outline.enclosingScrollView?.reflectScrolledClipView(clip)
                        } else {
                            outline.scrollRowToVisible(row)
                        }
                    }
                }
            }
            // Not used up until there is a window to take the keyboard in.
            if parent.focusToken != lastFocus, let window = outline.window {
                lastFocus = parent.focusToken
                window.makeFirstResponder(outline)
            }
        }

        private func sync(_ node: Node, _ outline: NSOutlineView) {
            let open = !node.children.isEmpty
            if outline.isItemExpanded(node) != open {
                if open { outline.expandItem(node) } else { outline.collapseItem(node) }
            }
        }

        /// Tells the page whether to hold the rows' order: while the pointer is over them, and
        /// for five seconds after a key press in the table, so neither a click nor an arrow key
        /// lands on a row that has just moved. With VoiceOver on, always.
        func updateHold() {
            let keyboard = outline?.window?.firstResponder === outline && Date().timeIntervalSince(lastKey) < 5
            // With VoiceOver, for as long as the table has the keyboard: not for good, or the
            // sort would stop meaning anything.
            let voiceOver = NSWorkspace.shared.isVoiceOverEnabled && outline?.window?.firstResponder === outline
            let wanted = pointerInside || keyboard || voiceOver
            if wanted != holding {
                holding = wanted
                // Never in the middle of a view update, which is where this is often called from.
                DispatchQueue.main.async { [weak self] in self?.parent.onHold(wanted) }
            }
        }

        func pointer(_ inside: Bool) {
            pointerInside = inside
            updateHold()
        }

        /// The row that stands for a selection. An app with one process has one row for both.
        private func row(for selection: Selection) -> Int? {
            guard let outline else { return nil }
            if let node = nodes[.row(selection)] {
                let row = outline.row(forItem: node)
                if row >= 0 { return row }
            }
            if case .process(let pid) = selection {
                for node in nodes.values {
                    if case .app(let app) = node.row, app.processCount == 1, app.leaderPid == pid {
                        let row = outline.row(forItem: node)
                        return row >= 0 ? row : nil
                    }
                }
            }
            return nil
        }

        // MARK: Data source

        func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
            (item as? Node)?.children.count ?? roots.count
        }

        func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
            (item as? Node)?.children[index] ?? roots[index]
        }

        func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
            guard let node = item as? Node else { return false }
            switch node.row {
            case .section: return true
            case .app(let app): return app.processCount > 1
            default: return false
            }
        }

        // MARK: Delegate

        func outlineView(_ outlineView: NSOutlineView, heightOfRowByItem item: Any) -> CGFloat {
            guard let node = item as? Node else { return 30 }
            switch node.row {
            // Air above every section but the first.
            case .section: return isLowered(node) ? 44 : 32
            case .app: return 30
            default: return 26
            }
        }

        func outlineView(_ outlineView: NSOutlineView, rowViewForItem item: Any) -> NSTableRowView? {
            let identifier = NSUserInterfaceItemIdentifier("row")
            let view = outlineView.makeView(withIdentifier: identifier, owner: nil) as? BasaltRowView ?? {
                let view = BasaltRowView()
                view.identifier = identifier
                return view
            }()
            view.isLowered = (item as? Node).map(isLowered) ?? false
            return view
        }

        func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
            guard let node = item as? Node, let column = tableColumn?.identifier.rawValue, column != "gutter" else { return nil }
            if column == "name" {
                let identifier = NSUserInterfaceItemIdentifier("name")
                let cell = outlineView.makeView(withIdentifier: identifier, owner: nil) as? NameCell ?? NameCell(identifier: identifier)
                cell.show(node.row, lowered: isLowered(node), parentName: parentName(of: node))
                return cell
            }
            guard value(for: node.row, column: column) != nil else { return nil }
            let identifier = NSUserInterfaceItemIdentifier("value")
            let cell = outlineView.makeView(withIdentifier: identifier, owner: nil) as? ValueCell ?? ValueCell(identifier: identifier)
            fill(cell, node.row, column)
            return cell
        }

        private func fill(_ cell: ValueCell, _ row: TableRow, _ column: String) {
            guard let value = value(for: row, column: column) else {
                cell.show("", color: Ink.text3, help: nil, spoken: "")
                return
            }
            let sorted = parent.sortKey.rawValue == column
            let title = column == "cpu" ? "CPU" : column.capitalized
            // The sorted column is the bright one, except where it only says zero.
            cell.show(value.text, color: value.unknown || value.zero ? Ink.text3 : (sorted ? Ink.text : Ink.text2),
                      help: value.unknown ? "macOS doesn't share this for processes that aren't yours" : nil,
                      spoken: "\(title) \(value.unknown ? "not shared by macOS" : (value.zero && value.text == "0" ? "none" : value.text))")
        }

        /// What a figure cell says. An empty cell is nothing worth showing; a dash is a figure
        /// macOS keeps to itself.
        private func value(for row: TableRow, column: String) -> (text: String, zero: Bool, unknown: Bool)? {
            switch row {
            case .app(let app):
                switch column {
                case "cpu": return app.cpu < 0.05 ? ("0", true, false) : (Fmt.cpu(app.cpu), false, false)
                case "memory": return (Fmt.bytes(app.memory), false, false)
                case "power": return app.isRestricted ? ("—", false, true) : (app.power < 0.005 ? ("0", true, false) : (Fmt.power(app.power), false, false))
                case "disk": return app.isRestricted ? ("—", false, true) : (app.diskRate < 1 ? ("0", true, false) : (Fmt.rate(app.diskRate), false, false))
                case "network": return app.netRate < 1 ? ("0", true, false) : (Fmt.rate(app.netRate), false, false)
                default: return nil
                }
            case .process(let process, _):
                let disk = process.diskReadRate + process.diskWriteRate
                let network = process.netInRate + process.netOutRate
                switch column {
                case "cpu": return process.cpu < 0.05 ? ("0", true, false) : (Fmt.cpu(process.cpu), false, false)
                case "memory": return (Fmt.bytes(process.memory), false, false)
                case "power": return process.isRestricted ? ("—", false, true) : (process.power < 0.005 ? ("0", true, false) : (Fmt.power(process.power), false, false))
                case "disk": return process.isRestricted ? ("—", false, true) : (disk < 1 ? ("0", true, false) : (Fmt.rate(disk), false, false))
                case "network": return network < 1 ? ("0", true, false) : (Fmt.rate(network), false, false)
                default: return nil
                }
            default:
                return nil
            }
        }

        func outlineView(_ outlineView: NSOutlineView, shouldSelectItem item: Any) -> Bool {
            guard let node = item as? Node else { return false }
            // A click on a heading opens or closes it; only the keyboard rests on one.
            if case .section = node.row, NSApp.currentEvent?.type == .leftMouseDown { return false }
            return true
        }

        func outlineViewSelectionDidChange(_ notification: Notification) {
            guard !syncing, let outline else { return }
            defer { outline.updateFocusCue() }
            guard let node = outline.item(atRow: outline.selectedRow) as? Node else {
                // Cleared by a click on empty space: the rest of the app is told.
                heldRowID = nil
                lastSelection = nil
                parent.onSelect(nil)
                return
            }
            if let selection = node.row.selection {
                heldRowID = nil
                lastSelection = selection
                parent.onSelect(selection)
            } else {
                // Nothing the details can describe: they stay on whatever they were showing.
                heldRowID = node.id
            }
        }

        // The table never opens or closes a row by itself. It asks, the model changes, and the
        // next pass brings the table in line: so a selection inside a closing row is handed on
        // by the model before the row goes.
        func outlineView(_ outlineView: NSOutlineView, shouldExpandItem item: Any) -> Bool { gate(item, open: true) }
        func outlineView(_ outlineView: NSOutlineView, shouldCollapseItem item: Any) -> Bool { gate(item, open: false) }

        private func gate(_ item: Any, open: Bool) -> Bool {
            if syncing { return true }
            if let node = item as? Node {
                let id = node.id
                DispatchQueue.main.async { [weak self] in self?.parent.onExpand(id, open) }
            }
            return false
        }

        /// What VoiceOver's actions menu offers on a row: the same as a right-click.
        func actions(forRow row: Int) -> [NSAccessibilityCustomAction] {
            guard let outline, let node = outline.item(atRow: row) as? Node else { return [] }
            return parent.menu(node.row).filter { !$0.isSeparator && $0.isEnabled }.map { entry in
                NSAccessibilityCustomAction(name: entry.title) {
                    entry.action()
                    return true
                }
            }
        }

        /// Typing a few letters jumps to the row whose name starts with them.
        func outlineView(_ outlineView: NSOutlineView, typeSelectStringFor tableColumn: NSTableColumn?, item: Any) -> String? {
            guard let node = item as? Node else { return nil }
            switch node.row {
            case .app(let app): return app.name
            case .process(let process, _): return process.name
            default: return nil
            }
        }

        @objc func doubleClicked(_ sender: Any?) {
            guard let outline, let node = outline.item(atRow: outline.clickedRow) as? Node else { return }
            switch node.row {
            case .others, .section:
                // Already acted on by the first click.
                break
            default:
                parent.onOpen()
            }
        }

        // MARK: Menu

        func menu(forRow row: Int) -> NSMenu? {
            guard let outline, let node = outline.item(atRow: row) as? Node else { return nil }
            let entries = parent.menu(node.row)
            guard !entries.isEmpty else { return nil }
            let menu = NSMenu()
            menu.autoenablesItems = false
            for entry in entries {
                if entry.isSeparator {
                    menu.addItem(.separator())
                    continue
                }
                let item = NSMenuItem(title: entry.title, action: #selector(runMenuItem(_:)), keyEquivalent: "")
                item.target = self
                item.isEnabled = entry.isEnabled
                item.representedObject = MenuAction(entry.action)
                menu.addItem(item)
            }
            return menu
        }

        @objc private func runMenuItem(_ sender: NSMenuItem) {
            (sender.representedObject as? MenuAction)?.run()
        }
    }

    final class MenuAction: NSObject {
        let run: () -> Void
        init(_ run: @escaping () -> Void) { self.run = run }
    }
}

/// The app's inks, for AppKit: the same constants as `Shade`, never a second copy.
enum Ink {
    static let text = NSColor(Shade.text)
    static let text2 = NSColor(Shade.text2)
    static let text3 = NSColor(Shade.text3)
    /// Decoration only, never text: the outline that stands in for an icon.
    static let dim = NSColor(Shade.cursor)
}

final class BasaltOutlineView: NSOutlineView {
    weak var coordinator: AppsOutline.Coordinator?
    private var tracking: NSTrackingArea?

    override func keyDown(with event: NSEvent) {
        coordinator?.lastKey = Date()
        coordinator?.updateHold()
        let selected = item(atRow: selectedRow)
        let node = selected as? AppsOutline.Node
        let onSectionRow: Bool = {
            switch node?.row {
            case .section, .others: return true
            default: return false
            }
        }()
        // Left on an app with nothing open would jump to its heading and empty the details.
        if event.keyCode == 123, case .app = node?.row, !isItemExpanded(selected) { return }
        switch event.keyCode {
        case 36 where onSectionRow, 76 where onSectionRow, 49 where onSectionRow: // Return, Enter or Space on a section opens or closes it.
            if let node { coordinator?.press(node) }
        case 36, 76: // Return, Enter: the details.
            if selectedRow >= 0 { coordinator?.parent.onOpen() }
        case 125 where selectedRow < 0: // Down with nothing selected: the first app, not a heading.
            for row in 0..<numberOfRows {
                if let node = item(atRow: row) as? AppsOutline.Node, node.row.selection != nil {
                    selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
                    scrollRowToVisible(row)
                    break
                }
            }
        case 53: // Escape closes the details if they are over the table.
            if coordinator?.parent.onEscape() != true { nextResponder?.keyDown(with: event) }
        case 126 where selectedRow <= 0: // Up from the top: back to the filter.
            coordinator?.parent.onLeaveTop()
        default:
            super.keyDown(with: event)
        }
    }

    /// A right-click, or a Control-click, acts on the row it lands on, and selects it first.
    override func menu(for event: NSEvent) -> NSMenu? {
        let row = self.row(at: convert(event.locationInWindow, from: nil))
        guard row >= 0 else { return nil }
        if !isRowSelected(row), delegate?.outlineView?(self, shouldSelectItem: item(atRow: row) as Any) != false {
            selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        }
        return coordinator?.menu(forRow: row)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        // Tracked whichever app is in front: a pointer that leaves while Basalt is in the
        // background must still end the hold.
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeAlways, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
        refreshPointer()
    }

    override func mouseEntered(with event: NSEvent) { refreshPointer() }
    override func mouseExited(with event: NSEvent) { refreshPointer(forceOutside: true) }
    override func mouseMoved(with event: NSEvent) { refreshPointer() }

    /// The row under the pointer is tinted, as rows are everywhere else in the app.
    private weak var hoveredView: BasaltRowView?

    /// Works out afresh whether the pointer is on the table and which row it is over. Asked
    /// whenever either could have changed: the pointer moved, the rows scrolled or were
    /// reloaded beneath it, or the window went away. A pointer over something lying on top of
    /// the table, such as the details when they float, is not on the table.
    func refreshPointer(forceOutside: Bool = false) {
        var inside = false
        var row = -1
        if !forceOutside, let window, let content = window.contentView {
            let point = window.mouseLocationOutsideOfEventStream
            let hit = content.hitTest(content.superview?.convert(point, from: nil) ?? point)
            let scroll = enclosingScrollView
            let onTable = hit.map { $0 === self || $0.isDescendant(of: self) || $0 === scroll || $0 === scroll?.contentView } ?? false
            let local = convert(point, from: nil)
            if onTable, visibleRect.contains(local) {
                inside = true
                row = self.row(at: local)
            }
        }
        coordinator?.pointer(inside)
        // Headings answer a click but are not rows to pick: no tint.
        if row >= 0, let node = item(atRow: row) as? AppsOutline.Node, case .section = node.row { row = -1 }
        let view = row >= 0 ? rowView(atRow: row, makeIfNecessary: false) as? BasaltRowView : nil
        if view !== hoveredView { hoveredView?.isHovered = false }
        // Set every time: a reload hands the same view back with its tint cleared.
        view?.isHovered = true
        hoveredView = view
    }

    /// The row under the pointer, or -1.
    var hoveredRowIndex: Int { hoveredView.map { self.row(for: $0) } ?? -1 }

    func forgetHover() { hoveredView = nil }

    /// A single click on "Show 12 more" shows them.
    override func mouseDown(with event: NSEvent) {
        let row = self.row(at: convert(event.locationInWindow, from: nil))
        // A single click on a heading or on "Show 12 more" acts on it.
        if let node = item(atRow: row) as? AppsOutline.Node, coordinator?.press(node) == true { return }
        super.mouseDown(with: event)
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        DispatchQueue.main.async { [weak self] in self?.updateFocusCue() }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        DispatchQueue.main.async { [weak self] in self?.updateFocusCue() }
        return resigned
    }

    /// With the keyboard in the table and no row selected, the list itself is outlined, so it
    /// is still plain where the next key press will go.
    func updateFocusCue() {
        (enclosingScrollView as? BasaltScrollView)?.showsFocus = window?.firstResponder === self && selectedRow < 0
    }

    // The row view draws the selection; nothing behind it.
    override func drawBackground(inClipRect clipRect: NSRect) {}

    /// The disclosure arrow sits a little in from the card's edge.
    override func frameOfOutlineCell(atRow row: Int) -> NSRect {
        var frame = super.frameOfOutlineCell(atRow: row)
        frame.origin.x += 10
        if let node = item(atRow: row) as? AppsOutline.Node, coordinator?.isLowered(node) == true { frame.origin.y += 6 }
        return frame
    }

    override func frameOfCell(atColumn column: Int, row: Int) -> NSRect {
        var frame = super.frameOfCell(atColumn: column, row: row)
        if column == 0 {
            frame.origin.x += 10
            frame.size.width -= 10
        }
        return frame
    }
}

/// The list's scroll view, which can outline the list while it has the keyboard.
final class BasaltScrollView: NSScrollView {
    private let focusLayer = CALayer()

    var showsFocus = false {
        didSet {
            guard showsFocus != oldValue else { return }
            wantsLayer = true
            if focusLayer.superlayer == nil {
                focusLayer.borderColor = NSColor(Shade.focus).cgColor
                focusLayer.borderWidth = 1
                focusLayer.cornerRadius = Metrics.controlRadius + 2
                focusLayer.cornerCurve = .continuous
                focusLayer.zPosition = 10
                layer?.addSublayer(focusLayer)
                needsLayout = true
            }
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            focusLayer.isHidden = !showsFocus
            CATransaction.commit()
        }
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        focusLayer.frame = bounds.insetBy(dx: 4, dy: 3)
        CATransaction.commit()
    }
}

/// A row: a rounded fill when selected, brighter and outlined while the table has the keyboard.
final class BasaltRowView: NSTableRowView {
    override var isEmphasized: Bool { didSet { needsDisplay = true } }
    private let hoverLayer = CALayer()

    /// The tint arrives at once and leaves over a moment, as it does on every other row in the app.
    var isHovered = false { didSet { if isHovered != oldValue { updateHover(animated: !isHovered) } } }
    override var isSelected: Bool { didSet { updateHover(animated: false) } }

    private func updateHover(animated: Bool) {
        CATransaction.begin()
        // The same 100 ms ease-out as every other row's hover in the app.
        CATransaction.setAnimationDuration(animated ? 0.1 : 0)
        CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(controlPoints: 0, 0, 0.58, 1))
        CATransaction.setDisableActions(!animated)
        hoverLayer.opacity = isHovered && !isSelected ? 1 : 0
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        wantsLayer = true
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if hoverLayer.superlayer == nil, let layer {
            hoverLayer.backgroundColor = NSColor(Shade.hover).cgColor
            hoverLayer.cornerRadius = Metrics.controlRadius
            hoverLayer.cornerCurve = .continuous
            hoverLayer.opacity = isHovered && !isSelected ? 1 : 0
            layer.insertSublayer(hoverLayer, at: 0)
        }
        hoverLayer.frame = highlightRect
        CATransaction.commit()
    }

    /// A heading under another section has air above it that is not part of the row.
    var isLowered = false { didSet { if isLowered != oldValue { needsLayout = true; needsDisplay = true } } }

    private var highlightRect: NSRect {
        var rect = bounds.insetBy(dx: 8, dy: 0.5)
        if isLowered {
            rect.origin.y += 12
            rect.size.height -= 12
        }
        return rect
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        isHovered = false
        updateHover(animated: false)
    }

    override func accessibilityPerformPress() -> Bool {
        guard let outline = superview as? BasaltOutlineView, let node = outline.item(atRow: outline.row(for: self)) as? AppsOutline.Node else { return false }
        return outline.coordinator?.press(node) ?? false
    }

    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        guard let outline = superview as? BasaltOutlineView else { return nil }
        return outline.coordinator?.actions(forRow: outline.row(for: self))
    }

    override func drawSelection(in dirtyRect: NSRect) {
        let shape = NSBezierPath(roundedRect: highlightRect, xRadius: Metrics.controlRadius, yRadius: Metrics.controlRadius)
        NSColor(isEmphasized ? Shade.rowFocused : Shade.selected).setFill()
        shape.fill()
        if isEmphasized {
            // The one focus ring, at 3:1 against its own fill.
            let ring = NSBezierPath(roundedRect: highlightRect.insetBy(dx: 0.5, dy: 0.5), xRadius: Metrics.controlRadius, yRadius: Metrics.controlRadius)
            NSColor(Shade.focus).setStroke()
            ring.lineWidth = 1
            ring.stroke()
        }
    }

    // Text keeps the app's own colours on a selected row.
    override var interiorBackgroundStyle: NSView.BackgroundStyle { .normal }
}

/// The first column: an icon, a name, and after it what goes with the name. Only the name gives
/// way when there is not room; the count and the "Suspended" mark never do.
final class NameCell: NSTableCellView {
    private let icon = NSImageView()
    private let label = NSTextField(labelWithString: "")
    private let extra = NSTextField(labelWithString: "")
    private var iconWidth: NSLayoutConstraint?
    private var labelLeading: NSLayoutConstraint?
    private var labelCentre: NSLayoutConstraint?
    private var extraText = ""

    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        icon.translatesAutoresizingMaskIntoConstraints = false
        icon.imageScaling = .scaleProportionallyUpOrDown
        for field in [label, extra] {
            field.translatesAutoresizingMaskIntoConstraints = false
            field.maximumNumberOfLines = 1
            field.cell?.usesSingleLineMode = true
            addSubview(field)
        }
        label.lineBreakMode = .byTruncatingTail
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        // The full name, only when it does not fit.
        label.allowsExpansionToolTips = true
        extra.setContentCompressionResistancePriority(.required, for: .horizontal)
        extra.setContentHuggingPriority(.required, for: .horizontal)
        addSubview(icon)
        textField = label
        let width = icon.widthAnchor.constraint(equalToConstant: 16)
        let leading = label.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 8)
        iconWidth = width
        labelLeading = leading
        let centre = label.centerYAnchor.constraint(equalTo: centerYAnchor)
        labelCentre = centre
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 2),
            icon.centerYAnchor.constraint(equalTo: centerYAnchor),
            icon.heightAnchor.constraint(equalToConstant: 16),
            width, leading, centre,
            extra.leadingAnchor.constraint(equalTo: label.trailingAnchor, constant: 6),
            extra.firstBaselineAnchor.constraint(equalTo: label.firstBaselineAnchor),
            extra.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -8),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    // On a selected row the quiet text steps up, to stay readable on the brighter fill.
    override var backgroundStyle: NSView.BackgroundStyle {
        didSet { extra.textColor = (superview as? NSTableRowView)?.isSelected == true ? Ink.text2 : Ink.text3 }
    }

    private static let plainProcess: NSImage? = {
        let image = NSImage(systemSymbolName: "app.dashed", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 13, weight: .regular).applying(.init(paletteColors: [Ink.dim])))
        return image
    }()

    func show(_ row: TableRow, lowered: Bool = false, parentName: String? = nil) {
        labelCentre?.constant = lowered ? 6 : 0
        var image: NSImage?
        var showsIcon = false
        var name = "", detail = "", spoken = ""
        var font = NSFont.systemFont(ofSize: 13), color = Ink.text
        switch row {
        case .section(let section, let count):
            name = section.title
            detail = Fmt.count(count)
            font = .systemFont(ofSize: 13, weight: .semibold)
            spoken = "\(section.title), \(count)"
        case .app(let app):
            // Only real apps carry icons; anything else gets a quiet outline in the same place.
            image = app.bundlePath.flatMap { IconCache.icon(bundlePath: $0) } ?? Self.plainProcess
            showsIcon = true
            name = app.name
            detail = [app.processCount > 1 ? String(app.processCount) : nil, app.isSuspended ? "Suspended" : nil].compactMap { $0 }.joined(separator: " · ")
            spoken = "\(app.name), \(app.processCount) process\(app.processCount == 1 ? "" : "es")" + (app.isSuspended ? ", suspended" : "")
        case .process(let process, _):
            // A helper named after its app is told apart by the rest of its name.
            name = process.name
            if let parentName, process.name.hasPrefix(parentName), process.name.count > parentName.count {
                let rest = process.name.dropFirst(parentName.count).trimmingCharacters(in: .whitespaces)
                if !rest.isEmpty { name = rest }
            }
            detail = String(process.pid) + (process.isSuspended ? " · Suspended" : "")
            font = .systemFont(ofSize: 12)
            color = Ink.text2
            spoken = "\(process.name), process \(process.pid)" + (process.isSuspended ? ", suspended" : "")
        case .others(_, let count):
            name = "Show \(count) more"
            font = .systemFont(ofSize: 12)
            color = Ink.text2
            spoken = "Show \(count) more process\(count == 1 ? "" : "es")"
        }
        icon.image = image
        icon.isHidden = !showsIcon
        // A process keeps the icon's room empty, so its name sits in from its app's name.
        let isSection: Bool = { if case .section = row { return true } else { return false } }()
        iconWidth?.constant = isSection ? 0 : 16
        labelLeading?.constant = isSection ? 0 : 8
        label.stringValue = name
        label.font = font
        label.textColor = color
        extra.stringValue = detail
        extra.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        extra.textColor = (superview as? NSTableRowView)?.isSelected == true ? Ink.text2 : Ink.text3
        toolTip = nil
        // Said for every kind of row: a reused cell must never speak for the row it showed last.
        setAccessibilityLabel(spoken)
    }
}

/// A figure, right-aligned, in digits that do not shift.
final class ValueCell: NSTableCellView {
    private let label = NSTextField(labelWithString: "")

    init(identifier: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        self.identifier = identifier
        label.translatesAutoresizingMaskIntoConstraints = false
        label.alignment = .right
        label.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        addSubview(label)
        textField = label
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor),
            label.trailingAnchor.constraint(equalTo: trailingAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ text: String, color: NSColor, help: String?, spoken: String) {
        label.stringValue = text
        label.textColor = color
        toolTip = help
        // With its column's name, so a figure is never read out bare.
        setAccessibilityLabel(spoken)
    }
}
