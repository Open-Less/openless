#!/usr/bin/env bash
# Real JNI/C ABI through real TLS + shared desktop native websocket adapter.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
: "${KOTLIN_LIB_DIR:?Kotlin compiler lib directory}"
: "${JSON_JAR:?real org.json jar}"
: "${IME_LIVE_JNI_LIBRARY:?host-built Android cdylib}"
: "${IME_HARMONY_LIVE_LIBRARY:?host-built Harmony cdylib}"
export IME_LIVE_JNI_LIBRARY IME_HARMONY_LIVE_LIBRARY
OUT=$(mktemp -d "${TMPDIR:-/tmp}/remote-microphone-jni.XXXXXX")
trap 'rm -rf "$OUT"' EXIT
STDLIB=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'kotlin-stdlib-[0-9]*.jar' -print -quit)
ANNOTATIONS=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'annotations-[0-9]*.jar' -print -quit)
java --enable-native-access=ALL-UNNAMED -cp "$KOTLIN_LIB_DIR/*" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
  -no-stdlib -no-reflect -classpath "$STDLIB:$ANNOTATIONS:$JSON_JAR" -d "$OUT/kotlin" \
  "$ROOT/scripts/tests/remote-microphone-jni/OpenLessNative.kt"
export REMOTE_MIC_JNI_CLASSPATH="$OUT/kotlin:$STDLIB:$JSON_JAR"
# Keep cold compilation / Cargo lock contention outside the fixture-ready timeout.
cargo test --manifest-path "$ROOT/openless-all/app/crates/openless-core/Cargo.toml" --locked --test remote_input_contract --no-run
python3 "$ROOT/scripts/test-remote-microphone-native.py"
