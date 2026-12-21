// swift-tools-version: 6.0
import PackageDescription

let package = Package(
  name: "LocalSpeech",
  platforms: [.iOS(.v16), .macOS(.v14)],
  products: [
    .library(name: "LocalSpeech", targets: ["LocalSpeech"]),
  ],
  targets: [
    .binaryTarget(name: "SherpaOnnxIOS", path: "Frameworks/sherpa-onnx.xcframework"),
    .binaryTarget(name: "OnnxruntimeIOS", path: "Frameworks/onnxruntime.xcframework"),
    .target(
      name: "LocalSpeech",
      dependencies: [
        .target(name: "SherpaOnnxIOS", condition: .when(platforms: [.iOS])),
        .target(name: "OnnxruntimeIOS", condition: .when(platforms: [.iOS])),
      ],
      linkerSettings: [.linkedLibrary("c++")]
    ),
    .testTarget(name: "LocalSpeechTests", dependencies: ["LocalSpeech"]),
  ]
)
