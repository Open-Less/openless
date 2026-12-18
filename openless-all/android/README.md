# OpenLess native Android

[English](README.md) | [简体中文](README.zh.md)

Android has one checked-in Gradle application: [`app/`](app/). The launcher and settings are native Kotlin UI; JNI calls the standalone [`rust/`](rust/) host and framework-independent Core. No Android Tauri project, generated Activity, WebView settings host or frontend bundle is built or packaged.

## Source map

| Path | Responsibility |
| --- | --- |
| `app/src/main/` | Native launcher, settings, application, JNI declarations, manifest and resources |
| `kotlin/`, `aidl/`, `assets/` | Shared native IME, resident runtime, overlay, Accessibility, Shizuku, Binder and offline assets |
| `kotlin/test/`, `app/src/test/` | Full JVM/Robolectric suite |
| `rust/` | Native JNI/Core host and Rust tests; no Tauri/Wry dependencies |
| `../app/mobile-ime/` | Shared librime JNI engine and dictionary staging |
| `frontend/` | Compatibility controls still imported by the shared desktop/preview React UI; **not an Android host or APK input** |

## Unified build, CI and release

Requirements: Node.js 22+, Rust with the desired Android targets, JDK 21, SDK 37, NDK 26.1.10909125, Python 3, CMake and `rime_deployer`. Set `ANDROID_HOME`, `ANDROID_NDK_HOME`, and optionally a writable `OPENLESS_CACHE_ROOT`. The caller's `CARGO_TARGET_DIR` is respected, never replaced.

From the repository root:

```bash
node scripts/cicd/cli.mjs check android
node scripts/cicd/cli.mjs android --abi aarch64 --mode debug
node scripts/cicd/cli.mjs android --abis all --mode release --sign release
```

The pipeline builds `android/rust/Cargo.toml`, stages pinned Sherpa libraries plus real Rime JNI/data/precompiled dictionaries into a task-private directory, then calls `android/gradlew :app:assembleDebug` or `:app:assembleRelease` with `openlessNativeStage`, `openlessAbis` and ABI splits. Gradle validates ELF ABI, native-host metadata and native-only payloads before packaging. APK collection checks ZIP integrity, exact ABI coverage and duplicate/missing splits. Outputs default to `android/build/android-apks/<mode>/`.

The Android APK bundles Zipformer 14M Streaming (Mandarin, 30,975,688 bytes of model data). Gradle stages four SHA-256-pinned artifacts under `assets/models/sherpa-onnx/zipformer-zh-14m-streaming/`; set `OPENLESS_ANDROID_ASR_MODEL_CACHE` to a directory with the extracted files to build without downloading them. The local benchmark cache is tried by default when present; otherwise Gradle uses the pinned upstream revision. On arm64, startup seeds the configured ModelStore once and selects the offline Sherpa channel on fresh installs without changing existing channel selections. The Android recognizer defaults to one CPU thread; set `OPENLESS_ANDROID_ASR_THREADS=1..8` when building the Rust host to override it. Startup preloads the selected bundled recognizer, and recordings reuse it subject to the existing keep-loaded setting.

Release APK signing is Gradle-native: provide `ANDROID_KEYSTORE_BASE64` (decoded into a private temporary keystore and deleted in `finally`) or `ANDROID_KEYSTORE_PATH`, plus `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`. `--sign signed-debug` uses that keystore for a debug variant. The existing shared release minisign signer and `TAURI_SIGNING_PRIVATE_KEY` secret remain solely for detached artifact signatures compatible with published manifests; they do not initialize or build Tauri Android.

`check android` runs native Rust unit/integration tests, ARM64/x86_64 JNI cargo checks, the full native JVM suite and device-test Kotlin compilation. A small `host-metadata` Rust example reports the compiled host metadata without starting a backend. CI reports connected tests as unavailable while its readiness is false; it does not bypass packaging checks. Once ready, `--emulator` additionally stages the x86_64 native host and runs native connected tests (an explicit request while unready fails clearly). CI/build jobs no longer download a frontend bundle for Android. Desktop macOS/Windows Tauri and Linux native hosts remain independent and unchanged.

## Distribution readiness is a separate gate

The native host currently declares `phase=repository-bootstrap`, `readyForDistribution=false`. Production APK/AAB and connected-test packaging deliberately fail closed until backend readiness is established by its own work. Switching toolchains does **not** change that declaration or make this a production-ready upgrade.

For explicit local UI acceptance only:

```bash
openless-all/android/scripts/build-native-debug-acceptance.sh --accept-incomplete-native-debug
```

This builds a real ARM64 debug APK with native dependencies, verifies its signature/ZIP alignment and unchanged false metadata, and stores it in its scratch workspace by default. It rejects CI and release signing credentials. It does not install, uninstall, reset app data, or copy an APK to `/data/`.

Frontend/contracts remain a separate desktop/shared-UI check: `node scripts/cicd/cli.mjs check frontend`. Validate cold starts, keyboard gestures, overlays, Accessibility and Shizuku on a matching device before distribution. Never uninstall an existing app to bypass a signing mismatch.
