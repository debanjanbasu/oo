// swift-tools-version:6.0

import PackageDescription

let package = Package(
    name: "NativePlugins",
    platforms: [
        .iOS(.v13),
        .macOS(.v11),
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
