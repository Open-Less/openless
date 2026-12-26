# IME Next-Wave Batch 1 — local backend delivery

Branch: `feat/ime-tx-foundation` (PR #1544). This delivery extends the existing transaction,
Rank32, speech DraftOnly and resource-generation foundation; it does not replace them.
No proprietary vocabulary/weights, network corpus download, AOCI or device build is involved.

## Scope by work package

| Package | Delivered locally | Remaining acceptance boundary |
| --- | --- | --- |
| B01 | Shared live-call capability/identity negotiation; core revision, dirty/source identity; per-actor Rank32 schema, model SHA-256, model generation, decoder schema/mode; DraftOnly writer; observed native resource generation; explicit missing/incompatible fallback | Native Rime revision/schema/content hashes remain `null` without native attestation. APK/HAP export/manifest checks and three-platform packaged-artifact matrix are not done. Unknown identity fails a matching requirement, never implies support. |
| B06 | Single background journal owner; asynchronous recovery and save; bounded latest-image mailbox; lifecycle startup/flush; exclusive lock, WAL recovery, compaction, epochs and ack barrier retained | No ARM/device latency measurements or power-cut campaign. Crash before successful flush may lose unflushed positive feedback; no two-second durability SLA under arbitrary disk stalls is claimed. |
| B08 | Versioned field-plus-scene policy for chat/search/code/address/email/number/password/OTP/payment/unknown; shared wire output and backend capability restriction | Mobile field-hint producers/settings must adopt the new command and honor literal spacing/punctuation output. Existing callers retain their old field contract. |
| B11 | Explicit-case names, identifiers, versions, URLs and emails become ordered byte-preservation evidence; deterministic and Rank32 ranking prefer preserved tokens over model scores; IDs and Top-20 budget preserved | No English lexicon/LM, mixed recall lattice or corpus quality claim. Ambiguous lowercase pinyin is deliberately not declared an English proper name. |
| B12/B13 | Explicit Applied-selection ledger yields bounded new-word suggestions only after three independent monotonic days; schema/mode/namespace isolation, recent-support expiry, rejection, undo, privacy and deletion all apply | Suggestions are NOT automatically imported into Rime. User reading confirmation and a public dictionary adapter are a later product milestone. No pronunciation inference or private userdb layout writes. Existing conservative cross-restart age freezing remains. |
| B15/B16/B17 | Added fuzzy/T9/seven-scheme double-pinyin boundary tests; retain exact-first reserve, eight-query cap, T9 syllable lock and full legal-syllable round trips | No learned T9 beam, dialect model or scheme-specific touch model. Existing upstream double-pinyin oracle remains explicitly opt-in. |

These are bounded Batch-1 backend increments, not completion of all B01–B28 or their proposed
large-data/device acceptance gates.

## Capability contract

`native_live_call("capabilities", "", "")` preserves `protocol: 1` and
`bounded_full_document: true`. Optional actor handle returns that actor's active Rank32 model
SHA-256 and generation (including rollback), rather than a global model guess.

A new caller may pass, for example:

```json
{"protocol":1,"required":["personal_async_io","scene_policy_v1"],"rank_schema":1}
```

Optional equality requirements: `core_revision`, `core_source_id`, `core_dirty`, `rank_schema`,
`rank_model`, `rime_schema`, `resource_generation`. `compatible: false`, `missing`, and
`fallback: "literal_local"` tell the caller to keep basic input and not activate that feature.
Rime/schema and model identity are never invented from source-file presence. Handle-free
model identity is null because models are actor-scoped. The native generation is an observed
process deployment epoch, **not** a resource content hash. `core_source_id` is a deterministic
non-cryptographic source fingerprint, not a security signature. Model identity is SHA-256.
Capabilities perform no resource load or personal-content read. Startup and settings should
use the same query; this change does not claim old installed mobile binaries now contain it.

## Persistence and lifecycle contract

* `AsyncJournal` owns at most one in-flight Store image and one pending latest image, each
  bounded by the existing event ledger limits. Coalescing is lossless for the *latest state*:
  every image contains events, epoch, monotonic event IDs and ack barrier.
* Directory creation, lock acquisition, recovery, serialization, append, fsync and compaction
  happen on the worker, not on key/ack dispatch. Submission clones bounded in-memory state;
  the mailbox mutex is never held over disk operations. Disk failure retains the latest image,
  reports failure, and retries with a bounded 200 ms worker backoff. Queue fullness never waits
  for space or discards the latest image.
* Recovery starts only under an allowed learning policy. Cold normal requests return retryable
  `Busy` without consuming their request ID until recovery finishes, rather than accepting
  learning and then overwriting it with recovered state. Hosts may call the lifecycle-only
  `prepare_personal` live operation **after entering an authorized editor**, off UI/key dispatch,
  before accepting input. A sensitive editor never triggers recovery. Recovery failure is
  visible and must not be presented as ready/durable learning. Hosts can re-enter with learning
  disabled to keep basic input available while reporting the unavailable personal store.
* `flush_personal` is an explicit lifecycle-only barrier. Hidden/background/extension-stopping
  memory signals flush before trimming. Registry destruction and Drop also drain/join the
  writer. These lifecycle barriers may wait for storage and must not run on the UI/key path.
  A failed explicit flush or registry destruction returns failure, not a deletion-success ack.
* Clearing updates memory immediately; an already loaded journal can persist a deletion epoch
  even after field permissions are removed. Clearing a configured but unrecovered journal
  returns Busy rather than claiming the unknown disk state was deleted. A UI must wait for a
  successful `flush_personal` before confirming durable deletion. Ordinary learning-change
  events are memory acceptance, not durability acknowledgements.
* Successful graceful flush preserves all accepted pending state. Sudden process kill/power
  loss before flush can lose unflushed feedback. Permanent I/O failure cannot promise durability;
  it is explicitly surfaced. No claim of crash-proof zero data loss or flash-latency SLA is made.

## Scene contract

`configure_scene` is a trusted, capability-restricting field transition. It clears old
composition/tickets/grants, returns `ScenePolicy`, and cannot upgrade a password/unknown field.
Changing to a more permissive scene cannot restore removed capabilities; a real `enter_editor`
is required. Sensitive/unknown/code/email/number scenes keep the raw/literal path and deny
personal reads/writes, context-derived candidates and cloud access through existing transaction
gates. Address disables cloud; search disables association. Backend command guards prevent
cloud/association/autospace bypasses even if a caller ignores policy output. Smart-punctuation
helpers in non-smart normal scenes preserve the requested scalar; literal restricted scenes
should use the basic raw input route, not context-reading helpers. No package whitelist,
location access, automatic mode switching or network call is introduced.

## Validation

Run from `openless-all/app` without changing `CARGO_TARGET_DIR`:

```sh
cargo test -p openless-core --lib ime
```

Result: **469 passed, 0 failed, 3 ignored** (the `ime` substring filter also matches existing
runtime/timeout tests). A nested existing subprocess test separately reports one pass.
The three opt-in ignores are live cloud smoke, public dictionary download, and the
SHA-verified upstream double-pinyin oracle. None were enabled for this local batch.

Coverage includes incompatible/missing native capabilities, schema/model mismatch, malformed
requests, model identity across invalid install/rollback, the field/scene matrix and sensitive
wire transitions on both host fixtures, stalled bounded writer, coalesced deletion/recovery,
I/O failure then retry, no private-field directory creation, mixed-case protection against
external ranking without bypassing the repair Top-3 reserve, new-word aging/rejection/undo/schema isolation, T9 locks/budgets and seven
scheme partial/Unicode/invalid-code boundaries. Existing transaction/privacy/speech/resource
regressions remain in the same run.
