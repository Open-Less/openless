#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$ROOT/.build/tests"
xcrun swiftc -swift-version 6 -target "$(uname -m)-apple-macos14.0" -parse-as-library \
  "$ROOT/scripts/AudioPCM.swift" "$ROOT/scripts/ReferencePCMWorker.swift" "$ROOT/scripts/audio-smoke.swift" \
  -o "$ROOT/.build/tests/audio-smoke"
"$ROOT/.build/tests/audio-smoke"
