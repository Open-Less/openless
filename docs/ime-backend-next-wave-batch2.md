# IME backend Next-Wave Batch 2 (PR #1544, local implementation)

## Scope and boundaries

This batch implements **local engineering slices of B10, B18, B21, and B07** (including
B04-style provenance requirements at the export boundary). It does not claim completion of
the research packages' data, native-device, quality, or performance acceptance gates.
No weights, vocabulary, candidate outputs or training labels from closed-source IMEs are used.
No AOCI, target-directory override, device performance claim, or push is part of this batch.

### B10: confirmed segment locks and partial re-decode

- `ime_context_prediction::partial::PartialDecode` is a revision-bound edit/lock planner.
  Only an explicit contiguous confirmed prefix is reusable. Each lock binds raw bytes and
  consumed span, not a Chinese-text-length guess. Editing inside a lock revokes that lock
  and all later locks. Insertion at its end preserves the prefix. Every edit invalidates
  suffix evidence; stale revisions cannot stitch candidates.
- The callback receives only the exact unlocked suffix, preserving `xian` versus `xi'an`.
  Lock/text/raw counts and lengths are bounded. Returned segments must consume the complete
  suffix contiguously; no offset guessing or partial-result publication is allowed.
- `SegmentPinyinLocked` is an actor command, guarded by the current composition `Scope` and
  local-candidate privacy policy, returning the existing `PinyinSegmented` preview event.
  Its local adapter uses the existing bounded pinyin segmenter on the suffix only. Search
  exhaustion returns raw-only, not a stitched misleading partial sentence.
- The local adapter retains the existing 128-byte suffix/512-term bounds and lowercase
  pinyin capability. Apostrophe-aware native decoding can consume `PartialDecode::plan`
  directly; it is **not** silently simulated by deleting separators. Whole raw is <=4096
  bytes, prefix <=128 explicit locks. This is not a replacement Chinese decoder.
- Platform/native selection adapters still must verify candidate identity/consumption before
  constructing locks. This command only produces previews and cannot commit text or learn.
  Automatic Rime frontier/LM-state caching and the 25% ARM64 P95 claim remain unvalidated.

### B10 follow-up: key-cost tiers and confirmed syllable locks in the native decoder

- Every lattice edge now carries a cost tier: `EXACT` full spelling, `INITIAL` for a
  syllable entered as its initial (`wozhj`, short-code expansion), and `CORRECTED` for a
  neighbor/slip/transposition repair (`zhemg`). The tier is a hard ordering key because the
  lexical prior spans about 2000 units between a rare and a maximal frequency, so no score
  penalty can keep a million-hit repaired word below an exact spelling.
- A spelling the lexicon covers end-to-end is never repaired: full-span `CORRECTED`
  candidates are dropped whenever an `EXACT` path consumes the whole input. Repairs remain
  available when nothing exact covers the input (`sui` -> 水, `zhemg` -> 正) and when real
  touch coordinates confirm the substitution. `xian` therefore keeps 先/现 and 西安 and no
  longer surfaces 险恶; single-syllable `xian` and two-syllable `xi+an` rank by real
  frequency instead of by correction cost.
- `NativeImeEngine::query_with_syllable_prefix` accepts the user's confirmed syllable prefix
  (for example `["xi", "an"]`). The prefix is converted to raw byte boundaries, tolerates a
  single apostrophe separator, and prunes every edge that spans an inner boundary, leaves
  the locked region early, or uses anything but an exact spelling inside it. Locking
  `xi+an` on `xian` makes 西安 lead even when it is far rarer than 先. A lock that no longer
  matches the live composition is dropped rather than failing the decode, and the unlocked
  suffix keeps its normal ranking.
- These are local decode changes only: no host write, no learning, no frontend or platform
  file is touched by this slice.

### B18: deterministic draft-only speech layer

- `ime_speech::postprocess` preserves separate raw/text output; coordinator retains raw ASR,
  processed draft, user edits and existing polish preview separately.
- `speech_create` optionally accepts
  `"postprocess":{"punctuation":true,"remove_fillers":true,"code_scene":false}`.
  All switches default off. Code scene bypasses both transformations.
- Conservative punctuation converts ASCII punctuation only between Han characters and adds
  final Chinese sentence/question punctuation to final blocks ending in Han. No speculative
  comma insertion on every partial or punctuation conversion inside ASCII tokens. A sentence
  ending in Latin/numbers is intentionally left alone rather than risk altering a URL/value.
- Optional cleanup removes only standalone leading `嗯 ` / `呃 ` / `额 ` tokens. No global
  repetition deletion, number conversion, ITN, name rewriting or semantic LLM normalization.
- Decimal/money/date/time/ASCII token characters are unchanged. The direct postprocessor
  additionally accepts sorted, nonoverlapping UTF-8 byte entity spans; invalid spans fail
  closed. Names and meaningful phrases are not globally substituted. There is no NER model.
- Only admitted ASR hypotheses enter the layer. User edits revoke ASR publication as before;
  stale hypotheses cannot overwrite edits. Finalization never authorizes a host write and
  production remains DraftOnly. Stable-audio streaming and device F1/CER gates are not claimed.

### B21: staged warmup and accountable resource bytes

- Native `staged_warmup` accepts trusted installed paths and host readiness observations:

  ```json
  {"core_ready":true,"first_local_snapshot":true,"idle_ms":200,
   "capture_starting":false,"budget_bytes":67108864,
   "auxiliary":["/trusted/ime/en.tsv"],"rank32":"/trusted/ime/rank32.olrt"}
  ```

- This is explicit opt-in asynchronous prefetch, not a new synchronous startup dependency.
  A single serial worker warms auxiliary artifact bytes first, then validates/warms OLRT.
  It does not install/activate ranking weights, modify Rime, or run model inference on UI.
  Existing synchronous core asset initialization is not changed by this optional API.
- Admission requires core + first local snapshot + >=200ms idle, no capture startup, sufficient
  budget, and no active warmup. The host must report these observations honestly and continue
  to drive activity calls; this backend does not invent frame/keyboard readiness evidence.
- Every stage rechecks epoch and accounted budget. Live activity and memory pressure revoke
  optional tickets; stale completion cannot publish. Reads are bounded to 8 MiB/artifact;
  model loader also enforces its 300,000-byte artifact cap. At most four auxiliary paths.
  A conservative 24 MiB transient reservation is held until the serial job settles.
- `resource_status` reports stage/running/completed/error/reserved bytes and deduplicated live
  Registry owned/mapped/native-file/cache bytes plus pending loads. Native file size is not
  owned memory; `resident_bytes` is explicitly null. Cache accounting uses Vec capacity.
- Budget is a pre-stage admission guard over Registry resources plus this job's reservation,
  not a process heap limiter: parsed actor lexicons, model graphs outside Registry, audio,
  concurrent mandatory allocations and OS page cache still need independent device profiling.
  It does not claim measured RSS/PSS or total-process memory compliance.

### B07/B04 export slice: reviewed numeric OLRT and cross-language golden

`python3 scripts/export-ime-olrt.py INPUT.json OUTPUT.olrt` exports an explicit, dependency-free
numeric interchange format (not a direct arbitrary LightGBM dump):

- `provenance`: nonempty `source`, `license`, `revision`, and explicit
  `reviewed_for_training_and_distribution: true`. This records a required human review;
  the script cannot itself establish that the declaration is true.
- `trees`: entries with `head: base|personal` and `tree_structure`. Nodes use LightGBM-style
  `split_feature`, numeric `threshold`, boolean `default_left`, `left_child`, `right_child`;
  leaves use `leaf_value`. Only `decision_type: <=`, `missing_type: NaN|None` supported;
  categorical and zero-as-missing models are rejected, not approximated.
- Optional `bias: [base,personal]`, `scale` default to zero biases / unit scale. Enforces
  schema/head feature allowlists, finite values, depth<=5, <=192 trees, node/size/overflow
  bounds, explicit missing routing, aligned directories, and both CRCs.
- Thresholds are **floor-to-f32**, including negative/subnormal values, not round-to-nearest.
  This preserves the source f64 `x_f32 <= threshold_f64` predicate. Leaves use ordinary f32
  conversion; numerical model quality remains a separate training gate.
- `--check INPUT.json OUTPUT.olrt` regenerates in memory and verifies identical bytes without
  rewriting the artifact. `--self-test` validates floor boundaries, allowlists/provenance and
  the checked-in synthetic golden. Rust loads that exact exported binary and checks positive,
  negative, adjacent-f32, missing, observed-zero and nonfinite-feature inference behavior.
- `ime_reranker/fixtures/boundary.{json,olrt}` are independently authored Apache-2.0 synthetic
  test trees, not trained/shipped weights. No licensed production model is fabricated here.

## Validation

From repository root:

```sh
python3 scripts/export-ime-olrt.py --self-test
python3 scripts/export-ime-olrt.py --check \
  openless-all/app/crates/openless-core/src/ime_reranker/fixtures/boundary.json \
  openless-all/app/crates/openless-core/src/ime_reranker/fixtures/boundary.olrt
cd openless-all/app
cargo test -p openless-core --lib ime
```

Tests cover edit/lock invalidation, exact suffix preservation, complete consumption, 128 long
edit sequences, reference-equivalent 16/32-segment outputs with fewer search edges, bounded
raw fallback, privacy, Android/Harmony actor preview integration, speech entity/option/user-edit
safety, resource byte ownership/trim, real asynchronous staged artifact loads, pressure epochs,
invalid models, admission guards, and Python-to-Rust exported boundary/missing semantics.

This slice additionally covers the reported `xian` regression and the manual syllable lock:
an exact spelling is never replaced by a speculative repair even when the repaired word has a
billion hits, a repair still surfaces when nothing exact covers the input, single-syllable
`xian` and two-syllable `xi+an` rank by real frequency, locking `xi+an` prunes every other
segmentation (including the unconstrained CJK tail), the lock tolerates an apostrophe and an
unlocked suffix, and a stale lock is ignored rather than failing the decode.

Final local result: `cargo test -p openless-core --lib ime`: **637 passed, 0 failed,
6 ignored** (1819 filtered out); `cargo test -p openless-core` (all targets, 54 test binaries):
**2811 passed, 0 failed**;
`cargo clippy -p openless-core --all-targets -- -D warnings`: clean. Python exporter
self-tests: **2 passed**, artifact `--check` passed, and `git diff --check` passed. The
existing ignored tests remain ignored; no device/SLA result is inferred from unit tests.
