// Builds Velm's app icon: one large, soft letter V, bigger than the tile and cropped by it, in
// pale grey on black. The left stroke is heavy and the right one light, the way a pen draws a V.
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

// The V, on the 1024-point icon canvas. It runs past the top and right edges on purpose and is
// cropped there.
// Outer edge of the heavy stroke, round the foot, up the light stroke, then back down and up
// around the counter, which ends in a soft round bottom instead of a point.
let letter = """
M -40 -80 \
C -20 240 150 560 300 760 \
C 370 852 440 935 500 985 \
C 548 1024 606 1018 640 968 \
C 740 820 800 600 868 410 \
C 920 265 990 150 1100 70 \
L 1100 -80 L 790 -80 \
C 800 180 730 430 668 610 \
C 646 676 566 684 532 622 \
C 440 455 345 200 350 -80 Z
"""
// The letter stops short of the tile's edge, leaving a black rim all the way round.
let rim = "<clipPath id=\"rim\"><rect x=\"52\" y=\"52\" width=\"920\" height=\"920\" rx=\"196\"/></clipPath>"

let header = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1024\" height=\"1024\" viewBox=\"0 0 1024 1024\">"
// Monochrome: the letter goes from white at the top to a pale grey at the foot, so it looks lit
// from above like the tile it sits on.
let mark = header
    + "<defs><linearGradient id=\"g\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">"
    + "<stop offset=\"0\" stop-color=\"#ffffff\"/><stop offset=\"1\" stop-color=\"#b9b9b9\"/></linearGradient>\(rim)</defs>"
    + "<path d=\"\(letter)\" fill=\"url(#g)\" clip-path=\"url(#rim)\"/>"
    + "</svg>\n"

let icon: [String: Any] = [
    // Shades of black, lit slightly from above.
    "fill": ["linear-gradient": ["srgb:0.16,0.16,0.16,1.0", "srgb:0.02,0.02,0.02,1.0"]],
    "groups": [
        [
            "name": "Mark",
            "layers": [["image-name": "mark.svg", "name": "mark", "glass": true] as [String: Any]],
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
