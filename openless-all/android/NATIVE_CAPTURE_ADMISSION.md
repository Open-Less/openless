# Android native capture admission

The native host and its Kotlin capture bridge own the admission state machine. Rust and Kotlin tests cover lifecycle, the process-local admission registry, teardown quarantine, and manifest isolation. The executable contract is `node openless-all/app/scripts/repo-docs-and-boundaries-contract.test.mjs` plus the Android host tests.

Android OS evidence is external to Rust. A microphone permission, IME status, overlay, queued intent, or JNI readiness does not prove microphone foreground-service promotion. Admission requires a visible resumed activity or an actual microphone-service promotion receipt. Unconfirmed `AudioRecord.release` quarantines capture until process restart.

`supports_in_app_dictation` is enabled. `supports_overlay` and `readyForDistribution` remain disabled pending physical-device and OEM validation. See the [Android foreground-service](https://developer.android.com/develop/background-work/services/fgs/service-types) and [shared audio input](https://developer.android.com/media/platform/sharing-audio-input) references.
