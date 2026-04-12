// swift-tools-version:6.2

import PackageDescription

let package = Package(
    name: "NativePlugins",
    platforms: [
        .iOS("26.0"),
        .macOS("26.0"),
    ],
    products: [
        .library(
            name: "NativePlugins",
            type: .static,
            targets: ["NativePlugins"]
        ),
        .library(
            name: "BiometricPlugin",
            type: .static,
            targets: ["NativePlugins"]
        ),
        .library(
            name: "QRScannerPlugin",
            type: .static,
            targets: ["NativePlugins"]
        ),
        .library(
            name: "DeepLinkPlugin",
            type: .static,
            targets: ["NativePlugins"]
        ),
        .library(
            name: "SharePlugin",
            type: .static,
            targets: ["NativePlugins"]
        ),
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
                .linkedFramework("Metal"),
                .linkedFramework("MetalKit"),
                .linkedFramework("Vision"),
            ]
        )
    ]
)
