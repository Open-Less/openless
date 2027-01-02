#!/bin/bash
# Assemble an existing binary. Signing must be explicit, including local ad-hoc use.
set -euo pipefail
[[ $# == 4 ]] || { echo "Usage: bundle.sh EXECUTABLE ICON.icns VERSION DESTINATION.app" >&2; exit 2; }
: "${APPLE_SIGNING_IDENTITY:?Set a signing identity or use - for a local test}"
here=$(cd "$(dirname "$0")" && pwd)
binary=$1 icon=$2 version=$3 destination=$4
[[ -x "$binary" && -f "$icon" && "$icon" == *.icns && "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
    { echo "Expected an executable, an ICNS icon and a numeric three-part version." >&2; exit 2; }
[[ "$destination" == *.app && ! -e "$destination" && ! -L "$destination" ]] ||
    { echo "Supply a new .app destination." >&2; exit 2; }
mkdir -p "$(dirname "$destination")"
stage=$(mktemp -d "$(dirname "$destination")/.openless.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
iconutil --convert iconset --output "$stage/verify.iconset" "$icon"
app="$stage/OpenLess.app"
mkdir -p "$app/Contents/"{MacOS,Resources}
install -m 755 "$binary" "$app/Contents/MacOS/OpenLess"
install -m 644 "$icon" "$app/Contents/Resources/OpenLess.icns"
plist="$app/Contents/Info.plist"
install -m 644 "$here/Info.plist" "$plist"
plutil -replace CFBundleShortVersionString -string "$version" "$plist"
plutil -replace CFBundleVersion -string "$version" "$plist"
plutil -lint "$plist" "$here/OpenLess.entitlements"
codesign --force --options runtime --sign "$APPLE_SIGNING_IDENTITY" \
    --entitlements "$here/OpenLess.entitlements" "$app"
codesign --verify --strict --deep "$app"
mv "$app" "$destination"
