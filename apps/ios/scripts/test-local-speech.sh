#!/bin/bash
# macOS integration test. Speaks only to temporary files. Models stay outside
# the app bundle and are verified against the pinned install manifest.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
repo_root="$(cd "$root/../.." && pwd)"
cache="$root/.vendor/local-speech"
export OPENLESS_TEST_COREML_DIR="${OPENLESS_TEST_COREML_DIR:-$cache/SenseVoiceCoreML}"
unset OPENLESS_SPEECH_REQUIRE_ONNX
if [[ "${1:-}" == "--with-onnx" ]]; then
  shift
  export OPENLESS_SPEECH_REQUIRE_ONNX=1
  export OPENLESS_TEST_ONNX_DIR="${OPENLESS_TEST_ONNX_DIR:-$cache/SenseVoiceONNX}"
else
  unset OPENLESS_TEST_ONNX_DIR
fi
bash "$root/scripts/bootstrap-local-speech.sh" --with-test-model
fixture="$(mktemp -d -t openless-speech)"
trap 'rm -rf "$fixture"' EXIT
ln -s "$(cd "$OPENLESS_TEST_COREML_DIR" && pwd)" "$fixture/SenseVoiceCoreML"
swift_args=(--package-path "$root/Packages/LocalSpeech" -c release --filter senseVoiceModelIntegration)
if [[ -n "${OPENLESS_TEST_ONNX_DIR:-}" ]]; then
  ln -s "$(cd "$OPENLESS_TEST_ONNX_DIR" && pwd)" "$fixture/SenseVoiceONNX"
  headers="$root/Packages/LocalSpeech/Frameworks/sherpa-onnx.xcframework/ios-arm64/SherpaOnnxC.framework/Headers"
  if [[ ! -f "$headers/sherpa-onnx/c-api/c-api.h" ]]; then
    echo "Missing SherpaOnnxC header at $headers/sherpa-onnx/c-api/c-api.h" >&2
    exit 1
  fi
  onnx_runtime_root="$cache/sherpa-runtime"
  mkdir -p "$onnx_runtime_root"
  onnx_runtime="$(cargo run --locked --quiet --manifest-path "$repo_root/Cargo.toml" \
    -p openless-sherpa-engine --example prepare_runtime -- "$onnx_runtime_root")"
  if [[ -z "$onnx_runtime" || ! -f "$onnx_runtime/libsherpa-onnx-c-api.dylib" || ! -f "$onnx_runtime/libonnxruntime.dylib" ]]; then
    echo "Failed to prepare Sherpa-ONNX runtime directory: $onnx_runtime" >&2
    exit 1
  fi
  escaped_headers="${headers//\\/\\\\}"
  escaped_headers="${escaped_headers//\"/\\\"}"
  printf 'module SherpaOnnxC {\n  header "%s/sherpa-onnx/c-api/c-api.h"\n  export *\n}\n' \
    "$escaped_headers" >"$fixture/module.modulemap"
  swift_args+=(
    -Xcc -fmodule-map-file="$fixture/module.modulemap"
    -Xcc -I"$headers"
    -Xlinker -L"$onnx_runtime"
    -Xlinker -lsherpa-onnx-c-api
    -Xlinker -lonnxruntime
    -Xlinker -rpath
    -Xlinker "$onnx_runtime"
  )
fi
/usr/bin/say -v Samantha -r 140 -o "$fixture/english.aiff" 'Please review this code before saving the file.'
/usr/bin/say -v Tingting -r 170 -o "$fixture/chinese.aiff" '请帮我检查这段代码，然后保存文件。'
for lang in english chinese; do
  /usr/bin/afconvert -f WAVE -d LEI16@16000 -c 1 "$fixture/$lang.aiff" "$fixture/$lang.wav"
  python3 - "$fixture/$lang" <<'PY'
import pathlib, sys, wave

stem = sys.argv[1]
with wave.open(stem + ".wav", "rb") as audio:
    assert (audio.getsampwidth(), audio.getframerate(), audio.getnchannels()) == (2, 16000, 1)
    pathlib.Path(stem + ".pcm").write_bytes(audio.readframes(audio.getnframes()))
PY
done
OPENLESS_SPEECH_FIXTURE="$fixture" swift test "${swift_args[@]}" "$@"
