#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../../.."

case "$*" in
  '') ;;
  --with-server)
    pin="$(git rev-parse --verify HEAD:services/cloud-sync)"
    if [[ ! -f services/cloud-sync/Cargo.toml ||
          "$(git -C services/cloud-sync rev-parse HEAD)" != "$pin" ]]; then
      echo "The pinned services/cloud-sync checkout is required" >&2
      exit 1
    fi ;;
  *) echo "Usage: $0 [--with-server]" >&2; exit 2 ;;
esac

cargo test --locked -p openless-sync-protocol -p openless-sync-client
cargo test --locked -p openless-sync-client --features test-loopback
node crates/sync-protocol/interop/verify.mjs

# A Rust filter can succeed with zero tests. Require the actual two-device run.
case_name=two_backends_sync_merge_revoke_recover_and_disconnect_over_dav
result="$(cargo test --locked -p openless-core --lib "$case_name" -- --format pretty)"
printf '%s\n' "$result"
grep -Fq "$case_name ... ok" <<< "$result"

if [[ -f services/cloud-sync/Cargo.toml ]]; then
  (cd services/cloud-sync && CARGO_TARGET_DIR=target cargo test --locked)
fi
if [[ "${1:-}" == --with-server ]]; then
  (cd services/cloud-sync && CARGO_TARGET_DIR=target cargo build --release --locked)
  python3 crates/core/tests/local_cloud_sync.py
fi
