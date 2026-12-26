#!/usr/bin/env bash

set -euo pipefail

RUSTC="$1"
shift

is_proc_macro=0
previous_arg=""
for arg in "$@"; do
  if [[ "$arg" == "--crate-type=proc-macro" || ("$previous_arg" == "--crate-type" && "$arg" == "proc-macro") ]]; then
    is_proc_macro=1
    break
  fi
  previous_arg="$arg"
done

if ((is_proc_macro)); then
  unset MACOSX_DEPLOYMENT_TARGET
fi

# macOS clears DYLD_* when starting the system shell. Restore the
# active toolchain's library directory for rustc's bundled rust-objcopy.
rust_lib="${OPENLESS_RUST_LIBDIR:-}"
if [[ -z "$rust_lib" ]]; then
  compiler=$(command -v "$RUSTC")
  rust_lib="${compiler%/bin/rustc}/lib"
fi
if [[ "$rust_lib" == /* && -f "$rust_lib/libLLVM.dylib" ]]; then
  export DYLD_FALLBACK_LIBRARY_PATH="$rust_lib:${DYLD_FALLBACK_LIBRARY_PATH:-/usr/local/lib:/usr/lib}"
fi

exec "$RUSTC" "$@"
