# Android Native ASR Host Adapter (`src/asr/`)

Inert factory (`asr::build(...)`) wired into `host_graph.rs` and `lib.rs` with zero audio/network/vault side effects during construction. Contracts are tested in `src/asr.rs` and `src/asr/sherpa*.rs`.

- **Native arm64 Android (`aarch64-linux-android`)**: links `sherpa-onnx` 1.13.8 shared libraries (`SHERPA_ONNX_LIB_DIR`), requiring `libsherpa-onnx-c-api.so` and `libonnxruntime.so` in the APK (`android/app/build.gradle.kts`). Non-arm64 and Foundry models fail closed.
- **Test WAV provenance**: `src/asr/local-asr-test.wav` must stay byte-identical to `openless-all/app/shared/local-asr/local-asr-test.wav` (enforced by SHA-256 in `openless-all/app/scripts/repo-docs-and-boundaries-contract.test.mjs`).
- **Remaining caveat**: real on-device Sherpa-ONNX arm64 inference has not yet been validated on physical hardware.
