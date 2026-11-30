// Builds Velm's app icon: a white spark, two zigzag strokes and two rays turning round a centre
// and set at 45 degrees, on a pure black tile.
//
// It writes the layered icon document (Resources/AppIcon.icon) and compiles it with Xcode's
// `actool` into Resources/Assets.car (the icon macOS 26 and later draw, in every appearance:
// default, dark, tinted and clear). It also draws Resources/AppIcon.icns itself, up to 1024
// pixels, for anything that still reads one.
//
// Usage: swift Scripts/make-icon.swift      (needs Xcode 26 or later for actool)
import AppKit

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
let strokeWidth = 56.0
let zigzags = [
    "M 212 512 L 392 512 L 302 302 L 512 392 L 512 212",
    "M 812 512 L 632 512 L 722 722 L 512 632 L 512 812",
]
// The two loose rays start well clear of the centre, so the heavy strokes keep air between them.
let rays = ["M 618 406 L 724 300", "M 406 618 L 300 724"]
let mark = header
    + "<g transform=\"rotate(45 512 512)\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"\(Int(strokeWidth))\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
    + rays.map { "<path d=\"\($0)\"/>" }.joined()
    + zigzags.map { "<path d=\"\($0)\"/>" }.joined()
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

for name in ["Assets.car"] {
    let source = output.appendingPathComponent(name), target = resources.appendingPathComponent(name)
    do {
        try? FileManager.default.removeItem(at: target)
        try FileManager.default.copyItem(at: source, to: target)
    } catch {
        fail("actool did not produce \(name): \(error.localizedDescription)")
    }
}

// The .icns that actool writes stops at 256 pixels, so it is drawn here instead, at every size up
// to 1024: the same strokes on the same black tile, in the standard macOS icon shape (an 824-point
// rounded square centred on the 1024-point canvas).
func points(_ path: String) -> [CGPoint] {
    let numbers = path.split(whereSeparator: { !"0123456789.".contains($0) }).compactMap { Double($0) }
    return stride(from: 0, to: numbers.count - 1, by: 2).map { CGPoint(x: numbers[$0], y: numbers[$0 + 1]) }
}

func png(side: Int) -> Data? {
    guard let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
        let context = NSGraphicsContext(bitmapImageRep: bitmap)?.cgContext else { return nil }
    let scale = Double(side) / 1024
    // Flipped, so the coordinates match the SVG's: y grows downwards.
    context.translateBy(x: 0, y: Double(side))
    context.scaleBy(x: scale, y: -scale)
    context.setFillColor(CGColor(gray: 0, alpha: 1))
    context.addPath(CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 186, cornerHeight: 186, transform: nil))
    context.fillPath()
    // The mark is drawn for the full canvas; here it is fitted to the tile and turned 45 degrees.
    context.translateBy(x: 512, y: 512)
    context.scaleBy(x: 824.0 / 1024, y: 824.0 / 1024)
    context.rotate(by: .pi / 4)
    context.translateBy(x: -512, y: -512)
    context.setStrokeColor(CGColor(gray: 1, alpha: 1))
    context.setLineWidth(strokeWidth)
    context.setLineCap(.round)
    context.setLineJoin(.round)
    for path in zigzags + rays {
        context.addLines(between: points(path))
        context.strokePath()
    }
    return bitmap.representation(using: .png, properties: [:])
}

let iconset = output.appendingPathComponent("AppIcon.iconset")
do {
    try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)
    for (name, side) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128),
                         ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
        guard let data = png(side: side) else { fail("could not draw the \(side)-pixel icon") }
        try data.write(to: iconset.appendingPathComponent("icon_\(name).png"))
    }
} catch {
    fail("could not write the icon set: \(error.localizedDescription)")
}
let iconutil = Process()
iconutil.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
iconutil.arguments = ["-c", "icns", iconset.path, "-o", resources.appendingPathComponent("AppIcon.icns").path]
do { try iconutil.run() } catch { fail("could not run iconutil: \(error.localizedDescription)") }
iconutil.waitUntilExit()
guard iconutil.terminationStatus == 0 else { fail("iconutil failed with status \(iconutil.terminationStatus)") }

print("Wrote Resources/AppIcon.icon, Resources/Assets.car and Resources/AppIcon.icns")
