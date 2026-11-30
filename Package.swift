// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "Lumen",
    platforms: [.macOS(.v26)],
    targets: [
        .target(
            name: "LumenCore",
            path: "Sources/LumenCore",
            linkerSettings: [.linkedFramework("IOKit"), .linkedFramework("Security"), .linkedFramework("SystemConfiguration")]
        ),
        .executableTarget(
            name: "Lumen",
            dependencies: ["LumenCore"],
            path: "Sources/Lumen"
        ),
        .testTarget(
            name: "LumenCoreTests",
            dependencies: ["LumenCore"],
            path: "Tests/LumenCoreTests"
        ),
    ]
)
