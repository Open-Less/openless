# Android native provider ports

`asr::build(credentials, spawner, data_dir, models_base_dir)` constructs ports only. It does not initialize an audio device, read a vault, download a model, contact a provider, or start dictation. The recorder is injected separately through `AsrPorts::dictation_engine(real_recorder)`; that factory preserves conventional local/cloud ASR + cloud polishing and Shared Omni routing with the same recorder and task executor.

## Host integration (not performed by this module)

- Add `pub mod asr` in the host crate.
- Supply the real Android CredentialStore and process-owned TaskSpawner.
- Connect `model_store` through `BackendDependencies.services.configure_model_store`, `default_models_root` through the matching Core service configuration, and `local_asr_runtime` to `BackendDependencies.local_asr_runtime`.
- Connect transcription and auxiliary_polisher through `configure_auxiliary_runtime`, and the same transcription engine to ProviderService's native transcription port.
- Connect CredentialStore's local readiness/status projection to the SAME ModelStore. Do not set capability flags merely because a router was constructed.
- The injected recorder must enforce the host's real session-bound capture admission. This module confers no microphone/FGS permission.
- Keep host distribution metadata/capability flags fail-closed until the complete host is wired and verified.

Default models remain `<data_dir>/models`; a custom parent remains `<base>/OpenLess/models`. The Core ModelStore owns catalog, pinned file verification, downloads, licenses, old-layout lookup/migration, and relocation. No independent catalog or network downloader is introduced here. The host must retain Core's migration/configuration startup, not replace it with empty directories.

## Native implementation

`sherpa.rs`, `sherpa_runtime.rs`, `sherpa_provider.rs`, and `blocking_decode.rs` were extracted from the same repository's `app/src-tauri/src/asr/local` modules, keeping the existing native algorithms. The only host adaptations are Core AudioConsumer/TranscriptOutput, Core PCM duration helpers, metadata-only diagnostic logging, explicit native target cfg, and removal of non-native fake successful loads/empty decode. This is not a Tauri shim.

Native inference uses `cfg(all(target_os = "android", target_arch = "aarch64"))`, sherpa-onnx 1.13.8 shared libraries. Build/link with:

```
SHERPA_ONNX_LIB_DIR=/data-win/openless-cache/android-target/sherpa-onnx-prebuilt/jniLibs/arm64-v8a
```

Package the matching official `libsherpa-onnx-c-api.so` and `libonnxruntime.so`; setting a link directory is not packaging. No other team's compact staging is used.

Offline SenseVoice/Paraformer/Whisper/Qwen and streaming Zipformer use the existing pinned model layouts. Qwen's 30-second chunks, recognizer serialization, timed-out worker ownership, streaming token replacement/offsets, endpoints, EOF tail context, and provider cancellation are preserved. The separate `finish_segment` helper remains available on SherpaOnnxAsr; Core's current AudioConsumer trait only carries PCM, as before the desktop Core bridge.

ModelRuntimeAdapter supports inspection/status, prepare/progress/cancellation, preload receipt checking, generation-bound release and activation lease release, storage rebind, and explicit model verification with the same repository-owned 16kHz mono test fixture (`local-asr-test.wav`). Verification is an explicit command, not run by construction/tests. Core handles file-backed Sherpa download/delete; vendor-native Foundry download/delete remain explicitly Unsupported, because Foundry is Windows-only. Generic retired models, Apple system speech, experimental macOS, and non-arm64 Android inference are not misrepresented as supported.

## Source and license provenance

The extracted Rust remains under the repository's existing root GNU AGPL v3 license, with source attribution at each module header; this port grants no different license. Model weights and Sherpa/ONNX runtime dependencies retain their separate upstream license requirements and existing Core catalog notices.

The test WAV is a byte-identical copy of `app/shared/local-asr/local-asr-test.wav` (120632 bytes, SHA-256 `9d10e65c03be8cb3c4236f3f33fd6a76d9d341093aaec9e4423c132b44e09a38`). Its most recent source-file commit is `f3127421774e87c1cb7aab142ccaac339751d48e`. No separate asset license notice was found alongside that existing fixture; this port preserves its repository provenance without asserting newly obtained third-party recording rights.

## Validation boundary

Host fixture tests exercise paths, PCM, worker cancellation/serialization, segment handling and release generations without models/devices/network. Android target compilation validates the actual arm64 Sherpa FFI path. Neither proves actual recognition, provider authentication, packaging, microphone operation, or end-to-end IME/overlay dictation on a device; those require separate authorized host integration validation.
