# PR #1513 — framework navigation, continuous candidates and independent numeric grid

## Changes

- Keep the standard `InputMethodService` window and docked framework insets. `ImeSurfaceHost` no longer pads a second navigation/mandatory-gesture strip; only the explicit `keyboard_raise_dp` preference lifts docked keys. Floating mode retains its precise `TOUCHABLE_INSETS_REGION`, without subtracting a guessed OEM strip. No edge-to-edge override, navigation hiding or keyboard-wide gesture exclusion is introduced.
- `ImeNavigationBar` sets the window navigation color/divider to the rendered keyboard bottom color, with light/dark icons through both legacy flags and the API 30 appearance controller. Disable contrast scrims, preserve unrelated system flags, and resynchronize on window show, surface rebuild and bottom-surface layout changes.
- Horizontal candidates and the expanded grid request another batch within 120 dp of their respective scroll ends, retaining existing items and scroll position. Underfilled viewports also request more. There are no candidate page-navigation rows. UI requests are coalesced; actor page tickets use atomic admission and validate session lifetime, focus, input epoch, candidate revision and returned page before appending/deduplicating candidate IDs. A new session/revision resets scroll positions; the normal candidate path clears the live pagination callback.
- Keep the original categorized symbol UI, symbol shortcuts and symbol-input channel exclusive to `SYMBOLS`. `NUMBERS` remains the independent 1–9/0 numeric grid with its own literal-key route and ABC return. Numeric tools open that grid directly, symbol entry opens symbols, and the symbol page's 123 key switches back to numbers without replacing either layout.

## Regression coverage

`ImeNavigationPagingUpgradeTest` covers both scroll axes, prefetch before the exact end, repeated notifications, append/scroll preservation, exhaustion, composition reset, absence of page buttons, independent numeric/symbol entry and layouts, navigation colors/icons on API 29/30, framework-owned docked insets and explicit-only keyboard raise. The existing symbol-return regression uses the independent numeric ABC key.

`ImeLiveSessionTest` exercises the real host JNI controller: append preserves IDs and the previous batch, repeated calls are single-use, candidate selection still commits the correct word, and expired callbacks cannot populate a new composition or retired session. Device integration pagination now uses the same automatic batch-loader API instead of looking for page buttons.

## Reproduction

From the repository root, build the host JNI test library with the **inherited**, unchanged `CARGO_TARGET_DIR`:

```sh
cargo build --manifest-path openless-all/android/rust/Cargo.toml --lib
```

From `openless-all/android`, using the installed JDK/Android SDK:

```sh
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
IME_LIVE_JNI_LIBRARY="$CARGO_TARGET_DIR/debug/libopenless_lib.so" \
./gradlew :app:test :app:compileReleaseKotlin :app:compileDebugAndroidTestKotlin \
  :app:assembleDebug :app:assembleDebugAndroidTest \
  -PopenlessAbis=arm64-v8a \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG \
  --no-daemon --no-parallel --max-workers=1 -Dorg.gradle.jvmargs=-Xmx3g
```

The unchanged arm64 native payload is reused for this Kotlin/UI-only device build. It remains an explicitly gated **local-debug-acceptance** package, not a production-distribution readiness claim. AOCI is not run; no APK is copied to `/data/`.

## Final results (2026-12-09)

- Host JNI build succeeded with the inherited target directory. Android full JVM suite: **1018 tests passed, 0 failures/errors, 0 skips**, including all 62 real-JNI session tests and the 5 navigation/paging UI cases. Hidden candidate surfaces do not initiate pagination.
- The complete Gradle command above succeeded (`BUILD SUCCESSFUL in 3m 3s`): Debug/Release Kotlin compilation, Android-test Kotlin compilation, Debug APK and Android-test APK assembly. Final log: `/tmp/1513-nav-paging-verified.log`.
- APK: `/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`.
- APK SHA-256: `10d27500208447a9f39c6590dea9e8cfd17577f3dc14686a59c01885c5e6d056`. `apksigner verify` succeeded; existing Android Debug certificate SHA-256: `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`.
- Direct `adb -s 192.168.1.24:5555 install -r <above APK>` returned **Performing Streamed Install / Success** on LYA-AL00 / Android 10. Package readback: versionCode `244`, versionName `2.0.4-Beta.1-local-debug-acceptance`, lastUpdateTime `2026-12-09 23:49:26`. No uninstall, app-data reset, APK push/copy to `/data/`, or default-input-method change was performed. This records successful installation, not an additional manual gesture/visual acceptance run.
