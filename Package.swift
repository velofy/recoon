// swift-tools-version: 6.0
import PackageDescription

// The engine is a static library built from core/ by scripts/build-app.sh.
let engine: [LinkerSetting] = [.unsafeFlags(["-Lcore/target/release", "-lrecoon_core"])]

let package = Package(
    name: "Recoon",
    platforms: [.macOS(.v15)],
    targets: [
        .target(name: "CRecoon"),
        .target(name: "RecoonKit", dependencies: ["CRecoon"], linkerSettings: engine),
        .executableTarget(name: "Recoon", dependencies: ["RecoonKit"]),
        .executableTarget(name: "recoon-probe", dependencies: ["RecoonKit"]),
    ],
    swiftLanguageModes: [.v5]
)
