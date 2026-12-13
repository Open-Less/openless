# PR #1544: bounded local recall and optional bilingual ASR

## Scope and provenance

No proprietary dictionaries or weights were imported. English grows from 16,000 to 32,000 entries from the already-pinned FrequencyWords/OpenSubtitles source (CC BY-SA 4.0). Common technical spellings are hand-authored. Chinese retains the existing general 24,000-phrase vocabulary and adds an optional 72,000-phrase `zh-long.tsv` tier from the same pinned Rime Ice `base.dict.yaml` (GPL-3.0). Attribution ships with both mobile resource channels. The long tier is content-hashed in `lexicon-v1.json`, loaded once, and does not enlarge glide or short-query prediction vocabularies. Older installations without the tier remain supported.

The replay and optional OLZHNG1 model remain external:

- Replay: `/data-win/openless-cache/ime-train/prod/validation-paired.jsonl`, 4,595 records, SHA-256 `59b8e475ca2a193d84ad0b61a10a607758a8e78c5e66115105dc6b0b1676fed5`.
- Model: `/data-win/openless-cache/ime-train/openless-compact-zh.bin`, SHA-256 `80a8a9915870b392ec76aae8222937c1b0e8a8d4797683f85b01bdebd345390a`.
- Generated assets: `/data-win/openless-cache/agent/scratch/pr1544-recall-expanded`.

This is the requested regression/tuning corpus, not an untouched generalization test or a direct comparison against a commercial IME. No reference sentences were added to a dictionary. A broader independent held-out evaluation is still necessary before claiming commercial parity.

## Failure analysis and changes

Mixed failures were not predominantly modern technical vocabulary: this replay also contains actor names, television stations, Latin personal names, building letters and truncated Wikipedia text. Examples include `林欣彤A`, `KBS水木连续剧…`, repeated `IEEE`, and `调节性T细胞…`. The old implementation required a single dictionary word of at least four letters and discarded all generic English whenever the entire reading could be segmented as pinyin. It also published at most eight mixed completions. Missing short letters, canonical case variants, and incomplete English coverage were structural barriers.

The new lattice normalizes ASCII case, preserves typed spelling where available, generates title/uppercase alternatives, supports short unknown Latin islands, and permits up to three separated known technical terms. It prevents adjacent unknown fragments and repeated-letter noise from taking over Chinese input. Generic dictionary words cannot simply replace a known Chinese reading. The raw identity candidate is still excluded at publication. Arbitrary multiword CamelCase, English that is also valid pinyin, and OOV Chinese names remain difficult: examples still missed include `王敏奕饰Gennie`, `林欣彤AreYouOkay插曲`, and `…INSEE市镇编码为`.

Long failures include missing low-frequency phrases, homophone alternatives pruned before sentence scoring, and unknown names. A reachability probe over the original assets found that only 36/220 reference long sentences could be spelled under the old four-single-character fallback cap; exposing eight alternatives raised this lexical upper bound to 74/220 even before ranking. Increasing beam width alone could not recover words absent from the lattice.

Long composition now searches the next frequency tier without changing short-query recall. It uses a bounded 20-path long beam and eight single-character alternatives. Native exact-query output contributes only soft local character-pair evidence, not an unrestricted rewrite. OLZHNG1 scoring carries the last two token IDs across edges instead of retokenizing a prefix suffix at every extension. A 2,048-slot, full-key-checked transition cache has a fixed memory bound; collisions only cause recomputation. Unknown-token and backoff penalties are capped; contextual gain is interpolated with unigram evidence. No model is trained or loaded on a keypress.

## Same-corpus results

Baseline commit `7f05277ad` was reproduced locally with the same optional OLZHNG1 model:

| Recall@20 | Before | After | Absolute change |
|---|---:|---:|---:|
| Chinese/English mixed | 22/83 (26.51%) | 37/83 (44.58%) | +18.07 percentage points |
| At least 20 characters | 24/220 (10.91%) | 45/220 (20.45%) | +9.55 percentage points |

The updated replay scans and publishes all 4,595 rows, not just the two selected categories. The stored native baseline remains 0/83 mixed and 4/220 long. The native stored top-20 overall is 2,593/4,595; the new merged overall result is 2,850/4,595. Native input to Core remains the first 16 rows, as required by the bridge lane budget.

Reproduce from `openless-all/app` (without changing `CARGO_TARGET_DIR`):

```sh
OPENLESS_IME_TEST_ASSET_DIR=/data-win/openless-cache/agent/scratch/pr1544-recall-expanded \
OPENLESS_IME_RECALL_REPLAY=/data-win/openless-cache/ime-train/prod/validation-paired.jsonl \
OPENLESS_TEST_COMPACT_LM=/data-win/openless-cache/ime-train/openless-compact-zh.bin \
  cargo test -p openless-core --lib production_mixed_and_long_recall_replay -- --ignored --nocapture
```

Set `OPENLESS_IME_RECALL_TRACE=1` to print misses and published top-20 candidates for diagnosis. Timings cover the complete `PublishPro` call, not only lattice expansion, and exclude model/lexicon loading. Debug-build measurements are not product latency claims.

An additional complete replay with `cargo --config 'profile.test.package.openless-core.opt-level=1' test ...` produced identical recall and these host measurements:

| PublishPro wall time | p50 | p95 |
|---|---:|---:|
| Mixed | 2.071 ms | 4.490 ms |
| Long | 8.626 ms | 12.983 ms |
| All 4,595 | 0.640 ms | 3.520 ms |

These are millisecond-scale host observations, **not sub-millisecond long-sentence latency**, not isolated release-build/device measurements, and not a guarantee for low-end mobile CPUs. The opt-level-1 test profile still includes test/debug overhead. Scratch optimized lattice-only probes were faster but are not substituted for these end-to-end figures.

## Final local verification

- `cargo test -p openless-core --lib`: **2,354 passed, 0 failed, 12 ignored** (`/tmp/pr1544-acceptance-parallel.log`). One earlier run failed in unrelated `store::safety_tests::damaged_header_is_quarantined_and_backup_is_reimported` with `cannot recover a live database`; a clean rerun of the exact requested command passed. No database code was changed to suppress it.
- `cargo clippy -p openless-core --lib --tests -- -D warnings`: passed (`/tmp/pr1544-acceptance-clippy.log`).
- `tsc --noEmit`: passed after adding translations in all supported locales.
- Python byte-compilation of both modified asset scripts: passed.
- Complete replay with opt-level 1: passed, 4,595 records (`/tmp/pr1544-replay-release.log`). Baseline reproduction is in `/tmp/pr1544-baseline.log`.
- No AOCI, no `git push`, and no override of the inherited `CARGO_TARGET_DIR`.

## Optional X-ASR

`x-asr-160ms-zh-en-streaming` is registered in unified `ModelCatalog`/`ModelStore` as an online Sherpa Zipformer with Chinese/English languages. It is not selected or downloaded on startup. The existing 30,975,688-byte Chinese 14M model remains the bundled default.

- License: Apache-2.0, upstream model card `https://huggingface.co/GilgameshWind/X-ASR-zh-en`.
- Archive: `https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-x-asr-160ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05.tar.bz2`.
- Archive bytes: 133,898,007; SHA-256 `8a6fca056e1a342546edd78be4d50274e2c01898e7b8ae8fc336f6410319c399`, independently rechecked against the local verified archive.
- Recognition files: approximately 169.2 MB; full archive extraction including sample audio: approximately 170.3 MB.

Downloads use the existing verified archive staging/install flow, with required encoder, decoder, joiner, tokens and BPE paths. Desktop and Android online runtimes now resolve filenames through the catalog target rather than hardcoding the older model's epoch filenames. UI options and all eight translations identify the optional package. Harmony receives catalog/storage support, not an unimplemented inference backend. Actual device first-character latency, endpoint behavior, noise robustness and memory remain follow-up acceptance work; the earlier ASR report is not replaced by this catalog integration.
