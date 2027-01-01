# Ticket 01 · Base reuse audit

Evidence is limited to public declarations on `refactor/l0-clean-slate` and patch
documentation and the root patch table at `8bc4fc47`. These are adoption decisions.
Importers still need to verify source digests, license notices and native behavior.

## Shared synchronization

| Source on the clean reference | Verdict | Evidence and follow-up |
|---|---|---|
| `crates/sync-protocol/src/{lib,block,identity,membership,tip,vault}.rs` | Direct reuse · 07 | Epsilon+ wire format, three scopes, explicit tombstones, recovery identities, membership and rollback faults. Preserve the protocol. |
| `crates/sync-client/src/{lib,ports,engine/mod}.rs` | Direct reuse · 07 | `SyncEngine<D,L>`, conditional directory writes, transactional LocalLedger, official auth and WebDAV. Preserve one writer per binding and strong validators. |
| Embedded client integration | Rewrite from scratch · 07 | Bridge the engine to injected credentials, SyncData and SyncJournal. Keep generation checks, frozen cut, atomic settlement and the engine's merge semantics. |
| Storage, host, UI and marketplace glue | Rewrite from scratch · 02–13 | Preserve the official upgrade path, marketplace wire behavior and desktop interactions. No inherited dispatch or storage architecture. |

## Pinned third-party sources

Versions and local tree SHA-256 prefixes come from `vendor/sources.lock.json`.
`vendor/README.md` documents retained imports. The root `[patch.crates-io]` at
lines 102–109 lists GPUI, xattr, Foundry and Sherpa. CPAL is documented in the lock
and patch notes. Its historical dependency wiring was outside this audit.

| Import | Verdict | Reason and verification |
|---|---|---|
| GPUI 0.2.2 · `a64e53acddf7750f` | Direct reuse of essential changes · 09 | `vendor/gpui/OPENLESS.md` records overlay focus and input regions, native closure, text remeasurement and renderer changes. Verify capsule, CJK, scale and interrupted transitions. Exclude unneeded benchmark exports. |
| CPAL 0.18.2 · `fac42335a104e518` | Direct reuse of essential changes · 12 | `vendor/cpal/OPENLESS_PATCH.md` covers passive PipeWire monitoring, PulseAudio input loss, WASAPI endpoint, COM ownership and packet lifetime. Retest disconnection and teardown. |
| Foundry Local SDK 1.2.1 · `75b8680eda0c278d` | Direct reuse if required · 03/12 | Preserve WinML ABI compatibility. Check the target selection and ZIP reader changes against the deployed runtime. |
| Sherpa ONNX Sys 1.13.8 · `869f776df3154102` | Direct reuse when the target needs the pin | The recorded rationale is Android ABI compatibility. Verify the package reader and runtime before activation. |
| xattr compatibility shim | Reject automatic carryover | Baseline patch comment describes Linux ENOATTR. Require a reproduced dependency incompatibility before retaining a shim. |
| Raw LaunchAgents and auto-launch | Reject | Native startup registration owns the installed application identity. |
| DSH Events subset | Defer to assembly · 13 | Confirm actual plugin use and license coverage. |
| Rime Stroke | Defer to Phase 2 | Android and HarmonyOS keyboard asset with a separate notice. |
| Icons, locales, prompts and packaging assets | Defer to assembly · 13 | Verify provenance and place platform resources with their platform. Asset contents were outside the Gate audit. |
| Legacy tests and CI | Reject | Fresh interface tests and later release verification follow the rebuild specification. |

Ticket 01 activates no patch and imports no third-party source.
