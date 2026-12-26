# OpenLess 开发者全平台构建指南

[English](building.md) | [简体中文](building.zh.md)

本仓库包含 OpenLess 的跨平台客户端源码。开始构建前建议先阅读 [文档总目录](../index.md) 与 [架构与模块说明](../architecture.md)。面向终端用户的安装与配置手册请访问官网文档：<https://openless.top/zh/docs/>。

## 桌面端构建（macOS / Windows / Linux）

桌面端三端已统一为 GPUI + Rust Core 架构，使用根目录统一的 [`Cargo.toml`](../../Cargo.toml) 与 `Cargo.lock`（默认构建无需私有凭据，`services/cloud-sync` 与 `services/marketplace` 保持各自构建边界）。共享资源位于 [`shared/`](../../shared/)（`assets`、`locales`、`contract`、`licenses`），定制依赖位于 [`vendor/`](../../vendor/)（`gpui`、`cpal`、`rime-stroke`、`foundry-local-sdk`、`sherpa-onnx-sys`），核心、界面与共享 crate 位于 [`crates/`](../../crates/)（`core`、`adapters-desktop`、`capsule-core`、`ask-host`、`desktop-ui`、`desktop-audio`、`micyou-dsp`、`micyou-infer`、`remote-tls`、`sherpa-engine`、`xattr-compat`），共享宿主辅助代码位于 [`platforms/shared/`](../../platforms/shared/)，移动端 Rime 位于 [`platforms/mobile-ime/`](../../platforms/mobile-ime/)。详见 [桌面端开发与打包指南](building.md#desktop-development)、[架构与模块说明](../architecture.md) 与 [CI/CD 工程指南](cicd-and-releasing.md)。

### 本地快速构建（日常测试）

只构建当前主机的原生 GPUI 可执行文件，跳过独立打包 CLI、安装包、签名、权限声明、IME DLL 和冒烟检查。`./build` 仍复用 `apps/desktop/target`（Linux 为 `apps/desktop/linux/target`）的增量缓存，只重新编译变更 crate。

```sh
# macOS / Windows（build.cmd）/ Linux：debug 模式构建当前主机应用
./build local

# 构建并启动，使用隔离的本地身份，不影响已安装版本的数据与权限
./build local --run

# 关闭 ThinLTO 的优化构建
./build local --mode fast

# iOS 模拟器构建（需要 macOS + Xcode；复用 DerivedData，不生成 IPA）
./build local ios
```

macOS / Windows 默认使用 `com.openless.app.local` 与 `OpenLess Local`（Linux 使用 `top.openless.linux.local`）作为编译期身份；同时设置 `OPENLESS_BUNDLE_ID` 和 `OPENLESS_APP_DIR_NAME` 可覆盖。

本地可重建缓存上限为 **30 GiB**（详见 [local.mjs](../../scripts/cicd/lib/cache/local.mjs)）。每次本地构建、检查或测试成功后，CLI 会在总占用超过 30 GiB 时自动按最近最少使用顺序清理缓存，并保留刚刚构建的缓存。可用 `./build cache local report` 查看、`./build cache local prune` 手动清理；`--dry-run` 跳过自动清理，`--no-cache-cleanup` 对单次命令禁用清理，`--limit-gb` 或 `OPENLESS_LOCAL_CACHE_LIMIT_GB` 可调整上限。GitHub Actions 云端缓存使用独立预算（`./build cache report|prune`）。

### 单参数平台测试与产物

每个平台测试都可以用单个参数调用，先运行对应平台测试，再直接构建并暂存该平台产物到 `artifacts/<platform>/`：

```sh
./build test macos       # 测试 + DMG/更新包 -> artifacts/macos/
./build test windows     # 测试 + NSIS/MSI/来源证明 -> artifacts/windows/
./build test linux       # 测试 + DEB/RPM/校验和 -> artifacts/linux/
./build test ios         # 测试 + 未签名设备 IPA -> artifacts/ios/
./build test-macos       # 等价简写
```

Windows 的 Beta 构建只生成 NSIS。安装测试在隔离 Windows 虚拟机的管理员终端运行。选择 Program Files 等由管理员管理的本机目录。[TSF 注册助手](../../platforms/windows/ime/src/registry.cpp)在注册前核验 x64 和 x86 两个 DLL 的实际路径。使用自定义 `CARGO_TARGET_DIR` 时，签名、安装测试与产物收集均使用本次构建的版本和架构。

只运行检查而不构建产物时使用 `./build check <area>`（含 `./build check contracts` 运行 `scripts/contracts/` 契约测试、以及 `./build check arch [--structural-only]` 架构门禁入口）。本地打包命令 `./build macos|windows|linux|ios` 也会把产物整理到 `artifacts/<platform>/`。桌面端保留 [`packaging/desktop/`](../../packaging/desktop/) 独立打包 CLI（`@tauri-apps/cli`）与 `-tauri` 发布标签作为既有契约。

### 全平台目录与完整发布

```sh
./build all                       # 云端构建全部平台，等待并下载到 artifacts/<platform>/
./build artifacts                 # 仅构建产物目录（默认 all）
./build artifacts macos           # 只构建单个平台目录
./build all --mode release        # 生产构建配置
./build release all               # 一键完整发布：打标签、推送、运行 release.yml、下载并发布
./build release all 2.0.6-Beta.1 --bump-revision --bump-ios
```

`artifacts/` 按平台分目录：`macos/`、`windows/`、`linux/`、`ios/`，另外保留 `manifests/`、`release/` 等发布元数据目录。详见 [构建、缓存与 CI/CD 工程指南](cicd-and-releasing.md#artifact-folders) 和 [完整发布流程](cicd-and-releasing.md#full-release)。

### 版本号统一管理

所有版本号统一维护在根目录 [version.json](../../version.json)（`version`、`revision`、`iosBuildNumber`），由 `./build version sync` 同步到 `VERSION`、桌面端 Cargo manifest 与根 `Cargo.lock`、Linux 包修订号、iOS `Version.xcconfig` 和 Harmony `AppScope/app.json5`：

```sh
./build version check
./build version sync
./build version set 2.0.6-Beta.1 --bump-revision --bump-ios
```

只修改 `version.json`（或使用 `version set`），再执行 `version sync`；不要手工修改派生版本文件。详见 [版本管理说明](cicd-and-releasing.md#versions)。

## Android 构建

Android（`com.openless.app`）当前与四端默认构建隔离，原生宿主 `readyForDistribution=false`（源码暂不能直接打包为可安装的成品 APK）。SDK/NDK 版本、`scripts/mobile/build-mobile-rime.py`（Android `--stage` 需绝对路径与 `rime_deployer`）、Release 签名环境变量及无损升级规范见 [Android 构建指南](../../platforms/android/README.zh.md#构建与验证) 与 [未来平台保全与接入指南](future-platforms.md)。

## HarmonyOS 构建

HarmonyOS（`openless.hm.com`）当前与四端默认构建隔离，原生 ArkUI 主界面仍在迁移中；打包必须显式提供已校验的独立 `OPENLESS_HARMONY_WEB_DIST`（不调用旧版 `openless-all/app/package.json`，不生成伪成功状态页），产物隔离输出至 `$OPENLESS_HARMONY_OUTPUT/<channel>/<versionName>-<versionCode>/`（默认 `${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/packages`）。SDK 准备、`aarch64-unknown-linux-ohos`、签名通道及 `.hap`/`.app` 校验见 [HarmonyOS 说明](../../platforms/harmony/README.zh.md) 与 [未来平台保全与接入指南](future-platforms.md)。

## iOS 构建

[`apps/ios/`](../../apps/ios/) 下已集成原生 SwiftUI/UIKit 应用与键盘扩展，Rust `CoreHost` 位于 [`platforms/ios-host/`](../../platforms/ios-host/)。在安装 Xcode 的 macOS 上可运行 `./build test ios`（测试并构建）或 `./build ios` 构建未签名设备 IPA，或运行 `./build ios --cloud` 在 GitHub Actions 云端构建。入口索引、键盘说明与外部物料清单见 [iPhone Duo 设计规范](../design/ios-iphone-duo-design.md)、[`apps/ios/KEYBOARD.md`](../../apps/ios/KEYBOARD.md) 与 [`apps/ios/MATERIALS.md`](../../apps/ios/MATERIALS.md)。

## 第三方组件署名

OpenLess 改编了 **Rare UI** 的部分组件（GitHub Activity、Password Input、Toast、AI Prompt Box / Streaming Response，Copyright (c) 2026 Swami Malode，MIT + Commons Clause + Attribution）。完整署名与许可文件见 [组件署名说明](../ATTRIBUTION.md)，应用内亦可在「设置 → 关于与更新 → 组件来源」查看。

## 忽略的本地产出

以下构建产物默认不纳入版本控制：

- `target/`（根 Cargo 工作区）
- `apps/desktop/target/`
- `apps/desktop/linux/target/`
- `scripts/node_modules/`
- `packaging/desktop/node_modules/`
- `apps/ios/.build/`、`apps/ios/DerivedData*/`、`platforms/ios-host/target/`
- `platforms/linux/fcitx5-plugin/build/`
- `artifacts/`（各平台测试/构建与云端下载产物目录）
- `.DS_Store`
