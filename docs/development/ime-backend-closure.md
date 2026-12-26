# IME backend closure: B01/B02/B03/B05/B16/B28

## Native consumption and identity

* The bridge binds the **librime 1.17.0 C++ ABI**, with a runtime version check.
  `Service::GetSession()->context()->composition().back().GetCandidateAt(index)`
  supplies actual `Candidate::start/end/type`. Lazy menu materialization is read-only:
  no candidate selection/replay, main-session keys, commits or userdb writes.
* Structured identity is `session:revision:absolute_index`. Android/Harmony require
  matching session, raw input, empty commit, revision, rank, identity, source and full
  `[0,input_bytes)` consumption. Input here is restricted to ASCII pinyin/table codes.
  Unknown/partial/stale candidates cannot borrow coverage from an equal text row.
* The trusted native identity callback is wired into **both** Rust hosts. Capabilities
  report actual availability, Rime version, deployed exact-schema readiness and a
  `sha1:` content digest. Registry deployment generation is still lifecycle metadata,
  never presented as a content hash. The digest covers sorted relative names, LE64
  lengths and actual main-resource bytes; userdb is excluded. Exact schema source is
  covered; volatile compiled-YAML timestamps are excluded. Mobile Rime builds disable
  timestamps so compiled prism checksums are reproducible too. Final package files
  are independently verified with SHA-256.

## Real replay (not a release-accuracy claim)

```sh
cd openless-all/app
cargo test -p openless-core --lib ime
cargo run -p openless-core --example ime_offline_bench -- \
  --real-rime /absolute/path/to/pinned-host-rime-engine.so \
  ../../scripts/tests/ime-replay-data > /tmp/ime-real.json
cargo run -p openless-core --example ime_offline_bench -- \
  --real-rime /absolute/path/to/pinned-host-rime-engine.so \
  ../../scripts/tests/ime-replay-data --baseline /tmp/ime-real.json
```

The host library is production `rime_engine.cpp`, linked against actual 1.17.0; the
optional test shutdown helper is `scripts/tests/ime-pro-rime-driver.cpp`. No model or
closed-source weights are needed. The CC0 dictionary in `ime-replay-data` is authored
for this small regression gate, not a mock callback and not external accuracy evidence.
The driver owns two disposable non-learning sessions (paired exact baseline/treatment).
Missing engine/data, wrong ABI, invalid identity or transport EOF are hard errors.
Synthetic callback smoke tests require explicit `--synthetic`; default invocation fails.

The real mode exercises the complete production correction syllable trie and reusable
workspace, native decoder queries, and current **shadow/exact-first/no-auto-rewrite**
policy. It reports seven independently annotated cases, clean proper-name attribution,
all five byte buckets (4/8/16/32/64), actual search and literal fallbacks, query/repair
counts, paired quality and host elapsed timings. Saved-baseline gates reject mismatched
engine/resource/policy/corpus, quality regressions and byte-bucket fallback/P99 regressions.
These IPC timings are **not** an ARM CPU/device-frame SLA or a statistical release gate.

## T9

The finite digit→syllable trie is compiled once. Approved installed `zh.tsv` rows
compile a bounded prefix-reachability/frequency index; each prefix/first-syllable-lock
stores at most eight paths. Scoring precedes generic segmentation truncation. Future
word reachability only scores the entered syllable prefix, not arbitrary untyped words.
Explicit locks have separate constrained queues and cannot be overridden by frequency.
`7487832` includes `shu'ru'fa`; tests exercise 2–32 digits without letter Cartesian products.

## Final artifact gate

```sh
python3 scripts/check-ime-final-package.py --package final.apk \
  --manifest coordinator-approved-ime-manifest.json \
  --capabilities installed-app-capabilities.json
```

Also accepts a HAP/ZIP or an unpacked final staging directory. No build/upload is done.
Use capabilities obtained **from that installed final artifact after exact-session
creation**, not a source-tree prediction. Manifest format:

```json
{
  "format": 1,
  "files": {
    "lib/arm64-v8a/libopenless_lib.so": {"sha256": "<64 hex>"},
    "lib/arm64-v8a/libopenless_rime.so": {"sha256": "<64 hex>"},
    "assets/rime/rime_ice.dict.yaml": {"sha256": "<64 hex>"}
  },
  "requirements": {
    "protocol": 1,
    "core_revision": "<actual revision>",
    "core_source_id": "<16 hex source identity>",
    "core_dirty": false,
    "rime.available": true,
    "rime.revision": "1.17.0",
    "rime.schema": "openless_pinyin_exact",
    "rime.resource_digest": "sha1:<40 hex>",
    "rime.candidate_query": "librime-1.17.0-cxx-span-v1"
  }
}
```

`files` must enumerate **every** packaged native library and Rime resource (the sample
above is deliberately incomplete). The gate streams large resources, verifies SHA-256,
rejects missing/extra files and archive path/duplicate errors, verifies required native
exports with `readelf`, and compares runtime protocol/content identity requirements.
The release coordinator must approve the manifest from the final package. Unit tests
cover valid directory/archive, tampering, inventory, ABI and runtime identity mismatches;
these fixture passes do not certify an APK/HAP that has not been supplied.

Additional checks:

```sh
IME_NATIVE_RIME_LIBRARY=/absolute/path/to/pinned-host-rime-engine.so \
  python3 scripts/tests/test-ime-native-consumption.py
KOTLIN_LIB_DIR=/path/to/kotlin/compiler/lib JSON_JAR=/path/to/org-json.jar \
  bash scripts/test-ime-live-rime-consumption.sh
python3 scripts/tests/test-ime-final-package.py
```

## Local validation for this closure

* `cargo test -p openless-core --lib ime`: **483 passed, 0 failed, 3 ignored**.
* Actual pinned 1.17.0 engine: **3 tests** (full/partial spans and main-session/userdb
  isolation, stale revision rejection, independently reproduced resource digest).
* Production Kotlin and ETS adapters: **5 groups each**, all passed.
* Final-package gate: **6 tests**, all passed; source-integrity/cache tests: **4 + 2**;
  existing adapter wiring contract: **6**, all passed.
* Real native replay and saved-baseline gate both passed: **7 paired cases**, all five
  nonempty byte buckets, zero introduced clean errors. Long-input search fallbacks remain
  explicitly reported, not treated as successful correction or device performance evidence.
* Both Rust hosts passed `cargo check --lib` (existing Android warnings remain). Actual
  host C++ bridge build/load and JNI/Harmony SDK C++ syntax checks passed; Harmony uses
  the builder's verified, compatibility-patched Boost working tree.
* No final APK/HAP was provided: artifact acceptance itself remains the coordinator's
  invocation of the new gate against the final package and its installed runtime snapshot.

All work is local; no AOCI, target-directory override or push is required.
