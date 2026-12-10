#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="$ROOT/.vendor/local-speech"
MODEL="$ROOT/Resources/SenseVoice"
FRAMEWORKS="$ROOT/Packages/LocalSpeech/Frameworks"
mkdir -p "$CACHE" "$MODEL" "$FRAMEWORKS"

fetch() {
  local sha="$1" output="$2"
  shift 2
  if [ -f "$output" ] && echo "$sha  $output" | shasum -a 256 -c - >/dev/null 2>&1; then return; fi
  local url attempt
  for url in "$@"; do
    for attempt in 1 2 3 4; do
      if curl --http1.1 -fL --continue-at - --connect-timeout 20 \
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

HF_MAIN="${HF_ENDPOINT:-https://huggingface.co}/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/2365baeacb507f821a0c8120fcee3d484dba7a07"
HF_MIRROR="https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/2365baeacb507f821a0c8120fcee3d484dba7a07"

fetch c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51 "$MODEL/model.int8.onnx" \
  "$HF_MAIN/model.int8.onnx?download=true" "$HF_MIRROR/model.int8.onnx?download=true"
fetch f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc "$MODEL/tokens.txt" \
  "$HF_MAIN/tokens.txt?download=true" "$HF_MIRROR/tokens.txt?download=true"

if [ ! -d "$FRAMEWORKS/sherpa-onnx.xcframework" ]; then
  fetch 6b8e769cb153343270fdccbe92e3b3db0d1c421d67fa0989ab01fdf5b2fcf2de "$CACHE/sherpa.zip" \
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/xcframework/sherpa-onnx-v1.13.8-ios-static.xcframework.zip"
  unzip -oq "$CACHE/sherpa.zip" -d "$FRAMEWORKS"
  rm -f "$CACHE/sherpa.zip"
fi

if [ ! -d "$FRAMEWORKS/onnxruntime.xcframework" ]; then
  fetch 2c2299acbb461d26d4bac4bc85985d40e7c177ed6072703ae0846d88b0b4599 "$CACHE/onnxruntime.zip" \
    "https://github.com/csukuangfj/onnxruntime-libs/releases/download/v1.28.2/onnxruntime-ios-static-xcframework-1.28.2.xcframework.zip"
  unzip -oq "$CACHE/onnxruntime.zip" -d "$FRAMEWORKS"
  rm -f "$CACHE/onnxruntime.zip"
fi

echo 'Bundled SenseVoice Small (~228 MiB int8) and official iOS xcframeworks verified.'
