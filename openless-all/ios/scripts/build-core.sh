#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PLATFORM="${1:-all}"
case "$PLATFORM" in
  all|device|simulator) ;;
  *) echo 'Usage: scripts/build-core.sh [all|device|simulator]' >&2; exit 2;;
esac

python3 "$ROOT/scripts/prepare-core.py"

# Homebrew rustc can precede rustup shims even when cargo is launched by rustup.
export RUSTC="$(rustup which --toolchain 1.99.0 rustc)"
export RUSTDOC="$(rustup which --toolchain 1.99.0 rustdoc)"
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_DEBUG=0
# Isolate iOS 26 artifacts from caches built with another deployment floor.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/.build/core-ios26}"

LOCK_FLAG=()
if [ -f "$ROOT/CoreHost/Cargo.lock" ]; then
  LOCK_FLAG+=(--locked)
fi

for spec in "device:aarch64-apple-ios:iphoneos" "simulator:aarch64-apple-ios-sim:iphonesimulator"; do
  IFS=: read -r platform target sdk <<< "$spec"
  [ "$PLATFORM" = all ] || [ "$PLATFORM" = "$platform" ] || continue
  mkdir -p "$ROOT/Frameworks/$platform"
  IPHONEOS_DEPLOYMENT_TARGET=26.0 SDKROOT="$(xcrun --sdk "$sdk" --show-sdk-path)" \
    rustup run 1.99.0 cargo build \
      --manifest-path "$ROOT/CoreHost/Cargo.toml" \
      "${LOCK_FLAG[@]}" \
      --release \
      --target "$target"
  cp "$CARGO_TARGET_DIR/$target/release/libopenless_ios_host.a" "$ROOT/Frameworks/$platform/libOpenLessCore.a"
  python3 "$ROOT/scripts/validate-deployment.py" --max-ios 26.0 "$ROOT/Frameworks/$platform/libOpenLessCore.a"
done
