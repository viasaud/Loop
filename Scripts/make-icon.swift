// Builds Basalt's app icon: a tall bar lit in white standing over a low one. It is an L, and it
// is the simplest chart there is: one reading that stands out above the level.
//
// It writes the layered icon document (Resources/AppIcon.icon), then compiles it with Xcode's
// `actool` into Resources/Assets.car (the icon macOS 26 and later draw, in every appearance:
// default, dark, tinted and clear) and Resources/AppIcon.icns (for anything older).
//
// Usage: swift Scripts/make-icon.swift      (needs Xcode 26 or later for actool)
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("make-icon: \(message)\n".utf8))
    exit(1)
}

// Paths are worked out from this file, so the script runs correctly from any directory.
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let resources = root.appendingPathComponent("Resources")
let document = resources.appendingPathComponent("AppIcon.icon")
let assets = document.appendingPathComponent("Assets")

// Geometry, on the 1024-point icon canvas: a tall stem and a foot, which together are an L.
let thickness = 160.0, height = 560.0, width = 520.0, gap = 32.0
// An L is heavy at its lower left, so its box is set a little right of and above the centre
// for the mark to look centred.
let left = (1024 - width) / 2 + 24
let top = (1024 - height) / 2 - 20

func number(_ value: Double) -> String { String(format: "%g", value) }

func rect(x: Double, y: Double, width: Double, height: Double, fill: String) -> String {
    "<rect x=\"\(number(x))\" y=\"\(number(y))\" width=\"\(number(width))\" height=\"\(number(height))\" rx=\"\(number(thickness / 2))\" fill=\"\(fill)\"/>"
}

let header = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1024\" height=\"1024\" viewBox=\"0 0 1024 1024\">"
// The stem is lit in white: the basalt, the reading that stands out. The foot is the level it
// stands above. Their order comes from brightness, not hue, so the mark holds at 16 points and
// in the tinted and clear appearances.
let mark = header
    + rect(x: left, y: top, width: thickness, height: height, fill: "#ffffff")
    + rect(x: left + thickness + gap, y: top + height - thickness, width: width - thickness - gap, height: thickness, fill: "#6ea8ff")
    + "</svg>\n"

let icon: [String: Any] = [
    // Shades of black, lit slightly from above.
    "fill": ["linear-gradient": ["srgb:0.20,0.20,0.20,1.0", "srgb:0.06,0.06,0.06,1.0"]],
    "groups": [
        [
            "name": "Mark",
            "layers": [["image-name": "mark.svg", "name": "mark", "glass": false] as [String: Any]],
            "shadow": ["kind": "neutral", "opacity": 0.3] as [String: Any],
            "translucency": ["enabled": false, "value": 0.5] as [String: Any],
        ] as [String: Any],
    ],
    "supported-platforms": ["squares": ["macOS"]],
]

do {
    try? FileManager.default.removeItem(at: document)
    try FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)
    try mark.write(to: assets.appendingPathComponent("mark.svg"), atomically: true, encoding: .utf8)
    let json = try JSONSerialization.data(withJSONObject: icon, options: [.prettyPrinted, .sortedKeys])
    try json.write(to: document.appendingPathComponent("icon.json"))
} catch {
    fail("could not write \(document.path): \(error.localizedDescription)")
}

let output = FileManager.default.temporaryDirectory.appendingPathComponent("basalt-icon-\(UUID().uuidString)")
defer { try? FileManager.default.removeItem(at: output) }
do {
    try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
} catch {
    fail("could not create \(output.path): \(error.localizedDescription)")
}

let task = Process()
task.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
task.arguments = [
    "actool", document.path, "--compile", output.path, "--app-icon", "AppIcon", "--platform", "macosx",
    "--minimum-deployment-target", "26.0", "--output-partial-info-plist", output.appendingPathComponent("partial.plist").path,
]
task.standardOutput = FileHandle.nullDevice
do {
    try task.run()
} catch {
    fail("could not run actool (is Xcode installed?): \(error.localizedDescription)")
}
task.waitUntilExit()
guard task.terminationStatus == 0 else { fail("actool failed with status \(task.terminationStatus)") }

for name in ["Assets.car", "AppIcon.icns"] {
    let source = output.appendingPathComponent(name), target = resources.appendingPathComponent(name)
    do {
        try? FileManager.default.removeItem(at: target)
        try FileManager.default.copyItem(at: source, to: target)
    } catch {
        fail("actool did not produce \(name): \(error.localizedDescription)")
    }
}
print("Wrote Resources/AppIcon.icon, Resources/Assets.car and Resources/AppIcon.icns")
