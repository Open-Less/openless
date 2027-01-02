# OpenLess 原生 Android

[English](README.md) | [简体中文](README.zh.md)

Android 唯一构建目标是仓库内的 [`app/`](app/) Gradle 工程：原生 Kotlin 主界面/设置 → JNI → [`rust/`](rust/) 独立宿主 → Core。已退役 Android Tauri 生成工程、WebView 设置宿主和脚手架合成链，不构建或打包 React/Vite 资源。macOS/Windows 的合法 Tauri、共享桌面依赖以及 Linux 独立原生宿主不受影响。

## 源码

- `app/src/main/`：原生入口、设置、Application、JNI 声明、清单和资源。
- `kotlin/`、`aidl/`、`assets/`：IME、常驻服务、悬浮窗、无障碍、Shizuku、Binder 与离线资源；Gradle 直接收集源码。
- `kotlin/test/`、`app/src/test/`：全量 JVM/Robolectric 测试。
- `rust/`：独立 JNI/Core 宿主和 Rust 测试，不依赖 Tauri/Wry。
- `../app/mobile-ime/`：共享 librime JNI 引擎、数据准备。
- `frontend/`：共享桌面/预览 React 仍导入的兼容控件，**不是 Android 宿主或 APK 输入**。

## 统一构建、CI、签名与发布

需要 Node.js 22+、Rust 及目标 Android target、JDK 21、SDK 37、NDK 26.1.10909125、Python 3、CMake 和 `rime_deployer`。设置 `ANDROID_HOME`、`ANDROID_NDK_HOME`，可用 `OPENLESS_CACHE_ROOT` 指定可写缓存。保留调用者的 `CARGO_TARGET_DIR`，不覆盖它。

仓库根目录运行：

```bash
node scripts/cicd/cli.mjs check android
node scripts/cicd/cli.mjs android --abi aarch64 --mode debug
node scripts/cicd/cli.mjs android --abis all --mode release --sign release
```

构建顺序：`android/rust/Cargo.toml` → 固定哈希 Sherpa 原生库和 Rime JNI/离线资源/预编译词库 → 独立临时 stage → `android/gradlew :app:assembleDebug/Release`。通过 `openlessNativeStage`、`openlessAbis`、ABI split 配置原生包。Gradle 检查 ELF/ABI、宿主元数据和禁止 Web 资源的策略；收集 APK 时检查 ZIP、ABI 完整性及重复/缺失。默认输出 `android/build/android-apks/<mode>/`。

APK 使用 Gradle 原生签名：提供 `ANDROID_KEYSTORE_BASE64` 或 `ANDROID_KEYSTORE_PATH`，以及 `ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`。Base64 密钥库以 0600 权限落入独立临时目录，结束后 `finally` 删除；不会改写 Gradle 源码。`--sign signed-debug` 可让 debug 使用同一密钥库。沿用共享发布 minisign 签名器和 `TAURI_SIGNING_PRIVATE_KEY` 仅为兼容现有分发清单的 `.sig` 协议，不执行 Android Tauri 初始化或构建。

`check android` 执行全量原生 Rust 单测/集成测试、ARM64 与 x86_64 JNI cargo check、全量原生 JVM 测试和设备测试 Kotlin 编译。`host-metadata` Rust 示例无需启动后端即可报告编译后的宿主元数据。CI 在 readiness 为 false 时明确提示 connected tests 暂不可执行，不绕过打包校验；宿主就绪后，`--emulator` 才准备 x86_64 stage 并执行 connected tests（未就绪时显式请求会清楚报错）。Android CI/build 不再下载前端包。

## 保留发布安全门

原生宿主目前仍声明 `phase=repository-bootstrap`、`readyForDistribution=false`。生产 APK/AAB 和 connected-test 打包会按设计拒绝；本次工具链替换不伪造后端完成度、不解除该门禁。

仅限本地原生 UI 验收时，显式运行：

```bash
openless-all/android/scripts/build-native-debug-acceptance.sh --accept-incomplete-native-debug
```

生成真实 ARM64 debug APK，检查签名、ZIP 对齐、原生数据和保持为 false 的宿主元数据。禁止 CI 和正式签名凭据；默认输出在本次 scratch 工作目录，不向 `/data/` 复制，也不安装、卸载或清理现有应用。

共享前端与合约独立运行 `node scripts/cicd/cli.mjs check frontend`。发布前仍须真机验证冷启动、键盘手势、悬浮窗、无障碍和 Shizuku；不要为绕过签名不匹配而卸载现有应用。
