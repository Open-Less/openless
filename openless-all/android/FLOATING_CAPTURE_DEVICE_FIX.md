# Floating capture device regression (PR #1513)

Device: `192.168.1.24:5555`; Android package `com.openless.app`.

## Evidence and cause

The initial unfiltered `adb logcat -d` was retained locally (not committed: it contains unrelated applications' private data). It includes historical December 8 microphone-FGS deadline crashes, but December 9 recording attempts successfully promoted their microphone notification and opened AudioRecord. The existing service already acknowledges foreground launches before consulting admission.

A diagnostic build reproduced the actual stop failure at December 9 09:23:57:

```
java.lang.IllegalStateException: strict captured accessibility insertion unavailable
    at com.openless.app.mainui.core.NativeRuntime.replyValue(NativeRuntime.kt:145)
```

There was no usable frozen accessibility editor target. The native insertion adapter deferred its failed capture until stop and returned Unsupported, losing the normal output path even after the model produced text (device history had `insertFailed`). A coarse failed Core frame also retired the producer before the command callback could classify the actual error. The generic overlay toast obscured both facts.

## Behavior

- A missing target is frozen as a final-only clipboard destination, not a failed insertion adapter. Recognition completes, the exact final text is copied, Core persists `copiedFallback`, and the overlay tells the user to paste.
- A captured editor is still strict: changed/rejected/unknown outcomes never write elsewhere, recapture focus, retry a write, or fall back to clipboard.
- Clipboard cancellation, empty/oversized text and duplicate completion cannot produce a second effect. API 33+ marks the clip sensitive.
- Failed frames do not consume an in-flight finish reply. Diagnostic categories and phase logs are allowlisted; no text, provider response bodies or credentials are logged.
- Cancellation is not displayed as a failure. Notification Stop may complete its exact overlay session; IME retains explicit commit requirements.

## Validation

- Android `:app:test` / `:app:testDebugUnitTest`: 894 tests, zero failures, including clipboard output/privacy, failure-frame ordering, notification completion and cancellation.
- Rust host `cargo test --locked --offline`: 175 unit tests + 3 integration tests passed; missing-target, copy failure, cancellation and strict-target no-fallback cases included.
- arm64 release JNI compiled from final sources and verified byte-for-byte against the packaged library; native Kotlin/Java and debug APK compilation passed.
- Debug APK installed with **`adb -s 192.168.1.24:5555 install -r`**, matching the device's existing debug signing certificate. No uninstall, data reset or APK delivery copy to `/data/`.
- Final installed APK, device 09:46:35–51: `promoted -> bound -> finish -> completed output=copiedFallback`. SQLite session `004fa69a-dcb5-4fd5-8310-a1cf4f89934d` has null error code, `copiedFallback`, 13,780 ms recorded audio and 16 final-text characters. The microphone foreground service exited after stop. An earlier short capture also completed. This verifies result output, not general recognition accuracy.
- Final APK SHA-256: `d3d31db75718f1e2d885e08b708966b49e88b70707fa459ade26ac1e1e5e094a`. `:app:compileDebugAndroidTestKotlin` also passed.
- A preceding model attempt still returned `polishFailed`; provider/network/empty-speech failures are not represented as successful transcription. The fix does not promise external provider availability.

The APK remains explicitly local-debug acceptance (`readyForDistribution=false`), not a production-readiness declaration. AOCI was not run and the inherited `CARGO_TARGET_DIR` was not changed.
