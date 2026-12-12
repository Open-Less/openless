# Android IME second repair batch — panel state and rendering

## Changes

- **P1-10:** renderer attachment replays the last published draft/candidate revision/status and studio snapshot without a new input/decoder event. This read-only replay also works while the writer is quarantined, retaining the actual error instead of replacing it with a ready hint. Snapshot publication/replay ordering is synchronized. A retired view cancels gestures without ending the model's tool ownership. Presentation rebuilds retain extension/handwriting visibility, position-editor controls/scroll and local-card bindings; persistent keyboard form/font preferences are reapplied. A same-target restart retains an actor only when its original connection lease and complete verified editor state still match; changed/uncertain targets keep the existing safe teardown.
- **P1-11:** shared headers route through the service. Tools requiring the typing surface first switch to it, then use its normal dispatcher; voice/clipboard/settings/system/script actions have direct routes. Numeric and symbol layers use the same routing as letters.
- **P1-12:** English suggestions bind connection, session epoch, exact word range and full extracted-document fingerprint. Selection/document/target drift invalidates the anchor. Candidate selection requires the exact current anchor and never guesses a shorter suffix or appends after a failed match. Original capitalization is preserved.
- **P1-13:** overlay panels and candidate-compatible extensions have separate visibility decisions. Translation/polish/handwriting retain selectable candidates; voice still blocks candidate actions, and true overlays still hide candidates. Clipboard-chip/voice repaint paths use the same visibility policy.
- **P2-01:** Pinyin replaces the nonfunctional Shift with an explicit ABC language switch; English retains real Shift/Caps Lock.
- **P2-02:** empty-side controls require their own DOWN, matching pointer/button and touch slop. Movement, multiple pointers, cancellation and lifecycle cancellation revoke activation. A key-origin UP can never become a side-button click.
- **P2-03:** `ime_traditional_output` is the single global IME script preference for actor, stroke and legacy Pinyin. Migration precedence is existing stroke override, then actor override, then application default; old per-engine keys are removed. Both toolbar and professional-settings controls write the canonical policy. Legacy Pinyin converts candidate labels and committed output consistently while retaining original decoder identities for selection/learning.
- **P2-04:** dimension changes preserve the position editor, stored slider values and scroll position across necessary rebuilds, including reset-to-default. No re-entry through a stale view is needed.

## Verification

Verified on 2026-12-09:

- Host JNI: `cargo build --locked --offline --manifest-path openless-all/android/rust/Cargo.toml -j 2` passed using the inherited `CARGO_TARGET_DIR` unchanged. Android native-backed tests loaded this newly built host library through `IME_LIVE_JNI_LIBRARY`.
- Android: `:app:testDebugUnitTest :app:assembleDebug :app:compileReleaseKotlin` passed. **117 suites / 932 tests, zero failures, errors or skips**. The existing complete JDK 21 was used; the final build used one Gradle worker and a 3 GiB heap rather than the insufficient default 1 GiB heap, without changing repository build defaults.
- `node scripts/cicd/cli.mjs check frontend` passed, including all **132 frontend/contract test files**. The legacy Android scaffolding copy list includes both new Kotlin helpers.
- Added regressions cover snapshot/studio/error replay with the real native actor, exact editor restart leases, actual service/header routing, numeric/symbol routes, candidate-extension coexistence, renderer retirement, real dimension rebuild/scroll restoration, canonical script migration, English anchor rejection/capitalization, and real panel empty-side gesture ownership. Existing assertions were updated where they encoded the removed per-engine script setting or fake Pinyin Shift.
- Direct `adb -s 192.168.1.24:5555 install -r <built APK>` returned `Success` using streamed installation. Package readback confirmed `lastUpdateTime=2026-12-09 13:17:33` and `versionName=2.0.4-Beta.1-local-debug-acceptance`. Existing application data was retained; no uninstall or input-method switching was performed.

Packaging uses the existing explicit local-debug-acceptance native stage; this is not a distribution-readiness or manual host-matrix acceptance claim.

No AOCI invocation, no `CARGO_TARGET_DIR` override and no APK copied into `/data/`.
