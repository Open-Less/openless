#!/usr/bin/env bash
set -euo pipefail

binary=${1:?expected the release binary}
output=${2:?expected an isolated output directory}
platform=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${RUN_ROOT:?}/bundle.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
contents="$work/OpenLess.app/Contents"
resources="$contents/Resources"
mkdir -p "$contents/MacOS" "$resources/licenses/micyou" "$output"
install -m 755 "$binary" "$contents/MacOS/openless"
cp "$platform/src-tauri/icons/icon.icns" "$resources/"
cp "$platform/../app/crates/micyou-dsp"/LICENSE* "$resources/licenses/micyou/"
cp "$platform/../app/crates/micyou-dsp/UPSTREAM.md" "$resources/licenses/micyou/"
python3 - "$platform" "$contents" <<'PY'
import json, pathlib, plistlib, sys

platform, contents = map(pathlib.Path, sys.argv[1:])
config = json.loads((platform / "src-tauri/tauri.conf.json").read_text())
info = plistlib.loads((platform / "Info.plist").read_bytes())
info.update(
    CFBundleIdentifier=config["identifier"],
    CFBundleDisplayName=config["productName"],
    CFBundleName=config["productName"],
    CFBundleExecutable="openless",
    CFBundlePackageType="APPL",
    CFBundleIconFile="icon.icns",
    CFBundleVersion=config["version"].split("-")[0],
    CFBundleShortVersionString=config["version"],
    NSHighResolutionCapable=True,
    LSMinimumSystemVersion=config["bundle"]["macOS"]["minimumSystemVersion"],
)
(contents / "Info.plist").write_bytes(plistlib.dumps(info))
PY
codesign --force --sign - --entitlements "$platform/Entitlements.plist" "$work/OpenLess.app"
codesign --verify --strict "$work/OpenLess.app"
ln -s /Applications "$work/Applications"
dmg="$output/OpenLess-GPUI-$(uname -m).dmg"
hdiutil create -volname OpenLess -srcfolder "$work" -format UDZO "$dmg"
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
codesign --verify --strict "$mount/OpenLess.app"
cmp "$contents/MacOS/openless" "$mount/OpenLess.app/Contents/MacOS/openless"
hdiutil detach "$mount"
trap 'rm -rf "$work"' EXIT
mv "$work/OpenLess.app" "$RUN_ROOT/OpenLess.app"
