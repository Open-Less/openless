# OpenLess 文档 · Documentation

[官网手册](https://openless.top/zh/docs/) · [Online manual](https://openless.top/en/docs/) · [下载与更新记录 · Releases](https://github.com/Open-Less/openless/releases)

## 安装与使用 · Get started

| 任务 | 中文 | English |
| --- | --- | --- |
| 产品与平台 | [OpenLess 简介](../README.zh.md) | [Overview](../README.md) |
| 安装、权限与听写 | [使用指南](../USAGE.zh.md) | [User guide](../USAGE.md) |
| 配置模型、取得密钥与试录 | [首次配置](guides/first-time-setup.zh.md) | [First dictation](guides/first-time-setup.md) |
| Windows 触屏输入 | [触屏听写](../USAGE.zh.md#windows-触屏听写) | [Touchscreen dictation](../USAGE.md#windows-touchscreen-dictation) |
| 纠正识别结果 | [纠正规则](guides/correction-rules.zh.md) | [Correction rules](guides/correction-rules.md) |

- [手机浏览器远程输入 · Phone input](guides/remote-input.md)
- [macOS 安装与更新提醒 · Homebrew](guides/homebrew.md)
- [实时语音设置 · Realtime voice typing](native-realtime.md)
- [润色示例 · Polishing examples](references/polish-reference-examples.sample.jsonl)
- [设备配对与撤销 · Device recovery](../crates/sync-client/README.md)

## 开发与验证 · Develop and verify

| 任务 | 入口 |
| --- | --- |
| 业务术语和职责 | [Glossary](../GLOSSARY.md) · [启动、听写和界面职责](development/desktop-boundaries.zh.md) · [Workspace](../Cargo.toml) |
| 构建和发布 | [构建指南](development/building.zh.md) · [Build guide](development/building.md) · [CI and releases](development/cicd-and-releasing.md) |
| Linux | [命令行、本地识别与桌面适配 · Linux CLI](linux-cli-and-fallbacks.md) |
| macOS | [听写验收步骤与历史测量](development/dictation-verification.zh.md) |
| iOS | [交互演示 · Design](design/ios-iphone-duo-design.html) · [键盘来源](../apps/ios/KEYBOARD.md) · [外部材料](../apps/ios/MATERIALS.md) |
| Android 与 HarmonyOS | [Build and upgrade](development/future-platforms.md) · [Android 中文](../platforms/android/README.zh.md) · [English](../platforms/android/README.md) · [HarmonyOS 中文](../platforms/harmony/README.zh.md) · [English](../platforms/harmony/README.md) |
| 移动输入法 | [中文](../platforms/mobile-ime/README.zh.md) · [Mobile IME](../platforms/mobile-ime/README.md) |
| 持久化和恢复 | [File system contract](../crates/core/tests/filesystem_port_contract.rs) · [SQLite recovery](development/core-sqlite-store.md) |

[贡献流程 · Contributing](../CONTRIBUTING.md) · [第三方署名 · Attribution](ATTRIBUTION.md) · [许可证 · License](../LICENSE)
