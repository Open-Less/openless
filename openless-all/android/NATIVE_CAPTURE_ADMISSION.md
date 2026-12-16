# Android Native Capture Admission Contract

Normative Android OS boundary for the standalone native Android host (`openless-all/android/app/` + `openless-all/android/rust/`). State-machine and host invariants are enforced in-tree by `android/rust/src/capture_lease/tests.rs`, `capture_host/tests.rs`, `tests/capture_reservation.rs`, `audio.rs`, and `android/app/src/test/.../capture/*Test.kt`.

## Android OS Rules (Non-Code External Constraints)

1. `RECORD_AUDIO` permission, being the current IME, or showing a floating overlay does **not** by itself prove microphone FGS eligibility; an enqueued `Intent` is not a promotion receipt.
2. Eligibility requires either a visible, resumed Main Activity or an actual `ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE` promotion receipt (`specialUse` services and JNI readiness never satisfy it).
3. Capture readiness must live in a process-local one-shot admission registry — never persisted in `SharedPreferences` (enforced by `openless-all/app/scripts/repo-docs-and-boundaries-contract.test.mjs`).
4. Never synthesize fake PCM/waveform data when capture cannot start; keep microphone FGS/lease alive until actual `AudioRecord.release` confirms teardown (unconfirmed release permanently quarantines capture for the process lifetime).

## Current Gate Status

- `supports_in_app_dictation` is enabled in the native host (`android/rust/src/lib.rs`); `readyForDistribution` and `supports_overlay` remain `false` until real Android hardware/OEM validation completes.
- References: [Android foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types), [Android sharing audio input](https://developer.android.com/media/platform/sharing-audio-input).
