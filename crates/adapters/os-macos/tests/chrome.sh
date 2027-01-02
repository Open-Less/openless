#!/bin/bash
# Run on a Mac with a graphical login. No visible window or focus changes.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../../../.."
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
clang -Wall -Wextra -fobjc-arc -fblocks -c "$here/chrome.m" -o "$scratch/chrome.o"
cargo rustc --locked -p openless-desktop-ui-kit --example hidden_window --jobs 4 \
    --message-format json -- -C "link-arg=$scratch/chrome.o" >"$scratch/build.json"
python3 -B - "$scratch" <<'PY'
import json, os, subprocess, sys
home = sys.argv[1]
with open(home + "/build.json") as f:
    binary = next(o["executable"] for o in map(json.loads, f)
                  if o.get("executable") and o["target"]["name"] == "hidden_window")
env = dict(os.environ, HOME=home, CFFIXED_USER_HOME=home, TMPDIR=home)
subprocess.run([binary], env=env, check=True, timeout=15)
PY
