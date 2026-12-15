# Mochi Android source dependency (#45)

The catalog pins HKLHaoBin/mochi-compose at `ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3`.
`:stageMochi` needs Git and HTTPS on a cold cache. It fetches the exact object into
an external bare cache and exports only both complete main sets, consumer rules,
stability configuration and notices. No JitPack, Maven Mochi binary, local checkout,
example, IME data or fork build script participates. Offline needs a populated cache.

MainActivity (explicit debug Compose candidate only) → ComposeMochiShell →
OpenLessTheme → :mochi-adapter MochiRoot → MochiTheme. PrimaryContent →
GlobalDockAndFab → GlobalNavigationFab → OpenLessFloatingActionButton slot →
OpenLessFabIcon → MochiFabGlyph → MochiLucideIcon (`plus`, tinted with the theme's
onPrimary). The shell keeps the underlying FAB collapsed while FabPortal owns
its menu. The button retains its 56dp target, localized label, enabled state and
ToggleFab intent; the decorative icon adds no focus or click. No host navigation,
edge-to-edge, Views rollback or native capability changes. See [compatibility](COMPATIBILITY.md).

Pending authorized verification: inspect :app:dependencies for debugCompileClasspath
and debugRuntimeClasspath, compile and run the contract tests, inspect every DEX
for actual definitions/calls and APK assets/notices, then compare device behavior
and visuals. No build or distribution approval is implied by these source checks.
