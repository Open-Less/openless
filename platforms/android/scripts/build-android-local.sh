#!/usr/bin/env bash
# Standalone native Android verification and Gradle assembly helper (no Tauri/WebView).
set -euo pipefail

ANDROID_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO_ROOT="$(cd "$ANDROID_ROOT/../.." && pwd)"

if [ -z "${OPENLESS_CACHE_ROOT:-}" ]; then
  if [ -d /data-win/openless-cache ] && [ -w /data-win/openless-cache ]; then
    CACHE_ROOT=/data-win/openless-cache
  else
    CACHE_ROOT="${XDG_CACHE_HOME:-$HOME/.cache}/openless"
  fi
else
  CACHE_ROOT="$OPENLESS_CACHE_ROOT"
fi

export OPENLESS_CACHE_ROOT="$CACHE_ROOT"
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$CACHE_ROOT/gradle}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$CACHE_ROOT/android-rust-target}"
export OPENLESS_ANDROID_ABIS="${OPENLESS_ANDROID_ABIS:-arm64-v8a}"

if [ -n "${OPENLESS_ANDROID_JAVA_HOME:-}" ]; then
  export JAVA_HOME="$OPENLESS_ANDROID_JAVA_HOME"
fi
if [ -n "${JAVA_HOME:-}" ]; then
  export PATH="$JAVA_HOME/bin:$PATH"
fi

MODE="check"
STAGE_DIR="${OPENLESS_NATIVE_STAGE:-}"

usage() {
  cat << 'EOF'
Usage: build-android-local.sh [--check | --assemble-debug | --assemble-release] [--stage <abs-dir>] [--abis <abi-list>]

Standalone native Android host helper (reads version/revision from root version.json; no Tauri/npm).

Modes:
  --check             Run Rust host unit tests (`openless-android-host`) and Gradle `:app:testDebugUnitTest`
  --assemble-debug    Run Gradle `:app:assembleDebug` using a verified native stage
  --assemble-release  Run Gradle `:app:assembleRelease` using a verified native stage

Options:
  --stage <abs-dir>   Absolute path to staged jniLibs/ and generatedAssets/ (required for assembly)
  --abis <abi-list>   Comma-separated Gradle ABIs (default: arm64-v8a)
  --help, -h          Show this help text
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --check) MODE="check"; shift ;;
    --assemble-debug) MODE="assemble-debug"; shift ;;
    --assemble-release) MODE="assemble-release"; shift ;;
    --stage)
      [ "$#" -ge 2 ] || { echo "error: --stage requires an absolute directory path" >&2; exit 2; }
      STAGE_DIR="$2"
      shift 2
      ;;
    --abis)
      [ "$#" -ge 2 ] || { echo "error: --abis requires a comma-separated ABI list" >&2; exit 2; }
      export OPENLESS_ANDROID_ABIS="$2"
      shift 2
      ;;
    --help | -h) usage; exit 0 ;;
    *) echo "error: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

[ -f "$REPO_ROOT/version.json" ] || {
  echo "error: missing root version manifest at $REPO_ROOT/version.json" >&2
  exit 1
}

run_gradle() {
  if [ -z "${ANDROID_HOME:-}" ] && [ -z "${ANDROID_SDK_ROOT:-}" ]; then
    for candidate in "$CACHE_ROOT/mobile-rime/android-sdk" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
      if [ -d "$candidate" ]; then
        export ANDROID_HOME="$candidate"
        export ANDROID_SDK_ROOT="$candidate"
        break
      fi
    done
  fi
  [ -n "${ANDROID_HOME:-}${ANDROID_SDK_ROOT:-}" ] || {
    echo "error: ANDROID_HOME / ANDROID_SDK_ROOT is not set and no Android SDK was found" >&2
    exit 1
  }
  "$ANDROID_ROOT/gradlew" --project-dir "$ANDROID_ROOT" "$@" --no-daemon
}

case "$MODE" in
  check)
    echo "[android-native] running Rust host unit tests"
    cargo test --locked --manifest-path "$ANDROID_ROOT/rust/Cargo.toml"
    echo "[android-native] running Android JVM unit tests (:app:testDebugUnitTest)"
    run_gradle :app:testDebugUnitTest "-PopenlessAbis=$OPENLESS_ANDROID_ABIS"
    ;;
  assemble-debug | assemble-release)
    [ -n "$STAGE_DIR" ] || {
      echo "error: packaging requires --stage <abs-dir> (or OPENLESS_NATIVE_STAGE); see docs/development/future-platforms.md" >&2
      exit 1
    }
    case "$STAGE_DIR" in
      /*) ;;
      *) echo "error: --stage must be an absolute path: $STAGE_DIR" >&2; exit 1 ;;
    esac
    TASK=":app:assembleDebug"
    if [ "$MODE" = "assemble-release" ]; then
      for required in ANDROID_KEYSTORE_PATH ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD; do
        if [ -z "${!required:-}" ]; then
          echo "error: signed release requires $required" >&2
          exit 1
        fi
      done
      [ -f "$ANDROID_KEYSTORE_PATH" ] || { echo "error: release keystore file not found" >&2; exit 1; }
      TASK=":app:assembleRelease"
    fi
    run_gradle "$TASK" "-PopenlessAbis=$OPENLESS_ANDROID_ABIS" "-PopenlessNativeStage=$STAGE_DIR"
    ;;
esac
