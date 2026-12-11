# PR #1544 — backend Batch 2 (#13–#20)

Design basis: `w2-03-voice-memory-latency.md`. This is a shared Rust foundation, not a claim that device PSS/startup/ASR accuracy targets have been measured. No proprietary model, vocabulary, audio or corpus is included.

## Speech contract (`ime_speech`)

`SpeechCoordinator` is owned by one serial actor. SDKs emit events; they never write the host. Execute returned `Action`s outside reducer locks. All event times and `advance()` calls use the same host monotonic millisecond clock. Schedule `advance()` at the nearest `deadlines()` entry even when no network event arrives; delayed physical timer callbacks carry the exact `Deadline` (stamp, stage, ID, absolute time). A stale callback cannot acquire authority.

Four independent, non-sliding **hard** deadlines:

| Stage | Starts | Budget | Result |
|---|---|---|---|
| Microphone | construction / start request | 1500 ms | revoke session, stop capture, keep draft |
| ASR drain | first stop | 3000 ms | freeze available final/partial, reject late ASR |
| Polish first event | explicit begin polish, after drain | 1200 ms | cancel polish, keep ASR/user text |
| Polish total | same begin, independent of first event | 4000 ms | discard uncompleted preview, keep usable text |

300 ms microphone hint / 1200 ms ASR soft UI hint are presentation policy, not extra authority grants. EOF, empty completed, deltas and timers never authorize host writes or Send. Only a nonempty valid `PolishCompleted` changes usable text. A final from one provider does not establish session completeness. Full hypotheses replace drafts, never concatenate recognizer strings. Coverage gaps remain explicit; no character-count audio alignment. An available final is not displaced by a later partial.

`Stamp` fences session, capture/editor epochs, draft token and both provider generations. Hypotheses carry draft base revision and monotonic per-source revision. `SampleMap` maps one continuous resampling/VAD/replay piece into the original sample clock with checked arithmetic. A new capture format requires a new epoch. PCM is accepted only in original contiguous order. Providers unable to prove time coverage must expose gaps, not invent timestamps. This foundation does not provide an ASR engine, PCM transport/ring, dual-provider scheduling, or reversible platform composing.

User edits advance revision and invalidate the old editor lease; stale ASR/polish cannot overwrite them. After an edit, text remains recoverable draft-only until the trusted HostEditor adapter obtains fresh explicit user confirmation, revalidates the current target, and calls `renew_lease_for_confirmation` for the exact current stamp/revision; this cannot rebind to a changed editor or resurrect a terminal session. Editor leases include connection identity, context revision, exact source/range and selection. Offsets are Unicode scalars; adapters convert explicitly to Android UTF-16 / verified Harmony SDK offset units.

Host protocol:

1. Explicit user action calls `confirm(operation_id, revision, current_lease)` once, freezing the chosen text and revoking producers. Its `HostEffect` is **Pending**, not write permission.
2. Execute `effect.cleanup` to stop capture/cancel producers/unlock UI. Revalidate the exact live editor/source/range/selection again on the host-edit queue.
3. Call `begin_effect(operation_id, current_lease)` immediately before the platform call. This is the at-most-once dispatch boundary. Cancel/editor change/user editing before it revokes the pending operation.
4. Observe the **original target**, then `acknowledge(Verified | Rejected | Unknown)`. A platform boolean acceptance is not verification. Unknown is terminal and must display “may already have been inserted”; neither same nor new operation ID can retry in this session. Cancellation after dispatch cannot undo the call.

No atomic cross-process text CAS / end-to-end exactly-once is promised. Platform adapters must refuse unverifiable replacements. Recovery may display text only, never replay pending writes. The pre-existing mobile `speech_*` recording ABI is unchanged; adopting this reducer in a concrete recorder requires translating SDK sample stamps/events and routing all host effects through the above gate (do not run two writers).

## Resource ownership and pressure (`ime_resources`)

`ResourceOwner::map_installed` maps an already opened file using read-only private `mmap`, at offset zero, without populate/lock. No whole-file read/JNI byte-array copy. The host opens read-only on its I/O worker and guarantees an immutable installed inode for every owner lifetime; this is an explicit unsafe mapping precondition. The file descriptor can close after mapping. Installation must fully verify untrusted content/hash/format, then fsync + atomic rename; never truncate/overwrite an inode with readers. Startup validates trusted installed length and a bounded header; format parsers use checked `bytes(offset,len)` rather than native struct casts. No 4 KiB page-alignment assumption is made (header length is a byte limit, not mapping alignment).

`ResourceRegistry::load` is single-flight per `(kind,locale,content_hash,format_version)`. I/O/parser runs without registry/flight locks. Waiters share success/failure; parser panics wake waiters instead of hanging. Failures are cached until trim; registry metadata is capped at 128 keys. In-flight entries survive trim, preventing duplicate loaders. Active jobs/native views hold `Arc<ResourceOwner>`; old and new generations coexist safely. If trim races required loading, its result may serve the waiting job but is not re-cached. Optional stale results are discarded. Cache-only refs are dropped on pressure; outstanding job refs are never forcibly unmapped.

Optional prediction loading requires `optional_ticket(first_local_snapshot, idle_ms>=200, !capture_starting, budget_admitted)`. Host submits work to its **single low-priority I/O worker**, not UI/Rime; ticket epoch is rechecked on publish. Key activity/model/editor changes call `invalidate_optional()` and reset the host idle clock before re-evaluating admission; this does not lift pressure policy or grow cache limits. The host owns the I/O queue and transient loading budget; tickets do not create worker threads or admit unbudgeted models.

Disposable caches are real byte-capacity-limited buffers (allocated capacity is counted): LM 1 MiB/1024 entries, user hot index 2 MiB, candidate snapshots 256 KiB/3 entries, glyph 1 MiB. Learning persistence and recoverable drafts do **not** belong here.

| Signal | Action |
|---|---|
| `visible_idle` | new epoch; reopen optional admission; restore normal cache limits |
| `hidden` / `moderate` | cancel optional publishing, evict optional mapping cache refs, clear snapshot/glyph caches, shrink LM to 128 KiB/128 entries and hot index to 256 KiB/128 entries; keep base dictionary cache |
| `background` / `critical` / `extension_stopping` | disable optional admission; clear all disposable caches/mapping cache refs; live owners remain valid |

These APIs can be invoked directly through **existing** JNI and async N-API entrypoints, without an editor handle or new FFI symbols:

```kotlin
OpenLessNative.nativeImeActorLiveCall("memory_signal", "", "\"moderate\"")
OpenLessNative.nativeImeActorLiveCall("memory_signal", "", "\"hidden\"")
```

```typescript
await nativeHost.imeActorLiveCall('memory_signal', '', JSON.stringify('background'));
```

Adapters map actual SDK lifecycle/pressure callbacks to symbolic signals (do not compare Android trim levels numerically or invent a Harmony callback). Hidden alone does not cancel authorized recording; capture/lease shutdown remains explicit speech policy. Reports distinguish `unmapped_bytes`, `deferred_bytes`, `in_flight_loads`, and actual disposable `cache_freed_bytes`; none is measured PSS. PSS decrease, allocator high-water behavior and device timing still need real-device measurement.

## Offline benchmark (`ime_eval_harness`)

`benchmark_offline` accepts a licensed/synthetic corpus plus an engine callback returning the complete ranked candidate list. Warmup rounds are excluded; measured rounds record whole-sentence exact Top-1, Top-5 recall, corpus-weighted Unicode-scalar Levenshtein CER, explicitly annotated no-typo-input wrong-change rate, and nearest-rank warm P50/P95 in microseconds. Clean pinyin may differ from reference Chinese. No normalization is implicit. CER includes insertions and may exceed 100%. Empty outputs count as misses/deletions; empty reference/corpus, no warmup/measurement, or callback errors fail evaluation.

Reports include a SHA-256 fingerprint over ordered input/reference/clean annotations and serialize to JSON. `assert_no_regression` rejects incomparable/empty corpora and independently checks Top-1/Top-5 drops, CER/clean-error increases, P50/P95 increases and an absolute P95 ceiling. Configure real statistical tolerances per platform; a synthetic microbenchmark is not a device SLA.

Existing M1 reranker fixtures/metrics remain compatible and are **candidate-list diagnostics**, not real pinyin accuracy. A standalone synthetic smoke runner demonstrates report/baseline usage:

```sh
cd openless-all/app
cargo run -p openless-core --release --example ime_offline_bench -- --synthetic > /tmp/ime-baseline.json
cargo run -p openless-core --release --example ime_offline_bench -- --synthetic --baseline /tmp/ime-baseline.json
# Real-engine paired/byte-bucket gate: see ime-backend-closure.md (--real-rime LIB DATA).
cargo test -p openless-core --lib ime
```

Replace the example callback/corpus with the actual licensed local engine for release assessment. Separate cold/warm runs, platform/device/OS/model versions and length buckets. Do not interpret callback CPU-ready latency as physical frame presentation.
