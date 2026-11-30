import AppKit
import BasaltCore
import Observation
import ServiceManagement
import SwiftUI

enum MenuBarReading: String, CaseIterable, Identifiable {
    // The order of the menu bar and of the chips in Settings: the processors, then what
    // flows and what powers.
    case cpu, memory, gpu, temperature, network, power, battery
    var id: String { rawValue }
    var label: String {
        switch self {
        case .cpu: return "CPU"
        case .memory: return "Memory"
        case .gpu: return "GPU"
        case .network: return "Network"
        case .temperature: return "Temperature"
        case .battery: return "Battery"
        case .power: return "Power"
        }
    }
    var symbol: String {
        switch self {
        case .cpu: return "cpu"
        case .memory: return "memorychip"
        case .gpu: return Page.gpu.symbol
        case .network: return Page.network.symbol
        case .temperature: return Page.sensors.symbol
        // The battery's symbol follows its charge; see `BatteryGlyph`.
        case .battery: return "battery.100percent"
        // A meter, not a bolt: in the menu bar a bolt means "charging".
        case .power: return "powermeter"
        }
    }
}

/// Preferences, persisted in UserDefaults.
@MainActor
@Observable
final class Settings {
    @ObservationIgnored private let defaults = UserDefaults.standard

    var updateInterval: Double { didSet { defaults.set(updateInterval, forKey: "updateInterval") } }
    var fahrenheit: Bool { didSet { defaults.set(fahrenheit, forKey: "fahrenheit") } }
    var menuBarReadings: [MenuBarReading] {
        didSet { defaults.set(menuBarReadings.map(\.rawValue), forKey: "menuBarReadings") }
    }
    var menuBarGraph: Bool { didSet { defaults.set(menuBarGraph, forKey: "menuBarGraph") } }
    var notifications: Bool { didSet { defaults.set(notifications, forKey: "notifications") } }
    var hideDockIcon: Bool { didSet { defaults.set(hideDockIcon, forKey: "hideDockIcon") } }
    var openWindowAtLaunch: Bool { didSet { defaults.set(openWindowAtLaunch, forKey: "openWindowAtLaunch") } }
    var historyDays: Int { didSet { defaults.set(historyDays, forKey: "historyDays") } }
    var cpuAlertPercent: Double { didSet { defaults.set(cpuAlertPercent, forKey: "cpuAlertPercent") } }
    var hotAlertCelsius: Double { didSet { defaults.set(hotAlertCelsius, forKey: "hotAlertCelsius") } }

    init() {
        defaults.register(defaults: [
            "updateInterval": 2.0,
            "menuBarReadings": [MenuBarReading.cpu.rawValue, MenuBarReading.memory.rawValue],
            "menuBarGraph": true,
            "notifications": false,
            "hideDockIcon": true,
            "openWindowAtLaunch": true,
            "historyDays": 30,
            "cpuAlertPercent": 90.0,
            "hotAlertCelsius": 95.0,
        ])
        updateInterval = defaults.double(forKey: "updateInterval")
        fahrenheit = defaults.bool(forKey: "fahrenheit")
        menuBarReadings = (defaults.stringArray(forKey: "menuBarReadings") ?? []).compactMap(MenuBarReading.init)
        menuBarGraph = defaults.bool(forKey: "menuBarGraph")
        notifications = defaults.bool(forKey: "notifications")
        hideDockIcon = defaults.bool(forKey: "hideDockIcon")
        openWindowAtLaunch = defaults.bool(forKey: "openWindowAtLaunch")
        historyDays = defaults.integer(forKey: "historyDays")
        cpuAlertPercent = defaults.double(forKey: "cpuAlertPercent")
        hotAlertCelsius = defaults.double(forKey: "hotAlertCelsius")
    }

    func applyAppearance() {
        // Basalt is built from shades of black, whatever the system appearance.
        NSApp.appearance = NSAppearance(named: .darkAqua)
    }

    func toggle(_ reading: MenuBarReading) {
        if let index = menuBarReadings.firstIndex(of: reading) {
            menuBarReadings.remove(at: index)
        } else {
            // Keep a stable, predictable order in the menu bar.
            menuBarReadings = MenuBarReading.allCases.filter { menuBarReadings.contains($0) || $0 == reading }
        }
    }

    var thresholds: InsightThresholds {
        var thresholds = InsightThresholds()
        thresholds.appCPU = cpuAlertPercent
        thresholds.hotCelsius = hotAlertCelsius
        thresholds.fahrenheit = fahrenheit
        return thresholds
    }

    // MARK: Launch at login

    /// Turns the login item on or off. Returns what went wrong, in plain words, if macOS refuses.
    func setLaunchAtLogin(_ enabled: Bool) -> String? {
        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
        } catch {
            return "macOS didn't allow that. Move Basalt to the Applications folder and try again."
        }
        return nil
    }
}

/// What macOS says about Basalt as a login item, read fresh each time.
enum SMAppServiceStatus {
    /// On, as far as the person is concerned: registered, whether or not macOS still wants a nod.
    static var isEnabled: Bool { SMAppService.mainApp.status == .enabled || needsApproval }
    /// Registered, but waiting for the person to allow it in System Settings.
    static var needsApproval: Bool { SMAppService.mainApp.status == .requiresApproval }
    static func openSettings() { SMAppService.openSystemSettingsLoginItems() }
}
