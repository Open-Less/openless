# OpenLess Android Platform Code

[English](README.md) | [简体中文](README.zh.md)

Android is preserved as an isolated native platform pending future integration alongside HarmonyOS. The canonical preservation, SDK, ABI, signing, installation, upgrade, and re-integration guide lives in [Future Platforms Guide](../../docs/development/future-platforms.md).

## Source Map

| Path | Responsibility |
| --- | --- |
| [`app/`](app/) | Standalone native Android Gradle module (`com.openless.app`, `minSdk = 26`, `compileSdk = 37`, `ndkVersion = 26.1.10909125`), reading `versionName` and `versionCode` from root [`version.json`](../../version.json) |
| [`rust/`](rust/) | Standalone native Rust JNI host (`openless-android-host` / `libopenless_lib.so`), audio capture, Sherpa-ONNX arm64 local ASR, v2 credential disk vault, captured insertion ([`rust/PORTING.md`](rust/PORTING.md), [`NATIVE_CAPTURE_ADMISSION.md`](NATIVE_CAPTURE_ADMISSION.md)) |
| [`kotlin/`](kotlin/) | Shared native Kotlin IME (`OpenLessImeService`), Rime controller, resident runtime, overlay, Accessibility, Shizuku, credential vault, local migration, JVM unit tests (`kotlin/test/`), and instrumented tests (`kotlin/androidTest/`) |
| [`aidl/`](aidl/) and [`assets/`](assets/) | Shizuku Binder AIDL (`IOpenLessShizukuUserService.aidl`) and static brand assets |
| [`scripts/`](scripts/) | ABI matrix (`android-abi-matrix.mjs`), SHA-256 verified Sherpa-ONNX downloader (`sherpa-onnx-android.mjs`), compact APK staging (`prepare-compact-apk.mjs`), and native local check/build wrapper (`build-android-local.sh`) |
| [`../../platforms/mobile-ime`](../../platforms/mobile-ime/README.md) | Shared `librime` C++ engine, JNI bridge (`libopenless_rime.so`), bundled dictionaries, and learning/privacy rules |

## Build and Verification

Android is intentionally isolated from the default four-platform build (`macOS`, `Windows`, `Linux`, `iOS`).

- **Host Rust unit tests** (no Android SDK required):
  ```bash
  cargo test --locked --manifest-path openless-all/android/rust/Cargo.toml
  ```
- **Mobile Rime build & staging** (`--stage` requires an absolute path and `rime_deployer`):
  ```bash
  python3 scripts/mobile/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --abi arm64-v8a --stage /abs/path/to/stage
  ```
- **Native Gradle JVM unit tests** (requires JDK 21 + Android SDK, no Tauri/npm):
  ```bash
  openless-all/android/gradlew --project-dir openless-all/android :app:testDebugUnitTest --no-daemon
  ```
- **Local helper** (runs Rust + Gradle unit tests, or staged assembly with `--stage <abs-dir>`):
  ```bash
  bash openless-all/android/scripts/build-android-local.sh --check
  ```

`openless-all/android/rust/src/lib.rs` currently sets `readyForDistribution: false`, so APK packaging is gated and **cannot yet produce a distributable finished APK**. `:app:assembleDebug` / `:app:assembleRelease` enforce the fail-closed `verifyNativePayload` gate (`-PopenlessNativeStage=<abs-dir>` with verified ELF ABIs, Rime assets, zero WebView HTML/JS payloads, and `readyForDistribution == true` inside `libopenless_lib.so`). Release packaging (`--assemble-release` / `:app:assembleRelease`) additionally requires all four signing environment variables (`ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`) and fails closed on partial configuration. `rust/` temporarily references `openless-all/app/crates/openless-core` and `openless-all/app/hosts/` pending workspace relocation. See [Future Platforms Guide](../../docs/development/future-platforms.md) for full SDK, ABI, signing, upgrade, and re-integration checklists.
