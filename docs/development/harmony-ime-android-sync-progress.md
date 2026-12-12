# Android IME → Harmony sync recovery checkpoint

Branch: `harmony-ime-alignment`; recovery started from clean `5bc2e7382`.
This is a **partial checkpoint**, not acceptance of all six requested items.

## Implemented in this checkpoint

- Opening a closed tools panel resets both selected page and indicator position to page 1. Existing explicit tab selection remains available after opening.
- Replace the expanded-menu phrase tile with native input-method selection. Keyboard, input-method and symbol entries retain distinct existing resource icons.
- Translation header removes source-language selection and exposes target selection plus explicit send; sending still requires a generated preview and uses the existing controller commit path.
- Remove the redundant editor shortcut strip from the clipboard history panel; native paste authorization, history actions and guarded full-content previews remain available.
- Render a readable clipboard suggestion capsule in the normal toolbar Row, between the brand and mode/dismiss controls. Flexible width and single-line ellipsis avoid absolute overlays. OTP content remains masked. Clicking uses the existing expiring editor-bound suggestion grant, clears the offer and delegates to the guarded clipboard writer. No new automatic clipboard reads were added.
- Add three source-contract regression tests and update the clipboard-panel contract to match removal of its redundant toolbar. Existing clipboard behavioral/security regressions remain intact.

## Remaining work (not claimed implemented)

- Full fixed-four-slot primary-toolbar parity (existing four-slot customization remains in the tools page).
- Compact style-pack dropdown and polish local-draft send/cancel/retype lifecycle.
- Next-word prediction in the non-experimental Rime path, and full single-location preedit audit.
- New-kernel / Rank32 / touch-correction / dynamic-hitbox settings connected to executable capabilities rather than inert toggles.
- Contact/calendar read-only external dictionaries with default-off gates, profile/permission fallback and revocation cleanup. Current contact implementation uses explicit picker-selected names; filesystem access is not equivalent to a permission-revocation check. Do not describe it as completed permission-backed integration.
- API-23 device acceptance. Native SDK compilation is not a device compatibility certification.

## Validation of this checkpoint

- `node --test --test-reporter=tap openless-all/app/scripts/harmony-*.test.mjs`: **334 passed, 0 failed**.
- `devecocli check lint openless-all/harmony/entry/src/main/ets`: **0 errors, 133 warnings**, 36 files; no rule suppression.
- Clean staged native `assembleHap --no-daemon`: **BUILD SUCCESSFUL**, 34 tasks executed. Reused existing staged Rust/Rime libraries; no Rust rebuild or `CARGO_TARGET_DIR` reassignment. Staging: `/data-win/openless-cache/agent/scratch/b1-1592462`.
- `verify-harmony-resource-ids.py`: **75 references match restool**. Existing pre-signing gate remains unchanged. No signing/install/device acceptance was performed in this checkpoint.
- `git diff --check`: passed.
- `PanelLayout.ets`, `KeyHoldGesture.ets`, `SymbolGesture.ets`, build/signing scripts and AttributeModifier implementations are untouched.
- No AOCI run and no remote push.

Logs: `/tmp/harmony-ime-resume-{tests,lint,assemble,resources}.log`.
