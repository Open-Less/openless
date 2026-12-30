# PR #1544: full-pinyin mixed publication

This follows [bounded local recall](ime-pr1544-recall-depth.md). The comparison point is `76e9d8dff`, **not** the stored native list. Use the same replay, OLZHNG1 model and resources as in that note. Asset manifest SHA-256: `7bdbefeae58752daca77bd41b8564d5122b913c5f7ef31614bcfb5b363c806ed`.

## What changes

- The primary, full-pinyin, non-T9 Chinese lane retains the raw escape (ID 0). English words can compete with a complete pinyin reading; common standalone words can prefer raw without emitting it twice. A short pure-pinyin path can now also supply a full Chinese conversion, even without a native decoder row.
- Language coverage is not adjacency. After Latin text, the next Chinese edge starts a fresh LM segment; subsequent Chinese edges advance it. Native pairs never jump over an English token. The tiny synthetic trigram test injects an isolated LM rather than mutating the running model registry.
- Exact and prefix lookups use sorted maps. Terminal predictions have at most four results per start and twelve per request. The suffix contributes no input length. Brand spellings, boundary priors and intent mappings are locally authored; word-frequency buckets use only the installed licensed English resource. No extra download or model is required. The optional long vocabulary is also consulted for short non-phonetic mixtures. Property names use a bounded character-class grammar and readings already in the installed Chinese dictionary, not stored addresses.
- Composition passes scores and completion metadata into the existing bounded merge. The primary candidate lease still freezes previously exposed identities. The existing letter-spacing preference formats decoded Han/Latin boundaries before publication; default is compact. Adjacent trusted English words use a space. Raw, protected host strings and unconfirmed suffixes are not rewritten. For alphabetic full-pinyin drafts Enter selects raw; Space selects the visible preferred row. This does not change the action key with an empty draft.
- Emoji remains opt-in. Intent suggestions follow a text row or a raw preferred item. Positive sentence forms are constrained, not inferred from an arbitrary suffix such as `不开心`. Explicit user preferences still take precedence. The legacy Rank32 model has no intent feature, so deterministic ordering is retained on those requests.

## Results and limitations

The historical 4,595-row test was rerun before and after the change. The stored native 16 candidates, strict Top-20 comparison, bucket definitions and compact default spacing were unchanged. Mixed and long buckets can overlap.

| Strict Recall@20 | `76e9d8dff` | Updated |
|---|---:|---:|
| Mixed | 37/83 (44.58%) | 52/83 (62.65%) |
| At least 20 target characters | 45/220 | 45/220 |
| All | 2,850/4,595 | 2,931/4,595 |

All 37 previous mixed hits survived. Of the 15 new hits, 11 are property/block-letter cases. This is a **tuning set**; the gain is not a measured effect of predictive typing or emoji. No proprietary asset, exact replay sentence, downloaded entity list or newly trained model was used.

### Complete PublishPro time on the development host

Core `eb6bea6fa`, test profile with `profile.test.package.openless-core.opt-level=1`, assets preloaded. The prior opt-level-1 p95 column is the published historical timing, not a simultaneous control. The stock debug build was used to reproduce the old 37/83 and establish the hit-by-hit comparison.

| Bucket | p50 (ms) | p95 (ms) | p99 (ms) | Prior p95 (ms) |
|---|---:|---:|---:|---:|
| Mixed | 2.050 | 5.357 | 10.167 | 4.490 |
| Long | 9.231 | 13.926 | 15.005 | 12.983 |
| All | 0.782 | 3.377 | 11.829 | 3.520 |

The mixed and long p95 figures are higher than the historical values, though under the proposed 5.5 and 15 ms host budgets. These are single-replay order statistics (83 mixed rows), not device key-to-frame times.

### Accounting for the 46 prior misses

| Observed outcome | Count | JSONL line numbers |
|---|---:|---|
| Now hits | 15 | 445, 1268, 1299, 1451, 2256, 2258, 2259, 2260, 2261, 2264, 2265, 2267, 2268, 2269, 2270 |
| Path present in the constrained DP, absent from finalists | 5 | 53, 54, 1501, 1693, 2203 |
| Requires relaxed Latin matching | 6 | 305, 311, 1367, 1523, 1608, 2120 |
| Missing reading/span even after Latin relaxation | 20 | 7, 8, 10, 14, 16, 22, 37, 40, 56, 239, 296, 315, 326, 439, 446, 451, 479, 814, 935, 2016 |

The observed strict graph covers 57/83 and the relaxed diagnostic covers 63/83. More ranking alone is insufficient for the proposed 67/83 goal. Work remaining includes licensed entity coverage, independent natural validation and device profiling. No new learned cross-language model, persisted personal overlay or incremental beam snapshot cache was deployed.

### Product checks

With the installed lexicon, `woxiangyongpy`, `dakaigith`, `fageiwoem` preferred `我想用Python`, `打开GitHub`, `发给我email`. `woaini` and `woheni` preferred the Chinese readings. With emoji enabled, `kaixin`, `jiayou`, `ok`, `xiexie`, `wohenkaixin` showed `😄`, `💪`, `👌`, `🙏`, `我很开心😄` at rank 2, behind text. The host matrix made 14,000 per-key publications with no observed raw duplication or invalid consumption. Final-key Top-3: 400/400 products, 400/400 prefixes, 200/200 acronyms and 200/200 adjacent pairs.

### Local verification

- `cargo test -p openless-core --lib`: 2,390 passed, 0 failed, 13 ignored. An earlier attempt hit `store::safety_tests::pending_quarantine_resumes_before_opening_replacement_database` (`cannot recover a live database`); subsequent parallel runs passed without database changes. The two external-data tests below were run separately.
- `cargo clippy -p openless-core --lib --tests -- -D warnings`: passed.
- Android Kotlin session + Rust JNI, Harmony TypeScript controller + Rust C ABI: host integration with deterministic editors; not physical-device tests. The new cases check that Enter commits `wifi`, Space commits `WiFi`, and Backspace recovers the draft. The fuzzy-recall test waits for a positive supplemental result instead of asserting on the first primary frame.

## Reproduction

From `openless-all/app`, export the three environment variables from the earlier note. No target-directory override is needed.

```sh
cargo test -p openless-core --lib
cargo clippy -p openless-core --lib --tests -- -D warnings
cargo test -p openless-core --lib installed_mixed_top_three_and_emoji -- --ignored --nocapture
cargo --config 'profile.test.package.openless-core.opt-level=1' test -p openless-core --lib production_mixed_and_long_recall_replay -- --ignored --nocapture
```

`OPENLESS_IME_RECALL_TRACE=1` additionally prints **offline test text**; keep that output private. It records 1-based JSONL row numbers, ranks, preferred text and elapsed microseconds. The observer reruns the graph after the publication timer. A separate dynamic program checks the reference against the observed edges without score pruning. The relaxed check additionally permits arbitrary literal ASCII with case folding. This is a diagnostic of observed spans, **not** an exhaustive upper bound over all possible segmentations or a claim that an unobserved word is absent from the underlying source dictionary. References are never passed to production inference.

From repository root, the independent synthetic smoke test uses the real host ABI, one partial native phrase, no learning, and no commits:

```sh
cargo build --locked --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host
IME_HARMONY_LIVE_LIBRARY="$CARGO_TARGET_DIR/debug/libopenless_harmony_host.so" \
  python3 scripts/tests/test-ime-mixed-matrix.py --per-key
```

The 1,200 final strings are generated from twenty verb prefixes paired with twenty products, twenty incomplete keys, ten acronyms and ten adjacent product/API pairs. This tests composition, duplicate raw exclusion and consumption bounds; it is not a held-out natural typing sample. No device latency is inferred from host results.
