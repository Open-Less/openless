#!/usr/bin/env bash
# Production native Android entry; readiness and signing validation are mandatory.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
exec node "$ROOT/scripts/cicd/cli.mjs" build android --mode debug "$@"
