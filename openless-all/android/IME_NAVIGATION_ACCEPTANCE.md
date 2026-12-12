# PR #1513 — size entry, square brand and emoji navigation

## Root causes and fixes

- Size/position editing remained implemented but was buried inside the keyboard-choice list. Add a first-screen `键盘大小与位置` tools tile routed through the existing shared tool dispatcher to the existing editor. Height, bottom raise and floating X/Y retain persistence, dimension refresh and reset behavior.
- The rounded-square header implementation preferred the legacy `openless_wordmark.png` bitmap for non-adaptive launcher icons. That asset is a nearly white horizontal wordmark, not the square OpenLess mark; it appeared blank on the device. Use a dedicated, tightly cropped square brand PNG derived from the existing launcher foreground, independent of OEM icon loading/masks and the old bitmap. Preserve rounded-square clipping and the expanded-state chevron. Pixel tests require both the dark ring and blue dash in light/dark themes.
- Emoji explicitly passed `showBack=false`. Also, the full-width symbol shortcut row could cover the shared header arrow when opening a subpanel from symbols. Enable the emoji return button and hide symbol shortcuts while subpanels are open, including async symbol repaints. Restore shortcuts on close. Both emoji return and header collapse return to the keyboard.

## Validation

- Added `ImeNavigationAcceptanceTest`: direct tile routing; all four slider persistence/change callbacks; reset; emoji return via both routes with candidates and symbol layer; visible hide control; actual brand pixel rendering in both themes even when passed the old white bitmap.
- Updated the existing tools inventory regression test.
- `:app:testDebugUnitTest :app:compileDebugKotlin :app:assembleDebug`: successful.
- `:app:test :app:compileReleaseKotlin`: successful. The configured full unit suite reports 938 tests, 0 failures/errors, 64 skipped.
- Debug packaging reused the existing native stage at `/data-win/openless-cache/agent/scratch/android-debug-acceptance.Ghdp3dMt/stage` with the project's explicit local-debug acceptance flag. This is a local acceptance APK, not a production-distribution readiness claim.
- APK: `/data-win/openless-cache/agent/scratch/android-ime-3fixes-gradle/app/outputs/apk/debug/app-debug.apk`.
- Matched the installed certificate using `/data-win/openless-cache/android-user/debug.keystore`, then directly ran `adb -s 192.168.1.24:5555 install -r <APK>`: **Success**, preserving installed app data. No APK was copied to `/data/`.
- Device screenshots verified the square brand, first-screen size tile, functioning height update, emoji bottom return and top-left chevron, and return to the typing keyboard.
- AOCI was not run; `CARGO_TARGET_DIR` was not overridden.
