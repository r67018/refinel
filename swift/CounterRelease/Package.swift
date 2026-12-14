// swift-tools-version: 6.0

import PackageDescription

let package = Package(
    name: "CounterRelease",
    platforms: [
        .macOS(.v14),
        .iOS(.v17),
    ],
    products: [
        .executable(name: "CounterApp", targets: ["CounterApp"]),
    ],
    targets: [
        .executableTarget(
            name: "CounterApp",
            path: "Sources/CounterApp"
        ),
    ]
)
