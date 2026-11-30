import Foundation
import Testing
@testable import BasaltCore

@Suite struct CommandLineTests {
    @Test func commandsAndTheirOptions() throws {
        #expect(try CLI.parse(["status"]) == .status(json: false))
        #expect(try CLI.parse(["status", "--json"]) == .status(json: true))
        #expect(try CLI.parse(["top"]) == .top(key: .cpu, count: 10, json: false))
        #expect(try CLI.parse(["top", "memory", "5", "--json"]) == .top(key: .memory, count: 5, json: true))
        #expect(try CLI.parse(["top", "3", "power"]) == .top(key: .power, count: 3, json: false))
        #expect(try CLI.parse(["ports", "--json"]) == .ports(json: true))
        #expect(try CLI.parse(["sensors"]) == .sensors(json: false))
        #expect(try CLI.parse(["agents"]) == .agents(json: false))
        #expect(try CLI.parse(["help"]) == .help)
        #expect(try CLI.parse(["-h"]) == .help)
        #expect(try CLI.parse(["--version"]) == .version)
    }

    @Test func anythingThatIsNotACommandOpensTheAppOrIsRefused() throws {
        // No arguments, or only options, open the app.
        #expect(try CLI.parse([]) == nil)
        #expect(try CLI.parse(["--hidden"]) == nil)
        #expect(try CLI.parse(["--tab", "cpu"]) == nil)
        #expect(try CLI.parse(["-NSDocumentRevisionsDebugMode", "YES"]) == nil)
        // A mistyped command is an error, never a reason to open a window.
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["stauts"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["status", "--jsn"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["top", "bogus"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["top", "0"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["top", "5", "6"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["ports", "cpu"]) }
        #expect(CLI.run(["--hidden"]) == nil)
        // An option the app does not have is refused too, never taken as "open the app".
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["--json"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["-v"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["--tab"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["--tab", "nowhere"]) }
        #expect(throws: CLI.UsageError.self) { try CLI.parse(["help", "top"]) }
        #expect(try CLI.parse(["--hidden", "--tab", "cpu", "-AppleLanguages", "(en)"]) == nil)
    }

    @Test func numbersAreWrittenWithoutFloatingPointNoise() throws {
        let object: [String: Any] = [
            "a": CLI.number(33.758000000000003, places: 1),
            "b": CLI.number(0.40600000000000003, places: 2),
            "c": CLI.number(.nan, places: 1),
        ]
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        #expect(String(decoding: data, as: UTF8.self) == #"{"a":33.8,"b":0.41,"c":null}"#)
    }

    @Test func statusIsValidJSONWithUnitsInItsKeys() throws {
        var snapshot = Snapshot()
        snapshot.cpu.user = 0.2
        snapshot.cpu.system = 0.155
        snapshot.memory.total = 16 << 30
        snapshot.battery.present = true
        snapshot.battery.percent = 80
        snapshot.battery.voltage = 12
        snapshot.battery.amperage = -1.5
        snapshot.sensors.temperatures = [TemperatureReading(name: "Chip die 1", rawName: "PMU tdie1", group: .cpu, celsius: 33.758)]
        let status = CLI.statusJSON(snapshot, system: SystemInfo())
        #expect(JSONSerialization.isValidJSONObject(status))
        let data = try JSONSerialization.data(withJSONObject: status, options: [.sortedKeys])
        let text = String(decoding: data, as: UTF8.self)
        #expect(text.contains(#""userPercent":20"#))
        #expect(text.contains(#""systemPercent":15.5"#))
        #expect(text.contains(#""hottestCelsius":33.8"#))
        // Negative while the battery drains, and said so in the help.
        #expect(text.contains(#""flowWatts":-18"#))
        // What the Mac does not report is null, never an empty string or a missing key.
        #expect(text.contains(#""powerWatts":null"#))
        #expect(text.contains(#""interface":null"#))
        #expect(text.contains(#""cycles":null"#))
        #expect(CLI.help.contains("flowWatts"))
        #expect(CLI.help.contains("cpuPercentOfCore"))
    }

    @Test func topRanksAppsAndBreaksTiesByName() {
        var snapshot = Snapshot()
        snapshot.processes.apps = ProcessSampler.group([
            process(pid: 1001, name: "Beta", path: "/Applications/Beta.app/Contents/MacOS/Beta", cpu: 5, memory: 10),
            process(pid: 1002, name: "Alpha", path: "/Applications/Alpha.app/Contents/MacOS/Alpha", cpu: 5, memory: 30),
            process(pid: 1003, name: "Gamma", path: "/Applications/Gamma.app/Contents/MacOS/Gamma", cpu: 9, memory: 20),
        ])
        #expect(CLI.sorted(snapshot, by: .cpu).map(\.name) == ["Gamma", "Alpha", "Beta"])
        #expect(CLI.sorted(snapshot, by: .memory).map(\.name) == ["Alpha", "Gamma", "Beta"])
        let top = CLI.topJSON(snapshot, key: .cpu, count: 2)
        #expect(top.count == 2)
        #expect(top.first?["name"] as? String == "Gamma")
        #expect(JSONSerialization.isValidJSONObject(top))
    }

    @Test func tableColumnsEndInAnEllipsisNotMidWord() {
        #expect(CLI.column("short", 10) == "short     ")
        #expect(CLI.column("2026-11-29-create-a-mac-app-in-dd1212b1", 30) == "2026-11-29-create-a-mac-app…  ")
        #expect(CLI.column("exactly8", 10) == "exactly8  ")
        #expect(CLI.fanText(FanReading(id: 0, rpm: 0, minRPM: 2317, maxRPM: 7826)) == "Off (runs at 2,317–7,826 rpm when needed)")
        #expect(CLI.fanText(FanReading(id: 0, rpm: 3120, minRPM: 2317, maxRPM: 7826)) == "3,120 rpm (range 2,317–7,826 rpm)")
    }

    @Test func linksSayWhatToOpen() throws {
        #expect(BasaltLink.parse(try #require(URL(string: "basalt://popover"))) == .popover)
        #expect(BasaltLink.parse(try #require(URL(string: "basalt://open"))) == .open(page: nil, filter: nil, selectTop: false))
        #expect(BasaltLink.parse(try #require(URL(string: "basalt://open?tab=cpu&filter=chrome&select=top"))) == .open(page: .cpu, filter: "chrome", selectTop: true))
        // A page that does not exist is ignored; the window still opens.
        #expect(BasaltLink.parse(try #require(URL(string: "basalt://open?tab=nowhere"))) == .open(page: nil, filter: nil, selectTop: false))
        // Anything else is not a Basalt link.
        #expect(BasaltLink.parse(try #require(URL(string: "basalt://delete"))) == nil)
        #expect(BasaltLink.parse(try #require(URL(string: "https://open"))) == nil)
        // Every page can be named on the command line.
        #expect(CLI.pages == PageID.allCases.map(\.rawValue))
        #expect(try CLI.parse(["--tab", "history"]) == nil)
    }

    @Test func helpIsOfferedAfterAnyCommand() throws {
        #expect(try CLI.parse(["top", "-h"]) == .help)
        #expect(try CLI.parse(["status", "--help"]) == .help)
        #expect(CLI.help.contains("70"))
    }
}

@Suite struct RepeatedArgumentTests {
    @Test func aSecondOrderingIsNamed() {
        #expect(throws: CLI.UsageError(message: "'basalt top' sorts by one thing; both 'cpu' and 'memory' were given.")) {
            try CLI.parse(["top", "cpu", "memory"])
        }
    }

    @Test func aSecondCountIsNamed() {
        #expect(throws: CLI.UsageError(message: "'basalt top' takes one number of apps; both 5 and 8 were given.")) {
            try CLI.parse(["top", "5", "8"])
        }
    }
}
