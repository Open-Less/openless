# PR #1513 merge and IME fixes — local acceptance

## Merge and compatibility

- Merged `origin/refactor/android-ime-ui-rewrite` at `9374bc177`; local merge commit: `ecc6e8808` (two parents). Existing native Views/settings and independent Android Rust host remain in place; deleted legacy Tauri JNI files were not restored.
- Fixed the 29 post-merge failures: Android-dependent tests now run with Robolectric, and Compose navigation understands the current shared dock's section entries and order instead of assuming the retired dock contract. Views remains the default host.

## Requested fixes

- Prediction candidates use a close cross with the accessibility label `关闭联想`; its action clears only auxiliary candidates via the existing clear-draft path. Ordinary candidate expansion is unchanged.
- Explicit translation tools use the configured provider rather than the restricted experimental offline phrase fallback. The source can be sent before a preview exists; the session generates then submits once. Translation submission checks the editor revision, reapplies composing preview when asynchronous decoder capture has cleared it, uses `commitText`, and publishes cleared source/candidate/studio state. External editor changes still reject submission.
- Polish send is exercised through the real Rust actor/provider-claim/write-grant path with a deterministic provider fixture, asserting one provider invocation and one result commit. Editing invalidates old work.
- Raised private Rime decoding and per-query assembly from 16 to 128, merged recall to 256 plus literal fallback. The bounded reranker still processes only its original hot-path budget; remaining decoder recall follows it and stays pageable. Contact completion no longer discards the decoder tail. Undo snapshots accept the same bounded expanded candidate set, preserving undo after selecting a low-ranked candidate.

## Final verification

- Built current Host JNI and Android arm64 Rust host with the inherited `CARGO_TARGET_DIR` unchanged.
- `./gradlew :app:testDebugUnitTest`, with `IME_LIVE_JNI_LIBRARY` pointing at the newly compiled Host JNI: **1428 tests, 176 suites, 0 failures, 0 errors, 0 skipped**. Includes actual native actor tests for polish send, translation generate/send, 100-candidate pagination, and low-ranked selection/undo; UI tests cover prediction dismissal, translation send availability and tool provider configuration.
- `./gradlew :app:assembleDebug` passed with the explicit local-debug acceptance policy and final staged native library. APK ZIP verified; packaged Rust host bytes match the final stripped build. This remains a non-distribution-ready local debug build, not a production release.
- Existing debug certificate SHA-256: `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`.
- APK: `/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk` (117738417 bytes).
- APK SHA-256: `f9e959043ecac76920fe89999f2d607fa9bf97f82a6e2d532a06d18bd024e1c9`.
- Direct streamed `adb -s 192.168.1.24:5555 install -r <above APK>` returned **Success**; MainActivity launch succeeded. No uninstall/data reset, no APK copy to `/data/`, no git push.

Provider responses in the automated end-to-end actor tests are deterministic fixtures. Installation/startup success does not claim a manual live cloud-provider or spoken-audio acceptance test.

Logs (local, not committed): `/tmp/pr1513-unit.log`, `/tmp/pr1513-assemble.log`, `/tmp/pr1513-host.log`, `/tmp/pr1513-rust.log`.

## Batch 3 — 大小与位置 sheet must not resize the IME window

- Root cause: `ImeFlexShell` derived its docked headroom from the presence of the `ime-position-editor` child (`dp(320)` while the sheet existed, `overhang + 104` otherwise), so entering 大小与位置 grew the IME window by ~164dp and closing it shrank the window again. The key body was bottom-anchored in both states, so what the user saw was the window/app inset jumping — the keyboard "jumping up out of the bottom" on open and "flashing down from the top" on close.
- Fix: the docked footprint now always reserves the whole adjustment range (`MAX_KEYBOARD_HEIGHT_DP - MIN_KEYBOARD_HEIGHT_DP`, i.e. 200dp) above the key body, regardless of whether the sheet exists. The reserve is exactly the room the scaled preview needs at the smallest height, and the tool extension (`translation`/`polish`) is subtracted from it, so opening an extension still keeps one window height (Batch 2 invariant). Entering, dragging inside and leaving the sheet therefore reuse a single window height and body rectangle — it switches in place without any vertical jump.
- Regression tests: `ImePositionEditorFootprintTest` (new, Robolectric `w400dp-h900dp`) asserts that (a) open → close returns an identical `(window height, shell height, key body rect)`, and (b) a full-range height drag only changes `scaleY`, keeps the window footprint, and stays inside the reserved headroom. Both tests fail against the previous headroom formula.
- `./gradlew :app:testDebugUnitTest --offline`: 214 suites, **1831 tests, 0 failures, 0 errors**, 97 skipped.
