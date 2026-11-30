// Builds Velm's app icon: a spark, two white zigzag strokes and two grey rays turning round a
// centre, on a pure black tile.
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

let header = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1024\" height=\"1024\" viewBox=\"0 0 1024 1024\">"

// The spark, on the 1024-point icon canvas. Each zigzag is an arm, a fold back and a second arm;
// the second zigzag is the first turned half way round the centre.
let zigzags = [
    "M 224 512 L 422 512 L 314 317 L 512 416 L 512 227",
    "M 800 512 L 602 512 L 710 707 L 512 608 L 512 797",
]
// The two loose rays are drawn in grey, the way the app sets a secondary figure beside the main one.
let rays = ["M 578 446 L 710 314", "M 446 578 L 314 710"]
let mark = header
    + "<g fill=\"none\" stroke-width=\"38\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
    + rays.map { "<path d=\"\($0)\" stroke=\"#8a8a8a\"/>" }.joined()
    + zigzags.map { "<path d=\"\($0)\" stroke=\"#ffffff\"/>" }.joined()
    + "</g></svg>\n"

let icon: [String: Any] = [
    // Pure black, with no gradient and no glow.
    "fill": ["linear-gradient": ["srgb:0,0,0,1.0", "srgb:0,0,0,1.0"]],
    "groups": [
        [
            "name": "Mark",
            "layers": [["image-name": "mark.svg", "name": "mark", "glass": false] as [String: Any]],
            "shadow": ["kind": "none", "opacity": 0] as [String: Any],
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

let output = FileManager.default.temporaryDirectory.appendingPathComponent("velm-icon-\(UUID().uuidString)")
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
