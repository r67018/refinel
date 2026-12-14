// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "RefinelDevKit",
    platforms: [
        .macOS(.v14),
        .iOS(.v17)
    ],
    products: [
        .library(
            name: "RefinelDevKit",
            targets: ["RefinelDevKit"]
        ),
        .executable(
            name: "CounterDevApp",
            targets: ["CounterDevApp"]
        )
    ],
    targets: [
        .target(
            name: "RefinelDevKit",
            path: "Sources/RefinelDevKit"
        ),
        .executableTarget(
            name: "CounterDevApp",
            dependencies: ["RefinelDevKit"],
            path: "Sources/CounterDevApp"
        ),
        .testTarget(
            name: "RefinelDevKitTests",
            dependencies: ["RefinelDevKit"],
            path: "Tests/RefinelDevKitTests"
        )
    ]
)
