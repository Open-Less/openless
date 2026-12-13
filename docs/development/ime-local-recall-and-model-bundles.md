# Local IME recall and mobile model bundles

Full-pinyin candidate publication can compose a complete reading from the local Chinese frequency table. Separate bounded beams cover mixed Chinese/English and long Chinese input. Generic English matches are suppressed for valid all-pinyin input; a small technical vocabulary covers common acronyms and product spellings that the general English dictionary can miss. If a host already installed an optional OLZHNG1 model, the long-sentence beam also uses its scores. Neither recall path opens files or requests network data on a keypress.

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

## Mobile packager contract

Before starting the Android or Harmony native host, an installer can unpack the catalog-pinned default Zipformer model into `<private_data>/bundled-models/<model_id>/`. For a package without weights, leave this directory absent. The startup worker registers it via `ModelStore::seed_bundled_model`; the app does not treat raw package resources as an installed model. Files must match the catalog revision, lengths and SHA-256 checksums. No weights are added to the repository.

The store adopts an already-valid installation without recopying it. A new install is staged and verified before being published under `<models_root>/sherpa-onnx/<model_id>/`. This operation does not need a network connection. Android uses its configured models root and warms the installed recognizer when native inference is available. Harmony registers the files in `<private_data>/models` without enabling a new inference backend. Desktop hosts keep on-demand downloads.
