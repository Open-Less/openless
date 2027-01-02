#!/bin/bash
# Assemble an existing binary. Signing must be explicit, including local ad-hoc use.
set -euo pipefail
[[ $# == 4 ]] || { echo "Usage: bundle.sh EXECUTABLE ICON.icns VERSION DESTINATION.app" >&2; exit 2; }
: "${APPLE_SIGNING_IDENTITY:?Set a signing identity or use - for a local test}"
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
binary=$1 icon=$2 version=$3 destination=$4
short_version=${version%%-*}
[[ -x "$binary" && -f "$icon" && "$icon" == *.icns && "$short_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
    { echo "Expected an executable, an ICNS icon and a three-part release version." >&2; exit 2; }

release="$root/shared/version.json"
released_version=$(plutil -extract version raw "$release")
build_version=$short_version
if [[ "$version" == "$released_version" ]]; then
    build_version=$(plutil -extract revision raw "$release")
elif [[ "$version" != "$short_version" ]]; then
    echo "Prerelease version does not match shared/version.json." >&2
    exit 2
fi
[[ "$destination" == *.app && ! -e "$destination" && ! -L "$destination" ]] ||
    { echo "Supply a new .app destination." >&2; exit 2; }
mkdir -p "$(dirname "$destination")"
stage=$(mktemp -d "$(dirname "$destination")/.openless.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
iconutil --convert iconset --output "$stage/verify.iconset" "$icon"
app="$stage/OpenLess.app"
resources="$app/Contents/Resources"
mkdir -p "$app/Contents/MacOS" "$resources/"{guide,licenses,prompts}
install -m 755 "$binary" "$app/Contents/MacOS/OpenLess"
install -m 644 "$icon" "$resources/OpenLess.icns"
if [[ "$version" == "$released_version" ]]; then
    install -m 644 "$release" "$resources/version.json"
fi
for clip in shortcut advanced materials; do
    gzip -dc "$root/shared/assets/desktop/guide/$clip.wav.gz" > "$resources/guide/$clip.wav"
    chmod 644 "$resources/guide/$clip.wav"
done
install -m 644 "$root/shared/prompts/"{speech_role,spoken_fidelity}.md "$resources/prompts/"
install -m 644 "$root/shared/licenses/"{OpenLess,rare-ui,sherpa-onnx,onnxruntime}-LICENSE.txt "$resources/licenses/"
install -m 644 "$root/vendor/cpal/LICENSE" "$resources/licenses/cpal-LICENSE.txt"
install -m 644 "$root/crates/adapters/desktop-ui-kit/assets/"LICENSE-{Lucide,mp4,OpenH264,OpenH264-Rust} \
    "$resources/licenses/"
plist="$app/Contents/Info.plist"
install -m 644 "$here/Info.plist" "$plist"
plutil -replace CFBundleShortVersionString -string "$short_version" "$plist"
plutil -replace CFBundleVersion -string "$build_version" "$plist"
plutil -lint "$plist" "$here/OpenLess.entitlements"
signing_options=(--force --options runtime)
if [[ "$APPLE_SIGNING_IDENTITY" != "-" ]]; then
    signing_options+=(--timestamp)
fi
codesign "${signing_options[@]}" --sign "$APPLE_SIGNING_IDENTITY" \
    --entitlements "$here/OpenLess.entitlements" "$app"
codesign --verify --strict --deep "$app"
mv "$app" "$destination"
