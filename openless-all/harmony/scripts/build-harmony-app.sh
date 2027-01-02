#!/usr/bin/env bash
#
# The single native HarmonyOS build entry point.
#
#   bash openless-all/harmony/scripts/build-harmony-app.sh
#
# Builds the Rust cdylib (build-harmony-backend.sh), stages the Rime data, offline speech model and
# mobile-ime assets into a disposable copy of the ArkTS project, runs hvigor and
# signs the debug HAP when local debug material is present. package-harmony-hap.sh
# drives this script for the release/test channels and re-signs the artifact with
# the channel material afterwards, so the actual build lives here once.
#
# Platform layout: the ArkTS project is openless-all/harmony (HARMONY_ROOT) while
# the Rust, web and IME sources stay in openless-all/app (APP_ROOT). Every hvigor
# and cargo intermediate goes to OPENLESS_CACHE_ROOT so the checkout stays clean.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARMONY_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
ALL_ROOT="$(cd "$HARMONY_ROOT/.." && pwd)"
APP_ROOT="$ALL_ROOT/app"

CACHE_ROOT="${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}"
HARMONY_TOOLCHAIN="${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}"
export DEVECO_SDK_HOME="$HARMONY_TOOLCHAIN/sdk"
export DEVECO_NODE_HOME="$HARMONY_TOOLCHAIN/tool/node"
export NODE_HOME="$DEVECO_NODE_HOME"
export PATH="$HARMONY_TOOLCHAIN/bin:$DEVECO_NODE_HOME/bin:$PATH"
export HVIGOR_USER_HOME="$CACHE_ROOT/harmony/hvigor"
export npm_config_cache="$CACHE_ROOT/npm"
SIGNING_DIR="${OPENLESS_HARMONY_SIGNING_DIR:-$HOME/.local/share/harmony/signing/local-test}"
export OPENLESS_HARMONY_CLIPBOARD_ACCESS="${OPENLESS_HARMONY_CLIPBOARD_ACCESS:-0}"
case "$OPENLESS_HARMONY_CLIPBOARD_ACCESS" in
  0 | 1) ;;
  *)
    echo 'OPENLESS_HARMONY_CLIPBOARD_ACCESS must be 0 or 1' >&2
    exit 1
    ;;
esac

# Keep the debug HAP on the same versionCode ladder as the release packaging:
# a release build carries package-revision, and installing a lower code over it
# fails with 9568263 "install version downgrade" (the only workaround would be
# an uninstall, which wipes the device's app data). The revision file lives with
# the platform directories, not under app/.
APP_JSON="$HARMONY_ROOT/AppScope/app.json5"
VERSION_CODE="${OPENLESS_HARMONY_VERSION_CODE:-$(< "$ALL_ROOT/linux/host/package-revision")}"
VERSION_NAME="${OPENLESS_HARMONY_VERSION:-$(node -p "require('$APP_ROOT/package.json').version" | sed 's/[-+].*//')}"
case "$VERSION_CODE" in
  '' | *[!0-9]*)
    echo "versionCode must be a positive integer, got '$VERSION_CODE'" >&2
    exit 1
    ;;
esac
[ -n "$VERSION_NAME" ] || {
  echo 'cannot resolve the HarmonyOS versionName' >&2
  exit 1
}

APP_JSON_BACKUP="$(mktemp)"
cp "$APP_JSON" "$APP_JSON_BACKUP"
restore_app_json() {
  cp "$APP_JSON_BACKUP" "$APP_JSON"
  rm -f "$APP_JSON_BACKUP"
}
trap restore_app_json EXIT
python3 - "$APP_JSON" "$VERSION_CODE" "$VERSION_NAME" << 'PY'
import re, sys
path, code, name = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path).read()
text = re.sub(r'"versionCode":\s*\d+', '"versionCode": ' + code, text)
text = re.sub(r'"versionName":\s*"[^"]*"', '"versionName": "' + name + '"', text)
open(path, 'w').write(text)
PY

BUILD_PROJECT="${OPENLESS_HARMONY_BUILD_PROJECT:-$CACHE_ROOT/harmony/openless-project}"
export OPENLESS_RIME_PREFIX="${OPENLESS_RIME_PREFIX:-$CACHE_ROOT/mobile-rime/harmony/install}"
export OPENLESS_HARMONY_RIME_DATA="${OPENLESS_HARMONY_RIME_DATA:-$CACHE_ROOT/mobile-rime/data}"
# PR #1544: restored install/data caches do not prove that the working sources
# referenced by openless-predict.cmake exist or match upstream integrity hashes.
# Run the idempotent verifier/builder even when install markers are present.
python3 "$APP_ROOT/scripts/build-mobile-rime.py" harmony
mkdir -p "$BUILD_PROJECT" "$HVIGOR_USER_HOME" "$CACHE_ROOT/npm"
# Share the exact output directory with the backend subprocess AND staging.
# A caller-provided CARGO_TARGET_DIR must never compile one library and ship an older one.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$CACHE_ROOT/harmony/rust-target}"
bash "$HARMONY_ROOT/scripts/build-harmony-backend.sh"

# Build a disposable copy so every Hvigor intermediate stays in the shared cache.
# Exactly two positional arguments: the fork fix in c64083df unpacks
# `source, target = map(Path, sys.argv[1:])`, so a third path raises
# "too many values to unpack". Extra inputs (the mobile-ime tree) travel as an
# environment variable instead of another argument.
export OPENLESS_HARMONY_MOBILE_IME="${OPENLESS_HARMONY_MOBILE_IME:-$APP_ROOT/mobile-ime}"
python3 - "$HARMONY_ROOT" "$BUILD_PROJECT" << 'PY'
from pathlib import Path
import json, os, re, shutil, sys
source, target = map(Path, sys.argv[1:])
mobile_ime = Path(os.environ['OPENLESS_HARMONY_MOBILE_IME'])
# restool assigns numeric IDs again when resources are added. Hvigor can reuse
# unchanged ArkTS/protoBin with OLD inlined $r IDs against the NEW resource table
# (c_bg -> c_accent_emerald, c_card -> c_accent_indigo). Source sync alone is not
# invalidation. Never ship incremental ArkTS/resource artifacts across staging.
# Keep Cargo/Rime/oh_modules caches; only disposable project build state is reset.
for build_state in (target / 'entry/build', target / 'build', target / '.hvigor'):
    if build_state.exists():
        shutil.rmtree(build_state)
# Replace source-owned trees so removed modules and renamed resources (e.g.
# SVG to PNG with the same resource name) cannot survive a previous build.
for staged in (target / 'entry/src/main/ets', target / 'entry/src/main/resources'):
    if staged.exists():
        shutil.rmtree(staged)
shutil.copytree(source, target, dirs_exist_ok=True, ignore=shutil.ignore_patterns('.hvigor', 'build', 'oh_modules', 'local.properties'))
# The ArkWeb shell is gone: drop any bundle an older build staged, otherwise the
# reusable project directory keeps shipping ~40 MB of dead web assets.
stale_web = target / 'entry/src/main/resources/rawfile/web'
if stale_web.exists():
    shutil.rmtree(stale_web)
# The source manifest targets all three form factors. The standard local debug
# profile only grants phone/tablet; strip desktop declarations in its staged copy.
# With a 2-in-1 debug profile, opt in via OPENLESS_HARMONY_DESKTOP_PROFILE=1.
desktop_profile = os.environ.get('OPENLESS_HARMONY_STORE_SIGNING') or os.environ.get('OPENLESS_HARMONY_DESKTOP_PROFILE') == '1'
clipboard = os.environ['OPENLESS_HARMONY_CLIPBOARD_ACCESS'] == '1'
if not desktop_profile or clipboard:
    manifest = target / 'entry/src/main/module.json5'
    module = json.loads(re.sub(r'(?m)^[ \t]*//[^\n]*\n', '', manifest.read_text()))
    if not desktop_profile:
        # The standard local debug profile only grants phone/tablet, so drop the
        # desktop device type. Keep "floating" in supportWindowMode: tablets
        # support the top-right swipe freeform window and stripping it only
        # disabled that form factor.
        module['module']['deviceTypes'].remove('2in1')
    if clipboard:
        # The release manifest already declares the approved permission. Keep
        # staging idempotent; this switch only enables the guarded read feature.
        permissions = module['module']['requestPermissions']
        if not any(item['name'] == 'ohos.permission.READ_PASTEBOARD' for item in permissions):
            permissions.append({
                'name': 'ohos.permission.READ_PASTEBOARD',
                'reason': '$string:clipboard_reason',
                'usedScene': {'abilities': ['EntryAbility', 'OpenLessInputMethod'], 'when': 'inuse'},
            })
        flags = target / 'entry/src/main/resources/base/element/boolean.json'
        flags.write_text(json.dumps({'boolean': [{'name': 'ime_clipboard_auto_read', 'value': True}]}))
    manifest.write_text(json.dumps(module, ensure_ascii=False, indent=2) + '\n')
# mobile-ime is an app/ source tree; with the platform split the ArkTS project no
# longer sits beside it, so the path arrives through the environment.
shutil.copytree(mobile_ime, target / 'mobile-ime', dirs_exist_ok=True)
rime_assets = target / 'entry/src/main/resources/rawfile/rime'
if rime_assets.exists():
    shutil.rmtree(rime_assets)
shutil.copytree(Path(os.environ['OPENLESS_HARMONY_RIME_DATA']), rime_assets)
libs = target / 'entry/src/main/libs/arm64-v8a'
libs.mkdir(parents=True, exist_ok=True)
host_library = Path(os.environ['CARGO_TARGET_DIR']) / 'aarch64-unknown-linux-ohos/release/libopenless_harmony_host.so'
shutil.copy2(host_library, libs)
if (libs / host_library.name).read_bytes() != host_library.read_bytes():
    raise SystemExit('staged Rust host differs from the freshly built library')

PY
# Supply a prepared OLX directory or a trusted OpenLess Android package.
python3 "$SCRIPT_DIR/stage-native-ime.py" "${OPENLESS_HARMONY_NATIVE_IME:-$CACHE_ROOT/ime-assets/native-ime}" "$BUILD_PROJECT"
python3 "$SCRIPT_DIR/stage-offline-model.py" "$BUILD_PROJECT" "$CACHE_ROOT"
cd "$BUILD_PROJECT"
# ohpm keeps its cache under $OHPM_HOME (default ~/.ohpm). The CLI's `--cache`
# flag only exists in newer DevEco builds, so set the home instead of guessing
# which flag this toolchain has.
export OHPM_HOME="${OHPM_HOME:-$CACHE_ROOT/harmony/ohpm}"
ohpm install --all
# `HVIGOR_JS` lets a runner without DevEco drive the standalone hvigor CLI; the
# DevEco install keeps using its own `hvigorw` wrapper.
if [ -n "${HVIGOR_JS:-}" ]; then
  HVIGOR=(node "$HVIGOR_JS")
else
  HVIGOR=(hvigorw)
fi
# AppGallery only accepts an App Pack (`.app`), never a bare `.hap`. hvigor
# cannot write a signingConfig from CI: `storePassword`/`keyPassword` must be the
# IDE-encrypted material (>= 32 chars), so the pack stays unsigned here and
# ../harmony/scripts/sign-harmony-hap.py signs it afterwards with `hap-sign-tool`.
"${HVIGOR[@]}" --mode module -p product=default -p module=entry@default -p buildMode=debug assembleHap --no-daemon
printf '\nHAP output: %s/entry/build/default/outputs/default/\n' "$BUILD_PROJECT"
python3 "$HARMONY_ROOT/scripts/verify-harmony-resource-ids.py" "$BUILD_PROJECT"

if [ -n "${OPENLESS_HARMONY_STORE_SIGNING:-}" ]; then
  # `--mode project`: `assembleApp` is a project-level task and is invisible in
  # module mode ("Task [ 'assembleApp' ] was not found in the project").
  "${HVIGOR[@]}" --mode project -p product=default -p buildMode=release assembleApp --no-daemon
  printf 'App Pack output: %s/build/outputs/default/\n' "$BUILD_PROJECT"
fi

if [[ -f "$SIGNING_DIR/debug.cer" && -f "$SIGNING_DIR/debug.p7b" ]]; then
  python3 "$HARMONY_ROOT/scripts/sign-harmony-hap.py" "$HARMONY_TOOLCHAIN" "$SIGNING_DIR" "$BUILD_PROJECT/entry/build/default/outputs/default"
fi
