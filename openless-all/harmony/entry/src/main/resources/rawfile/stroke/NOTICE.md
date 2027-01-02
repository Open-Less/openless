# rime-stroke data

`han.tsv` is a HarmonyOS IME derivative of the upstream `stroke.dict.yaml` from
https://github.com/rime/rime-stroke.

- Pinned commit: `1e8fff9b9494ddec23b0cbc526bcfd8171a6fd48`
- Upstream license: LGPL-3.0-only; see `LICENSE`.
- Source and credits: `openless-all/app/third_party/rime-stroke/stroke.dict.yaml`.
- Retain single U+4E00–U+9FFF characters with h/s/p/n/z codes, including
  alternate spellings. Sort by Android `stroke-frequency.tsv` rank (unlisted
  characters last), then by code and character. Write code, tab, character.
- No Rime runtime code is included.
