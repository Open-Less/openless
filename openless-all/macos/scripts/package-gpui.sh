#!/usr/bin/env bash
set -euo pipefail

binary=${1:?expected the release binary}
output=${2:?expected an isolated output directory}
platform=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${RUN_ROOT:?}/bundle.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
name=${OPENLESS_APP_DIR_NAME:-OpenLess GPUI Dev}
app="$work/$name.app"
contents="$app/Contents"
resources="$contents/Resources"
mkdir -p "$contents/MacOS" "$resources/licenses/micyou" "$output"
cp "$platform/../app/crates/openless-gpui/resources/icons-LICENSE" "$resources/licenses/"
install -m 755 "$binary" "$contents/MacOS/openless"
cp "$platform/src-tauri/icons/icon.icns" "$resources/"
cp "$platform/../app/crates/micyou-dsp"/LICENSE* "$resources/licenses/micyou/"
cp "$platform/../app/crates/micyou-dsp/UPSTREAM.md" "$resources/licenses/micyou/"
python3 - "$platform" "$contents" <<'PY'
import os, pathlib, plistlib, sys, tomllib

platform, contents = map(pathlib.Path, sys.argv[1:])
version = tomllib.loads((platform / "../app/crates/openless-gpui/Cargo.toml").read_text())["package"]["version"]
name = contents.parent.stem
info = plistlib.loads((platform / "Info.plist").read_bytes())
info.update(
    CFBundleIdentifier=os.getenv("OPENLESS_BUNDLE_ID", "com.openless.app.gpui.dev"),
    CFBundleDisplayName=name,
    CFBundleName=name,
    CFBundleExecutable="openless",
    CFBundlePackageType="APPL",
    CFBundleIconFile="icon.icns",
    CFBundleVersion=version.split("-")[0],
    CFBundleShortVersionString=version,
    NSHighResolutionCapable=True,
    LSMinimumSystemVersion=os.getenv("MACOSX_DEPLOYMENT_TARGET", "14.0"),
)
(contents / "Info.plist").write_bytes(plistlib.dumps(info))
PY
codesign --force --sign - --entitlements "$platform/Entitlements.plist" "$app"
codesign --verify --strict "$app"
ln -s /Applications "$work/Applications"
dmg="$output/OpenLess-GPUI-$(uname -m).dmg"
hdiutil create -volname "$name" -srcfolder "$work" -format UDZO "$dmg"
for attempt in 1 2 3 4 5; do
  if hdiutil verify "$dmg" > "$RUN_ROOT/verify.log" 2>&1; then break; fi
  if [[ "$attempt" == 5 ]] || ! grep -q 'Resource temporarily unavailable' "$RUN_ROOT/verify.log"; then
    cat "$RUN_ROOT/verify.log" >&2
    exit 1
  fi
  sleep "$attempt"
done
mount="$RUN_ROOT/verified-dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg"
trap 'hdiutil detach "$mount"; rm -rf "$work"' EXIT
codesign --verify --strict "$mount/$name.app"
cmp "$contents/MacOS/openless" "$mount/$name.app/Contents/MacOS/openless"
hdiutil detach "$mount"
trap 'rm -rf "$work"' EXIT
mv "$app" "$RUN_ROOT/OpenLess.app"
