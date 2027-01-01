#!/usr/bin/env bash
set -euo pipefail

MACOS_BUILD_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
# Cargo can pass a bare rustc or a rustup shim to the wrapper.
OPENLESS_RUST_LIBDIR="$("${RUSTC:-rustc}" --print sysroot)/lib"
export OPENLESS_RUST_LIBDIR
export RUSTC_WRAPPER="$MACOS_BUILD_ROOT/scripts/rustc-macos-proc-macro-wrapper.sh"
