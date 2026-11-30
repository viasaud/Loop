// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "Basalt",
    platforms: [.macOS(.v26)],
    targets: [
        .target(
            name: "BasaltCore",
            path: "Sources/BasaltCore",
            linkerSettings: [.linkedFramework("IOKit"), .linkedFramework("Security"), .linkedFramework("SystemConfiguration")]
        ),
        .executableTarget(
            name: "Basalt",
            dependencies: ["BasaltCore"],
            path: "Sources/Basalt"
        ),
        .testTarget(
            name: "BasaltCoreTests",
            dependencies: ["BasaltCore"],
            path: "Tests/BasaltCoreTests"
        ),
    ]
)
