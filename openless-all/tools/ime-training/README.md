# OpenLess IME training pipeline

This directory is the training boundary for the native decoder. It must consume only licensed or synthetic JSONL data and emit versioned OL resources. The runtime does not import Python or training dependencies.

Required artifacts:

- `corpus.jsonl` with `{text, source, license, split}`
- `pairs.jsonl` with `{raw, target, kind, layout, split}`
- `candidates.jsonl` with one candidate set per input revision
- `ranker.olrt` for the base ranker
- `ranker-personal.olrt` for the bounded residual ranker
- `metrics.json` containing Recall@10/20/50, MRR, NDCG@6, short-word visibility, English entity recall, long-prefix stability, correction error rate, and feature missingness

Training must be performed outside the Rust runtime. A release is rejected if the metrics artifact is absent or if the training set has no license and document-level split metadata.

## Reproducible bootstrap

`fetch_wikipedia.py` downloads plain-text random Chinese Wikipedia extracts through the public MediaWiki API. The corpus is CC BY-SA and stores provenance per row. `train_char_ngram.py` emits the compact `OLLM1` artifact for smoke tests and decoder integration. This bootstrap model is for pipeline validation, not a production language model.

## Additional public corpora

The pipeline accepts JSONL from any licensed source with `text`, `source`, `license`, and `split` fields. Recommended sources for commercial review are `open-chinese/chinese-corpus` under Apache-2.0 and `brightmart/nlp_chinese_corpus` under MIT. Research-only corpora must stay in evaluation splits. Keep source and license fields on every derived row so a model release can be audited.

## Deterministic corpus preparation and OLZHNG1

Run `prepare_corpus.py` first to normalize text, remove exact document duplicates, and create deterministic document-level train/validation/test splits:

```sh
python3 prepare_corpus.py --input raw.jsonl --out-dir prepared
python3 train_streaming_olzhng1.py \
  --source local:prepared/train.jsonl \
  --out-dir models/release-1 \
  --eval-corpus prepared/validation.jsonl \
  --vocab-min 3
```

The trainer reads only `split=train` rows, requires source and license metadata, samples using SHA-256 rather than Python's process-randomized hash, refuses empty training and evaluation corpora, and writes `model-manifest.json` with artifact SHA-256, byte sizes, corpus preparation manifest reference, and evaluation. The manifest never sets `release_ready` automatically. License review claims alone do not prove that the consumed corpus matches the cited manifest or that evaluation is adequate. `validation.jsonl` and `test.jsonl` must never be passed as training sources. Use validation for model iteration and reserve test for the final report.

The trainer has explicit in-memory cardinality limits (`--max-ngrams`, default 500,000, and 1,000,000 Chinese bigram types). The input stream is incremental, while counters are bounded by these limits. Raise them only after measuring the build host's memory. Oversized sources fail clearly instead of exhausting memory.


The generated `char-3gram.olzhng1` and `word-3gram.olzhng1` are bootstrap models. Their metrics are pipeline evidence only until the sources, licenses, independent document split, representative task-specific test set, and mobile-device measurements are reviewed.

