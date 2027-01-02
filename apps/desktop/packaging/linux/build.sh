#!/bin/sh
# Create a staging tree only. The caller chooses the installation prefix.
set -eu
[ "$#" = 2 ] && [ -f "$1" ] && [ ! -e "$2" ] ||
    { echo "Usage: build.sh ICON.svg NEW_STAGING_PREFIX" >&2; exit 2; }
here=$(CDPATH='' cd "$(dirname "$0")" && pwd)
root=$(CDPATH='' cd "$here/../../../.." && pwd)
target=${CARGO_TARGET_DIR:-"$root/target"}
desktop-file-validate "$here/openless.desktop"
cargo build --locked --manifest-path "$root/Cargo.toml" --target-dir "$target" --jobs 4 --release -p openless-desktop
cmake -S "$root/crates/adapters/os-linux/fcitx5" -B "$target/fcitx5" \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_INSTALL_LIBDIR="${OPENLESS_LIBDIR:-lib}"
cmake --build "$target/fcitx5" --parallel 4
cmake --install "$target/fcitx5" --prefix "$2"
install -Dm755 "$target/release/openless-desktop" "$2/bin/openless"
install -Dm644 "$here/openless.desktop" "$2/share/applications/openless.desktop"
install -Dm644 "$1" "$2/share/icons/hicolor/scalable/apps/openless.svg"
