# Harmony IME frontend alignment

Branch: `harmony-ime-alignment`. Design inputs: `w2-04-frontend-rendering.md` and `w2-05-frontend-touch-ux.md`.

## Implementation

- Rime UI rows carry the original session, editor generation, presentation lease, revision and absolute native token. DOWN captures that handle; selection checks ownership both before admission and inside the serial engine queue. Equal labels retain distinct local tokens. A provider reusing a revision cannot silently retarget an old token.
- Same-composition exposure leases append late/cloud suggestions instead of inserting them ahead of exposed slots. Actor rows retain original object ownership; missing/changed rows become inert slots until new input/page exposure. Click and long-press menus capture DOWN identity; cancelled menus cannot act later.
- Capacity-one mailboxes batch presentation only, never input, host writes or acknowledgements. The mounted panel supplies native `UIContext.postFrameCallback` / `FrameCallback` (API 12, supported by API 23); an unattached session uses a microtask fallback. Rime exposure reconciliation/handle mapping and actor exposure reconciliation happen after coalescing. Cancellation generations fence old frame callbacks, including after reattachment, and detach drops the retained UIContext closure.
- Shared cancellation covers multi-touch, Cancel, panel switches, geometry/context changes, blur and hide/detach. Hidden leases cannot revive on show. Delete Cancel stops preview/repeat without finalizing deletion. Space cursor drag anchors when recognized and accumulates fractional vp before consuming steps; native ArkUI scrolling retains its fractional offsets without JS integer conversion. Semantic tap feedback is deduplicated per gesture; no new vibrator permission, unsolicited vibration or BASIC-mode bypass was introduced.
- `ImeTheme.ets` resolves semantic colors through existing native base/dark resources. Existing conditional panel builders remain lazy; the heavyweight handwriting Canvas context is now created only when its panel/overlay is used. Cancellation releases handwriting caches/context and pending symbol caches; hidden sessions drop non-core cloud/presentation caches without discarding core composition.
- The pre-signing resource-ID verifier is retained and extended to include the new IME theme. No color resources or numeric IDs were added manually.

## Validation

- `node --test openless-all/app/scripts/harmony-*.test.mjs`: **289 passed, 0 failed**. New executable production-policy/Panel tests cover exposure order, duplicate labels, late handles, queue cancellation, menu cancellation, accessible actions, fractional reversals, feedback deduplication and delete Cancel. Existing extraction harnesses load the real new policy module, not substitute implementations.
- `devecocli check lint entry/src/main/ets`: **0 errors, 134 warnings** (37 files). Warnings are not suppressed.
- Clean staged native ArkTS `assembleHap --no-daemon`: **BUILD SUCCESSFUL**. Reused the prepared Rust/Rime artifacts; no Rust rebuild or `CARGO_TARGET_DIR` assignment. Disposable `entry/build`, `build` and `.hvigor` were cleared before compilation.
- `verify-harmony-resource-ids.py`: **75 references match restool**, including IME theme; tests also reject missing/stale IME theme artifacts.
- IPC audit `--check` and `git diff --check`: passed.

This validates Node behavior, lint, native ArkTS compilation and unsigned HAP packaging. No signing, installation, API-23 device run or frame-time measurements were performed. Linux CLI compatibility scanning does not support this host; newly used interfaces are existing API-23-compatible ArkUI/IME APIs. Minimum compatibility remains `6.1.0(23)`.

`PanelLayout.ets`, `KeyHoldGesture.ets` and `SymbolGesture.ets` are unchanged. No `AttributeModifier.animation()` changes, AOCI runs or remote pushes.

## Deep re-review closure

- **P0 — unleased destructive gestures:** the old actor delete adapter could finalize a drag range or clear the entire field on UP without a captured, verifiable host edit lease. API 23's current host adapter cannot prove a semantic range/CAS lease. These implicit destructive gestures are therefore disabled, not falsely labelled protected: movement beyond the allowed budget is consumed until a new DOWN, never converted into tap/clear/range-delete. This also stops subsequent repeats after movement, rejects missing pointer owners and handles Cancel/multi-touch in either keyboard mode. Ordinary backspace remains available; already completed repeats are not undone.
- **P0 — explicit candidate identity:** ordinary candidate click callbacks and actor long-press menus now require a captured DOWN identity. Move/UP from a different or missing pointer cannot inherit ownership. Explicit native accessibility actions continue to carry their own current handle and do not require a physical DOWN; session/native queue validation is retained.
- **P1 — pre-frame work:** replaced attached-panel microtask-only batching with native frame scheduling, moving exposure reconciliation ahead of mapping/binding into the mailbox consumer. Old actor click authority is revoked immediately when newer state arrives, even while its presentation waits for a frame. Only the latest payload is materialized, not each superseded callback.
- **P1 — memory pressure:** `InputMethodExtensionAbility.onMemoryLevel` (inherited Ability callback, API 9) now trims non-core cloud work and triggers shared touch/handwriting/context/symbol-cache release. Current exposure order, valid local handles, the bounded pending actor snapshot and decoder/editor transactions are preserved; memory pressure does not silently reorder candidates or detach input.
- Added executable tests for frame-boundary batching/cancellation generations, destructive gesture suppression, repeat interruption, pointer loss, explicit candidate identity and memory-release state preservation. Final validation rerun: **289 Node tests passed; lint 0 errors / 134 warnings; clean native `assembleHap` BUILD SUCCESSFUL (34 tasks executed); 75 resource references match restool**. Native build reused prepared Rust/Rime outputs and did not assign `CARGO_TARGET_DIR`. HAP remains unsigned; no device/performance claim is made.
