#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARMONY_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$HARMONY_ROOT/../.." && pwd)"

# shellcheck source=harmony-common.sh
source "$SCRIPT_DIR/harmony-common.sh"

harmony_resolve_cache_root
WORKTREE_KEY="$(harmony_worktree_key "$HARMONY_ROOT")"

TOOLCHAIN="${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}"
NATIVE="$TOOLCHAIN/sdk/default/openharmony/native"
MANIFEST_PATH="${OPENLESS_HARMONY_CARGO_MANIFEST:-$REPO_ROOT/Cargo.toml}"

[ -f "$MANIFEST_PATH" ] || {
  echo "error: missing HarmonyOS Cargo manifest at $MANIFEST_PATH (set OPENLESS_HARMONY_CARGO_MANIFEST)" >&2
  exit 1
}
command -v cargo > /dev/null 2>&1 || {
  echo "error: cargo not found on PATH" >&2
  exit 1
}

LINKER="$NATIVE/llvm/bin/aarch64-unknown-linux-ohos-clang"
ARCHIVER="$NATIVE/llvm/bin/llvm-ar"
[ -x "$LINKER" ] || {
  echo "error: missing HarmonyOS C linker at $LINKER (set OPENLESS_HARMONY_TOOLCHAIN)" >&2
  exit 1
}
[ -x "$ARCHIVER" ] || {
  echo "error: missing HarmonyOS llvm-ar at $ARCHIVER (set OPENLESS_HARMONY_TOOLCHAIN)" >&2
  exit 1
}

export CARGO_HOME="${CARGO_HOME:-$CACHE_ROOT/cargo}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$CACHE_ROOT/harmony/worktrees/$WORKTREE_KEY/rust-target}"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER="$LINKER"
export CC_aarch64_unknown_linux_ohos="$LINKER"
export AR_aarch64_unknown_linux_ohos="$ARCHIVER"

marker="$CARGO_TARGET_DIR/ohos-toolchain-path"
if [ "$(cat "$marker" 2> /dev/null || true)" != "$TOOLCHAIN" ]; then
  rm -rf "${CARGO_TARGET_DIR:?}"/aarch64-unknown-linux-ohos/release/build/aws-lc-sys-*
  rm -rf "${CARGO_TARGET_DIR:?}"/aarch64-unknown-linux-ohos/release/build/libsqlite3-sys-*
  mkdir -p "$CARGO_TARGET_DIR"
  printf '%s\n' "$TOOLCHAIN" > "$marker"
fi

cargo build --locked --manifest-path "$MANIFEST_PATH" -p openless-harmony-host --target aarch64-unknown-linux-ohos --release
