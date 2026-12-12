# PR #1513 — item A: compact floating resize and docked adjustment

## Implementation

- Removed the entire floating bottom resize rail (including its 28dp height and touchable extension). Four 24dp corner hit targets now overlay the actual keyboard rectangle. Dragging any corner changes the real key layout while anchoring the opposite corner; viewport/minimum/maximum limits still apply. Width, height, horizontal position and lift are saved independently from docked settings. Every layout refreshes the service's IME insets; its touchable region is exactly the content rectangle.
- `键盘大小与位置` always enters normal full-width docked mode and contains **no floating settings**. Based on `/data/Screenshot_20261208_174600_com.chrome.beta.jpg`, it dims the actual keyboard (including toolbar), overlays top/bottom drag markers, and centers reset/cancel/confirm actions. Top drag changes height (220–420dp); bottom drag moves the docked keyboard vertically using bottom raise (0–120dp). The current height/raise are shown live. No scrolling settings list or mock keyboard replaces the real preview.
- Each MOVE updates preferences and relayouts the existing shell rather than rebuilding the renderer/losing the pointer stream. Reset affects only docked height/raise; cancel restores the opening values (including originally absent preferences); confirm retains the previewed settings. Floating geometry is untouched. Docked bottom raise no longer introduces an internal spacer in floating mode.

## Regression coverage

- All four floating corners, opposite-corner anchoring, actual content dimensions, persisted recreation, boundary clamps, cancellation, rotation and absence of the old rail/extra touchable area.
- Floating service resize/insets consistency.
- Docked overlay live MOVE notifications, clamp/reset/confirm/cancel behavior, absent-key restoration, untouched floating preferences, normal-form entry, real-key visibility/accessibility suppression, and full-keyboard overlay geometry.
- Actual service preview changes key height without replacing the panel; floating mode excludes the docked raise spacer.
- Updated older navigation/presentation tests from slider expectations to overlay expectations. Other replacement pages retain their opaque viewport tests.

## Validation result

- `:app:test`: 981 tests, 917 passed, 64 skipped, zero failures/errors (125 suites).
- `:app:compileDebugAndroidTestKotlin` and `:app:assembleDebug`: successful. Reused the existing arm64 native stage for this Kotlin-only change, with the repository's explicit local-debug-acceptance gate; this is not a distribution-ready backend build.
- Direct `adb -s 192.168.1.24:5555 install -r <Gradle output APK>`: **Success**, without uninstalling or clearing app data. The first attempt exposed a different default debug key; rebuilding with the existing `/data-win/openless-cache/android-user` debug identity matched the installed certificate and allowed the in-place update.
- Device spot-check: actual dimmed keyboard overlay displayed; top drag updated the visible height from 300 to 339, bottom drag updated raise from 0 to 26 and visibly lifted the keyboard. Floating mode displayed four in-content corner marks with no bottom rail.
- No AOCI workflow was run, `CARGO_TARGET_DIR` was not changed, and no APK was copied to `/data/`.

The prior rail/slider description in `IME_RESIZE_TOOLBAR_POLISH.md` is superseded by this item A implementation. Toolbar customization and other PR tasks are unchanged.
