#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")"

target=i686-pc-windows-msvc
export XWIN_ARCH=x86
export CARGO_TARGET_I686_PC_WINDOWS_MSVC_RUSTFLAGS="${CARGO_TARGET_I686_PC_WINDOWS_MSVC_RUSTFLAGS:-} -C target-feature=+crt-static"

cargo fetch --locked --target "$target"
gpui_source=$(python3 - "${CARGO_HOME:-$HOME/.cargo}" <<'PY'
from pathlib import Path
import sys

registry = Path(sys.argv[1]) / "registry" / "src"
for manifest in sorted(registry.glob("*/gpui-pre-windows-0.3.15/Cargo.toml")):
    print(manifest.parent)
    break
else:
    sys.exit("gpui-pre-windows 0.3.15 was not found in the Cargo registry after fetch")
PY
)

# The upstream debug renderer loads HLSL from the build machine's Cargo cache.
# Compile the same shader text from embedded bytes in this portable build.
mkdir -p target/cross-deps dist
gpui_override="$PWD/target/cross-deps/gpui-pre-windows-0.3.15"
if [ ! -f "$gpui_override/.patched" ] || [ patches/gpui-embedded-shaders.patch -nt "$gpui_override/.patched" ]; then
  mkdir -p "$gpui_override"
  cp -R "$gpui_source/." "$gpui_override/"
  patch --batch -d "$gpui_override" -p1 < patches/gpui-embedded-shaders.patch
  touch "$gpui_override/.patched"
fi

path_override=$(python3 -c 'import json, sys; print(json.dumps([sys.argv[1]]))' "$gpui_override")
cargo xwin build --locked --target "$target" --target-dir target --config "paths=$path_override"
cp target/"$target"/debug/openless-gpui-demo.exe dist/OpenLess-GPUI-Demo-win-x86.exe
file dist/OpenLess-GPUI-Demo-win-x86.exe
