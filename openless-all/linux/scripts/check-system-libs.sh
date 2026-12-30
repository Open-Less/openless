#!/usr/bin/env bash
# Packaging gate: system ABIs must come from the target distribution, not a
# copied build-host library. Apply to every staged edition before archiving.
set -euo pipefail
root=${1:?usage: check-system-libs.sh STAGING_ROOT}
[ -d "$root" ] || { echo 'staging root is missing' >&2; exit 2; }
forbidden() {
  case "$1" in
    libopenless.so|libsherpa-onnx-c-api.so|libonnxruntime.so) return 1 ;; # project-owned addon + the pinned, SHA-256-verified Sherpa-ONNX runtime bundled under /usr/lib/openless/sherpa-onnx/v1.13.8/ (see package-linux.sh)
    *.so|*.so.[0-9]*) return 0 ;; # no build-host dependency bundling
    libdbus-1.so*|libpipewire-*.so*|libspa-*.so*|libc.so*|libpthread.so*|libdl.so*|librt.so*|libm.so*|ld-linux*.so*|libstdc++.so*|libgcc_s.so*|libglib-2.0.so*|libgio-2.0.so*|libgobject-2.0.so*) return 0 ;;
    *) return 1 ;;
  esac
}
while IFS= read -r -d '' path; do
  name=${path##*/}
  if forbidden "$name"; then
    echo "Refusing bundled system library: $path" >&2; exit 1
  fi
  if [ -L "$path" ]; then
    target=$(readlink "$path")
    if forbidden "${target##*/}"; then
      echo "Refusing disguised system-library symlink: $path" >&2; exit 1
    fi
  fi
done < <(find "$root" \( -type f -o -type l \) -print0)
