#!/usr/bin/env bash
set -euo pipefail

MACOS_BUILD_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
export RUSTC_WRAPPER="$MACOS_BUILD_ROOT/scripts/rustc-macos-proc-macro-wrapper.sh"
