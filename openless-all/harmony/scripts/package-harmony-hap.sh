#!/usr/bin/env bash
# Build, sign, and stage the HarmonyOS HAP for release.
set -euo pipefail

APP_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../app" && pwd)"
TOOLCHAIN="${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}"
# Channels: release (AppGallery), test (beta), debug (local devices), none (unsigned).
CHANNEL="${OPENLESS_HARMONY_CHANNEL:-release}"
case "$CHANNEL" in
  release | test) SIGN_PREFIX="$CHANNEL" ;;
  debug)
    SIGN_PREFIX="debug"
    SIGNING_DIR="${OPENLESS_HARMONY_SIGNING_DIR:-$HOME/.local/share/harmony/signing/local-test}"
    ;;
  none) SIGN_PREFIX="" ;;
  *)
    echo 'OPENLESS_HARMONY_CHANNEL must be release, test, debug or none' >&2
    exit 1
    ;;
esac
SIGNING_DIR="${SIGNING_DIR:-${OPENLESS_HARMONY_SIGNING_DIR:-$HOME/.local/share/harmony/signing/release}}"
CACHE_ROOT="${OPENLESS_CACHE_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/openless/harmony}"
OUTPUT="${OPENLESS_HARMONY_OUTPUT:-$APP_ROOT/target/harmony-packages}"

if [ -x "$TOOLCHAIN/bin/hvigorw" ]; then
  PATH="$TOOLCHAIN/bin:$TOOLCHAIN/tool/node/bin:$PATH"
  export PATH
fi

[ -d "$TOOLCHAIN/sdk" ] || {
  echo "missing HarmonyOS SDK at $TOOLCHAIN (set OPENLESS_HARMONY_TOOLCHAIN)" >&2
  exit 1
}
if [ -n "$SIGN_PREFIX" ] && [ ! -d "$SIGNING_DIR" ]; then
  echo "missing signing directory $SIGNING_DIR (set OPENLESS_HARMONY_SIGNING_DIR)" >&2
  exit 1
fi

APP_JSON="$APP_ROOT/../harmony/AppScope/app.json5"
VERSION="${OPENLESS_HARMONY_VERSION:-$(node -p "require('$APP_ROOT/package.json').version" | sed 's/[-+].*//')}"
VERSION_CODE="${OPENLESS_HARMONY_VERSION_CODE:-$(< "$APP_ROOT/../linux/host/package-revision")}"
[ -n "$VERSION" ] || {
  echo "cannot resolve the HarmonyOS versionName" >&2
  exit 1
}
case "$VERSION_CODE" in
  '' | *[!0-9]*)
    echo "versionCode must be a positive integer, got '$VERSION_CODE'" >&2
    exit 1
    ;;
esac

BACKUP="$(mktemp)"
cp "$APP_JSON" "$BACKUP"
restore_app_json() {
  cp "$BACKUP" "$APP_JSON"
  rm -f "$BACKUP"
}
trap restore_app_json EXIT
python3 - "$APP_JSON" "$VERSION" "$VERSION_CODE" << 'PY'
import re, sys
path, version, code = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path).read()
text = re.sub(r'"versionCode":\s*\d+', '"versionCode": ' + code, text)
text = re.sub(r'"versionName":\s*"[^"]*"', '"versionName": "' + version + '"', text)
open(path, 'w').write(text)
PY

HVIGOR_BIN=""
if [ -f "$TOOLCHAIN/standalone-hvigor/node_modules/@ohos/hvigor/bin/hvigor.js" ]; then
  HVIGOR_BIN="$TOOLCHAIN/standalone-hvigor/node_modules/@ohos/hvigor/bin/hvigor.js"
fi
if [ -z "$HVIGOR_BIN" ] && ! command -v hvigorw > /dev/null 2>&1; then
  echo "no hvigor available: install the SDK with ../harmony/scripts/prepare-harmony-sdk.sh or use a machine with DevEco Studio" >&2
  exit 1
fi

HVIGOR_JS="$HVIGOR_BIN" \
  OPENLESS_CACHE_ROOT="$CACHE_ROOT" \
  OPENLESS_HARMONY_TOOLCHAIN="$TOOLCHAIN" \
  OPENLESS_HARMONY_SIGNING_DIR="$SIGNING_DIR" \
  OPENLESS_HARMONY_STORE_SIGNING="${SIGN_PREFIX:+1}" \
  OPENLESS_HARMONY_SIGN_PREFIX="$SIGN_PREFIX" \
  bash "$APP_ROOT/../harmony/scripts/build-harmony-frontend.sh"

BUILD_PROJECT="$CACHE_ROOT/harmony/openless-project"
OUT_DIR="$BUILD_PROJECT/entry/build/default/outputs/default"
UNSIGNED=$(ls "$OUT_DIR"/*-unsigned.hap 2> /dev/null | head -1)
[ -n "$UNSIGNED" ] || {
  echo "hvigor produced no unsigned HAP in $OUT_DIR" >&2
  exit 1
}

SIGNED=""
APP_PACK=""
if [ -n "$SIGN_PREFIX" ]; then
  python3 "$APP_ROOT/../harmony/scripts/sign-harmony-hap.py" \
    "$TOOLCHAIN" "$SIGNING_DIR" "$OUT_DIR" --prefix "$SIGN_PREFIX"
  if [ -d "$CACHE_ROOT/harmony/openless-project/build/outputs/default" ]; then
    python3 "$APP_ROOT/../harmony/scripts/sign-harmony-hap.py" \
      "$TOOLCHAIN" "$SIGNING_DIR" "$CACHE_ROOT/harmony/openless-project/build/outputs/default" \
      --prefix "$SIGN_PREFIX" --skip-hap
  fi
  SIGNED="$OUT_DIR/entry-default-signed.hap"
  [ -f "$SIGNED" ] || {
    echo "expected a signed HAP at $SIGNED" >&2
    exit 1
  }

  APP_OUT="$BUILD_PROJECT/build/outputs/default"
  APP_PACK=$(ls "$APP_OUT"/*-signed.app 2> /dev/null | head -1 || true)
  [ -n "$APP_PACK" ] || {
    echo "store channel produced no signed .app App Pack in $APP_OUT (AppGallery requirement)" >&2
    exit 1
  }
else
  echo "no store signing: packaging the unsigned HAP only"
fi

rm -rf "$OUTPUT"
mkdir -p "$OUTPUT"
cp "$UNSIGNED" "$OUTPUT/OpenLess_harmony_arm64.hap"
if [ -n "$APP_PACK" ]; then
  cp "$APP_PACK" "$OUTPUT/OpenLess_harmony_arm64-signed.app"
fi
if [ -n "$SIGNED" ]; then
  cp "$SIGNED" "$OUTPUT/OpenLess_harmony_arm64-signed.hap"
fi
(cd "$OUTPUT" && sha256sum ./OpenLess_harmony_arm64.hap > SHA256SUMS)
echo "HAP packages ready in $OUTPUT"
ls -l "$OUTPUT"
