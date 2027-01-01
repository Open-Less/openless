#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
python3 "$ROOT/scripts/check-audio-ownership.py"
mkdir -p "$ROOT/.build/tests"
xcrun swiftc -swift-version 6 -target "$(uname -m)-apple-macos14.0" -parse-as-library \
  "$ROOT/App/Speech/AudioPCM.swift" "$ROOT/scripts/ReferencePCMWorker.swift" "$ROOT/scripts/audio-smoke.swift" \
  -o "$ROOT/.build/tests/audio-smoke"
"$ROOT/.build/tests/audio-smoke"

HISTORY_AUDIO_DIR="$(mktemp -d "${TMPDIR:-/tmp}/openless-history-audio-smoke.XXXXXX")"
trap 'rm -rf "$HISTORY_AUDIO_DIR"' EXIT
HISTORY_AUDIO_TARGET="$(uname -m)-apple-macos14.0"
xcrun swiftc -swift-version 6 -warnings-as-errors -strict-concurrency=complete \
  -target "$HISTORY_AUDIO_TARGET" -parse-as-library \
  -emit-module -emit-library -module-name OpenLessShared \
  -emit-module-path "$HISTORY_AUDIO_DIR/OpenLessShared.swiftmodule" \
  -o "$HISTORY_AUDIO_DIR/libOpenLessShared.dylib" \
  -Xlinker -install_name -Xlinker "@rpath/libOpenLessShared.dylib" \
  "$ROOT/Packages/OpenLessShared/Sources/OpenLessShared/AudioSessionCoordinator.swift"
xcrun swiftc -swift-version 6 -warnings-as-errors -strict-concurrency=complete \
  -default-isolation MainActor \
  -target "$HISTORY_AUDIO_TARGET" -parse-as-library \
  -I "$HISTORY_AUDIO_DIR" -L "$HISTORY_AUDIO_DIR" -lOpenLessShared \
  -Xlinker -rpath -Xlinker "$HISTORY_AUDIO_DIR" \
  "$ROOT/App/HistoryAudioPlayer.swift" "$ROOT/scripts/history-audio-smoke.swift" \
  -o "$HISTORY_AUDIO_DIR/history-audio-smoke"
"$HISTORY_AUDIO_DIR/history-audio-smoke"
