#!/usr/bin/env bash
# Unified version sync from version.json to all platform manifests.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ "${1:-}" = "" ]; then
  echo "用法: $0 <new-version | --sync | --check> [--revision <N> | --bump-revision] [--ios-build <N> | --bump-ios]" >&2
  echo "示例:" >&2
  echo "  $0 2.0.4" >&2
  echo "  $0 2.0.4-Beta.1" >&2
  echo "  $0 2.0.4-Beta.1 --bump-revision --bump-ios" >&2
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
