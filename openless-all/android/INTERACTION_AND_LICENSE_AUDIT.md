# Android real-touch, diagnostics and license audit

## Interaction root causes

The standalone main UI is Android Views, not Compose. `NativeSwitch` extends
`CompoundButton` without a checkbox/switch default style. Its clickable and
focusable flags were false. `CompoundButton.performClick()` still toggles the
value directly, so the old tests passed while normal touch dispatch did nothing.
The shared control now explicitly enables both flags, retaining native checked
listeners, accessibility, keyboard activation and disabled-state handling.

This fixes every live use of that control:

- Keyboard: input schemes (traditional/T9), public dictionary/cloud candidates,
  appearance, key feedback, handwriting, smart/clipboard/AI/translation options,
  transactional experiments, all ten fuzzy pairs and toolbar visibility.
- Account: automatic E2EE sync and per-conflict local/cloud selection.
- Audio enhancement: master, noise reduction, volume leveling and echo reduction.
- Input diagnostics: floating-overlay enablement.
- Local speech models: cloud-failure local fallback.
- History retention editor: retain debug recordings.

Persistence paths already existed: keyboard controls use the shared IME
preferences (including the migration fence); account/model/overlay controls use
revision-bound Core commands; audio enhancement uses the settings snapshot and
readback. No replacement in-memory preference model or artificial success state
was introduced.

A separate account issue existed when GitHub login was known but the independent
E2EE status request failed: `prepareEnable()` returned silently on null status.
A user click now retries that read and only then opens consent. Unsupported
commands and unknown preparation steps produce visible errors. Consent, password
validation, server/account scope proof, revision checks and explicit confirmation
are preserved; no automatic vault creation or cloud overwrite is introduced.

The audit also followed `MainUiViews.action`, `MainSettingsRow`, native sheet
buttons/pickers and screen callbacks through navigation, account, model/provider
editors, appearance, speech, Shizuku/system permissions, recording, history,
vocabulary, style library/market and translation. Buttons/rows register native
click listeners (which enable clickability); no equivalent global dead-button
flag was found. Read-only summary rows and busy/unsupported actions intentionally
remain noninteractive. Settings-sheet drag listeners are on headers/grabbers,
not the actionable child buttons. The old license rows were read-only labels;
the replacement catalog rows now open offline license/source/notice details.

Regression tests dispatch DOWN/UP events instead of only calling `performClick`
or assigning `isChecked`. Coverage includes every keyboard switch's persisted
state after reconstruction, common switch keyboard/disabled handling, E2EE
consent/cancel/setup/disable and status-failure recovery. Existing screen tests
continue to cover Core commands, stale callbacks, mutation failures and readback.

## Diagnostics simplification

- Removed the entire speech/model section and its credential/model requests.
- Removed the duplicate floating-overlay row under recording/input.
- Removed the refresh-check button and its now-empty section.
- Removed keyboard/typing, layout/feedback, IME status and keyboard-picker entries
  from the input/overlay diagnostics page. Keyboard setup remains available in
  the dedicated keyboard settings and installation pages.
- Retained floating-overlay controls, system permissions/background controls and
  Shizuku. Permission status still refreshes on return without starting capture
  or requesting permission automatically.

## Android-only licenses

`assets/android-licenses.json` is the offline inventory: **374 entries**, comprising
47 open-source Android runtime artifacts, 291 Android-target Rust/core/JNI crates,
26 native-engine/runtime/dictionary notices, 9 proprietary SDK artifacts and the
application license. Names and license identifiers are not translated; section
headings, explanations and actions are localized in Simplified Chinese, English
and Japanese. Original provided license texts are not translated or rewritten.

Sources checked:

- `app/build.gradle.kts` and resolved `debugRuntimeClasspath`; this project has no
  version catalog. `exportRuntimeDependencies` exports every resolved artifact,
  not merely the direct declarations. Gradle/AGP, JUnit, Robolectric and other
  build/test-only tools are not represented as distributed app dependencies.
- `rust/Cargo.toml`, its lockfile, `openless-core` and MicYou manifests, and
  `cargo metadata`/`cargo tree --target aarch64-linux-android --edges normal`.
  This excludes unrelated desktop targets and dev-only dependencies. License
  expressions, exceptions and upstream notice files are retained. When a
  published crate omits its license file, the declaration is identified as such;
  no copyright notice is invented.
- `build-native-debug-acceptance.sh`, `build-mobile-rime.py`, `ime-assets.py`,
  pinned Rime sources, NDK notices and the Sherpa Android archive. The actual
  bundled `libonnxruntime.so` reports **1.28.2**, not a guessed desktop version.
  ONNX Runtime's upstream third-party notices are included as well.

Main license families/projects:

| Runtime components | License |
| --- | --- |
| AndroidX; Kotlin stdlib/coroutines; JetBrains annotations; Guava listenablefuture; javax.inject; Firebase components/encoders/annotations; Google data transport | Apache-2.0 |
| Shizuku **API**, provider, shared and AIDL (not the Shizuku application) | MIT, verified against the published 13.1.5 POM |
| sherpa-onnx | Apache-2.0 |
| ONNX Runtime | MIT, plus upstream third-party notices |
| librime, librime-predict, librime-octagram, LevelDB | BSD-3-Clause |
| yaml-cpp, RapidJSON | MIT |
| OpenCC | Apache-2.0 |
| marisa-trie; Darts-clone | BSD-2-Clause OR LGPL-2.1-or-later; BSD-2-Clause |
| Boost; LLVM libc++; SQLite | BSL-1.0; Apache-2.0 WITH LLVM-exception; public domain |
| rime-pinyin-simp; rime-prelude/essay/stroke/emoji | Apache-2.0; LGPL-3.0 |
| rime-ice/melt_eng, double-pinyin, Wubi98 and derived Chinese lexicon | GPL-3.0 |
| Wubi86; FrequencyWords-derived English lexicon | LGPL-3.0; CC-BY-SA-4.0 |
| MicYou DSP/infer | GPL-3.0 with MicYou Plugin Exception 1.0 |
| Rust crates: Tokio, serde, JNI, reqwest/rustls/ring, rusqlite, Rhai, RustCrypto, ICU/Unicode, etc. | Each actual crate's declared SPDX expression/exception, listed separately in the catalog |
| OpenLess/core | AGPL-3.0-only |

Google Play services phone authentication/base/basement/tasks, Google ODML and
ML Kit scanner/common/vision binaries are **not open source**. They are listed
separately under Android SDK License / ML Kit Terms of Service, according to
published POMs. Optional Wanxiang is listed only when its model is staged; it is
not included in this default APK. The iOS Dictus/ios-keyboard-dictation list and
unused SymSpell acknowledgement have been removed.

Regeneration (cache paths are examples; do not override `CARGO_TARGET_DIR`):

```sh
./gradlew :app:exportRuntimeDependencies
python3 scripts/update-android-licenses.py \
  --gradle-report /absolute/build/app/reports/licenses/android-runtime.tsv \
  --rime-data /absolute/cache/mobile-rime/data-android \
  --cache /absolute/cache/android-license-downloads
# Add --check to verify that the checked-in catalog is current.
```

The generator uses pinned source license URLs where available, caches downloads,
deduplicates notices by SHA-256 and fails on unknown Android artifact families or
missing required native notices. The catalog and notices are bundled in the APK;
opening the page does not require a network connection or external browser.

## Verification (2026-12-08)

- Red/green reproduction: the new common-switch real-touch test failed on the
  original missing-clickability implementation and passes with the fix.
- `:app:test :app:compileDebugKotlin :app:compileReleaseKotlin`: **805 JVM cases,
  747 passed, 58 existing skips, zero failures/errors**. This includes all shared
  Kotlin tests and Robolectric screen tests, including toolbar and fallback touch
  regressions. AGP exposes only Debug unit-test variants in this configuration.
- `cargo test --locked --offline --manifest-path rust/Cargo.toml -j 2`:
  **165 unit tests + 3 integration tests passed**, no failures/ignored tests.
- Android ARM64 release JNI compilation succeeded. The original inherited
  `CARGO_TARGET_DIR` was preserved throughout all builds/tests.
- All **15 Android build/scaffolding and native-Japanese-copy script tests**
  passed. Japanese coverage still checks every source copy pair individually;
  its historical count smoke guard was adjusted for intentionally deleted copy.
- `update-android-licenses.py --check` passed against the resolved Gradle report,
  Android Cargo graph and the Rime data staged for this build.
- The standard-debug-signed, ARM64 debug acceptance APK built successfully with
  real Rust/Rime/Sherpa payloads. Signature, ZIP integrity, 16-KiB ZIP alignment,
  ABI, Rime precompiled data and the unchanged native readiness contract passed
  the repository build script's checks. The APK's license asset exactly matches
  the checked-in catalog.
- `adb -s 192.168.1.24:5555 install -r` returned **Success**; cold launch succeeded.
  No uninstall, app-data clearing or account reset was performed.
- Device touch checks passed: keyboard toggle changes and survives page re-entry
  (original preference restored); the signed-in account's automatic-sync switch
  and enable row both open consent (cancelled, sync remains disabled, no vault
  creation/upload); removed diagnostics are absent, overlay/permissions remain;
  Android license page opens its bundled full AGPL notice without a browser.
- Extra, non-gating `:app:lintDebug` surfaced **13 existing errors**, 349 warnings
  and 2 hints in untouched shared/platform/resources files (permission handling,
  deprecated Back integration, TV manifest requirements, pre-API-29 ICU calls,
  constants and missing legacy resource translations). No error points at files
  changed by this task. These are not suppressed or presented as a passing lint
  check. The requested unit tests, Debug/Release Kotlin compilation, native build
  and APK build all pass independently.

APK SHA-256:
`c0bd6cac03ab028c5b909cf58bfbf43234fa3566507bff7bbf5085c268899e75`
