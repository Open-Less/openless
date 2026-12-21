# Android Native Rust Host (`openless-android-host`)

Standalone native Android host bridging Kotlin (`openless-all/android/app/`) directly to `openless-core` with zero Tauri/Wry dependency. Distribution remains gated (`readyForDistribution: false`) pending real-device validation.

## Contracts Enforced by Code & Tests

- **Binary distribution gate**: `openless_android_host_metadata()` emits `OPENLESS_ANDROID_HOST_META_V1` JSON; `openless-all/android/app/build.gradle.kts` rejects packaging unless `readyForDistribution == true` and forbids bundled HTML/JS payloads.
- **Command surface**: `dispatch()` arms are locked to `SUPPORTED` + `INTERNAL_CAPTURE_COMMANDS` (`capture_finish`, `capture_cloud`, `capture_previous_style`) by `tests::dispatch_commands_match_declared_command_tables` in `src/lib.rs`. Preference writes stay restricted to `/themeMode`, `/historyRetentionDays`, and `/recordAudioForDebug` with CAS `expectedRevision` under `preferences_command_gate`.
- **Events**: Emitted to `com.openless.app.mainui.core.NativeCoreEvents.onCoreEvent(String, String)` (including `capture:event`, `backend:bootstrap`, and legacy overlay callbacks).
- **Credential vault**: `src/credentials/disk.rs` + `src/credentials/tests.rs` enforce v2 AAD (`openless-android-credentials\02\0com.openless.app\0credentials.v1`), `SyncWriteGate` lock ordering, durable atomic pending-write recovery, and zero `read_credential` / SIWC exposure.
- **Submodule boundaries**: see [`src/asr/README.md`](src/asr/README.md), [`src/audio/README.md`](src/audio/README.md), [`src/capture_lease/README.md`](src/capture_lease/README.md), and [`src/insertion/README.md`](src/insertion/README.md).

## Remaining Unported / Device-Verification Boundaries

- `supports_in_app_dictation = true`, `supports_overlay = false`, `readyForDistribution = false` (`src/lib.rs`).
- Strict captured text insertion (`src/insertion/`) and native overlay control are implemented and unit-tested, but remain device-untested; Shizuku/clipboard fallbacks, archive retention pruning, named audio device selection, playback mute guard, far-end AEC, and Voice Edit remain unported.
- Run host Rust unit tests with: `cargo test --locked` in `openless-all/android/rust/`.
