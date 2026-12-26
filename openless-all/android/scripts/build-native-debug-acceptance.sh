#!/usr/bin/env bash
# Explicit local-only, standard-debug-signed APK. Never changes native readiness.
set -euo pipefail
if [[ $# != 1 || "$1" != --accept-incomplete-native-debug ]]; then
  echo "Usage: $0 --accept-incomplete-native-debug" >&2
  echo 'Incomplete native backend; local UI acceptance only, NOT production distribution.' >&2
  exit 2
fi
for name in CI GITHUB_ACTIONS; do
  value="${!name:-}"; value="${value,,}"
  [[ -z "$value" || "$value" == false || "$value" == 0 ]] || { echo 'Local debug acceptance is forbidden in CI' >&2; exit 2; }
done
for name in ANDROID_KEYSTORE_PATH ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD; do
  [[ ! -v "$name" ]] || { echo 'Release signing credentials must not be supplied' >&2; exit 2; }
done
ANDROID_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export OPENLESS_CACHE_ROOT="${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}"
export JAVA_HOME="${OPENLESS_ANDROID_JAVA_HOME:-${JAVA_HOME:-/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2}}"
export ANDROID_HOME="${ANDROID_HOME:-$OPENLESS_CACHE_ROOT/mobile-rime/android-sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/android-ndk-r26b}"
export ANDROID_USER_HOME="${ANDROID_USER_HOME:-$OPENLESS_CACHE_ROOT/android-user}"
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$OPENLESS_CACHE_ROOT/gradle}"
export CARGO_HOME="${CARGO_HOME:-$OPENLESS_CACHE_ROOT/cargo}"
# Respect the caller's Cargo target directory (or Cargo's manifest default).
cargo_target="$(cargo metadata --no-deps --format-version 1 --manifest-path "$ANDROID_ROOT/rust/Cargo.toml" | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
ndk_bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$JAVA_HOME/bin:$ndk_bin:$PATH"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=aarch64-linux-android26-clang
export CC_aarch64_linux_android=aarch64-linux-android26-clang
export CXX_aarch64_linux_android=aarch64-linux-android26-clang++
export AR_aarch64_linux_android=llvm-ar
build_tools="${OPENLESS_ANDROID_BUILD_TOOLS:-$ANDROID_HOME/build-tools/36.0.0}"
for tool in "$JAVA_HOME/bin/javac" "$ndk_bin/llvm-strip" "$build_tools/apksigner" "$build_tools/zipalign"; do
  [[ -x "$tool" ]] || { echo "Missing executable: $tool" >&2; exit 2; }
done
command -v rime_deployer >/dev/null
command -v cargo >/dev/null
# Reuse Gradle intermediates per checkout. Keep mutable staging and logs per run.
checkout_id="$(printf '%s' "$ANDROID_ROOT" | sha256sum | cut -c1-16)"
build_root="$OPENLESS_CACHE_ROOT/android-native/acceptance-$checkout_id"
mkdir -p "$OPENLESS_CACHE_ROOT/agent/scratch" "$build_root"
exec 9>"$build_root/build.lock"
flock -n 9 || { echo 'Acceptance build already running for this checkout' >&2; exit 1; }
scratch="$(realpath -e "$OPENLESS_CACHE_ROOT/agent/scratch")"
work="$(mktemp -d "$scratch/android-debug-acceptance.XXXXXXXX")"
cleanup_staging() {
  local name dir
  [[ "$work" == "$scratch"/android-debug-acceptance.???????? ]] || return 1
  for name in stage sherpa rime-user; do
    dir="$work/$name"
    [[ -d "$dir" && "$(realpath -e -- "$dir")" == "$dir" ]] || continue
    rm -rf -- "$dir"
  done
}
trap cleanup_staging EXIT
# All native copies and stripping live here, never in shared source/dependency caches.
stage="$work/stage"
libs="$stage/jniLibs/arm64-v8a"
mkdir -p "$libs" "$stage/generatedAssets"
# Native OLX packs are supplied from an audited external scratch build. Never compile or vendor sources here.
if [[ -n "${OPENLESS_NATIVE_IME_STAGE:-}" ]]; then
  test -d "$OPENLESS_NATIVE_IME_STAGE"
  mkdir -p "$stage/generatedAssets/native-ime"
  cp -a "$OPENLESS_NATIVE_IME_STAGE/". "$stage/generatedAssets/native-ime/"
fi
# Reuse the pinned archive contract, but verify and extract fresh copies even when cached .so files exist.
IFS=$'\t' read -r archive_name archive_size archive_hash < <(node --input-type=module - "$ANDROID_ROOT/scripts/sherpa-onnx-android.mjs" <<'JS'
import { pathToFileURL } from 'node:url';
const { SHERPA_ONNX_ANDROID_ARCHIVE: a } = await import(pathToFileURL(process.argv[2]));
console.log([a.name, a.sizeBytes, a.sha256].join('\t'));
JS
)
archive="${OPENLESS_SHERPA_ARCHIVE:-$OPENLESS_CACHE_ROOT/android-target/sherpa-onnx-prebuilt/$archive_name}"
python3 - "$archive" "$archive_size" "$archive_hash" <<'PY'
import hashlib, pathlib, sys
p = pathlib.Path(sys.argv[1])
assert p.is_file() and p.stat().st_size == int(sys.argv[2]), 'Pinned Sherpa archive missing/wrong size'
assert hashlib.file_digest(p.open('rb'), 'sha256').hexdigest() == sys.argv[3], 'Pinned Sherpa archive SHA-256 mismatch'
PY
mkdir -p "$work/sherpa"
tar -xjf "$archive" -C "$work/sherpa" ./jniLibs/arm64-v8a/libsherpa-onnx-c-api.so ./jniLibs/arm64-v8a/libonnxruntime.so
export SHERPA_ONNX_LIB_DIR="$work/sherpa/jniLibs/arm64-v8a"
cp "$SHERPA_ONNX_LIB_DIR/"*.so "$libs/"

cargo build --locked --offline --manifest-path "$ANDROID_ROOT/rust/Cargo.toml" \
  --target aarch64-linux-android --release -j 2 > "$work/rust-release.log" 2>&1
cp "$cargo_target/aarch64-linux-android/release/libopenless_lib.so" "$libs/"
# Stage only into this task's private native payload directory.
python3 "$ANDROID_ROOT/../app/scripts/build-mobile-rime.py" android --ndk "$ANDROID_NDK_HOME" \
  --abi arm64-v8a --jobs 2 > "$work/rime-release.log" 2>&1
rime_library="$(awk '/^Android JNI: / {sub(/^Android JNI: /, ""); result=$0} END {print result}' "$work/rime-release.log")"
rime_data="$(awk '/^Rime data: / {sub(/^Rime data: /, ""); result=$0} END {print result}' "$work/rime-release.log")"
[[ -f "$rime_library" && -d "$rime_data" ]]
cp "$rime_library" "$libs/libopenless_rime.so"
cp "$ndk_bin/../sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$libs/"
cp -a "$rime_data" "$stage/generatedAssets/rime"
mkdir -p "$work/rime-user"
printf 'patch:\n  schema_list:\n    - schema: openless_pinyin_learning\n    - schema: openless_pinyin_private\n    - schema: pinyin_simp\n  menu/page_size: 8\n' > "$work/rime-user/default.custom.yaml"
rime_deployer --build "$work/rime-user" "$rime_data" > "$work/rime-precompile.log" 2>&1
cp -a "$work/rime-user/build" "$stage/generatedAssets/rime-prebuilt"
[[ -s "$stage/generatedAssets/rime-prebuilt/rime_ice.table.bin" ]]
for library in "$libs/"*.so; do
  "$ndk_bin/llvm-strip" --strip-unneeded "$library"
done

"$ANDROID_ROOT/gradlew" -p "$ANDROID_ROOT" :app:assembleDebug --no-daemon --max-workers=1 --no-parallel \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG \
  -Dorg.gradle.jvmargs="-Xmx4g -XX:MaxMetaspaceSize=1g -Dfile.encoding=UTF-8" \
  -PopenlessNativeStage="$stage" -PopenlessAbis=arm64-v8a \
  -PopenlessBuildRoot="$build_root/gradle" > "$work/gradle-debug.log" 2>&1
apk="$build_root/gradle/app/outputs/apk/debug/app-debug.apk"
[[ -s "$apk" ]]
"$build_tools/apksigner" verify --verbose --print-certs "$apk" > "$work/signature.txt"
"$build_tools/zipalign" -c -P 16 -v 4 "$apk" > "$work/zipalign.txt"
python3 - "$apk" <<'PY'
import json, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    assert z.testzip() is None, 'Corrupt ZIP entry'
    names = z.namelist()
    abis = {n.split('/')[1] for n in names if n.startswith('lib/') and n.endswith('.so')}
    assert abis == {'arm64-v8a'}, abis
    host = z.read('lib/arm64-v8a/libopenless_lib.so')
    prefix = b'OPENLESS_ANDROID_HOST_META_V1:'
    assert host.count(prefix) == 1
    meta = json.loads(host.split(prefix, 1)[1].split(b'\0', 1)[0])
    assert meta == dict(schemaVersion=1, phase='repository-bootstrap', readyForDistribution=False), meta
    assert not any(n.startswith('assets/') and n.endswith(('.html', '.js', '.mjs')) for n in names)
    assert 'assets/rime-prebuilt/rime_ice.table.bin' in names
    for n in names:
        if n.startswith('lib/') and n.endswith('.so'):
            assert z.getinfo(n).compress_type == zipfile.ZIP_DEFLATED, 'Native library not compressed: ' + n
    print('Verified: arm64-only, compressed native libraries, real Rime precompiled data, unchanged false host readiness.')
PY
output="${OPENLESS_DEBUG_APK_OUTPUT:-$work/OpenLess-native-ui-debug-acceptance-arm64-v8a.apk}"
[[ "$output" = /* && ! -e "$output" ]] || { echo 'Output must be a new absolute path' >&2; exit 2; }
mkdir -p "$(dirname "$output")"
cp "$apk" "$output"
chmod 644 "$output"
sha256sum "$output" | tee "$output.sha256"
printf 'APK: %s\nSize (bytes): %s\nBuild logs: %s\n' "$output" "$(stat -c %s "$output")" "$work"
echo 'Debug key only. Do not uninstall/reset an existing app to work around a signing mismatch.'
