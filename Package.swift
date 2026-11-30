// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "Velm",
    platforms: [.macOS(.v26)],
    targets: [
        .target(
            name: "VelmCore",
            path: "Sources/VelmCore",
            linkerSettings: [.linkedFramework("IOKit"), .linkedFramework("Security"), .linkedFramework("SystemConfiguration")]
        ),
        .executableTarget(
            name: "Velm",
            dependencies: ["VelmCore"],
            path: "Sources/Velm"
        ),
        .testTarget(
            name: "VelmCoreTests",
            dependencies: ["VelmCore"],
            path: "Tests/VelmCoreTests"
        ),
    ]
)
