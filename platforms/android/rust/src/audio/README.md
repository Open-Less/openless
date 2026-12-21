# Android Native Audio Capture (`src/audio/`)

Native `AudioRecord` / Core `AudioProcessor` capture adapter wired into `capture_host.rs` (`ObservedRecorder`). All lifecycle, `StartReceipt` mutual exclusion, 256-entry ledger caps, 48 kHz -> 16 kHz resampling, 5s/3s PCM deadlines, 32-frame bounded queue, and canonical WAV archive contracts are tested in-tree (`src/audio.rs` and `src/audio/archive.rs`).

- **Compile-time visibility boundary**: `NativeRecorder::rejected_before_attempt` is `pub(crate)` so only crate-internal `ObservedRecorder` can inspect pre-attempt ledger-full errors.
- **Unported boundaries**: archive retention pruning, named device selection, playback mute guard, and far-end AEC return `Unsupported`; physical Android device validation remains pending.
- References: [AudioRecord](https://developer.android.com/reference/android/media/AudioRecord), [Sharing audio input](https://developer.android.com/media/platform/sharing-audio-input).
