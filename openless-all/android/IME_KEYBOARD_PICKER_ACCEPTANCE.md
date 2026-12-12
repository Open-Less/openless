# PR #1513 — simplified tools and eight-tile keyboard picker

## Changes

- Removed `voice` from the expanded OpenLess tools menu. Deleted the standalone `ImeVoicePanel` page and its builder; old saved `voice` mode migrates to the typing keyboard, and mode navigation no longer offers that page. Retained the reusable microphone button/gesture primitive, header voice capsule, hold-to-speak, recording overlay, cancellation and voice-error feedback. Capsule taps start/finish dictation in place instead of navigating to another page.
- Replaced the mixed keyboard/settings list with exactly eight square cards in a 4-column, 2-row grid, with light/dark selected border, tint, bold label and accessible selected description. Labels: 拼音九键、拼音二十六键、拼音十四键、手写、五笔键盘、双拼键盘、英文二十六键、笔画键盘. System IME/settings/navigation are not additional cards.
- Picker actions configure the existing local actor: nine-key uses T9, Wubi uses `wubi86`, double Pinyin uses `flypy` (小鹤), handwriting opens the existing ink panel. Incompatible T9/scheme flags are reset when switching. Explicit advanced-mode selection enables the actor but does not enable learning, calibration or cloud options. Unsupported editor/native-owner admission gives a visible fallback message rather than falsely highlighting an unavailable mode. Fourteen-key is not implemented: its card explicitly announces fallback to usable full Pinyin/26 keys, which remains the highlighted actual mode.
- Removed traditional-input tools, toolbar customization/shortcut availability (including old persisted toolbar order), live session quick action and stroke keyboard script key. Stroke's former script-key position is now a comma. Conversion internals/preferences are retained for compatibility, not removed as an engine feature.

## Validation (2026-12-09)

From `openless-all/android`, with the existing JDK 21/SDK/cache locations and `ANDROID_USER_HOME=/data-win/openless-cache/android-user`:

```sh
./gradlew :app:test :app:compileDebugAndroidTestKotlin :app:compileReleaseKotlin :app:assembleDebug \
  --no-daemon --max-workers=1 --no-parallel \
  '-Dorg.gradle.jvmargs=-Xmx3g -Dfile.encoding=UTF-8' \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.Ghdp3dMt/stage \
  -PopenlessAbis=arm64-v8a
```

- **BUILD SUCCESSFUL**. All available Android JVM unit tests: **963 discovered, 899 passed, 64 skipped, 0 failures/errors**. This project's `:app:test` currently exposes the debug unit-test suite, not a separate release unit-test task. Release Kotlin and debug instrumentation-test sources also compile.
- Added picker rendering/geometry (320/480/1080 widths, both palettes), eight-route dispatch, selection/accessibility, config switching/malformed preferences, legacy toolbar filtering, old voice-page migration, service fallback and recording-capsule regression tests. Updated old menu/system-IME navigation assertions. Existing hold/release/cancel voice tests still pass.
- Extra `:app:lintDebug` was run and is **not clean**: 21 existing errors, 388 warnings, 2 hints, including `RemoteMicrophoneActivity` MissingPermission, existing IME API-level requirements, Activity back-navigation, TV manifest, Fragment dependency, and untranslated resources. No lint suppressions/baseline were added. These unrelated issues were not changed by this task.
- Reused the existing native acceptance stage (real Rime including Wubi data, Sherpa/ONNX and native host); no Rust sources changed and no new Rust rebuild is claimed. The APK remains a local debug acceptance package with incomplete production native readiness, not a release/distribution artifact.
- The first installation used a different default debug keystore and was rejected without modifying device app data. Rebuilding with the established Android-user debug keystore resolved it; final certificate SHA-256 is `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`.
- Final install command, directly from build output:

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

Final APK SHA-256: `73f1a75c8ea134f9610289df6ec74ac147f6bbdd861f038451398127540900a9`.
No uninstall/reset, APK copy into `/data/`, `CARGO_TARGET_DIR` override, or AOCI operation was performed. Installation is verified; a full manual on-device input/ASR walkthrough is not claimed.
