# `vocab-presets.json` upstream sources

The built-in professional vocabulary presets in this directory include
frequency-ranked excerpts from the following open-source lexicons:

- **THUOCL** (Tsinghua Open Chinese Lexicon) — <https://github.com/thunlp/THUOCL>
  - License: MIT
  - Categories used: `IT`, `medical`, `law`, `caijing`, `car`, `food`, `animal`,
    `diming`, `lishimingren`, `chengyu`, `poem`
  - Each bundled preset keeps the top 200 entries by the upstream DF value.
- **rime-ice** (雾凇拼音) `cn_dicts/base.dict.yaml` — <https://github.com/iDvel/rime-ice>
  - Pinned revision: `da1fbe602e38f26db846fa10120ee64c2b0324c0`
  - License: GPL-3.0-only (see the mobile rime-ice license notice in the repo)
  - `rime-ice-common` keeps the 200 highest-weight 2–4 character Chinese words.

All presets keep the existing `VocabPreset { id, name, phrases }` wire schema so
they travel through the existing `openless-core` `VocabPresetStore` cloud-sync
document (`vocab-presets.json`) and stay compatible with mobile clients.
