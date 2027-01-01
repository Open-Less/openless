#!/usr/bin/env bash
# Build the GPUI application. Use the existing installer toolchain only for
# bundle metadata, Apple signing/notarization and the Finder disk image.
set -euo pipefail
caller_pwd="$PWD"
cd "$(dirname "$0")/.."
MACOS_ROOT="$PWD"
REPO_ROOT="$(cd "$MACOS_ROOT/../.." && pwd)"
DESKTOP_ROOT="$REPO_ROOT/apps/desktop"
PACKAGING_ROOT="$REPO_ROOT/packaging/desktop"
source ./scripts/macos-build-env.sh
export MACOSX_DEPLOYMENT_TARGET=14.0
if [[ -n ${CARGO_TARGET_DIR:-} ]]; then
  if [[ $CARGO_TARGET_DIR != /* ]]; then
    CARGO_TARGET_DIR="$caller_pwd/$CARGO_TARGET_DIR"
  fi
else
  CARGO_TARGET_DIR="$DESKTOP_ROOT/target"
fi
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(cd "$CARGO_TARGET_DIR" && pwd)
export CARGO_TARGET_DIR
export OPENLESS_BUNDLE_ID=${OPENLESS_BUNDLE_ID:-com.openless.app}
export OPENLESS_APP_DIR_NAME=${OPENLESS_APP_DIR_NAME:-OpenLess}
if [[ -z ${APPLE_CERTIFICATE:-} && -z ${APPLE_SIGNING_IDENTITY:-} ]]; then
  export APPLE_SIGNING_IDENTITY=-
fi
case "$(uname -m)" in
  arm64) arch=aarch64; dmg_arch=aarch64 ;;
  x86_64) arch=x86_64; dmg_arch=x64 ;;
  *) echo "Unsupported macOS architecture" >&2; exit 1 ;;
esac
if [[ ${OPENLESS_TARGET_ARCH:-$arch} != "$arch" ]]; then
  echo "Use a matching macOS runner for $OPENLESS_TARGET_ARCH" >&2
  exit 1
fi
profile=release
cargo_args=(--release)
bundle_args=(bundle --ci --no-binary-patching --bundles app,dmg)
if [[ ${OPENLESS_BUILD_MODE:-release} == debug ]]; then
  profile=debug
  cargo_args=()
  bundle_args=(bundle --ci --no-binary-patching --debug --bundles app)
fi
version=$(cat "$REPO_ROOT/VERSION")
bundle="$CARGO_TARGET_DIR/$profile/bundle"
app="$bundle/macos/$OPENLESS_APP_DIR_NAME.app"
info="$app/Contents/Info.plist"
dmg="$bundle/dmg/${OPENLESS_APP_DIR_NAME}_${version}_${dmg_arch}.dmg"
archive="$bundle/macos/OpenLess_$arch.app.tar.gz"
if [[ ${INSTALL:-0} == 1 && $OPENLESS_BUNDLE_ID != com.openless.app ]]; then
  echo "Personal builds are left in the bundle directory." >&2
  exit 1
fi
# The build script validates both installation namespace components before
# they are used to construct output paths.
env -u TAURI_SIGNING_PRIVATE_KEY -u TAURI_SIGNING_PRIVATE_KEY_PASSWORD -u TAURI_SIGNING_PRIVATE_KEY_PATH \
  cargo build --locked --timings --manifest-path "$DESKTOP_ROOT/Cargo.toml" --bin openless ${cargo_args[@]+"${cargo_args[@]}"}
node "$DESKTOP_ROOT/scripts/notices.mjs" "$CARGO_TARGET_DIR/native-licenses" "$arch-apple-darwin"
overlay=$(node - <<'JS'
const { CARGO_TARGET_DIR, OPENLESS_APP_DIR_NAME: productName, OPENLESS_BUNDLE_ID: identifier } = process.env;
const resources = {};
for(const name of ['LICENSE','THIRD-PARTY.txt']) {
  resources[CARGO_TARGET_DIR + '/native-licenses/' + name] = 'licenses/' + name;
}
console.log(JSON.stringify({
  identifier, productName,
  bundle: { resources },
}));
JS
)
bundle_args+=(--config "$overlay")
node - "$app" "$dmg" "$archive" <<'JS'
const fs = require('node:fs');
const [, , app, dmg, archive] = process.argv;
fs.rmSync(app, { recursive: true, force: true });
fs.rmSync(dmg, { force: true });
// Only official release bundles produce an updater archive.
if (process.env.OPENLESS_BUNDLE_ID === 'com.openless.app' && process.env.OPENLESS_BUILD_MODE !== 'debug') {
  for (const file of [archive, archive + '.sig']) fs.rmSync(file, { force: true });
}
JS
cli="$PACKAGING_ROOT/node_modules/.bin/tauri"
if [[ ! -x "$cli" ]]; then
  echo "Missing Tauri CLI at $cli (run npm ci in $PACKAGING_ROOT)" >&2
  exit 1
fi
bundle_desktop() {
  (cd "$DESKTOP_ROOT" && "$cli" "$@")
}
if [[ "$arch" == aarch64 && "$profile" == release && "$OPENLESS_APP_DIR_NAME" == OpenLess ]]; then
  layout=$(mktemp -d "${TMPDIR:-/tmp}/openless-dmg-python.XXXXXX")
  trap 'python3 -c "import shutil, sys; shutil.rmtree(sys.argv[1])" "$layout"' EXIT
  python3 -m venv "$layout"
  python="$layout/bin/python3"
  "$python" -m pip install --quiet --disable-pip-version-check --only-binary=:all: --no-deps \
    --require-hashes -r ./scripts/macos-dmg-requirements.txt
  CI=true TAURI_BUNDLER_DMG_IGNORE_CI=false \
    OPENLESS_DMG_LAYOUT_PYTHON="$python" OPENLESS_DMG_LAYOUT_STAMP="$layout/layout-applied" \
    PATH="$MACOS_ROOT/scripts/macos-dmg-bin:$PATH" bundle_desktop "${bundle_args[@]}"
  test -s "$layout/layout-applied"
  "$python" ./scripts/macos-dmg-layout.py verify "$dmg"
else
  bundle_desktop "${bundle_args[@]}"
fi
test -x "$app/Contents/MacOS/openless"
test ! -e "$app/Contents/MacOS/openless-native-capsule"
test -s "$app/Contents/Resources/licenses/LICENSE"
test -s "$app/Contents/Resources/licenses/THIRD-PARTY.txt"
test -s "$app/Contents/Resources/licenses/micyou/LICENSE"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$info")" = "$OPENLESS_BUNDLE_ID"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$info")" = "$version"
bash ./scripts/check-macos-audio-usage-description.sh "$info"
codesign -d --entitlements :- "$app" 2>/dev/null | grep -q 'com.apple.security.device.audio-input'
codesign --verify --deep --strict --verbose=2 "$app"
if otool -L "$app/Contents/MacOS/openless" | grep -q 'WebKit.framework'; then
  echo 'Unexpected WebKit linkage in the native desktop' >&2
  exit 1
fi
if [[ $profile == release ]]; then
  test -s "$dmg"
  if [[ -n ${APPLE_CERTIFICATE:-} || ${APPLE_SIGNING_IDENTITY:--} != - ]] &&
    { [[ -n ${APPLE_ID:-} && -n ${APPLE_PASSWORD:-} && -n ${APPLE_TEAM_ID:-} ]] ||
      [[ -n ${APPLE_API_KEY:-} && -n ${APPLE_API_ISSUER:-} ]]; }; then
    spctl --assess --type execute --verbose=2 "$app"
    xcrun stapler validate "$app"
    xcrun stapler validate "$dmg"
  fi
  if [[ $OPENLESS_BUNDLE_ID == com.openless.app ]]; then
    COPYFILE_DISABLE=1 /usr/bin/tar --no-xattrs -czf "$archive" -C "$bundle/macos" "$OPENLESS_APP_DIR_NAME.app"
    if [[ -n ${TAURI_SIGNING_PRIVATE_KEY:-} || -n ${TAURI_SIGNING_PRIVATE_KEY_PATH:-} ]]; then
      node "$DESKTOP_ROOT/scripts/sign-update.mjs" darwin "$arch" "$archive"
    fi
  fi
fi
if [[ ${INSTALL:-0} == 1 ]]; then
  dest=/Applications/OpenLess.app
  if pgrep -f "^$dest/Contents/MacOS/openless([[:space:]]|$)" >/dev/null; then
    echo "Quit the installed OpenLess application before replacing it." >&2
    exit 1
  fi
  staging=$(mktemp -d /Applications/.openless-install.XXXXXX)
  ditto "$app" "$staging/OpenLess.app"
  codesign --verify --deep --strict "$staging/OpenLess.app"
  if [[ -e "$dest" ]]; then mv "$dest" "$staging/previous.app"; fi
  if ! mv "$staging/OpenLess.app" "$dest"; then
    [[ ! -d "$staging/previous.app" ]] || mv "$staging/previous.app" "$dest"
    exit 1
  fi
  python3 -c 'import shutil, sys; shutil.rmtree(sys.argv[1])' "$staging"
fi
printf '%s\n' "$app"
