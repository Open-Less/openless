#!/usr/bin/env bash
# Stage and build unsigned HarmonyOS HAP / App Pack artifacts in a unique per-run
# staging directory without modifying source files or calling openless-all/app/package.json.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARMONY_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$HARMONY_ROOT/../.." && pwd)"

# shellcheck source=harmony-common.sh
source "$SCRIPT_DIR/harmony-common.sh"

harmony_resolve_cache_root
WORKTREE_KEY="$(harmony_worktree_key "$HARMONY_ROOT")"

CHANNEL_INPUT="${OPENLESS_HARMONY_CHANNEL:-none}"
harmony_resolve_channel_policy "$CHANNEL_INPUT" "${OPENLESS_HARMONY_BUILD_MODE:-}"

if [ -n "${OPENLESS_HARMONY_ASSEMBLE_APP:-}" ]; then
  harmony_validate_bool_flag OPENLESS_HARMONY_ASSEMBLE_APP "$OPENLESS_HARMONY_ASSEMBLE_APP"
  if [ "$OPENLESS_HARMONY_ASSEMBLE_APP" -eq 1 ] && [ "$BUILD_MODE" != "release" ]; then
    echo "error: OPENLESS_HARMONY_ASSEMBLE_APP=1 requires buildMode=release (channel=$CHANNEL, buildMode=$BUILD_MODE)" >&2
    exit 1
  fi
  ASSEMBLE_APP="$OPENLESS_HARMONY_ASSEMBLE_APP"
fi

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
EXPECTED_BUNDLE="${OPENLESS_HARMONY_BUNDLE_NAME:-openless.hm.com}"

HARMONY_TOOLCHAIN="$(harmony_abspath "${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}")"
[ -d "$HARMONY_TOOLCHAIN/sdk" ] || {
  echo "error: missing HarmonyOS SDK at $HARMONY_TOOLCHAIN (set OPENLESS_HARMONY_TOOLCHAIN)" >&2
  exit 1
}

export DEVECO_SDK_HOME="$HARMONY_TOOLCHAIN/sdk"
export DEVECO_NODE_HOME="$HARMONY_TOOLCHAIN/tool/node"
export NODE_HOME="$DEVECO_NODE_HOME"
if [ -d "$DEVECO_NODE_HOME/bin" ]; then
  PATH="$DEVECO_NODE_HOME/bin:$PATH"
fi
if [ -d "$HARMONY_TOOLCHAIN/bin" ]; then
  PATH="$HARMONY_TOOLCHAIN/bin:$PATH"
fi
export PATH
export HVIGOR_USER_HOME="${HVIGOR_USER_HOME:-$CACHE_ROOT/harmony/hvigor}"
export OHPM_HOME="${OHPM_HOME:-$CACHE_ROOT/harmony/ohpm}"
export npm_config_cache="${npm_config_cache:-$CACHE_ROOT/npm}"

HVIGOR_BIN="${HVIGOR_JS:-}"
if [ -z "$HVIGOR_BIN" ] && [ -f "$HARMONY_TOOLCHAIN/standalone-hvigor/node_modules/@ohos/hvigor/bin/hvigor.js" ]; then
  HVIGOR_BIN="$HARMONY_TOOLCHAIN/standalone-hvigor/node_modules/@ohos/hvigor/bin/hvigor.js"
fi
if [ -n "$HVIGOR_BIN" ]; then
  [ -f "$HVIGOR_BIN" ] || {
    echo "error: HVIGOR_JS does not exist: $HVIGOR_BIN" >&2
    exit 1
  }
  command -v node > /dev/null 2>&1 || {
    echo "error: node is required to execute $HVIGOR_BIN" >&2
    exit 1
  }
  HVIGOR=(node "$HVIGOR_BIN")
elif command -v hvigorw > /dev/null 2>&1; then
  HVIGOR=(hvigorw)
else
  echo "error: no hvigor available; install the SDK with $SCRIPT_DIR/prepare-harmony-sdk.sh or set OPENLESS_HARMONY_TOOLCHAIN" >&2
  exit 1
fi

command -v ohpm > /dev/null 2>&1 || {
  echo "error: ohpm not found on PATH (expected under $HARMONY_TOOLCHAIN/bin)" >&2
  exit 1
}

HANDOFF_DIR="${OPENLESS_HARMONY_HANDOFF_DIR:-}"
OUTPUT_ROOT=""
if [ -n "$HANDOFF_DIR" ]; then
  HANDOFF_DIR="$(harmony_abspath "$HANDOFF_DIR")"
  [ -d "$HANDOFF_DIR" ] || {
    echo "error: OPENLESS_HARMONY_HANDOFF_DIR is not an existing directory: $HANDOFF_DIR" >&2
    exit 1
  }
  if [ -n "$(ls -A "$HANDOFF_DIR" 2> /dev/null || true)" ]; then
    echo "error: OPENLESS_HARMONY_HANDOFF_DIR must be empty: $HANDOFF_DIR" >&2
    exit 1
  fi
else
  OUTPUT_ROOT="$(harmony_abspath "${OPENLESS_HARMONY_OUTPUT:-$CACHE_ROOT/harmony/packages}")"
  harmony_validate_output_root "$OUTPUT_ROOT" "$HARMONY_ROOT" "$WEB_DIST"
fi

# Stage the shared mobile IME sources and their prebuilt Rime assets.
MOBILE_RIME_SCRIPT="${OPENLESS_MOBILE_RIME_SCRIPT:-$REPO_ROOT/scripts/mobile/build-mobile-rime.py}"
MOBILE_IME_DIR="${OPENLESS_MOBILE_IME_DIR:-$REPO_ROOT/platforms/mobile-ime}"
export OPENLESS_RIME_PREFIX="${OPENLESS_RIME_PREFIX:-$CACHE_ROOT/mobile-rime/harmony/install}"
RIME_DATA_DIR="${OPENLESS_RIME_DATA_DIR:-$CACHE_ROOT/mobile-rime/data}"

if [ ! -f "$OPENLESS_RIME_PREFIX/lib/librime.a" ] \
  || [ ! -f "$RIME_DATA_DIR/openless-data-version.txt" ] \
  || [ ! -f "$RIME_DATA_DIR/manifest.json" ]; then
  [ -f "$MOBILE_RIME_SCRIPT" ] || {
    echo "error: missing mobile Rime build script: $MOBILE_RIME_SCRIPT (set OPENLESS_MOBILE_RIME_SCRIPT)" >&2
    exit 1
  }
  python3 "$MOBILE_RIME_SCRIPT" harmony
fi
[ -f "$OPENLESS_RIME_PREFIX/lib/librime.a" ] || {
  echo "error: missing librime.a under $OPENLESS_RIME_PREFIX/lib" >&2
  exit 1
}
[ -f "$RIME_DATA_DIR/manifest.json" ] && [ -f "$RIME_DATA_DIR/openless-data-version.txt" ] || {
  echo "error: incomplete Rime data directory at $RIME_DATA_DIR" >&2
  exit 1
}
[ -d "$MOBILE_IME_DIR" ] || {
  echo "error: missing shared mobile-ime directory: $MOBILE_IME_DIR (set OPENLESS_MOBILE_IME_DIR)" >&2
  exit 1
}

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$CACHE_ROOT/harmony/worktrees/$WORKTREE_KEY/rust-target}"
OPENLESS_HARMONY_TOOLCHAIN="$HARMONY_TOOLCHAIN" bash "$SCRIPT_DIR/build-harmony-backend.sh"

RUST_LIB="$CARGO_TARGET_DIR/aarch64-unknown-linux-ohos/release/libopenless_harmony_host.so"
[ -s "$RUST_LIB" ] || {
  echo "error: missing or empty compiled HarmonyOS Rust host library: $RUST_LIB" >&2
  exit 1
}

STAGE_PARENT="${OPENLESS_HARMONY_STAGE_PARENT:-$CACHE_ROOT/harmony/staging}"
mkdir -p "$STAGE_PARENT" "$HVIGOR_USER_HOME" "$OHPM_HOME" "$npm_config_cache"
RUN_STAGE="$(mktemp -d "$STAGE_PARENT/frontend-XXXXXX")"
trap 'rm -rf "$RUN_STAGE"' EXIT

BUILD_PROJECT="$RUN_STAGE/project"

python3 - \
  "$HARMONY_ROOT" "$BUILD_PROJECT" "$MOBILE_IME_DIR" "$RIME_DATA_DIR" "$RUST_LIB" \
  "$EXPECTED_BUNDLE" "$VERSION" "$VERSION_CODE" "$OPENLESS_HARMONY_CLIPBOARD_ACCESS" << 'PY'
import json, os, re, shutil, sys
from pathlib import Path

(
    source_arg,
    target_arg,
    mobile_ime_arg,
    rime_data_arg,
    rust_lib_arg,
    expected_bundle,
    version_name,
    version_code,
    clipboard_flag,
) = sys.argv[1:10]

source = Path(source_arg)
target = Path(target_arg)
mobile_ime = Path(mobile_ime_arg)
rime_data = Path(rime_data_arg)
rust_lib = Path(rust_lib_arg)

def ignore_names(directory, names):
    rel = Path(directory).resolve()
    ignored = {'.hvigor', 'build', 'oh_modules', 'local.properties', '__pycache__'}
    if rel == (source / 'rust').resolve():
        ignored.add('target')
    return [n for n in names if n in ignored]

shutil.copytree(source, target, ignore=ignore_names)

# Stamp version metadata ONLY inside staging; never mutate tracked AppScope/app.json5.
app_json5 = target / 'AppScope/app.json5'
if not app_json5.is_file():
    sys.exit(f'error: missing staged AppScope/app.json5 at {app_json5}')
os.chmod(app_json5, 0o644)
app_text = app_json5.read_text(encoding='utf-8')
bundle_match = re.search(r'"bundleName"\s*:\s*"([^"]+)"', app_text)
if not bundle_match or bundle_match.group(1) != expected_bundle:
    found = bundle_match.group(1) if bundle_match else '<missing>'
    sys.exit(f'error: staged AppScope/app.json5 bundleName is {found!r}, expected {expected_bundle!r}')
app_text, code_count = re.subn(r'("versionCode"\s*:\s*)\d+', r'\g<1>' + version_code, app_text)
app_text, name_count = re.subn(r'("versionName"\s*:\s*)"[^"]*"', r'\g<1>"' + version_name + '"', app_text)
if code_count != 1 or name_count != 1:
    sys.exit(f'error: failed to stamp versionCode/versionName cleanly in {app_json5} (code={code_count}, name={name_count})')
app_json5.write_text(app_text, encoding='utf-8')

if clipboard_flag == '1':
    manifest = target / 'entry/src/main/module.json5'
    os.chmod(manifest, 0o644)
    module = json.loads(manifest.read_text(encoding='utf-8'))
    perms = module['module'].setdefault('requestPermissions', [])
    if not any(p.get('name') == 'ohos.permission.READ_PASTEBOARD' for p in perms):
        perms.append({
            'name': 'ohos.permission.READ_PASTEBOARD',
            'reason': '$string:clipboard_reason',
            'usedScene': {'abilities': ['EntryAbility', 'OpenLessInputMethod'], 'when': 'inuse'},
        })
    manifest.write_text(json.dumps(module, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    flags = target / 'entry/src/main/resources/base/element/boolean.json'
    os.chmod(flags, 0o644)
    flags.write_text(
        json.dumps({'boolean': [{'name': 'ime_clipboard_auto_read', 'value': True}]}, indent=2) + '\n',
        encoding='utf-8',
    )

shutil.copytree(mobile_ime, target / 'mobile-ime')
shutil.copytree(rime_data, target / 'entry/src/main/resources/rawfile/rime')

# Ensure rawfile/web starts clean before harmony-web-dist.py stages verified assets.
web_target = target / 'entry/src/main/resources/rawfile/web'
if web_target.exists():
    shutil.rmtree(web_target)

libs = target / 'entry/src/main/libs/arm64-v8a'
libs.mkdir(parents=True, exist_ok=True)
shutil.copyfile(rust_lib, libs / 'libopenless_harmony_host.so')
os.chmod(libs / 'libopenless_harmony_host.so', 0o644)
PY

STAGE_WEB_FLAGS=()
if [ "$OPENLESS_HARMONY_STARTUP_PROBES" -eq 1 ]; then
  STAGE_WEB_FLAGS+=(--enable-probes)
fi
if [ "$PROBES_ALLOWED" -eq 0 ]; then
  STAGE_WEB_FLAGS+=(--forbid-probes)
fi
python3 "$SCRIPT_DIR/harmony-web-dist.py" stage-dist \
  "$WEB_DIST" \
  "$BUILD_PROJECT/entry/src/main/resources/rawfile/web" \
  ${STAGE_WEB_FLAGS[@]+"${STAGE_WEB_FLAGS[@]}"}

(
  cd "$BUILD_PROJECT"
  ohpm install --all
  "${HVIGOR[@]}" --mode module -p product=default -p module=entry@default -p buildMode="$BUILD_MODE" assembleHap --no-daemon
  if [ "$ASSEMBLE_APP" -eq 1 ]; then
    "${HVIGOR[@]}" --mode project -p product=default -p buildMode=release assembleApp --no-daemon
  fi
)

# Strictly verify exactly one freshly produced unsigned HAP (and one unsigned .app when enabled).
HAP_OUT_DIR="$BUILD_PROJECT/entry/build/default/outputs/default"
HAP_MATCHES=()
for f in "$HAP_OUT_DIR"/*-unsigned.hap; do
  [ -f "$f" ] && HAP_MATCHES+=("$f")
done
if [ "${#HAP_MATCHES[@]}" -ne 1 ]; then
  echo "error: expected exactly 1 unsigned HAP in $HAP_OUT_DIR, found ${#HAP_MATCHES[@]}" >&2
  exit 1
fi
UNSIGNED_HAP="${HAP_MATCHES[0]}"

UNSIGNED_APP=""
if [ "$ASSEMBLE_APP" -eq 1 ]; then
  APP_OUT_DIR="$BUILD_PROJECT/build/outputs/default"
  APP_MATCHES=()
  for f in "$APP_OUT_DIR"/*-unsigned.app; do
    [ -f "$f" ] && APP_MATCHES+=("$f")
  done
  if [ "${#APP_MATCHES[@]}" -ne 1 ]; then
    echo "error: expected exactly 1 unsigned App Pack (.app) in $APP_OUT_DIR, found ${#APP_MATCHES[@]}" >&2
    exit 1
  fi
  UNSIGNED_APP="${APP_MATCHES[0]}"
fi

if [ -n "$HANDOFF_DIR" ]; then
  cp "$UNSIGNED_HAP" "$HANDOFF_DIR/entry-default-unsigned.hap"
  chmod 0644 "$HANDOFF_DIR/entry-default-unsigned.hap"
  if [ -n "$UNSIGNED_APP" ]; then
    cp "$UNSIGNED_APP" "$HANDOFF_DIR/openless-default-unsigned.app"
    chmod 0644 "$HANDOFF_DIR/openless-default-unsigned.app"
  fi
  echo "Staged unsigned HarmonyOS artifacts in handoff directory (buildMode=$BUILD_MODE, assembleApp=$ASSEMBLE_APP)"
  exit 0
fi

# Standalone invocation: verify unsigned outputs inside staging, then atomically deliver
# into an isolated unsigned/<buildMode>/<version>-<code/> directory without signing.
STAGE_DELIVERY="$RUN_STAGE/delivery"
mkdir -p "$STAGE_DELIVERY"
cp "$UNSIGNED_HAP" "$STAGE_DELIVERY/OpenLess_harmony_arm64.hap"
DELIVER_FILES=(OpenLess_harmony_arm64.hap)

VERIFY_FLAGS=(--allow-unsigned --expected-build-mode "$BUILD_MODE")
if [ "$PROBES_ALLOWED" -eq 0 ]; then
  VERIFY_FLAGS+=(--forbid-probes)
fi

bash "$SCRIPT_DIR/verify-harmony-hap.sh" \
  "$STAGE_DELIVERY/OpenLess_harmony_arm64.hap" \
  "$HARMONY_TOOLCHAIN" \
  "$VERSION" \
  "$VERSION_CODE" \
  "${VERIFY_FLAGS[@]}"

if [ -n "$UNSIGNED_APP" ]; then
  cp "$UNSIGNED_APP" "$STAGE_DELIVERY/OpenLess_harmony_arm64-unsigned.app"
  bash "$SCRIPT_DIR/verify-harmony-hap.sh" \
    "$STAGE_DELIVERY/OpenLess_harmony_arm64-unsigned.app" \
    "$HARMONY_TOOLCHAIN" \
    "$VERSION" \
    "$VERSION_CODE" \
    --allow-unsigned --forbid-probes --expected-build-mode release
  DELIVER_FILES+=(OpenLess_harmony_arm64-unsigned.app)
fi

harmony_write_sha256sums "$STAGE_DELIVERY" "${DELIVER_FILES[@]}"
DELIVER_FILES+=(SHA256SUMS)

DELIVERY_DIR="$OUTPUT_ROOT/unsigned/${BUILD_MODE}/${VERSION}-${VERSION_CODE}"
harmony_atomic_deliver "$STAGE_DELIVERY" "$DELIVERY_DIR" "${DELIVER_FILES[@]}"

echo "Unsigned HarmonyOS artifacts delivered to $DELIVERY_DIR (not directly installable without signing; use package-harmony-hap.sh for debug/test/release)"
ls -l "$DELIVERY_DIR"
