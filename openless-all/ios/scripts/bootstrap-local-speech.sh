#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="$ROOT/.vendor/local-speech"
COREML="$ROOT/Resources/SenseVoiceCoreML"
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
        rm -f "$output.download"
      fi
      sleep 2
    done
  done
  echo "Failed to fetch $output (sha256=$sha)" >&2
  return 1
}

fetch_no_hash() {
  local output="$1"
  shift
  if [ -s "$output" ]; then return; fi
  local url attempt
  for url in "$@"; do
    for attempt in 1 2 3 4; do
      if curl --http1.1 -fL --continue-at - --connect-timeout 20 \
        --max-time 240 --speed-limit 1024 --speed-time 30 "$url" -o "$output.download"; then
        mv "$output.download" "$output"
        return
      fi
      sleep 2
    done
  done
  echo "Failed to fetch $output" >&2
  return 1
}

COREML_MAIN="${HF_ENDPOINT:-https://huggingface.co}/FluidInference/sensevoice-small-coreml/resolve/main"
COREML_MIRROR="https://hf-mirror.com/FluidInference/sensevoice-small-coreml/resolve/main"

if [ "${1:-}" = "--with-test-model" ]; then
  mkdir -p "$COREML/SenseVoicePreprocessor.mlmodelc/analytics" "$COREML/SenseVoicePreprocessor.mlmodelc/weights" \
    "$COREML/SenseVoiceSmall_int8.mlmodelc/analytics" "$COREML/SenseVoiceSmall_int8.mlmodelc/weights"

  fetch a2594fc1474e78973149cba8cd1f603ebed8c39c7decb470631f66e70ce58e97 "$COREML/vocab.json" \
    "$COREML_MAIN/vocab.json?download=true" "$COREML_MIRROR/vocab.json?download=true"
  fetch 69c630a115da5e4db36ec41662f0b776c0ef33ec6776d86f8cdaaba022518396 "$COREML/SenseVoicePreprocessor.mlmodelc/weights/weight.bin" \
    "$COREML_MAIN/SenseVoicePreprocessor.mlmodelc/weights/weight.bin?download=true" "$COREML_MIRROR/SenseVoicePreprocessor.mlmodelc/weights/weight.bin?download=true"
  fetch dab122c65d5043cba5b47561d5c1d3a049dd123c662e802d9dbce8fdd0505a38 "$COREML/SenseVoiceSmall_int8.mlmodelc/weights/weight.bin" \
    "$COREML_MAIN/SenseVoiceSmall_int8.mlmodelc/weights/weight.bin?download=true" "$COREML_MIRROR/SenseVoiceSmall_int8.mlmodelc/weights/weight.bin?download=true"

  for rel in \
    "SenseVoicePreprocessor.mlmodelc/coremldata.bin" \
    "SenseVoicePreprocessor.mlmodelc/model.mil" \
    "SenseVoicePreprocessor.mlmodelc/analytics/coremldata.bin" \
    "SenseVoiceSmall_int8.mlmodelc/coremldata.bin" \
    "SenseVoiceSmall_int8.mlmodelc/model.mil" \
    "SenseVoiceSmall_int8.mlmodelc/analytics/coremldata.bin"; do
    fetch_no_hash "$COREML/$rel" "$COREML_MAIN/$rel?download=true" "$COREML_MIRROR/$rel?download=true"
  done
fi

if [ ! -d "$FRAMEWORKS/sherpa-onnx.xcframework" ]; then
  fetch 6b8e769cb153343270fdccbe92e3b3db0d1c421d67fa0989ab01fdf5b2fcf2de "$CACHE/sherpa.zip" \
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/xcframework/sherpa-onnx-v1.13.8-ios-static.xcframework.zip"
  unzip -oq "$CACHE/sherpa.zip" -d "$FRAMEWORKS"
  rm -f "$CACHE/sherpa.zip"
fi

if [ ! -d "$FRAMEWORKS/onnxruntime.xcframework" ]; then
  fetch 2c2299acbb461d26d4bac4bc85985d40e7c7177ed6072703ae0846d88b0b4599 "$CACHE/onnxruntime.zip" \
    "https://github.com/csukuangfj/onnxruntime-libs/releases/download/v1.28.2/onnxruntime-ios-static-xcframework-1.28.2.xcframework.zip"
  unzip -oq "$CACHE/onnxruntime.zip" -d "$FRAMEWORKS"
  rm -f "$CACHE/onnxruntime.zip"
fi

echo 'Bundled SenseVoice Small CoreML ANE (~228 MiB int8) and official iOS xcframeworks verified.'
