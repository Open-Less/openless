# Android PR #1513 — Pass 2: motion, Dock and visual polish

Scope: Android UI and regression tests only. No Core/Rust/backend changes. AOCI was not run; the inherited `CARGO_TARGET_DIR` was not overwritten.

## Changes

- Dock menus become inert as soon as closing begins. Each mounted menu has a one-shot action gate, including programmatic repeated clicks; opening/closing animation ownership is cleaned up on replacement/detach.
- Translation rows cancel the previous animator on DOWN and horizontal takeover, continue from the visible offset, and keep the delete circle mounted until the closing foreground animation finishes. A tap interrupting a close resumes closing rather than leaving a partial reveal stuck.
- IME panel motion binds the real content panel and Header identities before speech-draft/raise wrappers are added. Header position and wrapper child ordinals no longer decide animation targets. Header, speech preview and raise spacer remain anchored.
- Native sheets share an idempotent exit path for dismiss, cancel, outside touch, Back and owner disposal. Content remains attached but disabled until exit completes; native cancellation/dismissal notifications occur once. Vocabulary menu ownership transfers before its selected action can open another sheet.
- Edge Back rolls cancelled gestures smoothly to zero, completes committed slides before popping, and ignores input during settling. Explicit lifecycle reset cancels pending callbacks.
- Route and style-content changes retain disappearing views in native transition overlays. Vocabulary retains old rows through debouncing/async replacement (including failed reads), disables stale rows, and only swaps on a successful current-scope reply. Prompt/example text transitions coalesce read-back rebinds and cancel stale end actions.
- Status/navigation bars are transparent, with divider and API 29+ enforced contrast scrims disabled. Both icon appearances follow the effective app theme. Day/night resources agree with runtime settings.
- Dark canvas is always `#000000`; accent-tinted sky gradients remain light-only.
- The audio DSP label is now `去混响` / `Dereverberation` / `残響除去`; the existing comb-filter DSP semantics and backend settings are unchanged.

## Verification

Regression coverage includes duplicate Dock actions, interrupted language-row animations, explicit/nested Header identity with speech-draft wrappers, sheet exit retention and cancel/Back/outside/dispose paths, deferred edge-pop, text retarget/cancel, stale vocabulary row retention, pure-black canvases, and bar/icon theme changes on API 29–34.

Final serial verification: `:app:test :app:compileDebugAndroidTestKotlin :app:assembleDebug` succeeded. JUnit XML totals: **875 tests, 817 passed, 58 skipped, 0 failures/errors** (including API 29–34 theme/bar checks). APK signature verification and 16-KiB zip alignment checks passed.

`adb -s 192.168.1.24:5555 install -r` returned **Success** on the Android 10 device; existing app data was retained. MainActivity was confirmed resumed with no AndroidRuntime errors in the sampled log. This is an installation/startup smoke check, not a claim of full on-device visual acceptance across every Android version.

Artifacts: `/data-win/openless-cache/agent/scratch/android-pass2/final/app/outputs/apk/debug/app-debug.apk`; build log: `/data-win/openless-cache/agent/scratch/android-pass2/final.log`.
APK SHA-256: `59065c0645d35d0b603f011018d6ae7f2cba110ae517dde1c114e44da9096923`.

The debug APK uses the repository's explicit local-debug-acceptance mode and the unchanged, previously staged arm64 native libraries/assets. This remains a debug-key local acceptance build, **not a production-readiness claim**.
