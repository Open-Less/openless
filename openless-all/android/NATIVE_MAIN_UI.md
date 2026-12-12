# Native Android main application — migration checkpoint

**This target is not ready to replace the user's installed application.** The
native Views and data-host foundation is compilable, but recording, full
credentials, strict insertion, voice editing and overlay runtime ports are still
being migrated. Keeping their classes/JNI names is not proof they work.

## Boundaries

- Kotlin Android Views, not Compose, TauriActivity or an embedded browser.
- The independent Rust workspace in [rust](<rust/PORTING.md>) links Core/Tokio/JNI,
  not Tauri/Wry/Tao. It deliberately keeps the `openless_lib` library name and
  existing JNI identities for compatibility.
- The existing IME, overlay and accessibility sources are staged from the
  canonical Kotlin directory. Old Application/browser warmup sources are excluded
  from this target and replaced by native classes with compatible names.
- Desktop Tauri is unchanged. The legacy Android build remains available while
  required ports are incomplete; do not remove the working user path prematurely.
- Browser authorization/help must use external Android intents, never a hidden
  browser instance to recover state or warm Core.

## Current implementation

- Native four-root shell (overview, vocabulary, styles, settings), a stable 4+1
  Dock and a global menu for secondary history/market/translation routes. Root
  pages retain 104dp Dock clearance plus system insets. Fixed navigation chrome,
  scroll-linked titles, a single cancel-safe edge-back arbiter, non-blocking
  below-navigation notices, route/style/scroll restoration and native modal
  controls are present. See [the mobile UI alignment audit](MOBILE_UI_ALIGNMENT.md)
  for tested changes and the substantial remaining design gaps; this is not full
  iOS/prototype parity. The [settings alignment follow-up](SETTINGS_ALIGNMENT.md)
  documents the searchable five-group L1, platform-specific input/Shizuku pages,
  source-aware L2 return routes and in-place pipeline/status updates.
- Real retained-history/activity reads, paged history details, vocabulary CRUD,
  style activation, independent marketplace list/detail/install pages, native
  settings and channel editing. The market query/sort/results survive tab and
  detail round trips in an Activity ViewModel. Query epochs guard both success
  and failure; refresh errors keep visible cached cards; limits grow 20 to 200
  with identity deduplication. Installed badges match pack ID or originPackId.
  Market details have separate read retry and a fixed install/use/current action.
  History deletion requires explicit confirmation and rejects active recordings;
  vocabulary edits save phrase and note in one Core transaction. History pages are bounded to 50
  records per request and expose the retained total; the UI loads more explicitly
  without silently assuming the first preview is the whole history. History
  cards format metadata and render a bounded three-line excerpt; detail and
  clipboard still use complete text. Vocabulary pages filter before applying
  offsets, including phrase/note search, and old hosts are explicitly limited to
  their bounded preview. Shizuku settings expose status, permission/manager action
  feedback and the original confirmation-gated recovery flow on a worker.
- Translation settings read the shared language catalog, Core's actual single
  target and LLM configuration status. Changing or clearing the target uses
  the existing revision-checked preference transaction. Android does not
  advertise iOS multi-target editing or ordering.
- JNI startup and commands execute on workers. JSON DTO decoding also stays off
  the UI thread; closed screen scopes clear callbacks without stopping the
  process-wide IME/overlay host or pretending to roll back dispatched operations.
- The native event receiver has independent subscriptions; it does not steal the
  existing IME/overlay callback slot. Old events do not target new subscriptions.
- Settings snapshot and CAS response pairing is protected by a host preference
  gate. Future write/restore entry points must join it or use a formal Core atomic
  snapshot API; this is not a claim that all Core producers are globally locked.
- Original-v2 credential writes and channel metadata transactions use the existing
  Kotlin vault, verified private persistence and the Core write gate. Provider
  testing uses saved credentials and the real Core provider service. Changing
  protocol uses a new channel rather than transferring saved keys. Login-bound
  provider editing remains unavailable. ASR/LLM/Omni editors distinguish static
  model presets from explicit remote catalog lookups. Omni's current provider
  is read and selected through the encrypted vault, not by changing the legacy
  preference fallback. Developer LLM and Omni lists show only saved configurations
  satisfying Core credential rules, never untouched descriptor presets or incomplete
  drafts. Empty lists offer Add provider; failed tests and disabled configurations
  remain visible for repair. Test channel performs a real Core provider probe with
  a 45-second timeout and inline Chinese/English/Japanese progress and results
  directly below the channel's test button (including accessibility announcements);
  LLM results are recorded in channel metadata. Omni tests target the requested
  provider without changing the active provider. No keys or raw server errors cross
  this status UI. The pipeline selector persists the configured mode and
  multimodal enable flag in one revision-checked update.
- On arm64 Android, the Sherpa model page exposes Core catalog and installation
  status, mirror selection for downloads, progress, cancellation, resume and
  partial cleanup. Activation uses Core's installed-model check and updates the
  actual ASR channel; disabling retires that channel. An active model or one
  reserved for cloud-ASR fallback must be disabled before deletion. Closing the
  page stops polling, not the process-owned download; device QA remains required.
- Account settings use real Core E2EE status, GitHub device authorization, custom
  server configuration and remote backup metadata. GitHub tokens are process-local
  as in legacy Android; custom tokens are in the encrypted Vault. Full sync writes
  and restore remain unavailable until Android implements coherent Vault snapshot
  export and exclusive restore/key bindings. The UI never substitutes empty vaults.
- Real AudioRecord/DSP/archive and cloud/Omni/arm64 Sherpa adapters are wired into
  the process-owned main-app recording command. The overview's Android shortcut
  opens a dedicated native recording page with explicit permission/user-action/promotion stages, session-bound stop
  and cancel, real finite level and nonempty result/copy controls. Permission
  success never automatically replays Start. Local model assets, catalog, licenses
  and roots are preserved rather than replaced by cloud-only ASR.
- Main recording capability is separate from distribution readiness and from the
  still-unported IME/overlay producer commands. Production startup does not start
  capture. Local injected-controller/Views tests do not certify a phone's actual
  microphone, provider credentials, recognition, background limits or OEM behavior.
- A process-local capture-admission registry is bound through Core's explicit
  reservation observer before engine startup. The native microphone service uses
  actual platform promotion receipts and identity-bound teardown events, not a
  permission bit or an enqueued Intent as proof of capture eligibility. See
  [capture admission](<NATIVE_CAPTURE_ADMISSION.md>) for integration requirements.

The detailed supported/unported command and data matrix is in
[PORTING.md](<rust/PORTING.md>). `backend.running` is data-runtime lifecycle only;
read capabilities before enabling recording, overlays or mutations. Unsupported
operations fail visibly, rather than returning fake success or empty credentials.

## Overlay and IME preservation is mandatory

The [native manifest](<app/src/main/AndroidManifest.xml>) retains the IME,
microphone overlay service, special-use runtime service, separate accessibility
process, receivers, permission activities, Shizuku and the constrained FileProvider.
The real Application uses a tested native overlay policy for background/always/
never, permission denial, migration and rotation handoffs. Native settings save
mode, tap/long-press and size through Core CAS and show actual permission/root
state. The shared service checks the native Application's authority on direct
starts; legacy callers still use the original service path. Normal builds retain
production readiness gating; only the explicitly acknowledged local acceptance
debug variant can exercise the scoped producer path with readiness still false.
Closing the main UI never shuts down the shared backend.

**These structural/policy checks do not certify live window, microphone or
insertion behavior.** Current host metadata is `readyForDistribution=false`.
Packaging scans the actual native library's NUL-terminated metadata in bounded
memory, rejects missing/invalid/duplicate/false metadata and refuses incomplete
payloads. There is no `allowIncomplete` publishing switch.

The [portrait UI follow-up](PORTRAIT_UI_ALIGNMENT.md) supersedes the earlier
fixed-clearance and dashboard layout: three scrollable Hero cards, three ledger
metrics and a 2x2 Android shortcut grid. Vocabulary has direct editing and a
confirmed, cancel-safe batch-selection flow. The Dock uses navigationBars insets
plus a 10dp breathing gap. The [interaction polish](INTERACTION_POLISH.md)
adds capsule-clipped press feedback, looping Hero pages with centered geometric
indicators, compact word editors and explicit whole-vocabulary clear confirmation.
The [motion follow-up](MOTION_ALIGNMENT.md) replaces deletion-success page reloads
with acknowledged-ID row exits and component-level read reconciliation, and adds
340ms damped Dock travel with cancel-safe content press/release feedback.

The [style library follow-up](STYLES_ALIGNMENT.md) replaces summary rows with
native prototype-aligned cards, edit/detail/content routes and system ZIP import.
Core remains authoritative for activation, enable/disable, removal and builtin
restore. Dock tabs are transparent with no Android ripple overlay; only the HTML
selection tint is drawn above the static shell.

The [marketplace follow-up](MARKET_ALIGNMENT.md) moves search into a floating
bottom pill with native clear/close icons, adds cancel-safe pull refresh and
prototype-aligned market cards, and provides a mobile detail/content view. Real
query epochs, pagination/deduplication, cached return state and offline local
activation remain intact; unavailable remote examples are never fabricated.

## Build entry points: unified native toolchain

Unified CI, build and release now target this checked-in native project only.
The legacy Android Tauri toolchain and host have been retired:

| Entry | Actual target | What success establishes |
| --- | --- | --- |
| `.github/workflows/build.yml`, `ci.yml` via `scripts/cicd/lib/platforms/android.mjs` | Native `android/app` and `android/rust` | Full JVM/Rust checks, cross-target JNI checks; production packaging still requires distribution-ready host metadata |
| `openless-all/android/gradlew -p openless-all/android` | This standalone native Views project | Native Kotlin compilation and JVM tests; no native payload required for these tasks |
| `cargo test --manifest-path openless-all/android/rust/Cargo.toml --locked` | This standalone Rust/JNI host and shared Core dependencies | Host tests on the build machine, not arm64 Android linking or device acceptance |
| `openless-all/android/scripts/build-native-debug-acceptance.sh --accept-incomplete-native-debug` | This standalone Gradle project + freshly built arm64 Rust host + Rime/Sherpa libraries and data | Local, debug-signed acceptance APK only; retains `readyForDistribution=false` |

From the **repository root**, with a complete JDK21, SDK and external cache
variables configured as below, the explicit independent check commands are:

```sh
./openless-all/android/gradlew -p openless-all/android \
  :app:compileDebugKotlin :app:testDebugUnitTest --no-daemon
cargo test --manifest-path openless-all/android/rust/Cargo.toml --locked
```

These commands and unified `check android` use the same native source sets.
Android CI requires no frontend bundle or generated Tauri project. The local debug
acceptance script explicitly refuses CI and release signing credentials. Its
opt-in applies only to debug APK acceptance; production APK/AAB validators must
continue rejecting an incomplete host. Do not flip host readiness or reuse the
debug opt-in to satisfy a release gate.

## Local compile/test

Use a complete JDK21, Android platform37 and the shared external caches. For
example, with environment variables pointing to installed tools:

```sh
export JAVA_HOME=/absolute/path/to/jdk21
export ANDROID_HOME=/absolute/path/to/android-sdk
export GRADLE_USER_HOME=/absolute/external/cache/gradle
export OPENLESS_CACHE_ROOT=/absolute/external/cache
./gradlew :app:compileDebugKotlin :app:testDebugUnitTest --no-daemon
```

The wrapper prefers the mechanical cache when present and writable, otherwise a
portable user cache. Build/project caches are kept outside the source checkout.
An explicit absolute `-PopenlessBuildRoot=...` can isolate another worktree.

No native payload is required just to compile/test. Distribution APK/AAB packaging
requires `-PopenlessNativeStage=/absolute/stage` with real ABI-matched libraries,
Rime data/precompiled resources/licenses and a distribution-ready host. The
current partial host must be rejected, even though its ELF and JNI exports are
valid. Synthetic parser tests accepting a `true` marker do not prove functionality.

User-authorized **local debug acceptance only** has a separate opt-in path:

```sh
# A full JDK (including javac), SDK platform 37, NDK r26b, cached Rust dependencies,
# pinned Sherpa archive, and host rime_deployer are required. Never run in CI.
OPENLESS_ANDROID_JAVA_HOME=/absolute/path/to/full-jdk21 \
  ./scripts/build-native-debug-acceptance.sh --accept-incomplete-native-debug
```

By default the signed arm64-only APK and SHA-256 sidecar go to `/data`; override
`OPENLESS_DEBUG_APK_OUTPUT` with a new absolute file path if necessary. The script
refuses an existing output path. To replace a named local acceptance APK, build
to a new candidate path first, verify its size, signature, alignment, ZIP entries,
JNI metadata and hash, then replace the named artifact and regenerate its SHA-256
sidecar for the final pathname. Do not delete the last usable APK before the new
candidate passes validation. All build
logs and isolated strip/staging files stay under the external cache. The script
keeps host readiness false, does not change production or AAB packaging gates,
and does not install, grant permissions, switch IME or reset any data. See the
local debug exception and signing warning in `TAURI_REMOVAL_PLAN.md`.

Production dependencies are limited to AndroidX core/activity/annotation and
Shizuku. Unused direct KTX helpers, Material, AppCompat, WebKit and Tauri modules
are not added. Required transitive AndroidX runtime dependencies stay. The
`org.json` test runtime is only for JVM wire-contract tests, never the APK.

## Data and size acceptance

Keep application ID `com.openless.app`, Core data under `filesDir/OpenLess`, its
`cache/` child, credential envelope/AAD/Keystore aliases, Rime profiles and local
learning/clipboard formats. Never uninstall, clear user data, reset keys or
silently treat a malformed legacy store as empty. Actual upgrade/recovery
fixtures and device verification remain required. The old mirrored locale does
not retain whether the user chose the system default; do not guess this intent or
open a hidden browser to infer it.

Size comparisons must use the same ABI, functionality/assets, Rust profile,
strip/R8 settings, compression/alignment and signing policy. Do not compare this
data-only debug `.so` with an optimized full APK and call it a size saving. Keep
Rime, offline ASR/model capabilities and licenses unless a separate, evidenced
functional decision permits removal. No install, permissions, default-IME or
physical microphone/overlay test has been performed in this checkpoint.
