# Android Native ASR Host Adapter (`src/asr/`)

Inert factory (`asr::build(...)`) wired into `host_graph.rs` and `lib.rs` with zero audio/network/vault side effects during construction. Contracts are tested in `src/asr.rs` and `src/asr/sherpa*.rs`.

- **Native arm64 Android (`aarch64-linux-android`)**: links `sherpa-onnx` 1.13.8 shared libraries (`SHERPA_ONNX_LIB_DIR`), requiring `libsherpa-onnx-c-api.so` and `libonnxruntime.so` in the APK (`android/app/build.gradle.kts`). Non-arm64 and Foundry models fail closed.
- **Test WAV provenance**: The native desktop and Android probes use the single fixture in `shared/assets/local-asr-test.wav`.
- **Remaining caveat**: real on-device Sherpa-ONNX arm64 inference has not yet been validated on physical hardware.
