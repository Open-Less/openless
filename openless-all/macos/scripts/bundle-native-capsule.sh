#!/usr/bin/env bash
# Stage the helper architecture requested by Tauri alongside the signed host executable.
set -euo pipefail

cd "$(dirname "$0")/../native-capsule"
export CARGO_TARGET_DIR="$PWD/target"
profile=release
build_flags=(--release)
if [[ "${TAURI_ENV_DEBUG:-false}" == true ]]; then
  profile=debug
  build_flags=()
fi

triple="${TAURI_ENV_TARGET_TRIPLE:?missing Tauri bundle target}"
case "$triple" in
  universal-apple-darwin) targets=(aarch64-apple-darwin x86_64-apple-darwin) ;;
  aarch64-apple-darwin|x86_64-apple-darwin) targets=("$triple") ;;
  *) echo "Unsupported macOS bundle target: $triple" >&2; exit 1 ;;
esac

helpers=()
for target in "${targets[@]}"; do
  cargo build --locked --target "$target" ${build_flags[@]+"${build_flags[@]}"}
  helpers+=("$CARGO_TARGET_DIR/$target/$profile/openless-native-capsule")
done
mkdir -p target/bundle
if [[ ${#helpers[@]} -eq 1 ]]; then
  install -m 755 "${helpers[0]}" target/bundle/openless-native-capsule
else
  lipo -create "${helpers[@]}" -output target/bundle/openless-native-capsule
fi
