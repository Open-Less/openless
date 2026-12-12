# Mochi compatibility boundary

This is the Issue #27 source/contract record. M1 has no hard implementation
dependency: the catalog entries are reserved for the isolated adapter boundary
and the product does not yet consume Mochi from a feature package. This is not
an APK, emulator, device, or visual-acceptance result.

## Pinned source

- Repository: `https://github.com/HKLHaoBin/mochi-compose`
- Verified source SHA: `ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3`
- Verification: the SHA resolved from `git ls-remote` and the GitHub commit API;
  its tree contains `mochi-compose`, `mochi-icons`, and the cited notices.
- Resolution: the version catalog uses the exact SHA for the JitPack
  `mochi-compose` and `mochi-icons` artifacts. The catalog group includes the
  repository name required by JitPack's multi-module coordinates. Do not replace
  the pin with `main`, `latest`, or an unreviewed release tag.

## Compatibility matrix

| Boundary | OpenLess target | Mochi at the pinned SHA | Assessment |
| --- | --- | --- | --- |
| Kotlin/compiler | Kotlin `2.2.10` | Kotlin `2.3.0` | Newer library compiler is a source/ABI risk; the adapter must stay narrow and the registered build boundary must verify resolution. |
| Compose | Compose `1.8.3` | BOM `2025.04.01` | Same API family, but the exact consumer-resolved Compose artifacts are not verified in this source-only change. |
| compile SDK | `37` | `36` | Consumer is newer; no downgrade is allowed. |
| min SDK | `26` | `23` | OpenLess excludes the library's API 23–25 range; runtime fallbacks remain relevant for API 26–32. |
| JVM target | `1.8` | `17` | **Critical compatibility risk.** No build claim is made. A separately reviewed toolchain/target decision is required before treating the adapter as build-ready. |

The current source-only seam intentionally records this JVM mismatch instead of
silently changing the app target or claiming consumer compilation. The isolated
adapter remains blocked on that compatibility decision.

The repository Android standard requires third-party UI implementations to be
replaceable. The declarations therefore live at the app dependency boundary,
while feature packages are forbidden from importing Mochi, Backdrop, Cresto,
Material Kolor, or related implementation namespaces by
`MochiDependencyContractTest`.

## Replacement plan

1. Keep feature contracts in OpenLess-owned types; never expose a
   `ui.feice.mochi.*` type.
2. Replace Mochi with OpenLess-owned AndroidX Compose primitives, or pin a
   reviewed compatible fork, without changing feature state, intents, native
   adapters, IME/JNI, or the legacy Views/WebView/Tauri fallback.
3. Before changing the pin, rerun the source guard, dependency graph check,
   and scoped Kotlin contracts. A pin change is not a license or API waiver.

## Scope and exclusions

This seam does not change `app/src/main`, `kotlin`, `rust`, JNI, IME,
AccessibilityService, permissions, WebView/Tauri, or native/backend behavior.
No APK, emulator, ADB, device, or visual acceptance claim is made here.