# Optional OLZHNG1 language model

`ime_compact_lm` reads the compact training format using Rust and the core's existing
JSON/resource infrastructure. No Cargo dependencies, native LM runtime, model or
corpus assets are added.

Hosts can publish independently trained character and word tables together with
`install_bundle(registry, chars_path, chars_hash, words_path, words_hash, manifest_id)`.
Both files are size-limited, SHA-256 checked, and fully parsed before one immutable
`CompactLmBundle` becomes visible. A failed member leaves the previous bundle intact.
`bundle_snapshot()` returns an `Arc` snapshot that remains valid across later installs.
Bundle generations increase on each successful publication. The legacy `install` and
`snapshot` API remains available as a single-table compatibility path. New engine
instances prefer the bundle and use the legacy table for both roles only when no bundle
has been published. `set_word_evidence_enabled(true)` explicitly opts into word-level evidence. It is disabled
by default because the OLZHNG1 tokenizer is not guaranteed to match native lexicon
edges. The independent model tokenizers remain model-defined, so this API does not
imply that the two vocabularies share token boundaries.

A missing file returns `Ok(false)` without replacing any already installed model.
Invalid data returns an error without replacing it. Pressure disables publication
and drops the active generation; existing scoring snapshots remain valid. A host
must explicitly reinstall after returning to visible idle.

The loader accepts files up to 64 MiB (67,108,864 bytes). It checks the opened
file's metadata before allocating a read buffer or reading model data, then limits
the read to 64 MiB plus one byte to detect growth after the metadata check. An
oversized file returns an error before checksum validation or publication and
leaves the installed model unchanged. The limit applies to file size. Runtime
memory usage also includes read-buffer capacity and parsed structures.

The reader checks magic, JSON header/version/order/quantizer, vocabulary IDs,
checked record lengths, strict key ordering, packed IDs, and exact file length.
Each packed key is binary-searched; probabilities are `-q / 8` in log2, with one
log2 backoff penalty per missed order and unknown vocabulary ID zero, matching the
Python reference reader. Record storage is shared with the ResourceRegistry.

The text adapter uses greedy longest vocabulary matches of up to two Unicode
scalars. Consequently text segmentation is deterministic and lightweight without
a jieba dependency, but is not guaranteed identical to training segmentation.
Rank32 slots 8/9 receive
natural-log score/context gain sums (normalized by the existing feature extractor),
and slot 10 receives the mean backoff depth normalized to [0, 1]. Absent models
leave the existing evidence/missing-mask behavior unchanged. Next-word prediction
only weights existing dictionary matches; it never enumerates the LM vocabulary.

Run focused reader and installation validation with

```sh
cargo test -p openless-core --lib ime_compact_lm
# Optional external fixture, never copied into the repository:
OPENLESS_TEST_COMPACT_LM=/path/to/openless-compact-zh.bin cargo test -p openless-core --lib ime_compact_lm
```
