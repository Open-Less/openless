#!/usr/bin/env bash
# Test actual production Kotlin/ETS adapters with controlled native replies; no AOCI.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
: "${KOTLIN_LIB_DIR:?Kotlin compiler lib directory}"
: "${JSON_JAR:?real org.json jar}"
OUT=$(mktemp -d /tmp/ime-rime-coverage.XXXXXX)
trap 'rm -rf "$OUT"' EXIT
STDLIB=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'kotlin-stdlib-[0-9]*.jar' -print -quit)
ANNOTATIONS=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'annotations-[0-9]*.jar' -print -quit)
java -cp "$KOTLIN_LIB_DIR/*" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
  -no-stdlib -no-reflect -classpath "$STDLIB:$ANNOTATIONS:$JSON_JAR" -d "$OUT/classes" \
  "$ROOT/openless-all/android/kotlin/ImeLiveRimeDecoder.kt" \
  "$ROOT/scripts/tests/ime-live-rime-kotlin/AndroidContext.kt" \
  "$ROOT/scripts/tests/ime-live-rime-kotlin/Probe.kt"
java -cp "$OUT/classes:$STDLIB:$JSON_JAR" com.openless.app.ProbeKt
node --test "$ROOT/scripts/tests/ime-live-rime-consumption.test.cjs"
