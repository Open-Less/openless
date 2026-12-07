# Mobile private Wubi tables

Used only by the Android / Harmony experimental live decoder. No iOS integration.

* `wubi86.dict.yaml`: rime/rime-wubi commit
  `152a0d3f3efe40cae216d1e3b338242446848d07`, unmodified.
  Upstream distributes this dictionary under LGPL-3.0 (see `LGPL-3.0.txt`
  and `AUTHORS`). https://github.com/rime/rime-wubi
* `wubi98.dict.yaml`: lotem/rime-wubi98 commit
  `0bc5b2b296f536d38ffe38381d37e5011da55e59`, unmodified.
  The dictionary header explicitly licenses it GPLv3 and credits
  https://github.com/acevery/ibus-table-wubi; see `GPL-3.0.txt`.
  https://github.com/lotem/rime-wubi98
* `openless_wubi*.schema.yaml`: OpenLess private live profiles. Unlike the
  upstream interactive profiles these have no user dictionary, encoder,
  commit-history learning, reverse lookup, or auto-commit. Four keys still
  require explicit candidate selection/space and the existing transaction ack.

The build copies these source resources and license notices to the mobile Rime
asset directory. Never append candidate comments to the text committed to the
host editor.
