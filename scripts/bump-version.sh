#!/usr/bin/env bash
# Unified single-source version synchronization for OpenLess.
#
# Usage:
#   ./scripts/bump-version.sh 2.0.4                 # Stable version
#   ./scripts/bump-version.sh 2.0.4-Beta.1          # Beta prerelease
#   ./scripts/bump-version.sh 2.0.4+build.20261201  # Dated build metadata
#   ./scripts/bump-version.sh 2.0.4 --bump-revision # Also increment package-revision
#   ./scripts/bump-version.sh --sync                # Sync all targets from root VERSION file
#   ./scripts/bump-version.sh --check               # Verify version consistency across all files
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ "${1:-}" = "" ]; then
  echo "用法: $0 <new-version | --sync | --check> [--revision <N> | --bump-revision] [--ios]" >&2
  echo "示例:" >&2
  echo "  $0 2.0.4" >&2
  echo "  $0 2.0.4-Beta.1" >&2
  echo "  $0 --sync" >&2
  exit 1
fi

case "$1" in
  --sync)
    shift
    exec node "$REPO_ROOT/scripts/cicd/cli.mjs" version sync "$@"
    ;;
  --check)
    shift
    exec node "$REPO_ROOT/scripts/cicd/cli.mjs" version check "$@"
    ;;
  *)
    exec node "$REPO_ROOT/scripts/cicd/cli.mjs" version set "$@"
    ;;
esac
