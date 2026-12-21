# Future Platforms Preservation & Integration Guide (Android & HarmonyOS)

Android (`com.openless.app`) and HarmonyOS (`openless.hm.com`) are preserved as first-class native platforms for future integration. Per [the refactoring goal](../refactor/GOAL.md), both platforms remain **isolated from the default four-platform build and CI** (`macOS`, `Windows`, `Linux`, `iOS`) while their native projects, IMEs, Rust/JNI/N-API bridges, tests, resources, identities, and lossless upgrade paths are kept intact. Legacy `openless-all/app/src`, `openless-all/app/package*.json`, `openless-all/app/src-tauri`, Web tests, and old Android Tauri / HarmonyOS Web CI workflows are retired.

---

## 1. Platform Identity & Centralized Versioning

Root [`version.json`](../../version.json) is the single source of truth for version strings and monotonic package revisions on both platforms:

```json
{
  "version": "2.0.5-Beta.2",
  "revision": 244,
  "iosBuildNumber": 30
}
```

| Field | Android (`openless-all/android/app/build.gradle.kts`) | HarmonyOS (`openless-all/harmony/AppScope/app.json5` & `package-harmony-hap.sh`) |
| --- | --- | --- |
| **App Identifier** | `applicationId` / `namespace` = `com.openless.app` | `bundleName` = `openless.hm.com`, `vendor` = `OpenLess` |
| **Version Name** | `versionName` = `version.json#version` (e.g. `2.0.5-Beta.2`), overridable via `-PopenlessVersionName=...` | `versionName` = base `X.Y.Z` stripped of `-prerelease`/`+build` (e.g. `2.0.5`), overridable via `OPENLESS_HARMONY_VERSION` |
| **Version Code** | `versionCode` = `version.json#revision` (positive integer `<= 2,100,000,000`), overridable via `-PopenlessVersionCode=...` | `versionCode` = `version.json#revision` (positive integer), overridable via `OPENLESS_HARMONY_VERSION_CODE` |
| **Local Override Notes** | `OpenLessBuildInfo.kt` holds an internal keyboard diagnostic label (`"1.79"`), independent of APK `versionName` | `AppScope/app.json5` is kept synced by `./build version sync`; packaging stamps `versionName`/`versionCode` **only inside a unique per-run temporary staging copy** and never mutates tracked repo files |

> **Rule**: Never change `com.openless.app` or `openless.hm.com`, never reset `revision` downward, and never lose the production signing keys. Changing any of these breaks in-place upgrades and wipes or locks local user data.

---

## 2. Android (`com.openless.app`)

### 2.1 Preserved Native Layout

| Path | Role |
| --- | --- |
| [`openless-all/android/app/`](../../openless-all/android/app/) | Standalone native Android Gradle module (`MainActivity.kt`, `NativeApplication.kt`, `NativeBackendWarmupActivity.kt`, `mainui/*`, `AndroidManifest.xml`, `proguard-rules.pro`, unit tests) |
| [`openless-all/android/rust/`](../../openless-all/android/rust/) | Standalone native Rust JNI host (`openless-android-host` -> `libopenless_lib.so`): `asr/`, `audio/`, `capture_host/`, `capture_lease/`, `credentials/`, `insertion/`, `host_graph.rs` ([`PORTING.md`](../../openless-all/android/rust/PORTING.md), [`NATIVE_CAPTURE_ADMISSION.md`](../../openless-all/android/NATIVE_CAPTURE_ADMISSION.md)) |
| [`openless-all/android/kotlin/`](../../openless-all/android/kotlin/) | Native Kotlin IME (`OpenLessImeService`), Rime/stroke/English controllers, `OpenLessRuntimeService`, `OpenLessOverlayService`, `OpenLessAccessibilityService`, Shizuku bridge/service, `OpenLessCredentialVault`, `OpenLessUpdateInstaller`, `OpenLessLocalMigrationActivity`, JVM tests (`kotlin/test/`), instrumented tests (`kotlin/androidTest/`) |
| [`openless-all/android/aidl/`](../../openless-all/android/aidl/) & [`openless-all/android/assets/`](../../openless-all/android/assets/) | `IOpenLessShizukuUserService.aidl` and static wordmark assets |
| [`openless-all/android/scripts/`](../../openless-all/android/scripts/) | `android-abi-matrix.mjs`, `sherpa-onnx-android.mjs`, `prepare-compact-apk.mjs`, `build-android-local.sh` |
| [`openless-all/android/gradle/`](../../openless-all/android/gradle/) | Gradle Wrapper `9.6.1` (`gradlew`, `gradlew.bat`, `gradle-wrapper.jar`) and `native-host-metadata-fixtures.{py,kt}` |

### 2.2 SDK, Toolchain & ABI Matrix

| Component | Pinned Version / Config | Source of Truth |
| --- | --- | --- |
| Gradle Wrapper | `9.6.1` | `openless-all/android/gradle/wrapper/gradle-wrapper.properties` |
| Android Gradle Plugin (AGP) | `9.3.1` (`android.builtInKotlin=false`, `android.newDsl=false`) | `openless-all/android/build.gradle.kts`, `gradle.properties` |
| Kotlin Gradle Plugin | `2.2.10` (`JvmTarget.JVM_1_8`) | `openless-all/android/build.gradle.kts`, `app/build.gradle.kts` |
| JDK | JDK 21 (host Gradle runtime; `sourceCompatibility`/`targetCompatibility = 1.8`) | `gradle.properties`, `app/build.gradle.kts` |
| Android SDK | `minSdk = 26`, `compileSdk = 37`, `targetSdk = 37` | `openless-all/android/app/build.gradle.kts` |
| Android NDK | `26.1.10909125` | `openless-all/android/app/build.gradle.kts` |
| Rust Toolchain | `1.99.0` (`rust-version = "1.99"`) | `openless-all/android/rust/Cargo.toml` |
| Sherpa-ONNX (arm64 only) | `1.13.8` (`sherpa-onnx-v1.13.8-android.tar.bz2`, `46,093,321` bytes, SHA-256 verified) | `openless-all/android/scripts/sherpa-onnx-android.mjs`, `rust/Cargo.toml` |
| Mobile Rime | `librime 1.17.0`, `librime-predict`, `yaml-cpp 0.8.0`, `leveldb 1.23`, `OpenCC 1.1.9`, `Boost 1.85.0`, `rime-ice` (`da1fbe60...`), `rime-pinyin-simp`, `rime-essay`, `rime-prelude`, `vendor/rime-stroke` | `scripts/mobile/build-mobile-rime.py` |

> **SDK/AGP note**: `app/build.gradle.kts` targets `compileSdk = 37` / `targetSdk = 37` with AGP `9.3.1` (while legacy `scripts/cicd/lib/context.mjs` still lists `PINNED_ANDROID_API = 36`, and AGP 9.4+ expands full API 37 support). When re-enabling Android CI, verify Android SDK Platform 37 + Build-Tools on the Android runner or align `compileSdk`/`AGP` together and verify with `:app:testDebugUnitTest`.

Supported ABIs (`openless-all/android/scripts/android-abi-matrix.mjs`):

| CLI ABI | Rust Target | Gradle ABI | Required `jniLibs/<abi>/` Payloads |
| --- | --- | --- | --- |
| `aarch64` (default) | `aarch64-linux-android` | `arm64-v8a` | `libopenless_lib.so`, `libopenless_rime.so`, `libc++_shared.so`, `libsherpa-onnx-c-api.so`, `libonnxruntime.so` |
| `armv7` | `armv7-linux-androideabi` | `armeabi-v7a` | `libopenless_lib.so`, `libopenless_rime.so`, `libc++_shared.so` |
| `i686` | `i686-linux-android` | `x86` | `libopenless_lib.so`, `libopenless_rime.so`, `libc++_shared.so` |
| `x86_64` | `x86_64-linux-android` | `x86_64` | `libopenless_lib.so`, `libopenless_rime.so`, `libc++_shared.so` |

### 2.3 Native Build, Packaging Gate & Caching

- All Gradle caches and build outputs stay **outside the repository checkout** (`OPENLESS_CACHE_ROOT` -> writable `/data-win/openless-cache` -> `${XDG_CACHE_HOME:-$HOME/.cache}/openless`). `settings.gradle.kts` rejects any `GRADLE_USER_HOME` or `openlessBuildRoot` inside the source tree.
- Native staging directory layout required for `-PopenlessNativeStage=<abs-dir>`:
  ```text
  <abs-stage>/
    jniLibs/<gradle-abi>/
      libopenless_lib.so          # Rust openless-android-host cdylib
      libopenless_rime.so         # C++ mobile-ime JNI shared library
      libc++_shared.so            # Matching NDK STL for <gradle-abi>
      libsherpa-onnx-c-api.so     # Required for arm64-v8a only
      libonnxruntime.so           # Required for arm64-v8a only
    generatedAssets/
      rime/                       # manifest.json, openless_pinyin_learning.schema.yaml,
                                  # openless_pinyin_private.schema.yaml, pinyin_simp.schema.yaml,
                                  # openless-data-version.txt, librime-LICENSE, dicts & licenses
      rime-prebuilt/              # Precompiled Rime tables generated by rime_deployer
  ```
- **Fail-closed packaging gate (`verifyNativePayload`)**: Before any `:app:assemble*` / `:app:bundle*` / `:app:package*` task runs, `app/build.gradle.kts` verifies:
  1. Every required `.so` exists and matches the expected ELF class, little-endian header, and `e_machine` for each ABI.
  2. `libopenless_lib.so` contains exactly one NUL-terminated ASCII `OPENLESS_ANDROID_HOST_META_V1:{...}` record with `schemaVersion == 1` and `readyForDistribution == true`. (Currently `android/rust/src/lib.rs` sets `readyForDistribution: false` until full porting + device validation completes.)
  3. All required Rime assets and prebuilt tables exist and are non-empty.
  4. Zero `.html`, `.js`, `.mjs`, or `web/` payloads exist under `generatedAssets/` or `assets/`.
- **Commands (no `app/package.json` or Tauri required)**:
  ```bash
  # 1. Host Rust unit tests (no Android SDK required)
  cargo test --locked --manifest-path openless-all/android/rust/Cargo.toml

  # 2. Fetch & SHA-256 verify arm64 Sherpa-ONNX libs into external cache
  SHERPA_ONNX_LIB_DIR="$(node openless-all/android/scripts/sherpa-onnx-android.mjs)"

  # 3. Build Rime JNI + offline data (--stage requires an absolute path and rime_deployer)
  python3 scripts/mobile/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --abi arm64-v8a --stage /abs/path/to/stage

  # 4. Run native Gradle JVM unit tests (requires JDK 21 + Android SDK)
  openless-all/android/gradlew --project-dir openless-all/android :app:testDebugUnitTest --no-daemon

  # 5. Optional: strip native .so files in an isolated staging copy before assembly
  scratch="$(mktemp -d)"
  cp openless-all/android/app/build.gradle.kts "$scratch/"
  node openless-all/android/scripts/prepare-compact-apk.mjs \
    --gradle "$scratch/build.gradle.kts" \
    --source "$RAW_JNI_LIBS" --stage "$STRIPPED_JNI_LIBS" --strip "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$NDK_HOST/bin/llvm-strip"

  # 6. Assemble APK from a verified native stage (requires readyForDistribution=true in libopenless_lib.so;
  #    --assemble-release also requires all four ANDROID_KEYSTORE_*/ANDROID_KEY_* env vars)
  bash openless-all/android/scripts/build-android-local.sh --assemble-debug --stage /abs/path/to/stage --abis arm64-v8a
  ```

### 2.4 Signing, Installation & Lossless Upgrade Path

- **Release signing (env-var only; never commit keystores or passwords)**:
  - `openless-all/android/app/build.gradle.kts` enables the `openlessRelease` signingConfig automatically when **all four** environment variables are set (partial configuration fails closed). `openless-all/android/scripts/build-android-local.sh --assemble-release` requires all four variables upfront and verifies the keystore file exists:
    - `ANDROID_KEYSTORE_PATH` (absolute path to JKS/PKCS12 keystore file outside the repo)
    - `ANDROID_KEYSTORE_PASSWORD`
    - `ANDROID_KEY_ALIAS`
    - `ANDROID_KEY_PASSWORD`
  - In CI, materialize the keystore into a `0600` scratch file from `ANDROID_KEYSTORE_BASE64` and delete it in a `finally`/`trap` block.
- **Installation**:
  ```bash
  adb shell getprop ro.product.cpu.abi
  adb install -r /path/to/OpenLess_<version>_<abi>.apk
  ```
  - In-app self-update uses `OpenLessUpdateInstaller.installApk` via `FileProvider` (`${applicationId}.fileprovider`, paths `cache/updates/` and `external-cache/updates/`, permission `REQUEST_INSTALL_PACKAGES`).
- **Lossless upgrade invariants (official Android rules)**:
  1. `applicationId` MUST stay `com.openless.app`.
  2. Signing certificate MUST match the installed APK (or use a formal key-rotation chain); debug and release keystores are incompatible and force uninstall, destroying all app-private data and AndroidKeyStore keys.
  3. `versionCode` (`version.json#revision`) MUST strictly increase.
- **Persisted local state that MUST survive upgrades**:
  - App-private Core root: `context.filesDir/OpenLess/` (`/data/user/0/com.openless.app/files/OpenLess/`):
    - `openless.sqlite3` (`store_document` table read by Core and read-only by `OpenLessAndroidPreferences`)
    - `credentials.enc.json` (v2 AES-256-GCM envelope; AAD = `openless-android-credentials\02\0com.openless.app\0credentials.v1`; durable atomic `.json.pending` recovery)
    - `credentials.sw.key` & `credentials.sw.migrated` (software AES-GCM fallback when OEM AndroidKeyStore rejects AES-GCM)
    - `recordings/`, `style-pack-assets/`, `models/` (or custom `local_asr_models_base_dir/OpenLess/models`), `cache/`
    - Legacy `preferences.json` / `.migrated.bak` fallback read path
  - `AndroidKeyStore` aliases: `com.openless.app.credentials.v3` (and marker `.v3.migrated`), with read fallback to legacy `com.openless.app.credentials.v2` (and `.v2.migrated`).
  - Rime offline dictionaries & user learning state:
    - `filesDir/rime-shared-1.17.0-ice-da1fbe60-v1/` (+ `public-updates-v1/` for verified public updates)
    - `filesDir/rime-user/` (`pinyin_simp.userdb`, `*.custom.yaml`, precompiled `build/` tables)
  - `SharedPreferences`: `openless_runtime`, `openless_ime_ui` (never used for microphone FGS capture admission, which MUST remain process-local).
  - Process & security boundaries: `:accessibility` process hosts `OpenLessAccessibilityService`, `OpenLessAccessibilityCommandReceiver`, and `NativeCapturedInsertionReceiver` (`exported="false"`, zero `<intent-filter>`).

---

## 3. HarmonyOS (`openless.hm.com`)

### 3.1 Preserved Native Layout

| Path | Role |
| --- | --- |
| [`openless-all/harmony/AppScope/app.json5`](../../openless-all/harmony/AppScope/app.json5) & [`build-profile.json5`](../../openless-all/harmony/build-profile.json5) | App identity (`openless.hm.com`), HarmonyOS SDK compatibility (`5.0.0(12)` .. `6.0.0(20)`), and synced version metadata |
| [`openless-all/harmony/entry/src/main/ets/inputmethod/`](../../openless-all/harmony/entry/src/main/ets/inputmethod/) & [`pages/InputMethodPanel.ets`](../../openless-all/harmony/entry/src/main/ets/pages/InputMethodPanel.ets) | 100% native ArkUI `OpenLessInputMethod` (`InputMethodExtensionAbility`), Rime client (`RimeClient.ets`), voice dictation (`VoiceClient.ets`), clipboard history, panel layout, symbol gestures, key sound |
| [`openless-all/harmony/entry/src/main/ets/`](../../openless-all/harmony/entry/src/main/ets/) | `EntryAbility.ets`, `pages/Index.ets`, `HarmonyApi.ets`, `CredentialVault.ets`, `VoiceConfiguration.ets` |
| [`openless-all/harmony/entry/src/main/cpp/`](../../openless-all/harmony/entry/src/main/cpp/) | N-API C++ bridge (`bridge.cpp` -> `libopenless_harmony.so`) linking `libopenless_harmony_host.so` + `openless_rime_engine` (`CMakeLists.txt`) |
| [`openless-all/harmony/rust/`](../../openless-all/harmony/rust/) | Native HarmonyOS Rust host (`openless-harmony-host` -> `libopenless_harmony_host.so`): `credentials.rs`, `history.rs`, `siwc.rs` (`libasset_ndk.z`), `voice_configuration.rs`, `self_test.rs` |
| [`openless-all/harmony/scripts/`](../../openless-all/harmony/scripts/) | `harmony-common.sh`, `harmony-web-dist.py`, `prepare-harmony-sdk.sh`, `build-harmony-backend.sh`, `build-harmony-frontend.sh`, `package-harmony-hap.sh`, `check-harmony-signing.sh`, `harmony-signing-report.py`, `harmony-profile-report.py`, `sign-harmony-hap.py`, `verify-harmony-hap.sh`, `test-harmony-packaging.py`, `audit-harmony-ipc.mjs` |

### 3.2 SDK, Toolchain & ABI Matrix

| Component | Pinned Version / Config | Source of Truth |
| --- | --- | --- |
| HarmonyOS Command Line Tools | `commandline-tools-linux-x64-6.0.1.251.zip` (SHA-256 verified; MUST be HarmonyOS SDK with `sdk-pkg.json`, **not** OpenHarmony `oh-uni-package.json`) | `openless-all/harmony/scripts/prepare-harmony-sdk.sh` |
| Hvigor / Model Version | Hvigor `6.26.8`, `modelVersion = "6.0.0"`, `apiType = "stageMode"`, `runtimeOS = "HarmonyOS"` | `hvigor-config.json5`, `oh-package.json5`, `build-profile.json5`, `prepare-harmony-sdk.sh` |
| HarmonyOS SDK Levels | `compatibleSdkVersion = "5.0.0(12)"`, `targetSdkVersion = "6.0.0(20)"` (`compatibleSdkVersion <= targetSdkVersion <= compileSdkVersion`) | `openless-all/harmony/build-profile.json5` |
| Device Types | `phone`, `tablet` | `openless-all/harmony/entry/src/main/module.json5` |
| ABI & Rust Target | `arm64-v8a` only / `aarch64-unknown-linux-ohos` (`aarch64-unknown-linux-ohos-clang`, `llvm-ar`) | `entry/build-profile.json5`, `scripts/build-harmony-backend.sh` |
| Native Libraries in HAP | `libs/arm64-v8a/libopenless_harmony.so` (N-API + Rime), `libs/arm64-v8a/libopenless_harmony_host.so` (Rust Core host) | `entry/src/main/cpp/CMakeLists.txt`, `scripts/verify-harmony-hap.sh` |
| Host Utilities | `ohpm`, `hvigorw` (or standalone hvigor), `python3`, `java` + `keytool` (for `hap-sign-tool.jar`), `openssl` (CMS profile inspection), `unzip` | `openless-all/harmony/scripts/*` |

### 3.3 Native build and main UI handoff

The last integrated HarmonyOS UI is reproducible from [the pinned Beta source](https://github.com/Open-Less/openless/tree/2179aa2707638d6ea0ca70c218e8b34dbc72065c). These optional steps read that revision into a temporary directory. They leave the current checkout and the four production builds untouched. Use the output only for preservation and integration tests while ArkUI is in development. Never use it to connect to retired cloud services.

Run from the repository root with Git history, Node.js and npm available. Keep the temporary directory until HAP assembly finishes.

```bash
snapshot="$(mktemp -d)"
git archive 2179aa2707638d6ea0ca70c218e8b34dbc72065c \
  openless-all/app openless-all/android/frontend openless-all/harmony/entry/src/main/ets \
  | tar -x -C "$snapshot"
(
  cd "$snapshot/openless-all/app" || exit 1
  npm ci --ignore-scripts --no-audit --no-fund &&
    VITE_OPENLESS_PLATFORM=harmony npm run build:app -- --base=./ --outDir="$snapshot/dist"
)
export OPENLESS_HARMONY_WEB_DIST="$snapshot/dist"
python3 openless-all/harmony/scripts/harmony-web-dist.py validate-dist "$OPENLESS_HARMONY_WEB_DIST" --forbid-probes
```

The validator checks the entry point, local resources, bridge and diagnostic flags. It does not certify that native calls work on a device. Verify sign-in, dictation, vocabulary and history against disposable test data before any upgrade trial.


- **No legacy `app/src` / `app/package.json` dependency and no fake status page**:
  - Until native ArkUI replaces `entry/src/main/ets/pages/Index.ets`, `EntryAbility` still renders the main UI via `<Web src=$rawfile('web/index.html')>` bridged to `window.OpenLessHarmonyApi` (`HarmonyApi.ets` -> `libopenless_harmony.so` -> `openless-harmony-host`, `AssetStoreKit`, `VoiceConfiguration`), alongside the native ArkUI `OpenLessInputMethod` + Rime.
  - `build-harmony-frontend.sh` and `package-harmony-hap.sh` **never** call `npm run build` in `openless-all/app` and **never** synthesize a status-page substitute. They **fail closed** unless a verified standalone HarmonyOS ArkWeb build output is supplied via `OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist`.
  - **How to connect a verified standalone web build**:
    1. Build or obtain a verified standalone ArkWeb frontend artifact compiled for HarmonyOS `$rawfile` loading (relative base `./`, IIFE single-bundle output, `inlineDynamicImports: true`, `cssCodeSplit: false`, `modulePreload: false`, mounting `#root` and calling `window.OpenLessHarmonyApi`).
    2. Pre-validate the standalone artifact directory (read-only) with:
       ```bash
       python3 openless-all/harmony/scripts/harmony-web-dist.py validate-dist /abs/path/to/verified-web-dist --forbid-probes
       ```
       `harmony-web-dist.py` checks `index.html`, `#root`, local relative `<script src>` / `<link rel="stylesheet|preload" href>` existence and non-empty contents, rejects root-absolute `/...`, remote URLs, `<link rel="modulepreload">`, escaping symlinks, status-page placeholders, missing/empty JS, or bundles that do not reference `OpenLessHarmonyApi`.
    3. Pass `OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist` to `package-harmony-hap.sh` (or `build-harmony-frontend.sh`). Packaging copies into an isolated staging dir and adapts only the staged `index.html` (`type="module"` / `crossorigin` stripped, `defer` ensured) without ever mutating the input directory.
- **Unique staging, zero source mutation & channel/version output isolation**:
  - Every run builds inside a fresh `mktemp -d` staging directory (cleaned up on `EXIT`) and isolates default `CARGO_TARGET_DIR` per worktree hash (`$CACHE_ROOT/harmony/worktrees/<hash>/rust-target`), eliminating cross-worktree collisions and stale `.hap`/`.app` re-signing.
  - `versionName` (base `X.Y.Z`) and `versionCode` (`revision`) are read from root [`version.json`](../../version.json) (overridable via `OPENLESS_HARMONY_VERSION` / `OPENLESS_HARMONY_VERSION_CODE`) and stamped **only in the staged copy** of `AppScope/app.json5`; tracked repo files (`AppScope/app.json5`, `module.json5`, `boolean.json`) and `OPENLESS_HARMONY_WEB_DIST` are never modified.
  - `package-harmony-hap.sh` verifies every produced `.hap` and `.app` inside staging (`verify-harmony-hap.sh`: zip integrity, `pack.info` + single inner `.hap`, `bundleName`, `versionName`/`versionCode`, `EntryAbility` + `OpenLessInputMethod`, `app.debug` buildMode, AArch64 ELF headers on both `.so` libs, Rime `manifest.json` + listed files, ArkWeb product bundle, probe absence for release/test/`.app`, and cryptographic signature + profile check) **before** two-phase atomic delivery into `$OPENLESS_HARMONY_OUTPUT/<channel>/<versionName>-<versionCode>/` (default root: `$CACHE_ROOT/harmony/packages`). It never recursively deletes `OPENLESS_HARMONY_OUTPUT` and preserves pre-existing deliverables on any failure.
  - Optional clipboard auto-read permission (`ohos.permission.READ_PASTEBOARD`) is opt-in via `OPENLESS_HARMONY_CLIPBOARD_ACCESS=1` (default `0`, patched only inside staging).
- **Channel build-mode, signing & probe matrix**:

| `OPENLESS_HARMONY_CHANNEL` | Hvigor `buildMode` | Outputs Delivered (`<out>/<channel>/<ver>-<code>/`) | Signing | `OPENLESS_HARMONY_STARTUP_PROBES=1` | Installability |
| --- | --- | --- | --- | --- | --- |
| `none` | `debug` (or `OPENLESS_HARMONY_BUILD_MODE=release`) | `OpenLess_harmony_arm64.hap`, `SHA256SUMS` | None (never auto-signs) | Allowed only in `debug` mode; **forbidden** in `release` mode | **Not installable** on devices (unsigned build verification only) |
| `debug` | `debug` (rejects `release`) | `OpenLess_harmony_arm64.hap`, `OpenLess_harmony_arm64-signed.hap`, `SHA256SUMS` | Signs HAP **once** with `debug.{p12,cer,p7b}` (`type="debug"` + device UDIDs required) | Opt-in (`0` by default) | Sideloadable via `hdc`/`bm` **only** on UDIDs in `debug.p7b` |
| `test` | `release` (rejects `debug`) | `OpenLess_harmony_arm64.hap`, `OpenLess_harmony_arm64-signed.hap`, `OpenLess_harmony_arm64-signed.app`, `SHA256SUMS` | Signs HAP **once** + `.app` **once** with `test.{p12,cer,p7b}` (`type="release"` required) | **Forbidden** (fails closed in build & verify) | AppGallery beta/open-testing `.app` upload |
| `release` | `release` (rejects `debug`) | `OpenLess_harmony_arm64.hap`, `OpenLess_harmony_arm64-signed.hap`, `OpenLess_harmony_arm64-signed.app`, `SHA256SUMS` | Signs HAP **once** + `.app` **once** with `release.{p12,cer,p7b}` (`type="release"` required) | **Forbidden** (fails closed in build & verify) | AppGallery production `.app` upload |

- **Commands**:
  ```bash
  # 1. Host-only Rust unit tests + packaging/verification fixture regression suite (no HarmonyOS SDK/JDK required)
  cargo test --locked -p openless-harmony-host
  python3 openless-all/harmony/scripts/test-harmony-packaging.py

  # 2. Install & verify pinned HarmonyOS Command Line Tools (Linux x64 CI/build host;
  #    on macOS, point OPENLESS_HARMONY_TOOLCHAIN at DevEco Studio's installed toolchain + JDK)
  bash openless-all/harmony/scripts/prepare-harmony-sdk.sh
  rustup target add aarch64-unknown-linux-ohos

  # 3. Validate signing material before packaging (channel: release | test | debug)
  bash openless-all/harmony/scripts/check-harmony-signing.sh /path/to/signing-dir release

  # 4. Build & package (requires verified standalone OPENLESS_HARMONY_WEB_DIST;
  #    pass explicit manifest/Rime overrides until HarmonyOS shell defaults are updated)
  #    channel=none produces unsigned HAP only (not directly installable on devices);
  #    use debug (local UDID device) or test/release (AppGallery .app) for signed packages.
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=release \
    OPENLESS_HARMONY_SIGNING_DIR=/path/to/signing-dir \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh

  # 5. Standalone verification (fails closed on signed packages if hap-sign-tool.jar or java is missing)
  bash openless-all/harmony/scripts/verify-harmony-hap.sh \
    /path/to/OpenLess_harmony_arm64-signed.app "$OPENLESS_HARMONY_TOOLCHAIN" 2.0.5 244 --channel release
  ```

### 3.4 Signing, Installation & Lossless Upgrade Path

- **Signing channels & material layout (never commit keys, certs, profiles, or passwords)**:
  - Each signing directory holds `<channel>.p12`, `<channel>.cer`, and `<channel>.p7b` (`channel` in `debug`, `test`, `release`).
  - Passwords and aliases come from environment variables (`HARMONY_KEYSTORE_PASSWORD`, `HARMONY_KEY_PASSWORD`, `HARMONY_KEY_ALIAS` defaulting to `harmony-<channel>`), or local untracked files `keystore-password` / `key-password` with `0600` permissions.
  - CI secret names: `HARMONY_{RELEASE,TEST}_{CERT,PROFILE,KEYSTORE}_BASE64`, `HARMONY_{RELEASE,TEST}_{KEYSTORE,KEY}_PASSWORD`, plus AppGallery upload secrets `APPGALLERY_APP_ID` and either `APPGALLERY_SERVICE_ACCOUNT_{JSON,BASE64}` or `APPGALLERY_CLIENT_{ID,SECRET}`.
  - `sign-harmony-hap.py` invokes `hap-sign-tool.jar sign-app -mode localSign -signAlg SHA256withECDSA -compatibleVersion 12 -signCode 1` with explicit `--in-file` / `--out-file` atomic writes on `.hap` and `.app` (never re-signing stale files; `build-harmony-frontend.sh` never performs stealth signing).
  - `check-harmony-signing.sh` verifies keystore open, leaf certificate public-key match against the Huawei PEM chain, certificate expiration, CMS `.p7b` profile signature/embedded cert match, `bundleName == openless.hm.com`, strict channel profile type (`release` required for both `release` and `test`; `debug` required for `debug`), validity window, and (for `debug`) authorized device UDIDs.
  - `verify-harmony-hap.sh` fails closed on signed `.hap` and `.app` artifacts whenever `hap-sign-tool.jar` or `java` is missing, and cross-checks the verified profile's `bundle-name` and channel `type`.
- **Installation & AppGallery**:
  - **Real device sideloading** requires a **signed** `.hap` (for `debug`, the target device UDID must be listed in `debug.p7b`):
    ```bash
    hdc file send /path/to/OpenLess_harmony_arm64-signed.hap /data/local/tmp/openless.hap
    hdc shell bm install -p /data/local/tmp/openless.hap
    hdc shell rm -f /data/local/tmp/openless.hap
    ```
    - Debug downgrade testing requires `-d` (`hdc shell bm install -p /data/local/tmp/openless.hap -d`).
  - **AppGallery distribution** requires a signed **App Pack (`.app`)** produced by `assembleApp` (`OpenLess_harmony_arm64-signed.app`).
- **Lossless upgrade invariants (official HarmonyOS rules)**:
  1. `bundleName` MUST remain `openless.hm.com`.
  2. Signing certificate/profile identity MUST remain consistent with the installed package (mismatch rejects overwrite with error `9568332` `install sign info inconsistent`).
  3. `versionCode` (`version.json#revision`) MUST strictly increase (lower versionCode fails with error `9568263` `install version downgrade`).
- **Persisted local state that MUST survive upgrades**:
  - App & IME sandboxes (`EntryAbility` and `OpenLessInputMethod` run in separate HarmonyOS Stage Model sandboxes):
    - `context.filesDir + '/openless/'`: `openless.sqlite3`, `channels.json`, `recordings/`, `ime-voice-configuration.json`
    - `context.filesDir + '/rime-shared-1.17.0-ice-da1fbe60-v1/'` (+ `public-updates-v1/` with automatic rollback on init failure) and `context.filesDir + '/rime-user/'`
  - Cross-sandbox secure storage (`@kit.AssetStoreKit` / `libasset_ndk.z`, scoped to `bundleName` + signing certificate):
    - `DATA_LABEL_NORMAL_1 = 'openless.credentials'` (`CredentialVault.ets` / `HarmonyApi.ets`)
    - `DATA_LABEL_NORMAL_1 = 'openless.voice.configuration.v1'` (chunked 1024 B snapshots + `.manifest`, max 64 KiB, `VoiceConfiguration.ets`)
    - Native SIWC OAuth vault via `OH_Asset_*` (`openless-all/harmony/rust/src/siwc.rs`)

---

## 4. Shared Resources & Temporary Dependencies

- **Shared assets, IME & Rime**:
  - `platforms/mobile-ime/` — shared `librime` C++ engine and JNI/N-API bridge inputs.
  - `scripts/mobile/build-mobile-rime.py` — cross-build script for both platforms (Android `--stage` requires an absolute path and `rime_deployer`).
  - `vendor/rime-stroke/` — pinned stroke dictionary & license copied into generated Rime resources.
  - `shared/assets/local-asr-test.wav` — single canonical test WAV fixture (SHA-256 enforced by `scripts/contracts/repo-docs-and-boundaries-contract.test.mjs`).
- **Contract tests**: `scripts/contracts/android-{abi-matrix,compact-apk-contract}.test.mjs`, 9 `scripts/contracts/harmony-*.test.mjs` files, and `scripts/contracts/repo-docs-and-boundaries-contract.test.mjs` run via `./build check contracts` using `scripts/package-lock.json`.
- **Temporarily retained `openless-all/app/` paths**: `openless-all/android/rust/Cargo.toml` and `openless-all/harmony/rust/Cargo.toml` belong to the unified root `Cargo.toml` workspace while still referencing `openless-all/app/crates/openless-core`; both `src/lib.rs` files still `#[path]`-include `openless-all/app/hosts/{profiles/mod.rs,filesystem.rs}` pending workspace relocation.
- **Script default overrides**: Until HarmonyOS shell defaults are updated, pass `OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml"`, `OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py"`, and `OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime"` when invoking HarmonyOS build/packaging scripts.

---

## 5. Missing Conditions Before Re-Integration

### Android
1. **Unported native Rust host capabilities**: Flip `readyForDistribution` and `supports_overlay` in `openless-all/android/rust/src/lib.rs` ONLY after porting and verifying Shizuku/clipboard fallbacks, Voice Edit, local migration bundle JNI export/import, archive retention pruning, named audio device selection, playback mute guard, and far-end AEC.
2. **Core V2 migration**: Rebind `openless-android-host` to the new `crates/{domain,application,adapters-storage,adapters-ai,sync-client}` workspace crates and V2 post-quantum cloud sync (replacing `openless-core` and V1 sync write-gate assumptions).
3. **SDK / AGP alignment & runner setup**: Provide JDK 21, Android SDK Platform 37 (or aligned API/AGP), NDK `26.1.10909125`, CMake, `rime_deployer`, and Android Rust targets (`aarch64-linux-android`, etc.).
4. **Physical hardware validation**: OEM testing for `MicrophoneCaptureService` FGS promotion receipts, `OpenLessImeService` gestures + Rime, `OpenLessOverlayService`, `:accessibility` captured insertion, Shizuku recovery, and arm64 Sherpa-ONNX on-device inference.

### HarmonyOS
1. **Native ArkUI main UI (or verified standalone `OPENLESS_HARMONY_WEB_DIST`)**: Replace the ArkWeb `<Web>` container in `openless-all/harmony/entry/src/main/ets/pages/Index.ets` with native ArkUI screens bound directly to `libopenless_harmony.so` / `HarmonyApi` (retaining `AssetStoreKit` vault and `VoiceConfiguration` cross-sandbox sync). Until then, packaging requires an explicitly supplied, verified standalone HarmonyOS ArkWeb dist via `OPENLESS_HARMONY_WEB_DIST`; without it, no installable package can be built.
2. **Core V2 migration**: Rebind `openless-harmony-host` to the new workspace crates and V2 cloud sync while preserving `openless.sqlite3`, `channels.json`, and `AssetStoreKit` compatibility.
3. **HarmonyOS script defaults**: Update `build-harmony-backend.sh` and `build-harmony-frontend.sh` defaults to the root `Cargo.toml`, `scripts/mobile/build-mobile-rime.py`, and `platforms/mobile-ime/` (removing the need for env overrides).
4. **SDK, JDK, Rust OHOS target & physical device validation**: Linux x64 (or macOS DevEco Studio) HarmonyOS SDK 6.0.0(20), JDK (`java` + `keytool`), `aarch64-unknown-linux-ohos` Rust target, valid `debug`/`test`/`release` signing profiles, and physical HarmonyOS 5/6 device testing (`OpenLessInputMethod`, Rime, voice capture, `AssetStoreKit` persistence, SIWC background suspend delay, and AppGallery `.app` upload).

---

## 6. Future Re-Integration Test Plan

Do not treat compile-only checks as release acceptance. Re-integration must clear all three tiers:

| Tier | Scope | Android Verification | HarmonyOS Verification |
| --- | --- | --- | --- |
| **Tier 1 (Host-only)** | No mobile SDK required | `cargo test --locked --manifest-path openless-all/android/rust/Cargo.toml`; `node scripts/contracts/android-abi-matrix.test.mjs`; `node scripts/contracts/android-compact-apk-contract.test.mjs`; `node scripts/contracts/repo-docs-and-boundaries-contract.test.mjs` | `cargo test --locked -p openless-harmony-host`; `python3 openless-all/harmony/scripts/test-harmony-packaging.py` (fixture regression for web dist gate, isolated staging/delivery, signing rules, HAP/`.app` fail-closed verification); 9 `scripts/contracts/harmony-*.test.mjs` contract tests |
| **Tier 2 (SDK & Packaging)** | Requires platform SDK/NDK/JDK | `./gradlew :app:testDebugUnitTest --no-daemon`; `native-host-metadata-fixtures.py` (verifies `requireDistributionReadyHost` rejection & acceptance); staged `:app:assembleRelease` passing `verifyNativePayload` | `prepare-harmony-sdk.sh`; `aarch64-unknown-linux-ohos` Rust build + Rime cross-build; verified `OPENLESS_HARMONY_WEB_DIST` passed to `package-harmony-hap.sh` (`none`/`debug`/`test`/`release`); `verify-harmony-hap.sh` verifying `bundleName=openless.hm.com`, `versionName`/`versionCode`, AArch64 `.so` payloads, Rime `manifest.json` + data files, ArkWeb product bundle, probe prohibition, and `hap-sign-tool.jar verify-app` (requires real JDK + `hap-sign-tool.jar`) |
| **Tier 3 (Real Device & Upgrade)** | Physical Android / HarmonyOS devices | `:app:connectedDebugAndroidTest` (`kotlin/androidTest/*`); `adb install -r` over an older signed `com.openless.app` verifying `openless.sqlite3`, `credentials.enc.json` + AndroidKeyStore `v2`/`v3`, `rime-user/`, IME typing/dictation, FGS mic admission, overlay, Accessibility, Shizuku, and arm64 local ASR | `hdc`/`bm install` of signed `debug` HAP (never unsigned `none` or probe-less/status-page stub) over an older signed `openless.hm.com` verifying `openless.sqlite3`, `channels.json`, `AssetStoreKit` credentials + voice config sync, `rime-user/`, `OpenLessInputMethod` typing/gestures/voice dictation, debug `OPENLESS_HARMONY_STARTUP_PROBES=1` diagnostics, and signed AppGallery `.app` upload |
