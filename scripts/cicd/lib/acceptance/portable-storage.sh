#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../../.."

cargo test --locked -p openless-sync-protocol -p openless-sync-client
cargo test --locked -p openless-sync-client --features test-loopback
node crates/sync-protocol/interop/verify.mjs

# A Rust filter can succeed with zero tests. Require the actual two-device run.
case_name=two_backends_sync_merge_revoke_recover_and_disconnect_over_dav
result="$(cargo test --locked -p openless-core --lib "$case_name" -- --format pretty)"
printf '%s\n' "$result"
grep -Fq "$case_name ... ok" <<< "$result"

# When the pinned cloud-sync server submodule is checked out, verify the real WebDAV + OAuth server suite too.
if [[ -f services/cloud-sync/Cargo.toml ]]; then
  cargo test --locked --manifest-path services/cloud-sync/Cargo.toml
fi
