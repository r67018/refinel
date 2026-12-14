// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "FixirDevKit",
    platforms: [
        .macOS(.v14),
        .iOS(.v17)
    ],
    products: [
        .library(
            name: "FixirDevKit",
            targets: ["FixirDevKit"]
        ),
        .executable(
            name: "CounterDevApp",
            targets: ["CounterDevApp"]
        )
    ],
    targets: [
        .target(
            name: "FixirDevKit",
            path: "Sources/FixirDevKit"
        ),
        .executableTarget(
            name: "CounterDevApp",
            dependencies: ["FixirDevKit"],
            path: "Sources/CounterDevApp"
        ),
        .testTarget(
            name: "FixirDevKitTests",
            dependencies: ["FixirDevKit"],
            path: "Tests/FixirDevKitTests"
        )
    ]
)
