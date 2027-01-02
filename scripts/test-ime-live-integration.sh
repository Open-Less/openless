#!/usr/bin/env bash
# Host end-to-end: real Rust JNI/C ABI + frontend coordinators + injected deterministic editor.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
: "${KOTLIN_LIB_DIR:?Kotlin compiler lib directory}"
: "${JUNIT_JAR:?JUnit 4 jar}"
: "${HAMCREST_JAR:?Hamcrest jar}"
: "${JSON_JAR:?real org.json jar (not Android mock)}"
: "${IME_LIVE_JNI_LIBRARY:?host-built Android Rust cdylib}"
: "${IME_HARMONY_LIVE_LIBRARY:?host-built Harmony Rust cdylib}"
export IME_LIVE_JNI_LIBRARY IME_HARMONY_LIVE_LIBRARY
TSC=${TSC:-tsc}
OUT=$(mktemp -d "${TMPDIR:-/tmp}/ime-live-integration.XXXXXX")
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
node --test scripts/ime-speech-wiring-contract.test.mjs scripts/ime-twenty-wiring-contract.test.mjs scripts/ime-system-data-wiring-contract.test.mjs
TSC_ENTRY=$(readlink -f "$(command -v "$TSC")")
python3 scripts/tests/test-mobile-rime-source-integrity.py
python3 scripts/tests/test-mobile-rime-stage-cache.py
node openless-all/harmony/scripts/test-ime-native-port.cjs "$(dirname "$(dirname "$TSC_ENTRY")")/lib/typescript.js"
node openless-all/harmony/scripts/test-ime-system-data.cjs "$(dirname "$(dirname "$TSC_ENTRY")")/lib/typescript.js"
node openless-all/harmony/scripts/test-ime-privacy-bypasses.cjs "$(dirname "$(dirname "$TSC_ENTRY")")/lib/typescript.js"
node openless-all/harmony/scripts/test-voice-privacy.cjs "$(dirname "$(dirname "$TSC_ENTRY")")/lib/typescript.js"
node openless-all/harmony/scripts/test-remote-microphone.cjs "$(dirname "$(dirname "$TSC_ENTRY")")/lib/typescript.js"
bash scripts/test-remote-microphone-native.sh
STDLIB=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'kotlin-stdlib-[0-9]*.jar' -print -quit)
ANNOTATIONS=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'annotations-[0-9]*.jar' -print -quit)
java --enable-native-access=ALL-UNNAMED -cp "$KOTLIN_LIB_DIR/*" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
  -no-stdlib -no-reflect -classpath "$STDLIB:$ANNOTATIONS:$JUNIT_JAR:$JSON_JAR" -d "$OUT/kotlin" \
  openless-all/android/kotlin/ImeLiveSession.kt openless-all/android/kotlin/ImeSpeechDraft.kt scripts/tests/ime-live-jni/OpenLessNative.kt openless-all/android/kotlin/test/ImeLiveSessionTest.kt openless-all/android/kotlin/test/ImeSpeechDraftTest.kt
java --enable-native-access=ALL-UNNAMED -cp "$OUT/kotlin:$STDLIB:$JUNIT_JAR:$HAMCREST_JAR:$JSON_JAR" \
  org.junit.runner.JUnitCore com.openless.app.ImeLiveSessionTest com.openless.app.ImeSpeechDraftTest
"$TSC" --strict --target ES2020 --module commonjs --outDir "$OUT/ts" openless-all/harmony/entry/src/main/ets/imeactor/ImeLiveController.ts openless-all/harmony/entry/src/main/ets/imeactor/ImeWriterOwner.ts openless-all/harmony/entry/src/main/ets/imeactor/ImePhraseCatalog.ts openless-all/harmony/entry/src/main/ets/imeactor/ImeLocalContacts.ts
node openless-all/harmony/scripts/test-ime-phrase-catalog.cjs "$OUT/ts/ImePhraseCatalog.js"
node openless-all/harmony/scripts/test-ime-live-controller.cjs "$OUT/ts/ImeLiveController.js"
"$TSC" --strict --target ES2020 --module commonjs --outDir "$OUT/ts" openless-all/harmony/entry/src/main/ets/imeactor/ImeSpeechDraft.ts
node openless-all/harmony/scripts/test-ime-speech-draft.cjs "$OUT/ts/ImeSpeechDraft.js"
