# Android Core and native IME integration

## Source provenance

The Core and `openless-ime-engine` source trees are reconciled against backend commit `5768441e997c72ed760625b4c8b8a4825feaee7d`. Android's Compose interface, IME service, settings, writer ownership and editor admission remain on the Android branch.

The Android branch's one-shot IME translation target and public bundled Zipformer model identifier remain available. The canonical backend already contains the Zipformer catalog implementation.

Existing Android host contracts additionally require the Core changes from these original commits.

- `cee8145006f7528f5948c575901eb072b38915ab` supplies recoverable GitHub device authorization with encrypted host storage and recovery tests.
- `56bc45c8a9f7e74e20f0467fc244ae40ff099123` supplies independent count-based mobile history retention and explicit encrypted-sync startup recovery.
- `55c42c6f65d892cf1eaaee26f9c98bef0daf11b5` supplies clipboard style selection for IME polish. Reconciliation preserves the canonical speech cancellation and streaming controls.
- `103d6b7a2d9f42f81a0ce6c31b75ca428e97ee9e` supplies vocabulary note editing. Reconciliation preserves canonical SQLite transactions and duplicate checks.
- `a2707f7eb72aa30f2211b116b5330a68b4d28630` supplies explicit remote model listing.

Shared host filesystem installation stamps follow the canonical contract. Platform profile source paths retain the Android checkout's existing platform layout.

## Production route

The live actor reports `rank.native_pinyin_ready` for its own loaded resources. The flag is false without a nonempty, validated OLX1 pinyin pack. Resource loading happens during actor creation. A malformed optional native pack disables native pinyin for that actor while leaving the established Rime route available.

The Android session requests capabilities with its actor handle. Ordinary full-pinyin drafts use `query_native_candidates` when native pinyin is ready. English, nine-key, alternate schemes, literal drafts and the local extension editor retain their existing routes. A native query that rejects or produces no usable candidate falls back to the existing decoder.

Native queries carry the current scope and candidate revision. Candidate selection continues through the existing claim, editor verification, write receipt and acknowledgement flow. No additional editor writer is introduced.

Packaged optional OLX files are staged into the existing app-private `ime-native-assets-v1` directory alongside the native lexicons. This integration adds no OLX resource or language model. A normal installation without valid native packs therefore continues using Rime candidates. Backend availability alone does not establish that device input used NativeImeEngine.

## Verification coverage

The canonical Rust actor roundtrip test covers native OLX candidate publication and stale-revision rejection. Android JNI-backed session tests cover valid native resource routing and commit-once behavior, plus invalid-resource fallback. These session tests require a host JNI library through `IME_LIVE_JNI_LIBRARY` and otherwise skip under the existing test harness.

Device interaction testing is reserved for the user. Installation must retain app data through `adb install -r`.
