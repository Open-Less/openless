#!/bin/sh
# Create a staging tree only. The caller chooses the installation prefix.
set -eu
usage() {
    echo "Usage: build.sh [ICON.svg] NEW_STAGING_PREFIX" >&2
    exit 2
}
svg=
case $# in
    1) destination=$1 ;;
    2) svg=$1; destination=$2; [ -f "$svg" ] || usage ;;
    *) usage ;;
esac
[ ! -e "$destination" ] && [ ! -L "$destination" ] || usage
here=$(CDPATH='' cd "$(dirname "$0")" && pwd)
root=$(CDPATH='' cd "$here/../../../.." && pwd)
target=${CARGO_TARGET_DIR:-"$root/target"}
desktop-file-validate "$here/openless.desktop"
cargo build --locked --manifest-path "$root/Cargo.toml" --target-dir "$target" --jobs 4 --release -p openless-desktop
cmake -S "$root/crates/adapters/os-linux/fcitx5" -B "$target/fcitx5" \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_INSTALL_LIBDIR="${OPENLESS_LIBDIR:-lib}"
cmake --build "$target/fcitx5" --parallel 4
mkdir -p "$(dirname "$destination")"
stage=$(mktemp -d "$(dirname "$destination")/.openless.XXXXXXXX")
trap 'rm -rf "$stage"' 0
cmake --install "$target/fcitx5" --prefix "$stage"
data="$stage/share"
mkdir -p "$stage/bin" "$data/applications" "$data/metainfo" \
    "$data/openless/guide" "$data/openless/prompts" "$data/licenses/openless"
install -m 755 "$target/release/openless-desktop" "$stage/bin/openless"
install -m 644 "$here/openless.desktop" "$data/applications/openless.desktop"
install -m 644 "$here/top.openless.OpenLess.metainfo.xml" "$data/metainfo/top.openless.OpenLess.metainfo.xml"
for size in 32 48 64 128; do
    icon_path="icons/hicolor/${size}x${size}/apps"
    mkdir -p "$data/$icon_path"
    install -m 644 "$here/$icon_path/openless.png" "$data/$icon_path/openless.png"
done
if [ -n "$svg" ]; then
    mkdir -p "$data/icons/hicolor/scalable/apps"
    install -m 644 "$svg" "$data/icons/hicolor/scalable/apps/openless.svg"
fi
for clip in shortcut advanced materials; do
    gzip -dc "$root/shared/assets/desktop/guide/$clip.wav.gz" > "$data/openless/guide/$clip.wav"
    chmod 644 "$data/openless/guide/$clip.wav"
done
for prompt in speech_role spoken_fidelity; do
    install -m 644 "$root/shared/prompts/$prompt.md" "$data/openless/prompts/"
done
for notice in OpenLess rare-ui sherpa-onnx onnxruntime; do
    install -m 644 "$root/shared/licenses/$notice-LICENSE.txt" "$data/licenses/openless/"
done
install -m 644 "$root/vendor/cpal/LICENSE" "$data/licenses/openless/cpal-LICENSE.txt"
for notice in Lucide mp4 OpenH264 OpenH264-Rust; do
    install -m 644 "$root/crates/adapters/desktop-ui-kit/assets/LICENSE-$notice" "$data/licenses/openless/"
done
mv "$stage" "$destination"
