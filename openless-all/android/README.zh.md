# OpenLess Android 平台代码

[English](README.md) | [简体中文](README.zh.md)

Android 当前作为待接入原生平台予以完整保全，并与四端默认构建（macOS / Windows / Linux / iOS）保持隔离。完整的 SDK、ABI、构建、签名、安装、无损升级与后续接入测试规范见 [未来平台保全与接入指南](../../docs/development/future-platforms.md)。

## 源码定位

| 路径 | 职责 |
| --- | --- |
| [`app/`](app/) | 独立原生 Android Gradle 工程（`com.openless.app`，`minSdk = 26`，`compileSdk = 37`，`ndkVersion = 26.1.10909125`），版本号与 `versionCode` 直接读取根目录 [`version.json`](../../version.json) |
| [`rust/`](rust/) | 独立原生 Rust JNI 宿主（`openless-android-host` / `libopenless_lib.so`），含音频采集、arm64 Sherpa-ONNX 本地识别、v2 凭据加密存储与受控插字（[`rust/PORTING.md`](rust/PORTING.md)、[`NATIVE_CAPTURE_ADMISSION.md`](NATIVE_CAPTURE_ADMISSION.md)） |
| [`kotlin/`](kotlin/) | 共享原生 Kotlin 输入法（`OpenLessImeService`）、Rime 控制器、常驻服务、悬浮球、无障碍、Shizuku、凭据库、本地迁移、JVM 单元测试（`kotlin/test/`）与真机/模拟器插桩测试（`kotlin/androidTest/`） |
| [`aidl/`](aidl/) 与 [`assets/`](assets/) | Shizuku Binder AIDL（`IOpenLessShizukuUserService.aidl`）与静态品牌素材 |
| [`scripts/`](scripts/) | ABI 矩阵（`android-abi-matrix.mjs`）、SHA-256 校验的 Sherpa-ONNX 拉取脚本（`sherpa-onnx-android.mjs`）、精简包处理（`prepare-compact-apk.mjs`）及本地原生检查/组装脚本（`build-android-local.sh`） |
| [`../../platforms/mobile-ime`](../../platforms/mobile-ime/README.zh.md) | 共享 `librime` C++ 引擎、JNI 桥接（`libopenless_rime.so`）、词库与学习/隐私规则 |

## 构建与验证

- **宿主 Rust 单元测试**（无需 Android SDK）：
  ```bash
  cargo test --locked --manifest-path openless-all/android/rust/Cargo.toml
  ```
- **移动端 Rime 构建与暂存**（`--stage` 需绝对路径与 `rime_deployer`）：
  ```bash
  python3 scripts/mobile/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --abi arm64-v8a --stage /abs/path/to/stage
  ```
- **原生 Gradle JVM 单元测试**（需 JDK 21 与 Android SDK，不依赖 Tauri/npm）：
  ```bash
  openless-all/android/gradlew --project-dir openless-all/android :app:testDebugUnitTest --no-daemon
  ```
- **本地辅助脚本**（运行 Rust + Gradle 单元测试，或使用 `--stage <绝对路径>` 执行原生组装）：
  ```bash
  bash openless-all/android/scripts/build-android-local.sh --check
  ```

`openless-all/android/rust/src/lib.rs` 当前声明 `readyForDistribution: false`，尚不能直接打包为可分发/可安装的成品 APK。执行 `:app:assembleDebug` / `:app:assembleRelease` 时，Gradle 会强制执行 `verifyNativePayload` 门禁（要求 `-PopenlessNativeStage=<绝对路径>`、ELF/ABI 校验通过、Rime 离线资源完整、禁止打包 WebView HTML/JS 载荷，且 `libopenless_lib.so` 声明 `readyForDistribution == true`）。Release 打包（`--assemble-release` / `:app:assembleRelease`）还强制要求完整提供四个签名环境变量（`ANDROID_KEYSTORE_PATH`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`），缺一即失败。`rust/` 暂引用 `openless-all/app/crates/openless-core` 与 `openless-all/app/hosts/`，待后续统一重定位。详见 [未来平台保全与接入指南](../../docs/development/future-platforms.md)。
