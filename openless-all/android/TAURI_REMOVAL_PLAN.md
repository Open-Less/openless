# Android Tauri toolchain retirement — item C

## Completed migration

Android build/check/release resolve only `openless-all/android/app` and `openless-all/android/rust`. Unified CI uses JDK 21, SDK 37 and the native Rust workspace cache; it does not download frontend assets for Android. Native Gradle owns manifests, dependencies, ABI splits, payload validation and APK keystore signing. Rime staging accepts an explicit task-private stage directory. No initialization, scaffolding copy, manifest merge, Wry Kotlin generation or generated Android project remains in the toolchain.

Retired source groups:

- `android/scripts/run-android-tauri-{build,dev}.mjs`, `copy-android-scaffolding.mjs`, `merge-android-*-manifest.mjs`, `patch-android-shizuku-deps.mjs`, `configure-android-release-signing.mjs` and their generated-project tests.
- Legacy `android/kotlin/OpenLessApplication.kt`, `OpenLessBackendWarmupActivity.kt`, `OpenLessNative.kt`; the checked-in native app implementations remain. The native warmup Activity is a plain Android Activity, not a WebView host.
- `app/src-tauri/src/android/`, `mobile_runtime.rs`, `mobile_stubs/`, `style_zip_transfer.rs`, mobile handler macro, Android Tauri configuration, mobile capability and duplicate Android icons.
- Old `tauri:android:*` and Android scaffolding npm scripts, legacy manifest snippets and the unused WebView-recreation JNI export.

Desktop historical NotAndroid IPC responses remain in `desktop_android_compat.rs`; pure APK signature decoding used by desktop artifact discovery lives under `update_source/`. These are not Android hosts. The shared release minisign signer and historical signing secret names remain compatible with published artifact manifests, without invoking Tauri Android.

## Preserved boundaries

Do not remove macOS/Windows `src-tauri`, `openless-tauri-shared`, patched `tauri-runtime-wry`, desktop npm dependencies or desktop CI/release/signing. Linux native hosting and Harmony are independent. Shared React compatibility controls are not Android APK inputs. Wrapper source receipts record historical provenance only and are not build dependencies.

## Separate readiness gate

The native backend still advertises `repository-bootstrap`, `readyForDistribution=false`. Production APK/AAB packaging and explicitly requested connected-test packaging fail closed. CI reads the compiled `host-metadata` example and explicitly warns/skips connected tests while readiness is false; full JVM/Rust checks and instrumentation compilation still run. This migration must not forge readiness, weaken the validator, or use the local debug acknowledgement in CI/release. Explicit local ARM64 debug acceptance uses the native project, real dependencies and standard debug signing; its output defaults to its scratch workspace, never `/data/`. Device behavior and production readiness require separate acceptance.

See [README](README.md) for the new entry points, credentials and exact local-only acceptance command.
