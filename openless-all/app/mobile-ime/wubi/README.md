# Mobile private Wubi tables

Used only by the Android / Harmony experimental live decoder. No iOS integration.

The full dictionaries and duplicate GPL text are build assets, not tracked source files.
`../../scripts/ime-assets.py` (under `app/scripts`) pins raw upstream URLs and SHA-256
hashes; both downloaded and cached bytes are verified before staging. Run
`python3 openless-all/app/scripts/ime-assets.py` to prepare assets outside the checkout,
or use `build-mobile-rime.py` for platform packaging. No runtime download is performed.

* `wubi86.dict.yaml`: rime/rime-wubi commit
  `152a0d3f3efe40cae216d1e3b338242446848d07`, unmodified.
  Upstream distributes this dictionary under LGPL-3.0 (see `LGPL-3.0.txt`
  and `AUTHORS`, retained with the generated assets). https://github.com/rime/rime-wubi
* `wubi98.dict.yaml`: lotem/rime-wubi98 commit
  `0bc5b2b296f536d38ffe38381d37e5011da55e59`, unmodified.
  The dictionary header explicitly licenses it GPLv3 and credits
  https://github.com/acevery/ibus-table-wubi; see generated `wubi-GPL-3.0.txt` (the identical GPLv3 text fetched from pinned Rime Ice).
  https://github.com/lotem/rime-wubi98
* `openless_wubi*.schema.yaml`: OpenLess private live profiles. Unlike the
  upstream interactive profiles these have no user dictionary, encoder,
  commit-history learning, reverse lookup, or auto-commit. Four keys still
  require explicit candidate selection/space and the existing transaction ack.

The build stages verified upstream dictionaries, private schemas and license notices to the mobile Rime
asset directory. Never append candidate comments to the text committed to the
host editor.
