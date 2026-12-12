# PR #1513 — shared shell and letter touch acceptance

## Implementation

- Letter gestures use the dominant displacement axis, independently of the letter cursor setting: horizontal movement drives cursor steps; upward movement selects the secondary character. The axis is re-evaluated during movement, not permanently locked by the first crossing.
- Normal letter taps retain the touch-down key and its spatial sample. Moving across a neighbouring key boundary no longer changes the submitted letter. Explicit glide mode retains its path handling.
- Letter holds display a multi-cell bubble containing the secondary character, lower/uppercase and available accented variants. Horizontal movement changes the highlighted cell; release commits one choice; cancellation clears the bubble without committing.
- Symbol and number layers cover/collapse the candidate strip and restore header shortcuts. Incoming candidate updates cannot re-expose the strip until the letter layer returns.
- `ImeFlexShell` wraps the raised keyboard host for **every** service page, not just `ImeTypingPanel`. It owns floating width, horizontal placement, distance above the bottom, viewport clamping and single-hand presentation/controls. The former dedicated floating handle and secondary experimental drag implementation are removed.
- Floating dragging starts on the existing toolbar, preserves stationary toolbar clicks, cancels the child's interaction when taking over, and saves position. Service insets reserve no editor height and expose only the shell's actual content rectangle as touchable. Stroke-page floating/single-hand toolbar actions do not change the input mode.
- The legacy scaffolding copier includes both new Kotlin source files.

## Validation

Final source state:

- `:app:test`: **949 tests, zero failures** (the project's configured full JVM unit-test task).
- `:app:compileReleaseKotlin`, `:app:assembleDebug`, `:app:assembleDebugAndroidTest`: passed; Debug, Release and instrumentation Kotlin sources compile.
- `node scripts/cicd/cli.mjs check frontend`: passed, including Frontend & Contracts.
- Device `192.168.1.24:5555`: **15 instrumentation tests passed** across `ImeSurfaceHostInstrumentedTest`, `ImeDeviceCrashRegressionTest` and three Rime candidate/acknowledgement regressions. Includes actual stroke-panel toolbar dragging, leaving the bottom edge and restoring saved placement.
- Both debug application and instrumentation APKs installed successfully via direct `adb -s 192.168.1.24:5555 install -r <build-output.apk>`. No uninstall or data reset.

New JVM coverage in `ImeFlexAndTouchTest` exercises axis selection/change, touch-down key lock, upward symbols versus horizontal cursor, hold/slide/highlight/commit/cancel, candidate-to-symbol/number transitions, floating toolbar dragging/persistence, service touchable-region insets, actual stroke-panel shell layout, shared single-hand controls and stroke toolbar mode preservation.

Builds used a single worker and a 3 GiB Gradle heap after the default 1 GiB heap ran out of memory. Debug packaging uses the existing local native stage and matching shared Android debug keystore (`ANDROID_USER_HOME`), without changing native readiness. This remains a **local UI-acceptance debug APK, not a production distribution build**.

Logs, reports and APKs remain outside the checkout under `/data-win/openless-cache/agent/scratch/ime-flexshell-upgrade/`. No APK was copied to `/data/`; `CARGO_TARGET_DIR` was inherited unchanged; AOCI was not run.
