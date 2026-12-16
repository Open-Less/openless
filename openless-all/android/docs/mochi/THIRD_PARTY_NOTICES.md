# Mochi third-party notices and boundaries

The complete fork Android main sets are build inputs, not vendored sources.
The fork's THIRD_PARTY_NOTICES.md and mochi-icons/ASSET_NOTICES.md are staged
under META-INF/mochi-compose alongside Cresto notices. Lucide and Feather
terms travel in assets/mochi-icons/LICENSE-lucide.txt. See META-INF/openless-mochi
for the Apache license, modification credits and MaterialKolor MIT text.
The glass engine is part of the source dependency even with glass disabled.
Confirm downstream redistribution rights before distributing a build; upstream
permission to port is not itself evidence of a downstream sublicense.

## Mochi Compose

- Source: `HKLHaoBin/mochi-compose`
- Pinned source: `ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3`
- Project license: Apache License 2.0 (`LICENSE` in the pinned repository).
- Boundary: consume only through an OpenLess-owned, replaceable design-system
  adapter.

## Backdrop / AndroidLiquidGlass

- Project: Kyant, `https://github.com/Kyant0/AndroidLiquidGlass`
- Artifact: `io.github.kyant0:backdrop:1.0.6`
- License: Apache License 2.0, declared by the artifact POM and Mochi notice.
- Boundary: transitive implementation of the glass/backdrop adapter; never a
  feature import or product-facing contract.

## Cresto / Glasense overscroll

- Project: `https://github.com/Nevodev/Cresto`
- Pinned upstream revision recorded by Mochi:
  `74564563a686106d76d7d9a403dd994a4fbcb6a7`.
- License: Apache License 2.0; Mochi carries `LICENSE-Cresto.txt` and
  `NOTICE-Cresto.txt` resources.
- Boundary: adapted overscroll remains behind the Mochi/OpenLess adapter; no
  copied Cresto source belongs in an OpenLess feature package.

## Lucide icons

- Project: `https://github.com/lucide-icons/lucide`
- Mochi asset version: `lucide-static@1.86.0`.
- License: ISC for Lucide, with the Feather-derived subset under MIT; the
  pinned Mochi tree carries `LICENSE-lucide.txt` and `ASSET_NOTICES.md`.
- Boundary: icon artwork is consumed only by the isolated icon/design-system
  adapter. Feature code uses OpenLess semantic icon slots, not Lucide names.

## liquid.refract.im-derived implementation

- Source reference: `https://liquid.refract.im/launch/`
- License boundary: Mochi identifies the WebGL liquid-glass shader, recipe
  constants, press curves, and morph trajectories as proprietary and ported
  with the author's permission. This is not an OpenLess-owned source license
  and is not copied into this repository.
- Boundary: do not reproduce or extend this implementation here; keep it
  replaceable and obtain legal review before redistribution or source-level
  derivatives.

## mochi-ime data

The pinned public tree contains no `mochi-ime` module or IME data directory at
this SHA. The upstream build includes that module only when its directory
exists. OpenLess therefore adds no `mochi-ime` dependency, keyboard data, or
copied assets. Any later IME/data dependency needs separate provenance,
license, retention, and native IME ownership review; no secrets or proprietary
data may enter fixtures or documentation. The native OpenLess IME/JNI path is
not replaced by this compatibility record.

The upstream notice for a future `mochi-ime` data boundary identifies mixed
licenses: GPL-3.0, LGPL-3.0, CC BY 4.0, CC BY-SA 4.0, MIT, and Apache-2.0.
Those licenses are not a permission to package the data in OpenLess; the
applicable source notices and copyleft obligations must be reviewed before any
future distribution.

## OpenLess obligations

This notice does not relicense OpenLess, grant third-party trademark rights, or
replace licenses distributed by upstream artifacts. When an APK eventually
bundles these artifacts, release notice assembly must preserve the Apache,
ISC, MIT, and Cresto attribution material and the proprietary liquid-glass
permission boundary.
