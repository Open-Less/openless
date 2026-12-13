# Core IME: on-device online fusion

`openless-core` exposes an opt-in path alongside the existing rankers:

1. Once per local `LearningStore`, call `enable_fusion(path)` with a file in the device-private profile directory (outside sync/export roots, with a single writer). The parent directory must exist. A missing file starts at default weights; the first effective learning step creates it.
2. Call `LearningStore::rank_fused` for the current `ImeTransaction`. `LiveContext` accepts candidate-ID keyed tap affinities (already computed from keyboard geometry), a host-classified app scene with optional package metadata, and a cursor window. Publish in ranked order, keeping the raw escape separate and preserving commit identities. Set the transaction field to `Password` for actual password editors. Password scene hints also suppress feedback on fused candidate taps.
3. On pointer-down for a candidate, call `FusedRanking::press` with the rendered revision. Keep the returned lock through pointer-up. Space/Enter should still use `preferred_press`. Consume the transaction's learning sample only after `Applied`, with the existing `LearningStore::record` path. Other commit outcomes do not train.
4. On verified rollback, call `undo_last` (or `undo(event_id)` when the caller tracks that exact learning event). `pause_fusion` disables new micro-updates without changing current weights or disabling rollback.

The feature order is native (full-consumption Rime rank when available), decayed personal bigram, dictionary/contact evidence, negative rejection, tap proximity, app scene, before-cursor fit, and after-cursor fit. Cursor fit uses bounded windows and the optional local compact LM, with a duplicate-separator penalty available without the model. Literal protection precedes scoring. The app package ID is metadata, not a model key.

The sole new persistent payload is **32 bytes**: eight bounded little-endian `f32` weights. No app ID, cursor text, candidate text, taps, or updates enter this file or the learning snapshot. Undo history is session-local; reloading the file restores weights, not old editor undo receipts. Existing platform clients remain on their current ranking path until they opt in.
