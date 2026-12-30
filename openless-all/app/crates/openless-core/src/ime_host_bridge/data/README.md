# Mobile IME native lexicon v1

These resources serve the default-off Android/Harmony IME actor only. No runtime download,
network request or per-keystroke dictionary transfer. `OnceLock` parses each resource once.
Do not treat this as a trained contextual language model.

## Attribution and source locks

- `zh.tsv`: 24,000 highest-frequency multi-character entries and a reviewed everyday
  phrase supplement extracted from **Rime Ice**
  `cn_dicts/base.dict.yaml`, upstream commit `88bf44d41b4f33ed2578b896e9d9606b572f7592`.
  https://github.com/iDvel/rime-ice . Upstream GPL-3.0 text is included as `RIME-LICENSE`;
  retain attribution to Rime Ice and its upstream dictionary contributors (THUOCL,
  华宇野风, 现代汉语常用词表 and Tencent word vectors). Frequencies are the upstream
  tuned dictionary weights, not a claim of raw corpus occurrence counts.
  Source SHA256: `c1f07daa4680a437a04169211e4a80b19923fd61cff322753d3ee98a7e1bffc8`.
  Single-character fallbacks use `cn_dicts/8105.dict.yaml` at the same commit
  (SHA256 `1f9a42b91dea6982baee2551981780271aeffd78876662b9c9f324e56b37b120`),
  filtered to weighted ASCII pinyin and Han characters.
- `zh-long.tsv`: up to 72,000 additional phrases from that same `base.dict.yaml`
  (ranks 24,001–96,000, excluding duplicates), for long composition only.
- `en.tsv`: 32,000 lowercase ASCII entries ranked by actual OpenSubtitles2018 occurrence
  counts, from **FrequencyWords**, author **Hermit Dave**, commit
  `525f9b560de45753a5ea01069454e72e9aa541c6`, file `content/2018/en/en_50k.txt`.
  https://github.com/hermitdave/FrequencyWords . **CC BY-SA 4.0 content** (not the
  repository code's MIT license); license included as `CC-BY-SA-4.0.txt`.
  Adaptation: ASCII filtering, ranking and bounded subset, TSV format conversion.
  Source SHA256: `5351ff405b1126ef555791dd4d9798a48e3e9a501a9fc481a9da957752cfb458`.
  The derived English data retains CC BY-SA 4.0.

The TSVs are **not tracked or embedded in Rust**. Generate with
`python3 scripts/build-ime-native-lexicon.py [--output ASSET_DIRECTORY]`.
`openless-all/app/scripts/ime-assets.py` locks the exact raw upstream URLs and SHA-256
hashes, verifies fresh downloads AND cached bytes, then deterministically generates the
word and character rows. Default cache/output: `$OPENLESS_CACHE_ROOT/ime-assets`
(`/data-win/openless-cache/ime-assets` when unset), outside the checkout.
`build-mobile-rime.py` also generates these into the packaged Rime asset directory.
Licenses and this attribution travel with the generated resources.

Android/Harmony copy the packaged `zh.tsv` and `en.tsv` to a local asset directory and
pass `asset_dir` in the actor creation config. The actor parses and owns its assets once;
no filesystem access on keystrokes, global vocabulary mutation, or runtime downloads.
Explicit missing/malformed assets reject actor creation. Without `asset_dir`, production
uses an empty lexicon (Rime remains authoritative); Core unit tests use a tiny
inline fixture. Cargo builds/tests need no dictionary download.
For the full generated-data test, set `OPENLESS_IME_TEST_ASSET_DIR` to the output directory.

Native glide considers all entries, shortlists at most 1024 distinct spelling templates
using trace endpoints, and weights the template scorer by summed frequencies. Chinese
results remain pinyin intermediate forms and MUST pass the private Rime decoder before
being displayed. Failed/empty Rime results are omitted, never literal pinyin commits.

Prediction first uses the installed native Rime `predict.db` through the existing `predict`
operation, returning at most 16 rows (not a dictionary). When unavailable, native fallback
uses real Chinese phrase suffixes and English unigram frequencies at a space boundary.
The English fallback is explicitly **unigram backoff**, not fabricated bigrams.
