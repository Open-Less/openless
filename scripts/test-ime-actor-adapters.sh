#!/usr/bin/env bash
# Portable host contracts; no Android device/Harmony SDK/native library is loaded.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
: "${KOTLIN_LIB_DIR:?set to a Kotlin/Gradle compiler lib directory}"
: "${JUNIT_JAR:?set to junit-4.13.2.jar}"
: "${HAMCREST_JAR:?set to hamcrest-core.jar}"
TSC=${TSC:-tsc}
OUT=$(mktemp -d "${TMPDIR:-/tmp}/ime-actor-adapters.XXXXXX")
trap 'rm -rf "$OUT"' EXIT
cd "$ROOT"
python3 scripts/tests/test-ime-assets.py
node --test scripts/ime-actor-adapters-contract.test.mjs
STDLIB=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'kotlin-stdlib-[0-9]*.jar' -print -quit)
ANNOTATIONS=$(find "$KOTLIN_LIB_DIR" -maxdepth 1 -name 'annotations-[0-9]*.jar' -print -quit)
java --enable-native-access=ALL-UNNAMED -cp "$KOTLIN_LIB_DIR/*" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
  -no-stdlib -no-reflect -classpath "$STDLIB:$ANNOTATIONS:$JUNIT_JAR" \
  -d "$OUT/kotlin" openless-all/android/kotlin/ImeActorBridge.kt openless-all/android/kotlin/test/ImeActorBridgeTest.kt \
  openless-all/android/kotlin/ImeBackendExecutor.kt openless-all/android/kotlin/ImeBackendAsrRelay.kt openless-all/android/kotlin/ImeInputConnectionAdapter.kt openless-all/android/kotlin/test/ImeBackendExecutorTest.kt
java -cp "$OUT/kotlin:$STDLIB:$JUNIT_JAR:$HAMCREST_JAR" org.junit.runner.JUnitCore com.openless.app.ImeActorBridgeTest com.openless.app.ImeBackendExecutorTest

# Also type-check the exact ArkTS facade syntax as TypeScript against the actual N-API typings.
# This is NOT an ArkTS/HAP build; SDK-specific checks remain a device/SDK gate.
mkdir -p "$OUT/ts-src/node_modules/libopenless_harmony.so"
cp openless-all/harmony/entry/src/main/ets/imeactor/ImeActorController.ts "$OUT/ts-src/"
cp openless-all/harmony/entry/src/main/ets/imeactor/ImeBackendExecutor.ts "$OUT/ts-src/"
cp openless-all/harmony/entry/src/main/ets/imeactor/ImeBackendAsrRelay.ts "$OUT/ts-src/"
cp openless-all/harmony/entry/src/main/ets/imeactor/ImeInputSessionAdapter.ts "$OUT/ts-src/"
cp openless-all/harmony/entry/src/main/ets/imeactor/ImeActorBridge.ets "$OUT/ts-src/ImeActorBridge.ts"
cp openless-all/harmony/entry/src/main/cpp/types/libopenless_harmony/index.d.ts "$OUT/ts-src/node_modules/libopenless_harmony.so/index.d.ts"
"$TSC" --strict --allowSyntheticDefaultImports --target ES2020 --module commonjs --outDir "$OUT/ts" \
  "$OUT/ts-src/ImeActorController.ts" "$OUT/ts-src/ImeActorBridge.ts" "$OUT/ts-src/ImeBackendExecutor.ts" "$OUT/ts-src/ImeBackendAsrRelay.ts" "$OUT/ts-src/ImeInputSessionAdapter.ts"
node openless-all/harmony/scripts/test-ime-actor-controller.cjs "$OUT/ts/ImeActorController.js"
node openless-all/harmony/scripts/test-ime-backend-parity.cjs "$OUT/ts/ImeBackendExecutor.js"
${CXX:-g++} -std=c++17 -Wall -Wextra -Werror -DTEST_GENERIC_BRIDGE -Iopenless-all/harmony/tests/ime-actor \
  -Iopenless-all/app/mobile-ime openless-all/harmony/entry/src/main/cpp/bridge.cpp \
  openless-all/harmony/entry/src/main/cpp/ime_actor_napi.cpp openless-all/harmony/tests/ime-actor/napi_contract_test.cpp -o "$OUT/napi"
"$OUT/napi"
