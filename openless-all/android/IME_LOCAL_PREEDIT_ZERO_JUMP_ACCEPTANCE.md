# Android IME local preedit / zero-jump acceptance

## Scope

Only IME implementation, IME regression tests, and this IME acceptance record changed. No non-IME application page was modified. No AOCI commands or git push were run. The caller's CARGO_TARGET_DIR was preserved.

## Fixes

- Removed pinyin host composing-span writes and their cleanup bookkeeping. Unconfirmed spelling remains in Rime and the keyboard capsule; candidate selection, Space and Enter deliver confirmed output through commitText.
- Discarding spelling, finishing the input view, restarting input and changing targets invalidate queued decoder work and clear candidate presentation without mutating host text or selection.
- Clear/delete gestures distinguish pending decoder work from committed host text, including before the first decoder publication.
- The flex shell always reserves its transparent top slot independently of capsule visibility. The capsule uses INVISIBLE when empty. Docked insets are anchored to the keyboard body; floating editor insets remain non-resizing. Only the visible capsule rectangle joins the touchable region above the keyboard body.
- Geometry regression covers Normal, Left, Right and Floating through empty → first letter → empty. It compares body top/bottom, content/visible insets, slot top and host/shell heights, and compares the entire admitted top-band Region against the exact capsule rectangle (or the empty Region).

## Verification

Used the existing complete portable JDK 21 after the system Java 21 installation proved to lack javac. The original debug signing key is /data-win/openless-cache/android-user/debug.keystore; its certificate matches the previously installed APK.

Both commands completed with BUILD SUCCESSFUL from openless-all/android:

```sh
./gradlew :app:testDebugUnitTest --offline --max-workers=2 \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG \
  -PopenlessNativeStage=/tmp/openless-ime-regression.DCAKmtut/stage \
  -PopenlessBuildRoot=/tmp/openless-ime-regression.DCAKmtut/gradle
./gradlew :app:assembleDebug --offline --max-workers=2 \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG \
  -PopenlessNativeStage=/tmp/openless-ime-regression.DCAKmtut/stage \
  -PopenlessBuildRoot=/tmp/openless-ime-regression.DCAKmtut/gradle
```

JUnit XML aggregate: 155 suites, 1260 tests, 1187 passed, 73 skipped, 0 failures, 0 errors. ImeSevenFixesRegressionTest (6 tests) and ImeLegacyEditingRegressionTest (23 tests), including the new regressions, have no skipped tests.

Native Android host was built from this checkout with the unchanged caller CARGO_TARGET_DIR. Existing staged Rime/resources and native dependencies were reused. This remains the repository's explicitly acknowledged local debug acceptance build, not a production distribution.

## Direct device installation

APK: `/tmp/openless-ime-regression.DCAKmtut/gradle/app/outputs/apk/debug/app-debug.apk`

APK SHA-256: `06cbaa824a64920d1933a6edc1debf3d63873bfd8c96c6e69252e1ba3953c116`

Signing certificate SHA-256: `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`

```sh
adb -s 192.168.1.24:5555 install -r /tmp/openless-ime-regression.DCAKmtut/gradle/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

No APK was copied to /data/. No uninstall or data reset was performed. Device package verification reports versionCode 244 and lastUpdateTime 2026-12-12 17:46:51. Interactive human typing verification after installation is not claimed by this record.
