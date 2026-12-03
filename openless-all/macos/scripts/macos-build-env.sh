#!/usr/bin/env bash
# Shared Release Cargo environment for macOS builds.
set -euo pipefail

MACOS_BUILD_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Keep opt-level=3 and thin LTO, while allowing LLVM to compile large crates
# in parallel. The shared Cargo profile continues to govern other platforms.
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
# Avoid malformed proc-macro dylibs with the macOS strip tool.
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
export RUSTC_WRAPPER="$MACOS_BUILD_ROOT/scripts/rustc-macos-proc-macro-wrapper.sh"
