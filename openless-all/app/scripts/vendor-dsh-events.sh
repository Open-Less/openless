#!/usr/bin/env bash
# Vendor dsh-events plugin source and license into OpenLess: scripts/vendor-dsh-events.sh <src-dir>
set -euo pipefail

SRC="${1:-}"
if [[ -z "$SRC" || ! -f "$SRC/index.js" || ! -f "$SRC/package.json" || ! -f "$SRC/LICENSE" ]]; then
  echo "usage: $0 <path-to-dsh-events-checkout>" >&2
  exit 2
fi

VERSION=$(node -p "require('$SRC/package.json').version")
DEST="$(cd "$(dirname "$0")/.." && pwd)/app/src-tauri/src/coding_agent/vendor/dsh-events.js"

{
  echo "// Vendored from github.com/bigsongeth/dsh-events v${VERSION} — do not edit here."
  echo "// Run scripts/vendor-dsh-events.sh <path-to-checkout> to update, then bump"
  echo "// VENDORED_DSH_EVENTS_VERSION in dsh.rs to match."
  echo "//"
  awk '{ print (length($0) ? "// " $0 : "//") }' "$SRC/LICENSE"
  echo "//"
  cat "$SRC/index.js"
} > "$DEST"

echo "vendored dsh-events v${VERSION} -> ${DEST}"
echo "next: set VENDORED_DSH_EVENTS_VERSION = \"${VERSION}\" in coding_agent/dsh.rs"
