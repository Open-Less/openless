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
      fi
      rm -f "$output.download"
      sleep 2
    done
  done
  echo "Failed to fetch $output (sha256=$sha)" >&2
  return 1
}

if [ "${1:-}" = "--with-test-model" ]; then
  # Keep this fixture on the same verified snapshot as SenseVoiceModelManager.
  COREML_REF=74bdbe74b2258f25b5400db72f6cbfbef7c74ded
  COREML_PATH="FluidInference/sensevoice-small-coreml/resolve/$COREML_REF"
  COREML_PRIMARY="${HF_ENDPOINT:-https://huggingface.co}/$COREML_PATH"
  COREML_MIRROR="https://hf-mirror.com/$COREML_PATH"
  while read -r sha relative_path; do
    mkdir -p "$(dirname "$COREML/$relative_path")"
    fetch "$sha" "$COREML/$relative_path" \
      "$COREML_PRIMARY/$relative_path?download=true" "$COREML_MIRROR/$relative_path?download=true"
  done <<'MANIFEST'
a2594fc1474e78973149cba8cd1f603ebed8c39c7decb470631f66e70ce58e97 vocab.json
5bdb0b132e48c7e852ec18eeba7e217b6cb7153e6a939ce76b5ed17242e956dd SenseVoicePreprocessor.mlmodelc/analytics/coremldata.bin
e64cc73b2a9b01bad799a23874bc20dba3cf3342c23e3f60012c3e884f682944 SenseVoicePreprocessor.mlmodelc/coremldata.bin
1b9b18be0a35b11165269b1ca071a30af736deb314d8bd82d9540c769137a70e SenseVoicePreprocessor.mlmodelc/model.mil
69c630a115da5e4db36ec41662f0b776c0ef33ec6776d86f8cdaaba022518396 SenseVoicePreprocessor.mlmodelc/weights/weight.bin
ab5e9ee0d49e1f88838f1c2178cbe58a20dac12b50c4da803a75a54c6229845a SenseVoiceSmall_int8.mlmodelc/analytics/coremldata.bin
55ef1c194e641418817d7d07f6bfbd8032571e800b81264caba37eb63a95335b SenseVoiceSmall_int8.mlmodelc/coremldata.bin
015fe7242a15eeb2fc0ca7f908ca3a09a5826b36e7d7f704803c8bbe60c1a148 SenseVoiceSmall_int8.mlmodelc/model.mil
dab122c65d5043cba5b47561d5c1d3a049dd123c662e802d9dbce8fdd0505a38 SenseVoiceSmall_int8.mlmodelc/weights/weight.bin
MANIFEST
  echo 'SenseVoice Small CoreML test fixture verified.'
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

echo 'LocalSpeech iOS xcframeworks ready.'
