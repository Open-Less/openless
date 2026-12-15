# Mochi compatibility, licensing, and adapter boundary

Status: production source integration, not binary or distribution acceptance.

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
- The fork's main sets are compiled from source with the host Kotlin and Compose
  plugins (2.2.10), not imported as 2.3.0 AARs. Both libraries and the isolated
  adapter target JVM 17; the app remains at JVM 1.8 and calls non-inline wrappers.
  The two fork projects need SDK 36 in addition to the app's 37. No metadata
  suppression, force or downgrade. Source/API and binary compatibility remain
  risks, not verified build compatibility.
- Published Gradle metadata: Capsule 2.1.3 requests Compose 1.10.1 at runtime;
  Backdrop 1.0.6 requests 1.10.3, Shapes 1.2.0 and Kotlin stdlib 2.3.10.
  Immutable 0.5.2 and MaterialKolor 4.1.1 request stdlib 2.3.0. Direct app
  declarations are not a resolved version report. Check both classpaths and
  verify metadata, Compose test compatibility and D8/R8 before acceptance.
- Complete sources and Lucide tables, WAVs, profiles and resources increase build
  work and potential APK size. Icon preloading uses the library IO path. Measure
  first display, window effects and size; no performance claim. Keep glass off.

## Adapter contract

Feature packages under `com.openless.app.mainui.compose` may import only
OpenLess-owned components, semantic tokens, and typed state/intent contracts.
They must not import `ui.feice.mochi`, `com.github.feice11`,
`io.github.feice11`, or any other third-party UI package.

The :mochi-adapter module must:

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
This is source evidence only; no APK, emulator, ADB,
device, or CI result is claimed.
