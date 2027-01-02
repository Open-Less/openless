#!/bin/bash
# Local release build. Pass the platform icon and a new bundle destination.
set -euo pipefail
[[ $# == 2 ]] || { echo "Usage: build.sh ICON.icns DESTINATION.app" >&2; exit 2; }
: "${APPLE_SIGNING_IDENTITY:?Select a code signing identity first}"
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
manifest="$root/Cargo.toml"
target=${CARGO_TARGET_DIR:-"$root/target"}
export MACOSX_DEPLOYMENT_TARGET=14.0
version=$(cargo metadata --manifest-path "$manifest" --locked --format-version 1 --no-deps |
    python3 -B -c 'import json,sys;print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="openless-desktop"))')
cargo build --locked --manifest-path "$manifest" --target-dir "$target" --jobs 4 --release -p openless-desktop
exec "$here/bundle.sh" "$target/release/openless-desktop" "$1" "$version" "$2"
