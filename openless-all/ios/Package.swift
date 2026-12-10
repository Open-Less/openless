// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "OpenLessIOS",
    platforms: [.iOS("26.0")],
    products: [
        .library(name: "OpenLessAppUI", targets: ["OpenLessAppUI"]),
        .library(name: "OpenLessKeyboardUI", targets: ["OpenLessKeyboardUI"]),
        .library(name: "OpenLessAdapters", targets: ["OpenLessAdapters"]),
    ],
    dependencies: [.package(path: "Packages/OpenLessShared")],
    targets: [
        .target(name: "OpenLessDomain"),
        .target(name: "OpenLessApplication", dependencies: ["OpenLessDomain"]),
        .target(name: "OpenLessAdapters", dependencies: ["OpenLessDomain", "OpenLessApplication", .product(name: "OpenLessShared", package: "OpenLessShared")]),
        .target(name: "OpenLessKeyboardUI", dependencies: ["OpenLessDomain", "OpenLessApplication"]),
        .target(name: "OpenLessAppUI", dependencies: ["OpenLessDomain", "OpenLessApplication", "OpenLessKeyboardUI"],
                resources: [.process("Resources")]),
    ]
)
