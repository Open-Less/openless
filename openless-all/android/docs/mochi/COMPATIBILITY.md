# Mochi compatibility, licensing, and adapter boundary

Status: compatibility ledger only. This Issue does not add Mochi to the product
classpath and does not create a feature-facing API.

## Verified pins and compatibility

- Mochi source: `HKLHaoBin/mochi-compose`
- Verified source SHA: `ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3`
- Source revision date: 2026-12-09
- OpenLess Kotlin: `2.2.10`
- OpenLess Compose UI: `1.8.3`
- OpenLess compile SDK: `37`
- OpenLess minimum SDK: `26`
- Mochi source declares Kotlin `2.3.0`, Compose BOM `2025.04.01`, compile SDK
  `36`, min SDK `23`, and JVM target `17` at the pinned revision.
- The isolated adapter coordinates are
  `com.github.HKLHaoBin.mochi-compose:mochi-compose:<SHA>` and
  `com.github.HKLHaoBin.mochi-compose:mochi-icons:<SHA>` through JitPack. The
  current Android settings do not enable JitPack, so these aliases are recorded
  for the future adapter only and are not resolved by the application module.

Compatibility conclusion: the Android API floor is compatible because OpenLess
runs at min SDK 26, above Mochi's stated 23. The Kotlin 2.2.10 versus Mochi's
2.3.0 and Compose 1.8.3 versus Mochi's pinned Compose BOM are compatibility
risks, not verified build compatibility. Mochi is pre-1.0 and documents minor
release source incompatibility. The adapter must therefore own all dependency
translation and must not expose Mochi types to feature code.

The current OpenLess module uses direct Compose 1.8.3 artifacts and does not
currently resolve the ledger's Mochi coordinates. The version-catalog aliases
are a source-pin record for the future adapter, not a hard M1 implementation
dependency. Adding them to a production classpath is deferred until an
OpenLess-owned adapter module and its isolated repository / resolution policy
are reviewed.

## Adapter contract

Feature packages under `com.openless.app.mainui.compose` may import only
OpenLess-owned components, semantic tokens, and typed state/intent contracts.
They must not import `ui.feice.mochi`, `com.github.feice11`,
`io.github.feice11`, or any other third-party UI package.

A future adapter must:

1. be the only production source set that imports Mochi;
2. map Mochi behavior to OpenLess-owned components, tokens, states, and
   accessibility semantics;
3. keep Mochi types out of public/shared contracts; and
4. be removable or replaceable without feature-level rewrites.

This boundary preserves native Android IME, accessibility, overlays, lifecycle,
JNI/Rust, Views, WebView, and Tauri fallback ownership. No native capability is
moved into a UI library.

## Licensing and notices boundary

Mochi is Apache-2.0 at the pinned revision. Its repository credits and notices
identify these additional boundaries:

- Kyant AndroidLiquidGlass backdrop: Apache-2.0;
- Cresto/Glasense overscroll: Apache-2.0, with the pinned upstream revision
  recorded by Mochi;
- Lucide icons: ISC, with the upstream artwork attribution retained;
- `liquid.refract.im`: proprietary/no open-source license, published by Mochi
  as a permissioned port; do not copy its shaders, constants, or source into
  OpenLess;
- Mochi sound assets: first-party Apache-2.0 procedural assets;
- `mochi-ime` application dictionaries: mixed licenses including GPL-3.0,
  LGPL-3.0, CC BY 4.0, CC BY-SA 4.0, MIT, and Apache-2.0.

OpenLess must not package Mochi IME data or copy any proprietary source as part
of this seam. If a future adapter distributes Mochi-derived assets, it must
ship the applicable notices and license texts in that adapter's distribution
boundary and obtain legal review for the proprietary and copyleft entries.

## Replacement plan

Keep OpenLess tokens/components as the stable contract. If Kotlin, Compose, API,
licensing, maintenance, or performance checks reject Mochi, replace only the
adapter implementation with OpenLess-owned Compose primitives or another
reviewed implementation. Feature state, navigation, native adapters, and
legacy fallback remain unchanged.

## Evidence and scope

The source pin and compatibility values were checked against the local Mochi
repository's GitHub commit/tree and build metadata at the exact SHA, and the
OpenLess Android files at the Issue base SHA.
This document is documentation/contract evidence only; no APK, emulator, ADB,
device, or CI result is claimed.
