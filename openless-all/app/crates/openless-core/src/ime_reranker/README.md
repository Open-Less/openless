# Batch 1: native ranking and correction shadow backend

## Ownership and provenance

* `rank32.rs`: std-only OL-RANK-32 v1 evidence contract/extractor, mask-aware
  numeric GBDT inference, OLRT/Node16 validation, fixed Top-20 policy permutation,
  missing-file deterministic fallback and immutable active/previous model generations.
* `personal.rs`: independent bounded local event ledger (4096 events), randomized
  collision-checked lookup index, per-event saturated half-life decay, explicit rejection,
  support days, privacy-before-lookup, reliable Applied-sample authorization, exact replay
  undo, contact namespace revocation and epoch-bound checkpoint rollback.
* `../ime_correction.rs`: common-pitch full-covariance Gaussian, geometric neighbor gates,
  I/D/S/T × syllable trie DAG, uniform untrained syllable prior, separate exact reserve,
  fixed preallocated search workspace, deadlines, stamp checks and aggregate shadow stats.
* `../ime_host_bridge.rs`: existing single actor/ack/commit-token ownership; Android JNI
  continues forwarding the existing versioned protocol. No main application/UI changes.

All test trees are independently authored **synthetic fixtures**, not trained or shipped
weights. Syllable fixtures are handwritten linguistic examples, not vendor dictionaries.
No closed-source resources, new Rust dependencies, Rime userdb access or network endpoints.
The requested `docs/architecture/android-technology-standard.md` was absent from both this
worktree and `/opt/openless-harmony`; changes follow the requested Core/JNI layering boundary.

## Explicit opt-in and safe defaults

`configure_rank32 {enabled, model?}` installs already obtained trusted OLRT bytes on the cold
configuration path. `enabled` defaults to false. An absent model uses deterministic numeric
fallback; corrupt installation leaves the current model and enable state unchanged. Generic
OLRT supports up to 192 trees; the measured/reference shape is B96/U32, depth five.
`rollback_rank32_model` does not revert user statistics. Configuration invalidates old tickets.
`reserve_rerank` / `rerank_scores` retain original candidate IDs; only Top-20 is movable and
the tail retains original order. Existing explicit external scores keep their legacy path.

The current bridge is an honest **M0** adapter: original rank where known, scalar length,
mixed-script detection and authorized local statistics. It does not invent LM probabilities,
Rime exact/coverage/path metadata, contact permission or public frequency resources. Their
slots remain missing. Exact counts stay zero until reliable path metadata exists. Native
`Evidence` exposes all 32 transforms for future structured adapters. Personal residuals are
neutral for cold users, bounded by support, and disabled before private lookups in restricted
fields. Automatic default acceptance, exposure, failed/unknown/stale ack do not learn.
Legacy pause/undo/forget/full-clear also govern the sidecar.

`reject_rank32`, `undo_rank32_learning`, `clear_rank32_learning` operate only on this sidecar;
`delete_all_learning` clears both existing learning and this sidecar. Contact and explicit
phrase namespaces have independent revocation; no contact import is enabled by this batch.
The sidecar and checkpoints are **in-memory only**: this batch does not install a persistent
WAL/snapshot format, platform encryption/backup policy or cross-restart age restoration.
`AgeClock` provides explicit trusted-time reconciliation for a future persistence adapter.

`configure_correction` accepts authorized schema syllables and already normalized common-pitch
geometry. Both generation numbers must increase on replacement. `correction_shadow` verifies
scope/layout/schema/model generations and uses only the current uncommitted composition.
It emits readings and aggregate work counters, not Chinese candidates, commits, modified raw,
or Rime queries. No tap capture/UI integration is enabled. There is deliberately no concrete
`RepairResolver`: ordinary `process_key` cannot prove read-only/no-learning/bounded lookup.
The graph is bounded approximate beam search, **not** a claim of global N-best optimality.
The baseline first positions/literal intent are protected separately from model weights;
shadow readings cannot automatically replace any baseline candidate.

## Reproduction and measurements

Run from `openless-all/app` (respect the caller's existing `CARGO_TARGET_DIR`):

```sh
cargo test -p openless-core --lib ime
cargo test --release -p openless-core --lib \
  ime_reranker::rank32::tests::top20_worst_depth_benchmark -- --nocapture
```

Run Android Rust/JNI tests from `openless-all/android/rust`:

```sh
cargo test --lib
```

Batch validation: **450 passed / 3 existing ignored** Core tests selected by `ime`;
**177 passed** Android host/JNI tests. Added **42 Core + 2 JNI** tests. Cargo's substring
filter also selects some non-IME names such as realtime/timeout tests.

Release, x86_64 Intel Core i5-10400F, 2000 wall-clock samples, synthetic 130112-byte
B96/U32 full-depth-five model (no CPU affinity/governor control):

| Top-20 work | P50 | P95 | P99 |
| --- | ---: | ---: | ---: |
| Numeric inference + protected permutation | 51.743 µs | 59.300 µs | 99.523 µs |
| M0 extraction + indexed 4096-event sidecar + inference + sorting + materialization | 77.287 µs | 89.048 µs | 128.320 µs |

These are host regression measurements, **not ARM64 CPU/P99 admission**, Rime cost,
end-to-end input latency, learned-model quality evidence or a production rollout claim.
ARM64 measurements, licensed model training, persistent personal-state storage and a proven
read-only candidate resolver remain separate admission work.
