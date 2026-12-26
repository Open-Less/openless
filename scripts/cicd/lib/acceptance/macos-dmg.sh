#!/usr/bin/env bash
# Run only on an ephemeral Apple silicon runner with a fresh login and no installed OpenLess.
set -euo pipefail
artifact=${1:?downloaded package directory}
version=${2:?package version}
[[ "$(uname -m)" == arm64 ]]
[[ ! -e /tmp/com_openless_app_si.sock ]] || { echo "The test login is already in use" >&2; exit 1; }
dmg=$(find "$artifact" -type f -name "OpenLess_${version}_aarch64.dmg" -print)
test -f "$dmg"
shasum -a 256 "$dmg"
hdiutil verify "$dmg"
work=$(mktemp -d)
mount="$work/volume"
mkdir "$mount" "$work/home"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg"
trap 'hdiutil detach "$mount" >/dev/null' EXIT
app="$work/OpenLess.app"
ditto "$mount/OpenLess.app" "$app"
cmp "$mount/OpenLess.app/Contents/MacOS/openless" "$app/Contents/MacOS/openless"
codesign --verify --deep --strict --verbose=2 "$app"
lipo -verify_arch arm64 "$app/Contents/MacOS/openless"
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")" == com.openless.app ]]
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" == "$version" ]]
python3 "$(dirname "$0")/macos-profile.py" "$app/Contents/MacOS/openless" "$work/home"
