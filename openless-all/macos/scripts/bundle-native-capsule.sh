#!/usr/bin/env bash
# Stage Tauri's external binary before the host build; the bundler signs it with the app.
set -euo pipefail

cd "$(dirname "$0")/../native-capsule"
export CARGO_TARGET_DIR="$PWD/target"
profile=release
build_flags=(--release)
if [[ "${TAURI_ENV_DEBUG:-false}" == true ]]; then
  profile=debug
  build_flags=()
fi

# Direct Cargo tests and debug setup use the current architecture.
triple="${TAURI_ENV_TARGET_TRIPLE:-$(uname -m | sed 's/^arm64$/aarch64/')-apple-darwin}"
case "$triple" in
  universal-apple-darwin) targets=(aarch64-apple-darwin x86_64-apple-darwin) ;;
  aarch64-apple-darwin | x86_64-apple-darwin) targets=("$triple") ;;
  *)
    echo "Unsupported macOS bundle target: $triple" >&2
    exit 1
    ;;
esac

if [[ -n "${OPENLESS_PREBUILT_CAPSULE:-}" && "$profile" == release && "$OPENLESS_PREBUILT_CAPSULE" == "$triple" ]]; then
  test -x "target/bundle/openless-native-capsule-$triple"
  exit 0
fi

mkdir -p target/bundle
helpers=()
for target in "${targets[@]}"; do
  cargo build --locked --target "$target" ${build_flags[@]+"${build_flags[@]}"}
  staged="target/bundle/openless-native-capsule-${target}"
  install -m 755 "$CARGO_TARGET_DIR/$target/$profile/openless-native-capsule" "$staged"
  helpers+=("$staged")
done
# An unsigned thin sidecar is needed by tauri-build for each Cargo target, and
# the universal sidecar is the one the bundler installs and signs.
if [[ "$triple" == universal-apple-darwin ]]; then
  lipo -create "${helpers[@]}" -output "target/bundle/openless-native-capsule-${triple}"
fi
