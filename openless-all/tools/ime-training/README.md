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
