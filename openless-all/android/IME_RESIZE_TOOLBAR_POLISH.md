# PR #1513 — floating resize, toolbar catalogue and opaque panels

## Changes

1. **Floating size** — `ImeFlexShell` now exposes a visible bottom resize rail with left/right corner grips. Dragging resizes the actual shared page host, rather than scaling a screenshot or leaving the keys at their previous height. The opposite edge and top remain anchored. Width is bounded to 240dp–viewport width, height to 220–520dp and available window space; smaller windows clamp safely. Width/height and position are saved independently of docked keyboard height, restored on recreation, and also adjustable/resettable on the position page. Every layout notifies the service to refresh floating IME insets and the touchable rectangle, including the resize rail.
2. **Toolbar editor** — reviewed `/data/Screenshot_20261208_174*.jpg`, particularly `174508`. Replaced the checkbox list with a pinned row of occupied circular/capsule slots and remove badges, a green completion button, explicit tap-to-sort controls, and a separately scrolling four-column icon catalogue inside a rounded card. Selected tools use mint accents; additions/removals/order persist immediately, the eight-tool limit is enforced, and selected-slot/catalogue scroll positions remain usable while editing. The editor replaces the ordinary header instead of duplicating it.
3. **Opaque replacement pages** — local scroll pages now live inside stationary, full-size opaque viewports, with fill-viewport and no overscroll. Replacement pages hide the underlying QWERTY grid and ink layer and suppress T9 drawing/accessibility without collapsing geometry. The body supplies an opaque fallback while replacement pages are open. Emoji, candidate expansion, tools, history and handwriting follow the same key-visibility policy. Clipboard/voice are already complete, opaque replacement service surfaces; settings subpages are standalone full-screen surfaces. Voice hold retains its original pointer stream rather than being cancelled by the new visibility policy.
4. **Raised blank area** — spacer and floating rail colors are resolved from the rendered page's actual bottom. Ordinary typing uses the keyboard gradient endpoint; floating typing, T9, tools, emoji, clipboard, stroke, voice and local pages use their opaque surface color. This updates on layout and panel/theme changes, so both themes remain seamless instead of merely substituting one fixed color for another.

## Regression coverage

- New `ImeResizeToolbarPolishTest`: both corner gestures and anchoring, persistence/recreation, extreme bounds/cancellation, rotation/small windows, docked isolation, catalogue/slot structure, add/remove/tap-sort/cap recovery, opaque page extents and scrolling in both themes, actual service child resizing/insets, and raised colors before/during/after replacement pages.
- New `ImeResizeToolbarPolishInstrumentedTest`: real Android gestures on the shared stroke host, actual child resizing and saved size, toolbar operations and full-page coverage in both themes, and dynamic raised-color matching. Uses an isolated preference namespace and synthetic views, not the user's editor or clipboard. Exports light/dark view-rendered PNGs for visual inspection.
- Updated existing toolbar tests to exercise cards/slots rather than removed checkboxes, and scroll restoration tests to address the scroll child inside its new stationary viewport.
- Legacy scaffolding carries both new source/test files; its contract test passes.

## Validation and artifacts

Final validation uses `:app:test`, `:app:compileReleaseKotlin`, `:app:assembleDebug` and `:app:assembleDebugAndroidTest`. The full configured JVM suite contains **957 tests (893 passed, 64 skipped), zero failures/errors**. Device validation runs the three new instrumentation regressions plus `ImeSurfaceHostInstrumentedTest` and `ImeDeviceCrashRegressionTest`: **15 tests**.

Logs, test reports, APKs and device-rendered images remain outside the checkout:

`/data-win/openless-cache/agent/scratch/ime-resize-toolbar-polish/`

The debug application is built with the existing local native stage and matching Android debug key. Native code was unchanged; this remains a local UI-acceptance debug build, not a production-distribution readiness claim. Both app and test APKs are installed directly from Gradle output using `adb -s 192.168.1.24:5555 install -r`; no APK is copied to `/data/`, no app uninstall/data reset is performed, `CARGO_TARGET_DIR` is inherited unchanged, and AOCI is not run.
