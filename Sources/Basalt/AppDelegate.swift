import AppKit
import BasaltCore
import SwiftUI
import UserNotifications

#if DEBUG
@_silgen_name("CGWindowListCreateImage")
private func CGWindowListCreateImagePrivate(_ rect: CGRect, _ option: UInt32, _ window: UInt32, _ imageOption: UInt32) -> Unmanaged<CGImage>?

@MainActor
enum SnapshotCapture {
    /// The contents of one window, exactly as the window server holds it.
    static func image(of window: NSWindow) -> CGImage? {
        CGWindowListCreateImagePrivate(.null, 1 << 3, UInt32(window.windowNumber), 1 << 0)?.takeRetainedValue()
    }
}
#endif

/// The panel that drops from the menu bar item. A plain borderless window, so it can be an
/// opaque shade of black like the rest of the app.
final class MenuPanel: NSPanel {
    override var canBecomeKey: Bool { true }

    // Escape and ⌘W both dismiss it, as they would a menu or a window; neither beeps.
    override func cancelOperation(_ sender: Any?) {
        NSApp.sendAction(#selector(AppDelegate.dismissPanel(_:)), to: nil, from: self)
    }

    override func performClose(_ sender: Any?) {
        NSApp.sendAction(#selector(AppDelegate.dismissPanel(_:)), to: nil, from: self)
    }
}

/// The margin the panel's contents keep around the card for its own drawn shadow. The window is
/// larger than the card by this much, and everything that places or hit-tests it allows for that.
enum PanelMargin {
    static let side: CGFloat = 22
    static let top: CGFloat = 6
    static let bottom: CGFloat = 30
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, NSPopoverDelegate {
    let settings = Settings()
    private(set) lazy var store = Store(settings: settings)
    private var statusItem: NSStatusItem?
    private var panel: MenuPanel?
    private var panelHost: NSHostingController<AnyView>?
    private var clickMonitor: Any?
    private var localClickMonitor: Any?
    private var panelObservers: [NSObjectProtocol] = []
    private var panelClose: DispatchWorkItem?
    private var window: NSWindow?
    private var launchArguments: [String] = []
    private var wantsPanelAtLaunch = false

    func applicationWillFinishLaunching(_ notification: Notification) {
        // One Basalt at a time: two would mean two menu bar items and two writers of one history.
        // (A build run straight from the terminal has no bundle identifier and is left alone; it
        // only ever reads the history.)
        guard let identifier = Bundle.main.bundleIdentifier else { return }
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: identifier).filter { $0 != .current }
        if let running = others.first {
            // Whatever this launch was asked to do is handed to the copy already running: a
            // page, the panel, or (for a quiet launch) nothing at all.
            let arguments = Array(CommandLine.arguments.dropFirst())
            var link: String? = "basalt://open"
            if arguments.contains("--hidden") || Self.launchedAsLoginItem {
                link = nil
            } else if arguments.contains("--popover") {
                link = "basalt://popover"
            } else if let index = arguments.firstIndex(of: "--tab"), index + 1 < arguments.count {
                link = "basalt://open?tab=\(arguments[index + 1])"
            }
            if let link, let url = URL(string: link), let bundle = running.bundleURL {
                let done = DispatchSemaphore(value: 0)
                NSWorkspace.shared.open([url], withApplicationAt: bundle, configuration: NSWorkspace.OpenConfiguration()) { _, _ in done.signal() }
                _ = done.wait(timeout: .now() + 2)
            }
            exit(0)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        launchArguments = Array(CommandLine.arguments.dropFirst())
        settings.applyAppearance()
        buildMenu()
        buildStatusItem()

        store.onPauseChange = { [weak self] in self?.refreshStatusItem() }
        store.onSample = { [weak self] in
            if self?.wantsPanelAtLaunch == true {
                self?.wantsPanelAtLaunch = false
                self?.openPanel()
            }
            self?.refreshStatusItem()
            self?.layoutPanel()
        }
        store.start()

        if let index = launchArguments.firstIndex(of: "--tab"), index + 1 < launchArguments.count,
           let page = Page(rawValue: launchArguments[index + 1]) {
            store.go(to: page, animated: false)
        }
        if launchArguments.contains("--hidden") || launchArguments.contains("--popover") || !settings.openWindowAtLaunch || Self.launchedAsLoginItem {
            // A quiet start. The Dock icon stays unless the person asked for it to be hidden.
            NSApp.setActivationPolicy(settings.hideDockIcon ? .accessory : .regular)
        } else {
            showMainWindow(nil)
        }
        store.refreshNotificationStatus()
        if Bundle.main.bundleIdentifier != nil { UNUserNotificationCenter.current().delegate = self }
        let center = NotificationCenter.default
        // Whenever the window stops being looked at, nothing that depends on the pointer is left
        // showing: a tooltip or a chart readout would otherwise still be there on return.
        for name in [NSApplication.didResignActiveNotification, NSApplication.didHideNotification] {
            center.addObserver(forName: name, object: nil, queue: .main) { _ in
                NotificationCenter.default.post(name: Tip.dismissAll, object: nil)
                // Hidden, the window will never hear that the pointer left it.
                if name == NSApplication.didHideNotification { NotificationCenter.default.post(name: Tip.resetHover, object: nil) }
            }
        }
        center.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.layoutPanel() }
        }
        #if DEBUG
        if let index = launchArguments.firstIndex(of: "--snapshot"), index + 1 < launchArguments.count {
            let directory = launchArguments[index + 1]
            DispatchQueue.main.asyncAfter(deadline: .now() + 14) { [weak self] in self?.writeSnapshots(to: directory) }
        }
        #endif
        // The panel opens with the first reading, not on a guess at how long that takes.
        wantsPanelAtLaunch = launchArguments.contains("--popover")
    }

    /// True when macOS started Basalt at login rather than a person opening it.
    private static var launchedAsLoginItem: Bool {
        guard let event = NSAppleEventManager.shared().currentAppleEvent,
              event.eventID == kAEOpenApplication
        else { return false }
        return event.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }

    func applicationWillTerminate(_ notification: Notification) {
        store.stop()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showMainWindow(nil)
        return true
    }

    /// `basalt://open` shows the window, optionally on a page (`?tab=cpu`), with Apps filtered
    /// (`&filter=chrome`) or its busiest app selected (`&select=top`). `basalt://popover` toggles
    /// the menu bar panel. Anything else is ignored.
    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls { open(link: url) }
    }

    private func open(link url: URL, attempt: Int = 0) {
        switch BasaltLink.parse(url) {
        case .popover:
            // A link opens the panel; it never closes one that is already open.
            if !store.popoverVisible { togglePopover(nil) }
        case .open(let page, let filter, let selectTop):
            // A filter or a selection is about the Apps table, so that is where it leads.
            if filter != nil || selectTop {
                // A link that launched the app arrives before there is anything to select from:
                // it waits for the first readings, for up to ten seconds.
                if selectTop, !store.hasData, attempt < 40 {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in self?.open(link: url, attempt: attempt + 1) }
                    return
                }
                // The same reading of the filter as the table's own, so the app picked is one
                // of the rows the filter will show.
                let query = ProcessQuery(filter ?? "")
                let candidates = store.snapshot.processes.apps.filter { app in
                    var subject = QuerySubject(
                        name: app.name, path: app.bundlePath ?? "", cpu: app.cpu, memory: app.memory, power: app.power,
                        network: app.netRate, disk: app.diskRate, pids: app.pids, users: [],
                        isSuspended: app.isSuspended, isSystem: app.isSystem, isApp: app.bundlePath != nil && !app.isSystem, ports: []
                    )
                    subject.isRestricted = app.isRestricted
                    return query.isEmpty || query.matches(subject)
                }
                if selectTop, let top = candidates.max(by: { $0.cpu < $1.cpu }) {
                    store.reveal(app: top.id, animated: false)
                } else {
                    store.go(to: .apps, animated: false)
                }
                // After the reveal, which clears the filter to show its row.
                if let filter { DispatchQueue.main.async { [weak self] in self?.store.search = filter } }
            } else if let page {
                store.go(to: page, animated: false)
            }
            showMainWindow(nil)
        case nil:
            break
        }
    }

    #if DEBUG
    /// Development aid: `Basalt --snapshot <directory>` in a debug build lays every page out in a
    /// tall off-screen window, saves each as a PNG for design review, then quits.
    private func writeSnapshots(to directory: String) {
        try? FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
        if let top = store.snapshot.processes.apps.max(by: { $0.cpu < $1.cpu }) { store.selection = .app(top.id) }

        func stage(_ view: some View, size: NSSize) -> NSWindow {
            let stageWindow = NSWindow(contentRect: NSRect(origin: NSPoint(x: -4000, y: -4000), size: size), styleMask: [.borderless], backing: .buffered, defer: false)
            stageWindow.contentViewController = NSHostingController(rootView: view)
            stageWindow.setContentSize(size)
            stageWindow.backgroundColor = NSColor(hex: 0x0c0c0c)
            stageWindow.isReleasedWhenClosed = false
            stageWindow.orderFrontRegardless()
            return stageWindow
        }
        func save(_ stageWindow: NSWindow, as name: String) {
            guard let image = SnapshotCapture.image(of: stageWindow) else { return }
            let url = URL(fileURLWithPath: directory).appendingPathComponent(name + ".png")
            try? NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: url)
        }

        store.windowVisible = true
        let pageStage = stage(RootView().environment(store).environment(settings), size: NSSize(width: 1180, height: 1560))
        store.popoverVisible = true
        let panelStage = stage(PopoverView().environment(store).environment(settings).background(Color(hex: 0x050505)), size: NSSize(width: 384, height: 660))
        var delay = 1.0
        for page in Page.allCases {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.store.go(to: page, animated: false) }
            DispatchQueue.main.asyncAfter(deadline: .now() + delay + 2.6) { save(pageStage, as: page.rawValue) }
            delay += 2.8
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            save(panelStage, as: "menu-panel")
            self?.writeStatusItemSnapshots(to: directory)
            NSApp.terminate(nil)
        }
    }

    /// The menu bar item in each configuration, as it appears on a light and on a dark menu bar.
    private func writeStatusItemSnapshots(to directory: String) {
        let savedReadings = settings.menuBarReadings
        let savedGraph = settings.menuBarGraph
        defer {
            settings.menuBarReadings = savedReadings
            settings.menuBarGraph = savedGraph
        }
        let cases: [(String, [MenuBarReading], Bool)] = [
            ("status-default", [.cpu, .memory], true),
            ("status-no-graph", [.cpu, .memory], false),
            ("status-all", MenuBarReading.allCases, true),
            ("status-network-only", [.network], true),
            ("status-none", [], true),
        ]
        for (name, readings, graph) in cases {
            settings.menuBarReadings = readings
            settings.menuBarGraph = graph
            let image = StatusRenderer.image(store: store)
            let scale: CGFloat = 6
            let pad: CGFloat = 14
            let half = image.size.width + pad * 2
            let height: CGFloat = 24
            guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(half * 2 * scale), pixelsHigh: Int(height * scale),
                                             bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                             colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { continue }
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
            NSGraphicsContext.current?.cgContext.scaleBy(x: scale, y: scale)
            for (index, bar, ink) in [(0, NSColor(hex: 0xe6e6e8), NSColor.black), (1, NSColor(hex: 0x1c1c1e), NSColor.white)] {
                let origin = CGFloat(index) * half
                bar.setFill()
                NSRect(x: origin, y: 0, width: half, height: height).fill()
                // A template image takes the menu bar's ink colour.
                let tinted = NSImage(size: image.size, flipped: false) { rect in
                    image.draw(in: rect)
                    ink.set()
                    rect.fill(using: .sourceAtop)
                    return true
                }
                tinted.draw(in: NSRect(x: origin + pad, y: (height - image.size.height) / 2, width: image.size.width, height: image.size.height))
            }
            NSGraphicsContext.restoreGraphicsState()
            try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: directory).appendingPathComponent(name + ".png"))
        }
    }
    #endif

    // MARK: Window

    @objc func showMainWindow(_ sender: Any?) {
        closePanel()
        NSApp.setActivationPolicy(.regular)
        if window == nil {
            let hosting = NSHostingController(rootView: RootView().environment(store).environment(settings))
            let created = NSWindow(contentViewController: hosting)
            created.styleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
            created.title = "Basalt"
            created.titleVisibility = .hidden
            // Only the title bar strip drags the window; cards and charts are for pointing at.
            created.isMovableByWindowBackground = false
            created.isExcludedFromWindowsMenu = true
            created.titlebarAppearsTransparent = true
            created.isReleasedWhenClosed = false
            created.minSize = NSSize(width: 920, height: 600)
            created.setContentSize(NSSize(width: 1180, height: 780))
            created.center()
            created.setFrameAutosaveName("BasaltMainWindow")
            created.delegate = self
            created.tabbingMode = .disallowed
            created.backgroundColor = NSColor(hex: 0x0c0c0c)
            window = created
        }
        store.windowVisible = true
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    func windowWillClose(_ notification: Notification) {
        store.windowVisible = false
        NotificationCenter.default.post(name: Tip.dismissAll, object: nil)
        NotificationCenter.default.post(name: Tip.resetHover, object: nil)
        if settings.hideDockIcon {
            // Basalt keeps running in the menu bar; the Dock icon is only useful while the window
            // is open. The About panel goes with it rather than being left under a hidden app.
            for other in NSApp.windows where other !== window && other !== panel && other.isVisible && other.styleMask.contains(.titled) {
                other.close()
            }
            DispatchQueue.main.async { NSApp.setActivationPolicy(.accessory) }
        }
    }

    func windowDidMiniaturize(_ notification: Notification) {
        store.windowVisible = false
        NotificationCenter.default.post(name: Tip.dismissAll, object: nil)
        NotificationCenter.default.post(name: Tip.resetHover, object: nil)
    }

    func windowDidDeminiaturize(_ notification: Notification) {
        store.windowVisible = true
    }

    func windowDidChangeOcclusionState(_ notification: Notification) {
        guard let window, !window.isMiniaturized else { return }
        // A fully covered window does not need second-by-second updates.
        let visible = window.isVisible && window.occlusionState.contains(.visible)
        if store.windowVisible != visible { store.windowVisible = visible }
    }

    // MARK: Menu bar

    private func buildStatusItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.target = self
        item.button?.action = #selector(togglePopover(_:))
        item.button?.imagePosition = .imageOnly
        // On the way down, like the system's own menu bar items.
        item.button?.sendAction(on: [.leftMouseDown, .rightMouseDown])
        statusItem = item
        refreshStatusItem()
        // The panel follows the item when the menu bar rearranges itself under it.
        if let buttonWindow = item.button?.window {
            NotificationCenter.default.addObserver(forName: NSWindow.didMoveNotification, object: buttonWindow, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.layoutPanel() }
            }
        }
    }

    private func refreshStatusItem() {
        guard let button = statusItem?.button else { return }
        button.image = StatusRenderer.image(store: store)
        button.setAccessibilityLabel(StatusRenderer.accessibilityLabel(store: store))
    }

    func settingsChanged() {
        store.settingsChanged()
        refreshStatusItem()
    }

    @objc func togglePopover(_ sender: Any?) {
        // A right-click or Control-click on the item gets a short menu instead of the panel.
        if let event = NSApp.currentEvent, event.type == .rightMouseDown || (event.type == .leftMouseDown && event.modifierFlags.contains(.control)) {
            closePanel()
            showStatusMenu()
            return
        }
        // Decided from our own state, not the window's: while the panel is still fading out, a
        // second click reopens it rather than being lost.
        if store.popoverVisible {
            closePanel()
        } else {
            openPanel()
        }
    }

    /// Only ever closes: Escape, ⌘W and the panel's own exit command can all arrive for one key
    /// press, and a toggle would close it and open it again.
    @objc func dismissPanel(_ sender: Any?) {
        closePanel()
    }

    @objc func showStatusMenu() {
        let menu = NSMenu()
        menu.addItem(withTitle: "Open Basalt", action: #selector(showMainWindow(_:)), keyEquivalent: "")
        menu.addItem(withTitle: "Settings…", action: #selector(showSettings(_:)), keyEquivalent: "")
        let pause = menu.addItem(withTitle: store.paused ? "Resume Readings" : "Pause Readings", action: #selector(togglePause(_:)), keyEquivalent: "")
        pause.target = self
        menu.addItem(.separator())
        menu.addItem(withTitle: "Quit Basalt", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "")
        for item in menu.items where item.action != #selector(NSApplication.terminate(_:)) { item.target = self }
        // Shown as the item's own menu, so it sits flush under the menu bar with the item lit,
        // like any other; then taken away again so a plain click still opens the panel.
        statusItem?.menu = menu
        statusItem?.button?.performClick(nil)
        statusItem?.menu = nil
    }

    @objc func panelContentResized(_ sender: Any?) {
        layoutPanel()
    }

    private func openPanel() {
        if panel == nil {
            let host = NSHostingController(rootView: AnyView(PopoverView().environment(store).environment(settings)))
            let created = MenuPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
            created.contentViewController = host
            created.isFloatingPanel = true
            created.level = .popUpMenu
            created.isOpaque = false
            created.backgroundColor = .clear
            // The shadow is drawn with the panel's contents, so it grows and fades with them.
            created.hasShadow = false
            created.collectionBehavior = [.transient, .ignoresCycle, .fullScreenAuxiliary]
            created.isReleasedWhenClosed = false
            NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification, object: created, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.closePanel() }
            }
            panel = created
            panelHost = host
        }
        // A close still waiting for its fade must not take this opening with it.
        panelClose?.cancel()
        panelClose = nil
        store.panelRows = 5
        panel?.ignoresMouseEvents = false
        store.popoverVisible = true
        layoutPanel()
        panel?.makeKeyAndOrderFront(nil)
        // The item stays lit for as long as its panel is open, as a menu's title does. Set after
        // this click has finished, or the button's own mouse-up would clear it.
        DispatchQueue.main.async { [weak self] in
            guard let self, self.store.popoverVisible else { return }
            self.statusItem?.button?.highlight(true)
        }

        // Like a menu, the panel goes away as soon as attention moves anywhere else: a click of
        // any button in another app, a click in the clear margin around its own card, another
        // app coming forward, or a change of Space.
        clickMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] _ in
            MainActor.assumeIsolated { self?.closePanel() }
        }
        localClickMonitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] event in
            MainActor.assumeIsolated {
                guard let self, let panel = self.panel, event.window === panel else { return }
                let card = NSRect(x: PanelMargin.side, y: PanelMargin.bottom,
                                  width: panel.frame.width - PanelMargin.side * 2,
                                  height: panel.frame.height - PanelMargin.top - PanelMargin.bottom)
                if !card.contains(event.locationInWindow) { self.closePanel() }
            }
            return event
        }
        let workspace = NSWorkspace.shared.notificationCenter
        for name in [NSWorkspace.activeSpaceDidChangeNotification, NSWorkspace.didActivateApplicationNotification] {
            panelObservers.append(workspace.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let activated = (note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication)?.processIdentifier
                MainActor.assumeIsolated {
                    // Basalt itself coming forward is how the panel got its keyboard focus.
                    if activated == getpid() { return }
                    self?.closePanel()
                }
            })
        }
    }

    /// Closes the panel. The view fades out first; the window follows once it has.
    private func closePanel() {
        if let clickMonitor { NSEvent.removeMonitor(clickMonitor) }
        clickMonitor = nil
        if let localClickMonitor { NSEvent.removeMonitor(localClickMonitor) }
        localClickMonitor = nil
        panelObservers.forEach { NSWorkspace.shared.notificationCenter.removeObserver($0) }
        panelObservers = []
        guard let panel, panel.isVisible, store.popoverVisible else { return }
        let instant = Motion.isKeyboardDriven
        store.popoverVisible = false
        // Fading out, it is no longer something to click.
        panel.ignoresMouseEvents = true
        statusItem?.button?.highlight(false)
        // No tooltip or hover tint is left showing for the next time the panel opens.
        NotificationCenter.default.post(name: Tip.dismissAll, object: nil)
        NotificationCenter.default.post(name: Tip.resetHover, object: nil)
        panelClose?.cancel()
        if instant {
            panel.orderOut(nil)
        } else {
            // Only the latest close removes the window; reopening in the meantime cancels it.
            let work = DispatchWorkItem { [weak self] in
                guard let self, !self.store.popoverVisible else { return }
                panel.orderOut(nil)
            }
            panelClose = work
            DispatchQueue.main.asyncAfter(deadline: .now() + Motion.exitDuration + 0.01, execute: work)
        }
    }

    /// Sizes the panel to its content and hangs it under the menu bar item, top edge fixed.
    private func layoutPanel() {
        guard let panel, let host = panelHost, store.popoverVisible,
              let button = statusItem?.button, let buttonWindow = button.window
        else { return }
        let size = host.view.fittingSize
        let anchor = buttonWindow.convertToScreen(button.convert(button.bounds, to: nil))
        let screen = buttonWindow.screen ?? NSScreen.main
        let visible = screen?.visibleFrame ?? .zero
        // On a small display the panel lists fewer apps rather than running off the bottom. It
        // floats above the Dock, so the whole screen below the menu bar is available to it.
        let available = anchor.minY - (screen?.frame.minY ?? visible.minY) - 8
        // Fewer apps first; then, on the shortest screens, no list at all.
        if size.height - PanelMargin.bottom > available, store.panelRows > 0 {
            store.panelRows -= store.panelRows > 2 ? 1 : store.panelRows
            DispatchQueue.main.async { [weak self] in self?.layoutPanel() }
            return
        }
        // The card, not the window with its shadow margin, keeps 8 pt from the screen's edges.
        var x = anchor.midX - size.width / 2
        x = min(max(visible.minX + 8 - PanelMargin.side, x), visible.maxX - size.width - 8 + PanelMargin.side)
        let frame = NSRect(x: x, y: anchor.minY - size.height, width: size.width, height: size.height)
        if panel.frame != frame { panel.setFrame(frame, display: true) }
        // The panel grows from the menu bar item, which is off-centre whenever the panel is nudged
        // in from the screen's edge.
        store.panelAnchor = min(1, max(0, (anchor.midX - frame.minX) / max(1, frame.width)))
    }

    // MARK: Menus

    @objc func showSettings(_ sender: Any?) {
        store.go(to: .settings, animated: false)
        showMainWindow(nil)
    }

    @objc func showPage(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String, let page = Page(rawValue: raw) else { return }
        store.arrivedBySidebarKeys = false
        store.go(to: page, animated: false)
        showMainWindow(nil)
    }

    @objc func sortApps(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String, let key = AppSort(rawValue: raw) else { return }
        if store.appsSort != key {
            store.appsSort = key
            store.appsAscending = key == .name
        }
        // The table is where a sort can be seen.
        store.arrivedBySidebarKeys = false
        store.go(to: .apps, animated: false)
        showMainWindow(nil)
    }

    @objc func setAppSortDirection(_ sender: NSMenuItem) {
        store.appsAscending = sender.tag == 1
        store.arrivedBySidebarKeys = false
        store.go(to: .apps, animated: false)
        showMainWindow(nil)
    }

    @objc func togglePause(_ sender: NSMenuItem) {
        // The menu bar item says so at once, through the store's own hook.
        store.paused.toggle()
    }

    /// ⌘F: the Apps filter, from anywhere.
    @objc func findApp(_ sender: Any?) {
        store.go(to: .apps, animated: false)
        showMainWindow(nil)
        store.searchFocusPending = true
    }

    @objc func showHelp(_ sender: Any?) {
        // The filter examples on the Apps page are the one thing in Basalt that needs explaining.
        store.go(to: .apps, animated: false)
        store.showFilterHelp = true
        showMainWindow(nil)
    }

    @objc func showAbout(_ sender: Any?) {
        NSApp.activate()
        NSApp.orderFrontStandardAboutPanel(options: [
            .applicationName: "Basalt",
            .applicationVersion: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? CLI.version,
            .credits: NSAttributedString(
                string: "A system monitor for Mac.\nNothing about what you run ever leaves this Mac.",
                attributes: [.font: NSFont.systemFont(ofSize: 11), .foregroundColor: NSColor.secondaryLabelColor]
            ),
        ])
    }

    private func buildMenu() {
        let main = NSMenu()

        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "About Basalt", action: #selector(showAbout(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Settings…", action: #selector(showSettings(_:)), keyEquivalent: ",")
        appMenu.addItem(.separator())
        let services = NSMenu(title: "Services")
        appMenu.addItem(withTitle: "Services", action: nil, keyEquivalent: "").submenu = services
        NSApp.servicesMenu = services
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Hide Basalt", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        let hideOthers = appMenu.addItem(withTitle: "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
        hideOthers.keyEquivalentModifierMask = [.command, .option]
        appMenu.addItem(withTitle: "Show All", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Quit Basalt", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let appItem = NSMenuItem()
        appItem.submenu = appMenu
        main.addItem(appItem)

        let file = NSMenu(title: "File")
        file.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let fileItem = NSMenuItem()
        fileItem.submenu = file
        main.addItem(fileItem)

        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        let redo = edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "z")
        redo.keyEquivalentModifierMask = [.command, .shift]
        edit.addItem(.separator())
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        edit.addItem(.separator())
        edit.addItem(withTitle: "Find…", action: #selector(findApp(_:)), keyEquivalent: "f")
        let editItem = NSMenuItem()
        editItem.submenu = edit
        main.addItem(editItem)

        let view = NSMenu(title: "View")
        let pages: [Page] = [.overview, .apps, .cpu, .memory, .gpu, .disk, .network, .battery, .sensors]
        for (index, page) in pages.enumerated() {
            let item = view.addItem(withTitle: page.title, action: #selector(showPage(_:)), keyEquivalent: "\(index + 1)")
            item.representedObject = page.rawValue
            item.image = NSImage(systemSymbolName: page.symbol, accessibilityDescription: nil)
        }
        view.addItem(.separator())
        for (index, page) in [Page.developer, .history].enumerated() {
            let item = view.addItem(withTitle: page.title, action: #selector(showPage(_:)), keyEquivalent: "\(index + 1)")
            item.keyEquivalentModifierMask = [.command, .option]
            item.representedObject = page.rawValue
            item.image = NSImage(systemSymbolName: page.symbol, accessibilityDescription: nil)
        }
        view.addItem(.separator())
        // Sorting the Apps table, for anyone working from the keyboard.
        let sort = NSMenu(title: "Sort Apps By")
        for (index, key) in AppSort.allCases.enumerated() {
            let item = sort.addItem(withTitle: key.title, action: #selector(sortApps(_:)), keyEquivalent: "\(index + 1)")
            item.keyEquivalentModifierMask = [.command, .control]
            item.representedObject = key.rawValue
        }
        sort.addItem(.separator())
        sort.addItem(withTitle: "Ascending", action: #selector(setAppSortDirection(_:)), keyEquivalent: "").tag = 1
        sort.addItem(withTitle: "Descending", action: #selector(setAppSortDirection(_:)), keyEquivalent: "").tag = 0
        view.addItem(withTitle: "Sort Apps By", action: nil, keyEquivalent: "").submenu = sort
        view.addItem(.separator())
        // Not ⌘P: everywhere else on a Mac that prints.
        let pause = view.addItem(withTitle: "Pause Readings", action: #selector(togglePause(_:)), keyEquivalent: "p")
        pause.keyEquivalentModifierMask = [.command, .option]
        let viewItem = NSMenuItem()
        viewItem.submenu = view
        main.addItem(viewItem)

        let windowMenu = NSMenu(title: "Window")
        windowMenu.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windowMenu.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        windowMenu.addItem(.separator())
        windowMenu.addItem(withTitle: "Basalt", action: #selector(showMainWindow(_:)), keyEquivalent: "0")
        windowMenu.addItem(.separator())
        windowMenu.addItem(withTitle: "Bring All to Front", action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
        let windowItem = NSMenuItem()
        windowItem.submenu = windowMenu
        main.addItem(windowItem)
        NSApp.windowsMenu = windowMenu

        // A Help menu gives every Mac app its menu search field.
        let help = NSMenu(title: "Help")
        // No shortcut of its own: ⌘? belongs to the menu's search field.
        help.addItem(withTitle: "Filtering Apps", action: #selector(showHelp(_:)), keyEquivalent: "")
        let helpItem = NSMenuItem()
        helpItem.submenu = help
        main.addItem(helpItem)
        NSApp.helpMenu = help

        NSApp.mainMenu = main
    }
}

extension AppDelegate: NSMenuItemValidation {
    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        if menuItem.action == #selector(togglePause(_:)) {
            menuItem.title = store.paused ? "Resume Readings" : "Pause Readings"
        }
        if menuItem.action == #selector(setAppSortDirection(_:)) {
            menuItem.state = (menuItem.tag == 1) == store.appsAscending ? .on : .off
        }
        if menuItem.action == #selector(sortApps(_:)), let raw = menuItem.representedObject as? String {
            menuItem.state = store.appsSort.rawValue == raw ? .on : .off
        }
        if menuItem.action == #selector(showPage(_:)), let raw = menuItem.representedObject as? String, let page = Page(rawValue: raw) {
            // A Mac with no battery, or no readable graphics processor, has no such page to show.
            menuItem.isHidden = store.hasData && !store.isAvailable(page)
            menuItem.state = store.page == page && store.windowVisible ? .on : .off
        }
        return true
    }
}

extension AppDelegate: UNUserNotificationCenterDelegate {
    /// Alerts still show while Basalt is the app in front.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list]
    }

    /// Clicking an alert opens the window on what the alert is about.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let info = response.notification.request.content.userInfo
        let insight = info["insight"] as? String ?? ""
        let app = (info["app"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        await MainActor.run {
            store.open(alert: insight, app: app, animated: false)
            showMainWindow(nil)
        }
    }
}
