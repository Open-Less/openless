# PR #1513 — item B: first-class keyboards and hold/slide language picker

## Changes

- Ordinary local keyboard decoding no longer depends on `ime_actor_enabled`. The 4×2 picker and the language-key gesture use the same service route for full Pinyin, T9 Pinyin, handwriting, Wubi86, 小鹤 double Pinyin, stroke and English. Scheme/T9 flags are reset on selection; handwriting is a persisted keyboard, not a temporary tool requiring another settings visit.
- Selecting a keyboard does **not** turn on the experimental master, learning, calibration or cloud features. Session configuration keeps the old opt-in boundary for experimental extras. Password/private/unverifiable editor safeguards and unknown-write quarantine remain in force; unsupported editor admission still gives an honest fallback, not a false selected-state claim.
- Switching revokes and discards the unconfirmed old draft without committing it, detaches old decoder publications and drains already-claimed writes through the shared writer barrier before admitting the next owner. Repeated selections during drain coalesce to the latest choice; editor/lifecycle teardown invalidates queued layout intent. Stroke/legacy composition state is reset through the existing mode-switch route. Short language taps also remember the previous Chinese keyboard.
- Added one compact 4×2 hold/slide selector with the seven implemented keyboard choices (not the unimplemented fourteen-key card). Hold 中/EN, slide up/across to highlight, release to switch. Release at the original key, in the blank cell or outside the hot region does nothing. Cancellation, second pointers, detach, hide, resizing and renderer/mode teardown revoke the gesture. Full keyboards, T9, handwriting and stroke share this controller and their panel cancellation mechanisms.
- T9 has a language key; the handwriting keyboard has language, clear, backstroke/backspace and space controls. The existing fourteen-key picker fallback is unchanged; implementing fourteen-key is not part of B.

## Validation — 2026-12-09

Using the inherited `CARGO_TARGET_DIR` unchanged:

```sh
cargo build --locked --offline --manifest-path openless-all/android/rust/Cargo.toml -j 2
cargo test --locked --offline --manifest-path openless-all/android/rust/Cargo.toml -j 2
```

Host build succeeded; Android Rust host tests: **175 unit + 3 integration passed**, no failures or ignored tests.

From the repository root, with the full cached JDK 21, Android SDK and existing debug signing identity:

```sh
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
IME_LIVE_JNI_LIBRARY="$CARGO_TARGET_DIR/debug/libopenless_lib.so" \
openless-all/android/gradlew -p openless-all/android \
  :app:test :app:compileReleaseKotlin :app:compileDebugAndroidTestKotlin \
  :app:assembleDebug :app:assembleDebugAndroidTest \
  --no-daemon --max-workers=1 --no-parallel \
  '-Dorg.gradle.jvmargs=-Xmx3g -Dfile.encoding=UTF-8' \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.Ghdp3dMt/stage \
  -PopenlessAbis=arm64-v8a
```

**BUILD SUCCESSFUL**. All available Android JVM unit tests: **990 passed, 0 failures/errors, 0 skipped**, including native JNI-backed tests. Debug/release Kotlin and instrumentation sources compile; debug application and test APKs assemble. `git diff --check` passes.

Added/extended tests cover config transitions without experimental consent, dormant-extras isolation, pending-selection coalescing, real native candidate/commit/retire cycles, late decoder rejection, all seven hold/slide routes from full/T9 keyboards, short taps, outside/no-slide cancellation, second pointers, hide/detach/mode cancellation and stroke gesture routing.

### Real-device input and installation

Direct installation, without an intermediate APK copy:

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

The debug instrumentation APK was also installed directly with `adb install -r`. Ran:

```sh
adb -s 192.168.1.24:5555 shell am instrument -w -r \
  -e class com.openless.app.ImeKeyboardInputIntegrationTest \
  com.openless.app.test/androidx.test.runner.AndroidJUnitRunner
# OK (1 test)
```

This test exercises **12 repeated mode transitions** across all six Chinese keyboards plus English, with real bundled Rime decoding, the native actor, an actual EditableInputConnection and exact committed-text assertions. It covers full Pinyin `nihao`, ambiguous T9 `64426` with `ni` syllable filtering and candidate paging, Wubi `wqiy`, 小鹤 `nihc`, handwriting horizontal stroke, stroke `h` and English `hello`. Each actor transition deliberately leaves a draft and verifies that retirement does not insert it or leak it into the next owner. The first device-test attempt incorrectly assumed `你好` must occupy T9's first page; the final test explicitly exercises the available filter/page selection instead of depending on candidate ranking.

Application APK SHA-256: `01b27e8e76121a38f001d4d3f6bfa8dd469614e3e6853b693542503dda61f4e9`.
Debug certificate SHA-256: `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`.

Logs: `/data-win/openless-cache/agent/scratch/ime-item-b/{final,rust-tests,device-input,install}.log`.

No AOCI operation, `CARGO_TARGET_DIR` override, uninstall/data reset, or APK copy into `/data/` was performed. The unchanged native acceptance stage was reused for this Kotlin-only change; this is a local debug acceptance APK with `readyForDistribution=false`, not a production-distribution readiness claim. Device automation verifies engine/editor integration; an exhaustive manual system-IME walkthrough is not claimed.
