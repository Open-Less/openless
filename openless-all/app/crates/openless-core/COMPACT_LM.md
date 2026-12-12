# Optional OLZHNG1 language model

`ime_compact_lm` reads the compact training format using Rust and the core's existing
JSON/resource infrastructure; no Cargo dependencies, native LM runtime, model or
corpus assets are added.

Hosts explicitly call `ime_compact_lm::install(shared_registry(), path, content_hash)`
on their resource I/O worker, after normal idle/budget admission. The identity must
change when content changes; it is supplied by the trusted installer, not computed
or authenticated by this API. Nothing opens files from the key/rerank/predict path.
A missing file returns `Ok(false)` without replacing any already installed model.
Invalid data returns an error without replacing it. Pressure disables publication
and drops the active generation; existing scoring snapshots remain valid. A host
must explicitly reinstall after returning to visible idle.

The reader checks magic, JSON header/version/order/quantizer, vocabulary IDs,
checked record lengths, strict key ordering, packed IDs, and exact file length.
Each packed key is binary-searched; probabilities are `-q / 8` in log2, with one
log2 backoff penalty per missed order and unknown vocabulary ID zero, matching the
Python reference reader. Record storage is shared with the ResourceRegistry.

The text adapter uses greedy longest vocabulary matches of up to two Unicode
scalars, not jieba. Consequently text segmentation is deterministic and lightweight
but not guaranteed identical to training segmentation. Rank32 slots 8/9 receive
natural-log score/context gain sums (normalized by the existing feature extractor),
and slot 10 receives the mean backoff depth normalized to [0, 1]. Absent models
leave the existing evidence/missing-mask behavior unchanged. Next-word prediction
only weights existing dictionary matches; it never enumerates the LM vocabulary.

Validation:

```sh
cargo test -p openless-core --lib
cargo clippy -p openless-core --lib --tests -- -D warnings
# Optional external fixture, never copied into the repository:
OPENLESS_TEST_COMPACT_LM=/path/to/openless-compact-zh.bin cargo test -p openless-core --lib ime_compact_lm
```
