// swift-tools-version:6.2

import PackageDescription

let package = Package(
    name: "NativePlugins",
    platforms: [
        .iOS(.v18),
        .macOS(.v15),
    ],
    products: [
        .library(
            name: "NativePlugins",
            type: .static,
            targets: ["NativePlugins"]
        )
    ],
    dependencies: [],
    targets: [
        .target(
            name: "NativePlugins",
            path: "Sources",
            linkerSettings: [
                .linkedFramework("LocalAuthentication"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("Foundation"),
            ]
        )
    ]
)
