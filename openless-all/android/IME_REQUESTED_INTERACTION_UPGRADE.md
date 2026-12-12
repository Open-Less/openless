# Android IME interaction upgrade acceptance

## Scope and behavior

Only IME implementation, IME tests and this acceptance record changed; no main-app page changed.

- Numeric pad retains its dedicated five-column geometry: four equal operators over the upper three digit rows, right deletion/@/period rail, and flush Symbols / Space / 0 / Return / Enter footer. Added exact geometry coverage and updated legacy expectations.
- Held speech uses the existing session-owned NORMAL / CANCEL / TRANSLATE / POLISH release pipeline. The target overlay is shown only after leaving the normal area; selected target and release hint stay synchronized. Region changes emit one light selection tick, not warning/lock feedback. Highlights are static (no motion), and the existing user haptic policy remains authoritative. The visible cancel action shares the same terminal boundary. Added actual toolbar-pointer lifecycle tests and native bridge flag/cancellation coverage, including release before microphone promotion.
- Letter-row space weight reduced from 3.7 to 3.3. The typing header has four bounded tool slots, no horizontal scroller and no hide button; the separate brand/tools entry remains.
- Candidates have a leading inset, symmetric text padding and persistent soft rounded backgrounds with a stronger pressed state.
- Docked content/visible insets exclude the transparent pinyin overhang, while the visible pill remains touchable. Floating behavior and final safe-domain touch clipping are preserved.
- Pinyin editing hides the header, expands across the available row, uses 17sp instead of compact 13sp text, and tightens text padding to 3dp per side. The initial cursor hit is resolved before changing font size, preserving tap accuracy. Clearing composition restores the normal header.

## Validation

- `./gradlew :app:testDebugUnitTest`: **1182 total, 1114 passed, 68 existing skips, 0 failures/errors**.
- `./gradlew :app:assembleDebug`: **BUILD SUCCESSFUL**.
- Debug instrumentation APK built and streamed directly to `192.168.1.24:5555`.
- Device instrumentation: **OK (3 tests)** — pinyin/numeric rendering, fixed-toolbar customization and replacement surfaces in both themes, and bundled Rime Chinese decoding. UI tests use isolated preferences and do not alter the selected system IME.
- `git diff --check`: clean.
- Live cloud ASR/translation/polishing provider calls were not exercised; release routing and Core finish flags are covered by tests.

## Packaging and installation

Existing JDK 21 / SDK environment; inherited `CARGO_TARGET_DIR` unchanged. Build commands use:

```sh
export JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2
export ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk
export ANDROID_USER_HOME=/data-win/openless-cache/android-user
./gradlew :app:testDebugUnitTest
./gradlew :app:assembleDebug :app:assembleDebugAndroidTest \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
adb -s 192.168.1.24:5555 install -r /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
```

Final application install: **Success**. No APK copied to `/data/`, no uninstall or app-data reset, no signing configuration edited. An initial default-home debug signature was rejected; the final rebuild uses the original Android-user debug keystore.

- Debug certificate SHA-256: `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`.
- APK SHA-256: `bf070c2905d61c8b617d9a5fa57e6f8eac6841d7a17c3d0aaefcb344c3a1e4e0`.
- Native host SHA-256: `f12df20a9cd6c3739be56f206523893cf78129642da1f56d89c3f0251462a8b2`, unchanged from the preceding debug APK. No Rust rebuild.

The repository's existing native host remains `repository-bootstrap`, `readyForDistribution=false`. This is a local UI-acceptance debug package, not a production distribution build. No readiness guard was bypassed or weakened. Local commit only; no push.
