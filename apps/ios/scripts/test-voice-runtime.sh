#!/bin/bash
# Exercise the production voice pipeline and its test adapters without a
# simulator. Link the original sources, leaving UIKit and the FFI entry out.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
# SwiftPM checks local binary targets even when running only the macOS tests.
bash "$root/scripts/bootstrap-local-speech.sh"
work="$(mktemp -d -t openless-voice)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/Sources/OpenLess" "$work/Tests/OpenLessTests"
ln -s "$root/Packages" "$work/Packages"
for file in App/Adapters/{MailboxApplicationAdapter,SharedStagedAudioAdapter}.swift Keyboard/Application/KeyboardVoiceCoordinator.swift App/Application/{AccountSyncUseCase,ApplicationPorts,VoiceSessionUseCase,StagedAudioRecovery,CoreHostEventDispatcher}.swift App/Domain/*.swift App/Speech/*.swift App/{AccountSettingsDTO,DeveloperSettings}.swift; do
  ln -s "$root/$file" "$work/Sources/OpenLess/"
done
for file in AppTests/{AccountSyncTests,MockApplicationPorts,NativeSpeechAndEventDispatchTests,VoiceSessionUseCaseTests}.swift \
  Packages/OpenLessShared/Tests/OpenLessSharedTests/MemoryDefaults.swift; do
  ln -s "$root/$file" "$work/Tests/OpenLessTests/"
done
cat > "$work/Package.swift" <<'SWIFT'
// swift-tools-version: 6.2
import PackageDescription

let package = Package(
  name: "OpenLessVoiceTests",
  platforms: [.macOS(.v26)],
  dependencies: [
    .package(path: "Packages/OpenLessShared"),
    .package(path: "Packages/LocalSpeech"),
  ],
  targets: [
    .target(
      name: "OpenLess",
      dependencies: ["OpenLessShared", "LocalSpeech"],
      swiftSettings: [
        .defaultIsolation(MainActor.self),
        .enableUpcomingFeature("NonisolatedNonsendingByDefault"),
      ]
    ),
    .testTarget(
      name: "OpenLessTests",
      dependencies: ["OpenLess", "OpenLessShared", "LocalSpeech"],
      swiftSettings: [.defaultIsolation(MainActor.self)]
    ),
  ]
)
SWIFT
swift test --package-path "$work" "$@"
