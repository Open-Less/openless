# IME dictation / idle toolbar device regression (#1513)

## Actual failure evidence

Device: `192.168.1.24:5555`. The first action was `adb ... logcat -d`, saved locally as `/tmp/android-native-main-ui-logcat.txt` (not committed: full device logs can contain private data).

- 13:36:34.415 and 13:37:14.220: `OpenLessCapture source=IME stage=terminal reason=CaptureFinishFailed`, requests 1 and 2.
- Both requests reached promoted/bound/finish; Android AudioRecord successfully entered recording. This was not a microphone-permission/start denial.
- Read-only inspection of the corresponding retained WAVs found **0 / 320 samples at 16 kHz (0 / 20 ms)**. Matching history entries report `transcribeFailed`, `sherpa-onnx-local`, `zipformer-bilingual-zh-en-streaming`, `insertStatus=notRequested`.
- A temporary debug-only probe reproduced the underlying error at 13:48:11.265: `未收到有效音频，请检查麦克风输入设备后重试`. The probe was removed; raw exception/provider messages are **not** logged by the final build.
- Core's buffered-transcription guard rejects <100 ms of canonical PCM before ASR finalization. It previously conflated short/microphone-warm-up captures with all-zero audio. Kotlin then collapsed both into `CaptureFinishFailed` and the IME replaced every non-cancellation error with “听写失败，请重试”. No Omni request or editor insertion caused these two failures.

## Fixes

1. Distinguish `RecordingTooShort` / `NoAudio` / `NoSpeech` end-to-end. Preserve actual short-audio validation instead of inventing recognized text, recording after the user releases, switching providers silently, or removing the audio guard. Show concise localized IME errors. Keep a value-free logcat diagnostic containing stage, `InvalidArgument`, category and PCM byte count; never provider response bodies, audio, credentials or dictated text.
2. Candidate-slot occupancy depends only on actual candidates/preedit/clipboard suggestion, never status/ready/error hint text. The idle toolbar returns through submit, clipboard updates and accessibility/panel refreshes. Recovery feedback stays outside the candidate slot.
3. Remove idle candidate placeholders, transaction-ready/next-word captions, duplicate recording gesture/processing instructions, idle “tap to speak”, and idle swipe-mode guidance. Keep actionable controls/accessibility descriptions, short error feedback, recording state and the active mode indicator.
4. Render the logo in a square with 22% rounded corners and a rounded rectangular background. For adaptive icons draw the original layers within that clip, bypassing OEM launcher masks. Preserve equal dimensions and the expanded-panel chevron.

## Automated verification

- Android JVM/Robolectric full suite: **935 tests, 0 failures, 0 errors**; `:app:compileDebugKotlin` passes.
- Android native Rust host full library suite: **175 passed**.
- Core dictation-engine regression suite: **64 passed**, including empty/20 ms/sub-100 ms, >=100 ms all-zero PCM, quiet nonzero PCM and cancellation paths.
- Added toolbar idle/status/error/clipboard/preedit transitions, rounded-square drawing, concise bilingual error/privacy checks, and precise short-recording errors surviving an earlier failed Core frame.

## Build/install constraints

Use the inherited `CARGO_TARGET_DIR` unchanged. Build real arm64 Rust/Rime/Sherpa libraries and a standard-debug-signed APK with `build-native-debug-acceptance.sh`; keep native distribution-readiness false. Set `OPENLESS_DEBUG_APK_OUTPUT` under `/data-win/openless-cache/agent/scratch/`, not `/data/`. Install directly using `adb -s 192.168.1.24:5555 install -r <apk>` with the existing debug certificate (`ANDROID_USER_HOME=/data-win/openless-cache/android-user`). No uninstall, app-data reset or provider/settings rewrite.

## Device/build outcome

- Final debug APK: `/data-win/openless-cache/agent/scratch/OpenLess-ime-dictation-toolbar-debug.apk` (93,130,627 bytes).
- SHA-256: `dfcfae24073d84da549852e467f106b522de72cdbb32f7857eee7fb0c21d8ff0`.
- Fresh inherited-target arm64 release build, real Rime JNI/precompiled data, Sherpa/ONNX packaging, APK signature and 16 KB ZIP alignment checks passed.
- Direct `adb -s 192.168.1.24:5555 install -r <apk>` returned **Success**; no uninstall/reset or APK copy to `/data/`.
- During diagnosis, an ordinary held recording completed at 13:47:53.256 (`stage=completed output=notRequested`); a short hold reproduced the exact audio-validation failure at 13:48:11.265. This was on the diagnostic APK, not a claim of final-build recognition verification.
- The device automatically locked while the final build ran. Final installation succeeded, but final keyboard screenshots/recording re-verification require the owner to unlock the fingerprint/face lock screen. Requested unlock; do not bypass device authentication or misreport final screenshots as verified.

