// swift-tools-version:6.0

import PackageDescription

let package = Package(
    name: "BiometricPlugin",
    platforms: [
        .iOS(.v13),
        .macOS(.v11),
    ],
    products: [
        .library(
            name: "BiometricPlugin",
            type: .static,
            targets: ["BiometricPlugin"]
        )
    ],
    dependencies: [],
    targets: [
        .target(
            name: "BiometricPlugin",
            path: "Sources",
            linkerSettings: [
                .linkedFramework("LocalAuthentication"),
                .linkedFramework("Foundation"),
            ]
        )
    ]
)
