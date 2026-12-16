# OpenLess 开发者全平台构建指南

[English](README.md) | [简体中文](README.zh.md)

本目录包含 OpenLess 的跨平台客户端源码。开始构建前建议先阅读 [文档总目录](../docs/index.md) 与 [架构与模块说明](../docs/architecture.md)。面向终端用户的安装与配置手册请访问官网文档：<https://openless.top/zh/docs/>。

## 桌面端构建（macOS / Windows / Linux）

桌面端三端已统一为 GPUI + Rust Core 架构，详见 [桌面端开发与打包指南](README.md#desktop-development)、[架构与模块说明](../docs/architecture.md) 与 [CI/CD 工程指南](../docs/development/cicd-and-releasing.md)。

## Android 构建

Android SDK/NDK 依赖、脚手架生成、多架构 APK（`arm64-v8a`、`armeabi-v7a`、`x86_64`、`x86`）构建与真机验证见 [Android 构建指南](android/README.zh.md#构建与验证)。

## HarmonyOS 构建

依赖环境：HarmonyOS Command Line Tools（可用 `../harmony/scripts/prepare-harmony-sdk.sh` 按固定 SHA-256 拉取）、Python 3、Node.js 22+ 以及 `rustup target add aarch64-unknown-linux-ohos`。

```bash
cd openless-all/app
bash ../harmony/scripts/build-harmony-frontend.sh
```

未签名 HAP 输出到 `${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/openless-project/entry/build/default/outputs/default/`；打包脚本将交付文件暂存到 `app/target/harmony-packages/`。

## iOS 构建

`ios/` 下已集成原生 SwiftUI/UIKit 应用、键盘扩展与 Rust `CoreHost`。在安装 Xcode 的 macOS 上可运行 `./build ios` 构建未签名设备 IPA，或运行 `./build ios --cloud` 在 GitHub Actions 云端构建。入口索引、键盘说明与外部物料清单见 [iOS 架构索引](../docs/design/ios-ui-architecture-redesign.md)、[ios/KEYBOARD.md](ios/KEYBOARD.md) 与 [ios/MATERIALS.md](ios/MATERIALS.md)。

## 第三方组件与字体署名

OpenLess 改编了 **Rare UI** 的部分组件（GitHub Activity、Password Input、Toast、AI Prompt Box / Streaming Response，Copyright (c) 2026 Swami Malode，MIT + Commons Clause + Attribution），并内置 **Open Runde** 字体（SIL Open Font License 1.1）。完整署名与许可文件见 [组件与字体署名说明](../docs/ATTRIBUTION.md)，应用内亦可在「设置 → 关于与更新 → 组件来源」查看。

## 忽略的本地产出

以下构建产物默认不纳入版本控制：

- `app/node_modules/`
- `app/dist/`
- `app/target/`
- `desktop/target/`
- `desktop/linux/target/`
- `desktop/packaging/node_modules/`
- `app/src-tauri/target/`
- `app/src-tauri/gen/`
- `.DS_Store`
