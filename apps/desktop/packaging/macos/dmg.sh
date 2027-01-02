#!/bin/bash
# Package the already verified app. Do not change or rebuild the executable.
set -euo pipefail
[[ $# == 2 ]] || { echo "Usage: dmg.sh OpenLess.app OUTPUT.dmg" >&2; exit 2; }
[[ -d "$1" && "$2" == *.dmg && ! -e "$2" && ! -L "$2" ]] ||
    { echo "Expected an app and a new .dmg destination." >&2; exit 2; }
[[ $(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist") == com.openless.app ]]
codesign --verify --deep --strict "$1"
mkdir -p "$(dirname "$2")"
stage=$(mktemp -d "$(dirname "$2")/.openless.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/volume"
ditto "$1" "$stage/volume/OpenLess.app"
codesign --verify --deep --strict "$stage/volume/OpenLess.app"
ln -s /Applications "$stage/volume/Applications"
hdiutil create -volname OpenLess -fs HFS+ -format UDZO -srcfolder "$stage/volume" "$stage/OpenLess.dmg"
hdiutil verify "$stage/OpenLess.dmg"
mv "$stage/OpenLess.dmg" "$2"
