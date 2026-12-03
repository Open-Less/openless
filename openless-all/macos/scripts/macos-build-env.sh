#!/usr/bin/env bash
set -euo pipefail

MACOS_BUILD_APP_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../app" && pwd)"

export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
export RUSTC_WRAPPER="$MACOS_BUILD_APP_ROOT/../macos/scripts/rustc-macos-proc-macro-wrapper.sh"
