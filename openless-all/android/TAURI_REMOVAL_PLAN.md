# Android Tauri/WebView/React removal gate

This document is a migration checklist, not permission to delete the legacy Android path.

## Current state

The repository contains two Android paths:

1. Standalone Kotlin Views + Rust/JNI under `openless-all/android`.
2. Legacy Tauri/React/WebView Android generated build under `openless-all/app/src-tauri/gen/android`.

The standalone path has no direct Tauri, Wry, Tao, WebKit, Material or AppCompat dependency. The legacy path still owns real permission, overlay configuration, Accessibility, Shizuku, IME/Rime, migration, updater and credential UI behavior.

## Must remain until parity

- `openless-all/android/kotlin`, `aidl`, `manifests`, `assets`, and the legacy scaffolding copy source.
- `openless-all/android/frontend` and the Android permissions panel.
- `openless-all/app/src-tauri/src/android/**` and shared desktop Tauri/React sources.
- Android Tauri init/merge scripts and legacy release scaffolding until deletion gate is met; standalone `android-apk.yml` no longer invokes the init/copy/merge path, but the scripts remain needed by the legacy build path during transition.

## Safe deletion order after parity

1. Complete native Settings parity: overlay configuration/recovery, Accessibility/Shizuku recovery, microphone permission, credential editing/testing, migration/update/file entry points.
2. Complete native IME/overlay producer and captured insertion device evidence, including Android 10/OEM background behavior.
3. Switch Android CI and release jobs to standalone `openless-all/android`; prove a clean checkout no longer generates `app/src-tauri/gen/android`.
4. Compare equivalent APKs (same ABI, assets, Rust profile, strip/R8, compression, alignment and signing policy).
5. Delete only Android-specific Tauri generated/scripts/frontend resources. Preserve desktop `app/src-tauri`, React and shared Tauri dependencies.
6. Re-run legacy contract tests, standalone Gradle/JVM/Rust tests, instrumentation and signed install-upgrade tests without clearing user data.

## Runtime extraction boundary

The standalone app already uses `NativeBackendWarmupActivity`, which is a pure `Activity → NativeRuntime.ensureStarted → NativeEntryPoints` path. The copied legacy `OpenLessBackendWarmupActivity` remains required by the generated Tauri build and must not be deleted from the shared source directory yet.

Source-set isolation is now in place: standalone staging excludes legacy `OpenLessApplication.kt`, `OpenLessBackendWarmupActivity.kt`, and `OpenLessNative.kt`, while native replacements under `app/src/main/java` are compiled. The standalone JNI bridge no longer declares `nativeEnsureMainWebviewWindow`; the legacy copy chain remains available for the generated build. Staging and the full JVM regression verify this separation. Preserve `OpenLessRuntimeService` demand locks, JNI context registration, foreground-service promotion and IME authorization. Only after locale/theme mirroring moves to native preferences may the WebView-only `watchWebViewMirroredState`, `evaluateJavascript`, locale polling and WebView reattach/recovery branches be removed.

## Current safety gate

The native host embeds `readyForDistribution=false` while parity is incomplete. `verifyNativePayload` must continue rejecting distribution APK/AAB packaging until the above evidence exists. No device install, permission grant, default-IME switch or data reset is implied by this document.

## Explicit local debug acceptance exception

For user-authorized local UI acceptance only, `scripts/build-native-debug-acceptance.sh --accept-incomplete-native-debug` builds a standard-debug-signed arm64-v8a APK. This is not feature parity, production distribution, or an upgrade guarantee. It does not change `readyForDistribution=false`, host capability gates, or the strict `verifyNativePayload` validator.

The separate `verifyLocalDebugPayload` path requires the exact acknowledgement `-PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG`, a single arm64-v8a ABI, no CI environment and no release signing credentials. Only `assembleDebug`/`packageDebug` opt into it; release and all AAB packaging retain the production validator. It accepts only unchanged schema-1 `repository-bootstrap` metadata with readiness false, and still checks ELF/ABI, native dependencies, Rime assets and absence of Web payloads.

The script builds the current Rust host in release mode, compiles the current Rime bridge, verifies the pinned Sherpa archive, generates real Rime precompiled dictionaries, copies all native inputs into an isolated external staging directory and strips only those copies. JNI libraries remain compressed in the APK. The version name ends in `-local-debug-acceptance`; the package ID stays unchanged to preserve existing native component contracts. A production-signed installation may reject this debug certificate: do not uninstall or clear user data to force an upgrade. No device operation is automatic.
