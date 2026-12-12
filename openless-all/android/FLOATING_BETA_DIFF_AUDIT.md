# Floating ball beta comparison and real-window race fix (PR #1513)

## Comparison boundary

- Requested comparison: `git diff origin/beta...HEAD`.
- Fetched beta / merge base: `c65ac3c1af405d1b1d4486af8d8dac4dd9cbf380`.
- Branch before this task: `ab86280ec3c2694142212320c35af6e17662b571`.
- Beta is an ancestor, so the requested triple-dot comparison also compares the actual beta tip.
- Full device logs and working diff captures are local only; unrelated app logs, credentials, dictated text and database contents are not committed.

## Source audit

Paths below are relative to `openless-all/android`. This distinguishes changed control-path code from unchanged dependencies; absence of a diff is not a claim that a file was removed.

| Source / contract | All relevant differences from beta before this fix |
| --- | --- |
| `kotlin/OpenLessOverlayService.kt` | Adds read-only geometry diagnostics; authority checks on display/start/destroy; logging of command rejection; stop-rejection retry restoration; classified failure and clipboard notices; hides IME-owned recording controls instead of showing an inert red ball; processing click upgrades to cancellation. Native root registration, attach filtering, drag/slop, tap/hold DOWN/UP/MOVE/CANCEL handlers were inherited unchanged. The pre-attach race was therefore a latent bug, not a newly added touch threshold. |
| `kotlin/OpenLessOverlayBridge.kt` | Adds `OpenLessOverlayAuthority`; session-aware callback transport itself unchanged. |
| `kotlin/OverlayProducerBinding.kt` | Adds `endRejected`: retain exact request/session ownership while making a rejected stop retryable. |
| `app/src/main/java/com/openless/app/NativeApplication.kt` | Adds overlay authority/state notification; reconciles bootstrap, overlay-preference and restore events; explicitly hides when authority is lost. Process-owned recording remains independent of screen lifetimes. |
| `app/src/main/java/com/openless/app/MainActivity.kt` | Adds an `onResume` overlay reconciliation and platform status refresh. Moves in-app recording visibility/start from Overview to the Recording settings page. New navigation, theme, history/style/account views do not own the floating-ball admission. Screen disposal still does not globally cancel overlay capture. |
| `app/.../mainui/core/NativeOverlayPolicy.kt` | Allows explicit local debug acceptance without asserting distribution readiness; revoked permission/authority hides an existing service. |
| `app/.../mainui/core/NativeRuntime.kt` | Passes local-acceptance/data-ready evidence into overlay policy; startup/status also reconcile encrypted sync jobs. Capture command transport remains process-scoped. |
| `app/.../mainui/core/NativeCoreEvents.kt` | Allows overlay-state and restore-target notifications. Session-aware capsule parsing is unchanged. |
| `app/.../mainui/capture/MicrophoneCaptureService.kt` | Promotes an eligible microphone FGS launch before asynchronous admission lookup; stops preliminary promotion if idle; preliminary notification accepts null session. Prevents historical foreground-deadline crashes, without granting capture. |
| `app/.../mainui/capture/NativeImeProducerBridge.kt` | Retains observers during cancellation of failed destination changes; tracks confirmed release; classifies stage failures; allowlisted phase diagnostics; permits notification Stop completion for an overlay, but not implicit IME commit; carries insertion outcome; represents overlay cancellation separately from failure; waits for actual finish reply rather than discarding it on a coarse failed frame. |
| `app/.../mainui/capture/NativeMainRecording.kt` | Explicit pending cancellation, exact admission cancellation before/after session binding, release-based fresh-start gate, suppression of late start/results; not a replacement for overlay ownership. |
| `app/.../mainui/capture/MainRecordingCard.kt` | Native level meter, result share action, and explicit view-close-not-capture-cancel contract. |
| `app/.../mainui/capture/NativeCapturedInsertion.kt` | Adds worker-only final clipboard output for a missing frozen editor; bounded text; sensitive clip flag on API 33+. |
| `kotlin/CaptureFailureNotice.kt` | New allowlisted error classification and user notices; no provider bodies, dictated text or credential logging. |
| `rust/src/insertion.rs` | Validates UUID-shaped captured target tokens; a missing target becomes a frozen, final-only clipboard destination; one-shot completion/cancellation; a changed/rejected captured editor still cannot redirect to clipboard/current focus. |
| `rust/src/audio.rs`, `audio/archive.rs` | Adds persisted debug-audio retention pruning/count policy. Microphone opening, PCM routing, DSP and recorder ownership are unchanged. |
| `rust/src/host_graph.rs` | Separate count-only text history retention, marketplace/sync config and bound restore effects. Same capture host, recorder, inserter and engine wiring. |
| `rust/src/lib.rs` | Android-only overlay/local-ASR capabilities and debug capability metadata; writable/validated overlay trigger, activation and size settings; provider/model, local-model, sync, translation and IME command additions. `capture_start` options, `capture_finish` routing and capture admission ABI are unchanged. |
| `kotlin/OpenLessAndroidPreferences.kt` | New secondary-label default and fail-closed cursor-context reading; overlay mode, gesture, size defaults and validation unchanged. |
| `app/src/main/AndroidManifest.xml` | Adds boot/contact permission, native keyboard/remote-microphone/contact/SMS activities and sync job service. Existing overlay/microphone/accessibility service declarations and their permissions/types/process boundary remain present. |
| `scripts/merge-android-overlay-manifest.mjs` | Adds remote microphone activity to generated legacy manifests; does not replace accessibility/overlay services. |
| `app/build.gradle.kts` | Standalone source isolation excludes legacy JNI bridge; explicit local arm64 debug packaging gate; Android-resource Robolectric tests; runtime dependency/license export; SMS/scanner dependencies; additional Rime asset verification. No microphone permission is granted by packaging. |

No beta diff in the shared accessibility service/command receiver/selection/target/paste-verification contracts, overlay/microphone permission activities, runtime service, producer bridge interfaces, capture promotion launcher/gateway/router/state/lease JNI, `rust/src/capture_host.rs`, `capture_lease.rs`, or the recording-control protocol. Those contracts were not bypassed to restore usability. Beta's legacy/Tauri host does not activate the standalone producer-owner path in the same way as the native Application.

## Actual evidence, not historical-crash attribution

Device: `192.168.1.24:5555`, Huawei Android 10. Times below are the device clock, December 9.

1. Initial `adb logcat -d` included December 8 microphone-FGS deadline exceptions. They are historical, not evidence of this attempt crashing.
2. At **10:15:28.685**, the service reported its first `overlay shown ... roots=1`. At **10:15:28.687**, a second SHOW arrived with `rootAttached=false`; at **10:15:28.703**, it created another root. OS `dumpsys window windows` then showed **two** `com.openless.app` APPLICATION_OVERLAY windows at the same coordinates, although the application registry reported one.
3. `WindowManager.addView()` has registered the ViewRoot/parent before first traversal attaches the view. `reconcileOverlayRoots()` filtered exclusively on `isAttachedToWindow`, revoked the first root's native touch/owner binding, and forgot it. `removeOverlayRoot()` also refused to remove a not-yet-attached root. The forgotten root subsequently became visible without live controls. Repeated lifecycle SHOW notifications make this race observable in the native host.
4. A separate interaction regression changed taps while `binding.ending` into cancellation, whereas the legacy tap path ignores processing taps. The native CANCEL handler also canceled any active tap-mode recording, even when Android canceled an unrelated touch stream.
5. Another live stop failed with the exact error **`no speech in the recording`**. This is not an insertion failure or a dead click. It now has a specific NoSpeech notice instead of a generic broken-voice-input message. Temporary private diagnostic code/file was removed before final packaging.
6. Huawei SystemManager also explicitly force-stopped the app during testing (`iAwareF[SystemManager]`). No application can promise a surviving floating window after an explicit OS force-stop; this was kept separate from the window race and no battery/permission policy was silently changed.

## Fix in this task

- Preserve a registered root while either attached **or already parented**, so pre-traversal SHOW reuses it and retains its owner/touch binding.
- Remove WindowManager registrations even before attachment on HIDE/replacement. Do not leak an invisible-then-inert root.
- Ignore repeated processing taps instead of turning them into cancellation. Explicit cancel swipe/owner revocation remains available.
- ACTION_CANCEL cancels only a hold-owned recording that has not begun finishing, not an unrelated tap stream or recognition in progress.
- Exact allowlisted NoSpeech classification and actionable notice; no weakening of strict insertion, permission or recording ownership.

## Validation and installation

- `:app:test`: **902 collected, 844 executed, 58 skipped by the existing suite; zero failures/errors**. Six new unit tests cover pre-attach reconciliation, early/bound repeated stop taps, tap CANCEL, held CANCEL, post-stop CANCEL and NoSpeech classification.
- `:app:compileDebugAndroidTestKotlin`, `:app:assembleDebug`, `:app:assembleDebugAndroidTest`: passed with Java 21. Native binaries are unchanged in this task; packaging reused the existing verified arm64 native stage, not a newly claimed Rust rebuild.
- New opt-in **real-device** `OverlayWindowRegistrationTest`: **OK (1 test)**. In one main-thread callback, repeatedly SHOWs before first traversal, verifies the same enabled root is retained, HIDEs before attachment and verifies its parent is removed, then confirms exactly **one OS overlay window** using shell `dumpsys`. This tests real WindowManager registration, not merely our own root count. Run with `-e floatingOverlayAcceptance true`.
- Three cold-start checks also each found exactly one OS overlay window.
- This run observed live `promoted -> bound -> finish -> completed output=copiedFallback` at **10:06:17** on the diagnostic build with the same native recognition/insertion implementation. Later no-speech samples correctly failed recognition; these are not represented as successful dictated-speech acceptance on the final build. Final recognition accuracy and strict insertion into a real external editor still require a spoken, focused-editor retest; no fabricated input was injected into another app.
- Final app and instrumentation APKs installed using **`adb -s 192.168.1.24:5555 install -r`**. An initial default debug certificate mismatch was resolved by using the existing Android debug keystore, without uninstalling or clearing app data.
- Final APK: `/data-win/openless-cache/agent/scratch/float-beta-fix-build/app/outputs/apk/debug/app-debug.apk`.
- Final APK SHA-256 (also verified against installed `base.apk`): `dc3411d067c707b571ed8152e85b34378f317ef4c1cafad36c8880f8cb8f7dd3`.
- No APK was copied to `/data/`; AOCI was not run; inherited `CARGO_TARGET_DIR` was not changed. This remains local-debug acceptance, not a production-readiness declaration.
