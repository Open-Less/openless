# PR #1544: personal bigram recency and compact LM v2 replay

## Personal learning

`openless-core/src/ime_learning.rs` extends the existing acknowledged-commit learning event set rather than introducing a second, unguarded learning database. `Class::Association` / `Semantics::Association { previous }` represents the exact personal `(previous -> selected word)` transition. Each accepted event now stores Unix-second `used_at`; `frequency` retains the raw live co-occurrence count and `last_used` reports the newest live event timestamp.

Effective frequency is the sum of `2^(-age_seconds / 2,592,000)` over live events (30-day half-life). This is per-contribution decay: selecting an old pair again does not rejuvenate all its historical counts. Future timestamps have age clamped to zero. Legacy snapshots lacking `used_at` remain readable and keep their raw counts, but get no recency bonus; there is no invented migration date that would make old words dominant. Timestamps participate in existing event conflict detection and snapshot persistence. The schema remains an additive version-1 event extension.

Candidate reranking and context prediction now consume decayed counts, rounded at their existing integer scoring boundary. The existing frequency cap and weight scale are unchanged. This provides a decaying personal prior in candidate/context ranking, not a claim that every internal sentence beam edge has a new personalized LM score. No personal data is added to the public compact LM.

`undo_last` retracts the latest live contribution from this replica only. Existing `undo(id)` is still the preferred precise inverse for a particular backspace/commit receipt, especially when multiple commits or replicas are involved. Undo tombstones survive merge, single-key deletion is delete-wins, and dataset clearing remains irreversible. Existing per-class pause and privacy/acknowledgement checks also gate the timestamped recording path. Hosts must invoke undo in response to a confirmed user undo/back-delete; arbitrary text deletion is not automatically inferred as a learning undo.

Tests cover cold start, exact bigram frequency/timestamp, half-life and two-half-life decay, future clock skew, snapshot roundtrip/merge, replica-local latest undo, no resurrection of an undone contribution, pause, single-key deletion, clear, and legacy untimed data. Existing privacy, stale-sample and non-applied-commit tests remain in force. These are independently implemented mechanisms, not imported commercial dictionaries/weights or evidence of overall parity with commercial IMEs.

## Replay setup

Same complete 4,595-row paired replay and expanded lexicon as [the depth report](ime-pr1544-recall-depth.md). No replay reference text was added to a dictionary and no personal learning was seeded during evaluation.

- Replay SHA-256: `59b8e475ca2a193d84ad0b61a10a607758a8e78c5e66115105dc6b0b1676fed5`.
- v1: `/data-win/openless-cache/ime-train/openless-compact-zh.bin`, 2,603,475 bytes.
- v2: `/data-win/openless-cache/ime-train/openless-compact-zh-v2.bin`, 9,999,912 bytes, SHA-256 `3b34a27257174c2e39dc3f6e7c8d50a035ae926aabc2da00591a1628c20f1ba6`.
- Test command uses `cargo --config 'profile.test.package.openless-core.opt-level=1' test -p openless-core --lib production_mixed_and_long_recall_replay -- --ignored --nocapture`, setting only `OPENLESS_IME_TEST_ASSET_DIR`, `OPENLESS_IME_RECALL_REPLAY` and `OPENLESS_TEST_COMPACT_LM` as in the depth report.

The measured interval is complete `PublishPro`, excluding asset/model loading. Timings are host observations with test/debug overhead, not release/device guarantees. No beam/lexicon tuning was performed solely to manufacture an improvement on this corpus.

## Results

Both models were replayed consecutively using the **same opt-level-1 test executable** produced by the cargo command above. After a redundant cargo rebuild stalled in the compiler cache, it was stopped and the existing executable was invoked directly with `production_mixed_and_long_recall_replay --ignored --nocapture`; no source/profile/model changes were substituted. Logs: `/tmp/pr1544-v1-new.log`, `/tmp/pr1544-v2-confirm.log`. The first independent v2 cargo run (`/tmp/pr1544-v2-new.log`) produced identical recall.

| Subset | v1 Recall@20 | v2 Recall@20 | v1 p50 / p95 | v2 p50 / p95 |
|---|---:|---:|---:|---:|
| Mixed | 37/83 (44.58%) | 37/83 (44.58%) | 2.004 / 4.438 ms | 1.984 / 4.117 ms |
| Long (at least 20 characters) | 45/220 (20.45%) | 45/220 (20.45%) | 8.512 / 13.185 ms | 9.143 / 15.072 ms |
| All | 2,850/4,595 (62.02%) | 2,854/4,595 (62.11%) | 0.680 / 3.583 ms | 0.651 / 3.822 ms |

Overall net gain is four hits (+0.087 percentage points). Long p50/p95 increased approximately 7.4%/14.3% in this paired host observation. Mixed timings decreased slightly; single-run differences must not be treated as stable speedups. The v2 model is not automatically bundled or selected as the default by this change.

V2 does **not** improve the requested mixed/long counts over the reported v1 baseline (37/83 and 45/220). More model bytes alone do not remove lexical reachability/beam constraints. No claim of commercial parity follows from this replay.

## Verification

- `cargo test -p openless-core --lib`: **2,360 passed, 0 failed, 12 ignored**, `/tmp/pr1544-personal-test.log`.
- `cargo clippy -p openless-core --lib --tests -- -D warnings`: passed, `/tmp/pr1544-personal-clippy.log`.
- No AOCI, no `git push`, no override of inherited `CARGO_TARGET_DIR`.
