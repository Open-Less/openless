# Harmony IME frontend alignment

Branch: `harmony-ime-alignment`. Design inputs: `w2-04-frontend-rendering.md` and `w2-05-frontend-touch-ux.md`.

## Implementation

- Rime UI rows carry the original session, editor generation, presentation lease, revision and absolute native token. DOWN captures that handle; selection checks ownership both before admission and inside the serial engine queue. Equal labels retain distinct local tokens. A provider reusing a revision cannot silently retarget an old token.
- Same-composition exposure leases append late/cloud suggestions instead of inserting them ahead of exposed slots. Actor rows retain original object ownership; missing/changed rows become inert slots until new input/page exposure. Click and long-press menus capture DOWN identity; cancelled menus cannot act later.
- Capacity-one microtask mailboxes batch presentation only, never input, host writes or acknowledgements. Rime handle mapping happens after coalescing; unchanged candidate arrays/actor rows are not republished. This is batch coalescing, not a claimed VSync implementation.
- Shared cancellation covers multi-touch, Cancel, panel switches, geometry/context changes, blur and hide/detach. Hidden leases cannot revive on show. Delete Cancel stops preview/repeat without finalizing deletion. Space cursor drag anchors when recognized and accumulates fractional vp before consuming steps; native ArkUI scrolling retains its fractional offsets without JS integer conversion. Semantic tap feedback is deduplicated per gesture; no new vibrator permission, unsolicited vibration or BASIC-mode bypass was introduced.
- `ImeTheme.ets` resolves semantic colors through existing native base/dark resources. Existing conditional panel builders remain lazy; the heavyweight handwriting Canvas context is now created only when its panel/overlay is used. Cancellation releases handwriting caches/context and pending symbol caches; hidden sessions drop non-core cloud/presentation caches without discarding core composition.
- The pre-signing resource-ID verifier is retained and extended to include the new IME theme. No color resources or numeric IDs were added manually.

## Validation

- `node --test openless-all/app/scripts/harmony-*.test.mjs`: **283 passed, 0 failed**. New executable production-policy/Panel tests cover exposure order, duplicate labels, late handles, queue cancellation, menu cancellation, accessible actions, fractional reversals, feedback deduplication and delete Cancel. Existing extraction harnesses load the real new policy module, not substitute implementations.
- `devecocli check lint entry/src/main/ets`: **0 errors, 134 warnings** (37 files). Warnings are not suppressed.
- Clean staged native ArkTS `assembleHap --no-daemon`: **BUILD SUCCESSFUL**. Reused the prepared Rust/Rime artifacts; no Rust rebuild or `CARGO_TARGET_DIR` assignment. Disposable `entry/build`, `build` and `.hvigor` were cleared before compilation.
- `verify-harmony-resource-ids.py`: **75 references match restool**, including IME theme; tests also reject missing/stale IME theme artifacts.
- IPC audit `--check` and `git diff --check`: passed.

This validates Node behavior, lint, native ArkTS compilation and unsigned HAP packaging. No signing, installation, API-23 device run or frame-time measurements were performed. Linux CLI compatibility scanning does not support this host; newly used interfaces are existing API-23-compatible ArkUI/IME APIs. Minimum compatibility remains `6.1.0(23)`.

`PanelLayout.ets`, `KeyHoldGesture.ets` and `SymbolGesture.ets` are unchanged. No `AttributeModifier.animation()` changes, AOCI runs or remote pushes.
