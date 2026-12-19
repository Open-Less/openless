# Android native Rust host (`openless-android-host`)

The host bridges Kotlin directly to `openless-core` without Tauri or Wry. Source contracts and Rust/Kotlin tests own command tables, preference CAS, event names, credential storage, capture admission, and manifest isolation.

## Device boundaries

- `supports_in_app_dictation = true`, `supports_overlay = false`, `readyForDistribution = false` (`src/lib.rs`).
- Strict captured text insertion, native overlay control, capture admission, and local ASR are implemented and unit-tested, but remain device-untested. Shizuku/clipboard fallbacks, archive retention pruning, named audio device selection, playback mute guard, far-end AEC, and Voice Edit remain unported.
- Capture admission trusts Kotlin/JNI OS evidence and permanently quarantines the process after an unconfirmed `AudioRecord.release`.
- Run host Rust unit tests with `cargo test --locked` in `openless-all/android/rust/`.
