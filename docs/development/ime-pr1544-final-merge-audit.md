# PR #1544 — beta merge and final independent audit

## Merge and preservation

- Fetched and merged `origin/beta` at `e94f9d16070f6d72bed25d0f7888c00c600b2edf`.
- Both that beta tip and the previous PR tip `2f1f99f73b123ad3943798b5501dd83e621b0a95` remain ancestors of the result.
- Resolved three conflicted files:
  - `cloud_providers.rs`: use upstream compiled prompts/material policy while retaining the document-permission dispatch boundary and PR transcript alternatives.
  - `dictation_engine.rs`: use upstream `has_materials` rather than appending the retired material prompt manually.
  - `remote_input_service.rs`: retain both native-pairing attempt limits and upstream cumulative PIN-failure limits.
- No wholesale ours/theirs replacement. Existing IME optimizations and Next-Wave modules remain; the final audit changes only their personal-persistence admission/deletion seam and regression tests, plus equivalent C++ initialization and a stale wiring assertion.

## Independent review closure

A separate read-only reviewer checked merge semantics and IME native consumption, resource generations, partial decoding, speech writer gates and personal persistence. Findings were fixed and re-reviewed:

1. Optional personal recovery no longer returns Busy for editor startup or ordinary candidate/raw writes. Sidecar learning and personal mutations cannot overwrite an unrecovered ledger.
2. Explicit cold delete-all works with learning disabled and never reads snapshot/WAL contents. One request queues erasure even if an existing recovery worker is running or subsequently fails. The same worker owns the lease; flush waits for the erasure revision.
3. Erasure publishes the durable epoch barrier before removing old images, resets WAL accounting, and keeps failure observable through flush. Unauthorised `prepare()` may await deletion but cannot publish any recovered personal image. Re-enabling learning cannot resurrect the pre-deletion image.

Five new tests cover both host platforms, invalid tombstones, oversized WALs, non-directory storage paths, lease contention, one-shot deletion during latched successful/failed recovery, disabled-policy prepare, erasure failure after polling, and learning again after deletion. The reviewer’s final static verdict was **OK with notes**, with no remaining evidenced P0/P1 in the reviewed scope; execution evidence is separate below.

## Local validation

Evidence directory: `/data-win/openless-cache/agent/scratch/pr1544-final-merge-audit/`.
Stable-source Rust logs and final Python/Node logs are under `verified/`.

- `cargo test -p openless-core --lib ime`: **534 passed, 0 failed, 3 ignored**; all five new regressions passed.
- Full `cargo test -p openless-core --lib`: **2298 passed, 0 failed, 11 ignored** (`verified/core-lib.log`).
- Android and Harmony Rust host `cargo check`: **both passed**, exit receipts **0** (`verified/{android,harmony}-check.log`). Core/Harmony emitted no warnings; Android reported **35 pre-existing host-only unused/dead-code diagnostics**.
- C++ engine/JNI syntax and executable Harmony N-API contracts: passed with `-Wall -Wextra -Werror`. Optional Octagram/predict paths also syntax-checked; third-party headers are system includes for this strict-warning check.
- Newly rebuilt host Rime library: real native consumption/session isolation, stale revisions and resource identity tests **3 passed** (`native-consumption.log`).
- Python assets **8**, final-package **6**, source-integrity **4**, stage-cache **2**, exporter **2** tests passed; golden OLRT regeneration matched. Official double-pinyin oracle passed **2448 schema/syllable checks**. AST parsing passed for all **17** changed Python scripts.
- Node wiring/scaffolding/workflow contracts: **18 passed**. Updated the stale speech assertion to require DraftOnly admission and forbid retired writer acquire/bind.
- Targeted Rustfmt checks and `git diff --check`: passed.

Android host-only unused/dead-code warnings are pre-existing and are not represented as a zero-warning build. No device, Android APK/Harmony HAP release build, or signed-package acceptance is claimed by this local host preflight. Existing ignored tests remain ignored.

No AOCI was run. The inherited `CARGO_TARGET_DIR` was not set or overridden. All commits are local; no `git push` was executed.
