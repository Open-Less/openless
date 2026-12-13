# Local IME recall and mobile model bundles

Full-pinyin candidate publication composes complete readings from the local Chinese frequency table. Separate bounded beams keep pure-pinyin and mixed paths from crowding each other out during search. Mixed paths cover a dictionary word, an unknown short Latin island, or up to three separated technical terms. They try case variants and short out-of-dictionary islands, and do not publish an identity row. Generic English matches are suppressed for lowercase input with a complete pinyin parse. The 32,000-word English asset is derived from the same pinned CC BY-SA FrequencyWords source; the built-in technical spellings are hand-authored.

Long inputs additionally search the optional `zh-long.tsv` frequency tier from the existing pinned GPL-3.0 Rime Ice dictionary. This tier is not used for glide or short-query prediction. Long inputs retain more homophones and can use the leading exact-query native candidates as soft character-bigram evidence. When OLZHNG1 is installed, paths carry the last two model token IDs, cache transitions for the current decode, and cap the effect of missing unigrams and unattested history. The model does not change the dictionary's reading constraints. Neither recall path opens files or requests network data on a keypress.

The production replay is opt-in because its generated assets and validation corpus are not part of the repository. Give it JSON Lines records with `input`, `text`, and `candidates` fields. The baseline is the stored native top 20; the replay feeds the first 16 native candidates (the host bridge lane limit) through Core and measures the published top 20. The stored replay has no native coverage metadata.

```sh
OPENLESS_IME_TEST_ASSET_DIR=/path/to/generated/lexicon \
OPENLESS_IME_RECALL_REPLAY=/path/to/validation-paired.jsonl \
  cargo test -p openless-core --lib production_mixed_and_long_recall_replay -- --ignored --nocapture
```

Set `OPENLESS_TEST_COMPACT_LM=/path/to/openless-compact-zh.bin` to repeat with OLZHNG1.

| Recall@20 | Stored native baseline | Frequency beam | Frequency + OLZHNG1 |
| --- | ---: | ---: | ---: |
| Mixed Chinese/English | 0/83 | 22/83 | 22/83 |
| At least 20 characters | 4/220 | 7/220 | 24/220 |

The subsequent depth optimization raises frequency + OLZHNG1 recall to **37/83 mixed (44.58%)** and **45/220 long (20.45%)** on the same replay. See [the detailed analysis, latency and verification report](ime-pr1544-recall-depth.md).

## Mobile packager contract

Before starting the Android or Harmony native host, an installer can unpack the catalog-pinned default Zipformer model into `<private_data>/bundled-models/<model_id>/`. For a package without weights, leave this directory absent. The startup worker registers it via `ModelStore::seed_bundled_model`; the app does not treat raw package resources as an installed model. Files must match the catalog revision, lengths and SHA-256 checksums. No weights are added to the repository.

The optional `x-asr-160ms-zh-en-streaming` entry uses the same Sherpa model store. The [Apache-2.0 X-ASR weights](https://huggingface.co/GilgameshWind/X-ASR-zh-en) are sourced from the [Sherpa release archive](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-x-asr-160ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05.tar.bz2), pinned by SHA-256 `8a6fca056e1a342546edd78be4d50274e2c01898e7b8ae8fc336f6410319c399`. Download size is 133.9 MB; recognition files occupy 169.2 MB (170.3 MB for the full extracted release, including sample audio). This is an on-demand download, not part of the app package. Desktop and Android Sherpa streaming configurations resolve the model's actual encoder/decoder/joiner filenames; Harmony does not gain a new native inference backend.

The store adopts an already-valid installation without recopying it. A new install is staged and verified before being published under `<models_root>/sherpa-onnx/<model_id>/`. This operation does not need a network connection. Android uses its configured models root and warms the installed recognizer when native inference is available. Harmony registers the files in `<private_data>/models` without enabling a new inference backend. Desktop hosts keep on-demand downloads.
