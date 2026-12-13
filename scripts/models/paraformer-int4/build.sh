#!/usr/bin/env bash
set -euo pipefail
# All weights/output remain OUTSIDE the repository. Use an isolated environment.
# python3.13 -m venv /data-win/openless-cache/paraformer-build-venv
# /data-win/openless-cache/paraformer-build-venv/bin/pip install -r requirements.txt
here=$(cd -- "$(dirname -- "$0")" && pwd)
input=$(realpath "${1:?usage: build.sh INPUT_PA_DIRECTORY OUTPUT_BUNDLE_DIRECTORY}")
mkdir -p "${2:?output bundle directory required}"
output=$(realpath "$2")
repo=$(git -C "$here" rev-parse --show-toplevel)
case "$output/" in "$repo/"*) echo 'Output must be outside the repository' >&2; exit 1;; esac
printf '%s  %s\n' 916d1e5b901ca2e7eaec96e079d88fee79c4c2266de8822ed1d4482008199c25 "$input/model.compact.onnx" 4b2d964e18b9cf139b473003b6698fb2ed9a2a5ec55b93daa677b28f578897aa "$input/tokens.txt" | sha256sum -c -
"${PYTHON:-python3}" "$here/quantize.py" "$input/model.compact.onnx" "$output/model.int4-b64.onnx"
cp "$input/tokens.txt" "$output/tokens.txt"
(cd "$output" && sha256sum -c "$here/SHA256SUMS")
