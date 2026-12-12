# Android IME: seven interaction and visual refinements (PR #1513)

## Behavior

1. **Floating geometry** — `ImeFlexShell` measures the complete keyboard hierarchy in its normal design space and applies width/height transforms to the root. Keys, main/secondary labels, icons, candidate strip, toolbar, padding and replacement panels share the same transform. Android's inverse view transform maps pointer coordinates back into that design space. Grip placement, drag limits, persisted dimensions and IME touchable insets use the rendered rectangle, not the unscaled layout rectangle. Returning to docked mode resets both transforms.
2. **Editable preedit extension** — raw pinyin appears in an upper-left rounded pill, outside the candidate slot. The unused upper-right area stays transparent. A tap positions the composition cursor rather than committing the text. Live composition uses its existing draft cursor. Legacy Rime keeps a raw-input cursor and atomically replays the edited spelling on its worker queue: the deployed schema ignores navigation keys, so the implementation deliberately does not depend on Home/Right bindings. Subsequent insertion and backspace edit at that position without editor writes. The displayed cursor tracks legacy edits as well.
3. **Typing toolbar** — the OpenLess logo is gone while pinyin/candidates are displayed and returns when idle. Candidate content starts at the left edge instead of retaining the old logo gutter.
4. **Enter** — Chinese composition commits the raw spelling and ends composition. An empty legacy composition still invokes the editor action. The live path commits candidate `0` without depending on asynchronously decoded candidate rows; English confirmation is unchanged.
5. **Chinese letter/Shift policy** — Chinese letters display uppercase while sending lowercase pinyin. Idle Shift is a case key, not a language action. While a spelling exists, that position becomes `xi'an` and inserts the ASCII apostrophe through the composition engine. The separate bottom language key remains on the letter page.
6. **Numbers** — the numeric page has no language key. Digits 1–9 form three right-hand columns, with 0 centered underneath. Symbols/controls occupy the left column; return to letters, backspace, space, symbol navigation and editor action remain available.
7. **Tool tiles** — 68dp × 84dp tiles replace the large full-height 82dp cards. Each tile has 10dp horizontal and 12dp vertical outer margins, 2dp elevation, and the existing shared surface/text/secondary palette in both themes.

## Regression coverage

- `ImeSevenPolishTest`: uppercase-vs-raw spelling, dynamic separator, numeric geometry and language neutrality, independent pill and tap offset, logo restoration, floating transform/pointer mapping/reset, compact tiles and spacing.
- Existing model, toolbar, resize and preedit tests updated where the old assertions explicitly contradicted the new requirements; rendered geometry/insets remain asserted.
- `ImeLiveSessionTest.rawPinyinEnterDoesNotRequireDecodedCandidateRows`: raw commit with a delayed decoder (requires the optional host JNI test library, like the other tests in this suite).
- Device `RimeEngineIntegrationTest`: queued raw Enter followed by empty editor action, middle-of-spelling insertion/deletion through the real Rime queue, apostrophe separation.
- Device `ImeKeyboardInputIntegrationTest.rawEnterCommitsSpellingBeforeDelayedDecoderCompletes`: real native actor + editor raw commit before a delayed decoder returns.
- Device `ImeResizeToolbarPolishInstrumentedTest`: actual transformed bounds during corner resize, native preedit tap positioning, and pinyin/numeric/tools render snapshots.

## Build and device verification

Uses the repository's explicit local-debug acceptance policy and existing native payload staging. No native Rust/C++ source changes are needed for these Kotlin UI refinements. This remains a local debug acceptance APK, not a production-distribution readiness claim.

Verification completed:

- Gradle `:app:test :app:assembleDebug :app:assembleDebugAndroidTest`: **BUILD SUCCESSFUL**. Unit tests: **996 total, 929 passed, 67 skipped, 0 failures/errors**. The skips require the optional `IME_LIVE_JNI_LIBRARY` host library; the new delayed-decoder raw-commit case was additionally executed against the real native actor on the device.
- Targeted device instrumentation: **8/8 passed**, including real Rime editing/raw Enter/apostrophe, live-actor raw Enter with a delayed decoder, four-corner rendered geometry, preedit click positioning, and replacement-panel checks.
- Both final app and instrumentation APKs installed successfully using streamed `adb -s 192.168.1.24:5555 install -r`. The first attempt used a different default debug key and was rejected; rebuilding with the existing `ANDROID_USER_HOME` debug key resolved it without uninstalling or clearing user data. OpenLess remains the selected IME.
- Final app APK SHA-256: `21173b6efe62fb2e860c068d067793772e465af993e485b41b035bdac68b0760`.

No manual APK copy to `/data/` is used. `CARGO_TARGET_DIR` is inherited unchanged, and AOCI is not run, as requested.
