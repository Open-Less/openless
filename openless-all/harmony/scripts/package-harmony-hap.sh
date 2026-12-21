#!/usr/bin/env bash
# Build, sign, verify, and atomically deliver HarmonyOS HAP / App Pack artifacts
# isolated by channel and version, using root version.json without mutating repo files.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARMONY_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$HARMONY_ROOT/../.." && pwd)"

# shellcheck source=harmony-common.sh
source "$SCRIPT_DIR/harmony-common.sh"

harmony_resolve_cache_root
TOOLCHAIN="$(harmony_abspath "${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}")"

# Channels: release (AppGallery), test (AppGallery beta), debug (local devices), none (unsigned).
CHANNEL_INPUT="${OPENLESS_HARMONY_CHANNEL:-release}"
harmony_resolve_channel_policy "$CHANNEL_INPUT" "${OPENLESS_HARMONY_BUILD_MODE:-}"

export OPENLESS_HARMONY_CLIPBOARD_ACCESS="${OPENLESS_HARMONY_CLIPBOARD_ACCESS:-0}"
export OPENLESS_HARMONY_STARTUP_PROBES="${OPENLESS_HARMONY_STARTUP_PROBES:-0}"
harmony_validate_bool_flag OPENLESS_HARMONY_CLIPBOARD_ACCESS "$OPENLESS_HARMONY_CLIPBOARD_ACCESS"
harmony_validate_bool_flag OPENLESS_HARMONY_STARTUP_PROBES "$OPENLESS_HARMONY_STARTUP_PROBES"

if [ "$OPENLESS_HARMONY_STARTUP_PROBES" -eq 1 ] && [ "$PROBES_ALLOWED" -eq 0 ]; then
  echo "error: OPENLESS_HARMONY_STARTUP_PROBES=1 is forbidden for channel=$CHANNEL buildMode=$BUILD_MODE" >&2
  exit 1
fi

WEB_DIST="${OPENLESS_HARMONY_WEB_DIST:-}"
if [ -z "$WEB_DIST" ]; then
  cat >&2 << 'EOF'
error: OPENLESS_HARMONY_WEB_DIST is required until native ArkUI replaces entry/src/main/ets/pages/Index.ets.
HarmonyOS packaging no longer calls openless-all/app/package.json and never substitutes a status page.
Pass a verified standalone HarmonyOS ArkWeb dist directory via:
  OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist
See openless-all/harmony/README.md and docs/development/future-platforms.md.
EOF
  exit 1
fi

WEB_DIST="$(harmony_abspath "$WEB_DIST")"

WEB_VALIDATE_FLAGS=()
if [ "$PROBES_ALLOWED" -eq 0 ]; then
  WEB_VALIDATE_FLAGS+=(--forbid-probes)
fi
python3 "$SCRIPT_DIR/harmony-web-dist.py" validate-dist "$WEB_DIST" ${WEB_VALIDATE_FLAGS[@]+"${WEB_VALIDATE_FLAGS[@]}"}

harmony_resolve_version "$REPO_ROOT/version.json" "${OPENLESS_HARMONY_VERSION:-}" "${OPENLESS_HARMONY_VERSION_CODE:-}"

OUTPUT_ROOT="$(harmony_abspath "${OPENLESS_HARMONY_OUTPUT:-$CACHE_ROOT/harmony/packages}")"
harmony_validate_output_root "$OUTPUT_ROOT" "$HARMONY_ROOT" "$WEB_DIST"
DELIVERY_DIR="$OUTPUT_ROOT/$CHANNEL/${VERSION}-${VERSION_CODE}"

if [ -d "$TOOLCHAIN/tool/node/bin" ]; then
  PATH="$TOOLCHAIN/tool/node/bin:$PATH"
fi
if [ -d "$TOOLCHAIN/bin" ]; then
  PATH="$TOOLCHAIN/bin:$PATH"
fi
export PATH

[ -d "$TOOLCHAIN/sdk" ] || {
  echo "error: missing HarmonyOS SDK at $TOOLCHAIN (set OPENLESS_HARMONY_TOOLCHAIN)" >&2
  exit 1
}

HVIGOR_BIN="${HVIGOR_JS:-}"
if [ -z "$HVIGOR_BIN" ] && [ -f "$TOOLCHAIN/standalone-hvigor/node_modules/@ohos/hvigor/bin/hvigor.js" ]; then
  HVIGOR_BIN="$TOOLCHAIN/standalone-hvigor/node_modules/@ohos/hvigor/bin/hvigor.js"
fi
if [ -z "$HVIGOR_BIN" ] && ! command -v hvigorw > /dev/null 2>&1; then
  echo "error: no hvigor available; install the SDK with $SCRIPT_DIR/prepare-harmony-sdk.sh or use DevEco Studio" >&2
  exit 1
fi

SIGNING_DIR=""
if [ -n "$SIGN_PREFIX" ]; then
  if [ "$CHANNEL" = "debug" ]; then
    SIGNING_DIR="$(harmony_abspath "${OPENLESS_HARMONY_SIGNING_DIR:-$HOME/.local/share/harmony/signing/local-test}")"
  else
    SIGNING_DIR="$(harmony_abspath "${OPENLESS_HARMONY_SIGNING_DIR:-$HOME/.local/share/harmony/signing/release}")"
  fi
  [ -d "$SIGNING_DIR" ] || {
    echo "error: missing signing directory $SIGNING_DIR (set OPENLESS_HARMONY_SIGNING_DIR)" >&2
    exit 1
  }
  SIGN_TOOL_JAR="$TOOLCHAIN/sdk/default/openharmony/toolchains/lib/hap-sign-tool.jar"
  [ -f "$SIGN_TOOL_JAR" ] || {
    echo "error: missing hap-sign-tool.jar at $SIGN_TOOL_JAR; cannot sign or verify channel=$CHANNEL" >&2
    exit 1
  }
  command -v java > /dev/null 2>&1 || {
    echo "error: java not found on PATH; cannot sign or verify channel=$CHANNEL" >&2
    exit 1
  }
  bash "$SCRIPT_DIR/check-harmony-signing.sh" "$SIGNING_DIR" "$SIGN_PREFIX"
fi

STAGE_PARENT="${OPENLESS_HARMONY_STAGE_PARENT:-$CACHE_ROOT/harmony/staging}"
mkdir -p "$STAGE_PARENT"
RUN_STAGE="$(mktemp -d "$STAGE_PARENT/package-XXXXXX")"
trap 'rm -rf "$RUN_STAGE"' EXIT

UNSIGNED_DIR="$RUN_STAGE/unsigned"
STAGE_DELIVERY="$RUN_STAGE/delivery"
SUBSTAGE_PARENT="$RUN_STAGE/substage"
mkdir -p "$UNSIGNED_DIR" "$STAGE_DELIVERY" "$SUBSTAGE_PARENT"

HVIGOR_JS="$HVIGOR_BIN" \
  OPENLESS_CACHE_ROOT="$CACHE_ROOT" \
  OPENLESS_HARMONY_TOOLCHAIN="$TOOLCHAIN" \
  OPENLESS_HARMONY_CHANNEL="$CHANNEL" \
  OPENLESS_HARMONY_BUILD_MODE="$BUILD_MODE" \
  OPENLESS_HARMONY_ASSEMBLE_APP="$ASSEMBLE_APP" \
  OPENLESS_HARMONY_VERSION="$VERSION" \
  OPENLESS_HARMONY_VERSION_CODE="$VERSION_CODE" \
  OPENLESS_HARMONY_WEB_DIST="$WEB_DIST" \
  OPENLESS_HARMONY_HANDOFF_DIR="$UNSIGNED_DIR" \
  OPENLESS_HARMONY_STAGE_PARENT="$SUBSTAGE_PARENT" \
  bash "$SCRIPT_DIR/build-harmony-frontend.sh"

UNSIGNED_HAP="$UNSIGNED_DIR/entry-default-unsigned.hap"
[ -f "$UNSIGNED_HAP" ] || {
  echo "error: build produced no unsigned HAP at $UNSIGNED_HAP" >&2
  exit 1
}

UNSIGNED_APP=""
if [ "$ASSEMBLE_APP" -eq 1 ]; then
  UNSIGNED_APP="$UNSIGNED_DIR/openless-default-unsigned.app"
  [ -f "$UNSIGNED_APP" ] || {
    echo "error: store channel '$CHANNEL' produced no unsigned .app App Pack at $UNSIGNED_APP" >&2
    exit 1
  }
fi

cp "$UNSIGNED_HAP" "$STAGE_DELIVERY/OpenLess_harmony_arm64.hap"
DELIVER_FILES=(OpenLess_harmony_arm64.hap)

if [ -n "$SIGN_PREFIX" ]; then
  python3 "$SCRIPT_DIR/sign-harmony-hap.py" \
    "$TOOLCHAIN" "$SIGNING_DIR" \
    --prefix "$SIGN_PREFIX" \
    --in-file "$UNSIGNED_HAP" \
    --out-file "$STAGE_DELIVERY/OpenLess_harmony_arm64-signed.hap"
  DELIVER_FILES+=(OpenLess_harmony_arm64-signed.hap)

  if [ "$ASSEMBLE_APP" -eq 1 ]; then
    python3 "$SCRIPT_DIR/sign-harmony-hap.py" \
      "$TOOLCHAIN" "$SIGNING_DIR" \
      --prefix "$SIGN_PREFIX" \
      --in-file "$UNSIGNED_APP" \
      --out-file "$STAGE_DELIVERY/OpenLess_harmony_arm64-signed.app"
    DELIVER_FILES+=(OpenLess_harmony_arm64-signed.app)
  fi
else
  echo "channel=none: packaging unsigned HAP only (not directly installable on HarmonyOS devices)"
fi

# Verify every artifact in staging (version, identity, product resources, probes, and signatures)
# BEFORE delivering anything to $DELIVERY_DIR.
VERIFY_COMMON=(--channel "$CHANNEL" --expected-build-mode "$BUILD_MODE")
if [ "$PROBES_ALLOWED" -eq 0 ]; then
  VERIFY_COMMON+=(--forbid-probes)
fi

bash "$SCRIPT_DIR/verify-harmony-hap.sh" \
  "$STAGE_DELIVERY/OpenLess_harmony_arm64.hap" \
  "$TOOLCHAIN" \
  "$VERSION" \
  "$VERSION_CODE" \
  --allow-unsigned \
  "${VERIFY_COMMON[@]}"

if [ -n "$SIGN_PREFIX" ]; then
  bash "$SCRIPT_DIR/verify-harmony-hap.sh" \
    "$STAGE_DELIVERY/OpenLess_harmony_arm64-signed.hap" \
    "$TOOLCHAIN" \
    "$VERSION" \
    "$VERSION_CODE" \
    "${VERIFY_COMMON[@]}"

  if [ "$ASSEMBLE_APP" -eq 1 ]; then
    bash "$SCRIPT_DIR/verify-harmony-hap.sh" \
      "$STAGE_DELIVERY/OpenLess_harmony_arm64-signed.app" \
      "$TOOLCHAIN" \
      "$VERSION" \
      "$VERSION_CODE" \
      "${VERIFY_COMMON[@]}"
  fi
fi

harmony_write_sha256sums "$STAGE_DELIVERY" "${DELIVER_FILES[@]}"
DELIVER_FILES+=(SHA256SUMS)

harmony_atomic_deliver "$STAGE_DELIVERY" "$DELIVERY_DIR" "${DELIVER_FILES[@]}"

echo "HarmonyOS packages verified and delivered to $DELIVERY_DIR (channel=$CHANNEL, buildMode=$BUILD_MODE)"
ls -l "$DELIVERY_DIR"
