# OpenLess Android 平台代码

[English](README.md) | [简体中文](README.zh.md)

[构建与升级](../../docs/development/future-platforms.md#android)

## 构建与验证

- **宿主 Rust 单元测试**（无需 Android SDK）：
  ```bash
  cargo test --locked --manifest-path platforms/android/rust/Cargo.toml
  ```
- **移动端 Rime 构建与暂存**（`--stage` 需绝对路径与 `rime_deployer`）：
  ```bash
  python3 scripts/mobile/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --abi arm64-v8a --stage /abs/path/to/stage
  ```
- **原生 Gradle JVM 单元测试**（需 JDK 21 与 Android SDK，不依赖 Tauri/npm）：
  ```bash
  platforms/android/gradlew --project-dir platforms/android :app:testDebugUnitTest --no-daemon
  ```
- **本地辅助脚本**（运行 Rust + Gradle 单元测试，或使用 `--stage <绝对路径>` 执行原生组装）：
  ```bash
  bash platforms/android/scripts/build-android-local.sh --check
  ```

`platforms/android/rust/src/lib.rs` 当前声明 `readyForDistribution: false`，尚不能直接打包为可分发/可安装的成品 APK。执行 `:app:assembleDebug` / `:app:assembleRelease` 时，Gradle 会强制执行 `verifyNativePayload` 门禁（要求 `-PopenlessNativeStage=<绝对路径>`、ELF/ABI 校验通过、Rime 离线资源完整、禁止打包 WebView HTML/JS 载荷，且 `libopenless_lib.so` 声明 `readyForDistribution == true`）。Release 打包（`--assemble-release` / `:app:assembleRelease`）还强制要求完整提供四个签名环境变量（`ANDROID_KEYSTORE_PATH`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`），缺一即失败。`rust/` 暂引用 `crates/core` 与 `platforms/shared/`，待后续统一重定位。详见 [未来平台保全与接入指南](../../docs/development/future-platforms.md)。
