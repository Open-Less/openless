#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="$ROOT/.vendor/local-speech"
COREML="${OPENLESS_TEST_COREML_DIR:-$ROOT/Resources/SenseVoiceCoreML}"
FRAMEWORKS="$ROOT/Packages/LocalSpeech/Frameworks"
mkdir -p "$CACHE" "$FRAMEWORKS"

fetch() {
  local sha="$1" output="$2"
  shift 2
  if [ -f "$output" ] && echo "$sha  $output" | shasum -a 256 -c - >/dev/null 2>&1; then return; fi
  local url attempt
  for url in "$@"; do
    for attempt in 1 2 3 4; do
      rm -f "$output.download"
      if curl --http1.1 -fL --connect-timeout 20 \
        --max-time 240 --speed-limit 1024 --speed-time 30 "$url" -o "$output.download"; then
        if echo "$sha  $output.download" | shasum -a 256 -c - >/dev/null 2>&1; then
          mv "$output.download" "$output"
          return
        fi
      fi
      rm -f "$output.download"
      sleep 2
    done
  done
  echo "Failed to fetch $output (sha256=$sha)" >&2
  return 1
}

if [ "${1:-}" = "--with-test-model" ]; then
  # Compile the same manifest as the app so changing model revisions or
  # checksums cannot leave a stale second set of fixtures in this script.
  builder="$(mktemp -d -t openless-speech-manifest)"
  trap 'rm -rf "$builder"' EXIT
  cat >"$builder/main.swift" <<'SWIFT'
import Foundation

let model = SenseVoiceModelFormat(rawValue: CommandLine.arguments[1])!
for file in model.files {
  print(file.sha256, file.expectedBytes, file.relativePath,
        model.huggingFaceRepo + "/resolve/" + model.gitRef + "/" + file.relativePath)
}
SWIFT
  swiftc -swift-version 6 "$builder/main.swift" \
    "$ROOT/Packages/LocalSpeech/Sources/LocalSpeech/SenseVoiceModelManifest.swift" \
    -o "$builder/manifest"

  fetch_model() {
    local format="$1" folder="$2" sha bytes path source
    "$builder/manifest" "$format" >"$builder/entries"
    test -s "$builder/entries"
    while read -r sha bytes path source; do
      mkdir -p "$(dirname "$folder/$path")"
      fetch "$sha" "$folder/$path" \
        "${HF_ENDPOINT:-https://huggingface.co}/$source?download=true" \
        "https://hf-mirror.com/$source?download=true"
      [[ $(wc -c <"$folder/$path") -eq $bytes ]]
    done <"$builder/entries"
  }
  if [[ "${OPENLESS_TEST_ONNX_DIR:-}" != "" ]]; then
    fetch_model onnxINT8 "$OPENLESS_TEST_ONNX_DIR"
  fi
  fetch_model coreMLANE "$COREML"
  echo 'SenseVoice Small CoreML test fixture verified.'
fi

if [ ! -s "$FRAMEWORKS/sherpa-onnx.xcframework/Info.plist" ]; then
  fetch 6b8e769cb153343270fdccbe92e3b3db0d1c421d67fa0989ab01fdf5b2fcf2de "$CACHE/sherpa.zip" \
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/xcframework/sherpa-onnx-v1.13.8-ios-static.xcframework.zip"
  unzip -oq "$CACHE/sherpa.zip" -d "$FRAMEWORKS"
  rm -f "$CACHE/sherpa.zip"
fi

if [ ! -s "$FRAMEWORKS/onnxruntime.xcframework/Info.plist" ]; then
  fetch 2c2299acbb461d26d4bac4bc85985d40e7c7177ed6072703ae0846d88b0b4599 "$CACHE/onnxruntime.zip" \
    "https://github.com/csukuangfj/onnxruntime-libs/releases/download/v1.28.2/onnxruntime-ios-static-xcframework-1.28.2.xcframework.zip"
  unzip -oq "$CACHE/onnxruntime.zip" -d "$FRAMEWORKS"
  rm -f "$CACHE/onnxruntime.zip"
fi

echo 'LocalSpeech iOS xcframeworks ready.'
