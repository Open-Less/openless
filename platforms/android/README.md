# OpenLess Android Platform Code

[English](README.md) | [简体中文](README.zh.md)

[Build and upgrade guide](../../docs/development/future-platforms.md#android)

## Build and Verification

Android is intentionally isolated from the default four-platform build (`macOS`, `Windows`, `Linux`, `iOS`).

- **Host Rust unit tests** (no Android SDK required):
  ```bash
  cargo test --locked --manifest-path platforms/android/rust/Cargo.toml
  ```
- **Mobile Rime build & staging** (`--stage` requires an absolute path and `rime_deployer`):
  ```bash
  python3 scripts/mobile/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --abi arm64-v8a --stage /abs/path/to/stage
  ```
- **Native Gradle JVM unit tests** (requires JDK 21 + Android SDK, no Tauri/npm):
  ```bash
  platforms/android/gradlew --project-dir platforms/android :app:testDebugUnitTest --no-daemon
  ```
- **Local helper** (runs Rust + Gradle unit tests, or staged assembly with `--stage <abs-dir>`):
  ```bash
  bash platforms/android/scripts/build-android-local.sh --check
  ```

`platforms/android/rust/src/lib.rs` currently sets `readyForDistribution: false`, so APK packaging is gated and **cannot yet produce a distributable finished APK**. `:app:assembleDebug` / `:app:assembleRelease` enforce the fail-closed `verifyNativePayload` gate (`-PopenlessNativeStage=<abs-dir>` with verified ELF ABIs, Rime assets, zero WebView HTML/JS payloads, and `readyForDistribution == true` inside `libopenless_lib.so`). Release packaging (`--assemble-release` / `:app:assembleRelease`) additionally requires all four signing environment variables (`ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`) and fails closed on partial configuration. `rust/` temporarily references `crates/core` and `platforms/shared/` pending workspace relocation. See [Future Platforms Guide](../../docs/development/future-platforms.md) for full SDK, ABI, signing, upgrade, and re-integration checklists.
