# OpenLess 文档总目录

从你的目标直接进入对应文档。面向用户的在线手册持续维护于 **OpenLess 官网文档**：<https://openless.top/zh/docs/>（English: <https://openless.top/en/docs/>）。

## 上手与使用 OpenLess

| 想做什么 | 文档入口 |
| --- | --- |
| 了解 OpenLess、平台支持、功能亮点与路线图 | [中文 README](../README.zh.md) · [English README](../README.md) · [官网文档](https://openless.top/zh/docs/) |
| 下载各平台安装包与查看更新记录 | [官网下载与安装](https://openless.top/zh/docs/installation/) · [GitHub Releases](https://github.com/Open-Less/openless/releases) |
| 安装、授予系统权限、听写、风格包、词典与云同步 | [中文使用指南](../USAGE.zh.md) · [English User Guide](../USAGE.md) |
| 首次配置（所需凭据、新旧控制台区别、授权排查、快速验证与长提示词起步） | [中文首次配置指引](guides/first-time-setup.zh.md) · [English First-Time Setup Guide](guides/first-time-setup.md) |
| 配置语音识别（ASR）、语言模型（LLM）、多模态或 DeepSeek 大统一 | [官网配置入门](https://openless.top/zh/docs/setup/) · [仓库入口说明](guides/speech-services.md) |
| 使用纠正规则替换术语、数字或正则捕获内容 | [纠正规则指南](guides/correction-rules.zh.md) · [Correction rules](guides/correction-rules.md) |
| 查看润色、口述改口与 Prompt 结构化参考样例 | [润色参考样例（JSONL）](references/polish-reference-examples.sample.jsonl) · [官网语音输入与润色](https://openless.top/zh/docs/voice-input/) |
| 用手机浏览器录音并把文字输入到电脑 | [手机远程输入指南](guides/remote-input.md) |
| 为 macOS Homebrew 安装的 OpenLess 开启更新提醒 | [Homebrew 更新提醒](guides/homebrew.md) |

## 开发、构建与架构

| 主题 | 文档入口 |
| --- | --- |
| 工作区与依赖方向 | [Cargo 工作区](../Cargo.toml) · [架构检查](../scripts/cicd/lib/arch.mjs) · [边界测试](../scripts/contracts/architecture.test.mjs) |
| 开发者全平台构建指南（macOS / Windows / Linux / Android / HarmonyOS / iOS） | [中文全平台构建指南](development/building.zh.md) · [English Build Guide](development/building.md) |
| 统一构建入口（`./build`）、单参数平台测试、全平台产物目录、版本集中管理、缓存策略与完整发布流程 | [构建、缓存与 CI/CD 工程指南](development/cicd-and-releasing.md) |
| Linux CLI 模式、多协议回退与宿主说明 | [Linux CLI 与回退链路](linux-cli-and-fallbacks.md) |
| iPhone | [交互演示](design/ios-iphone-duo-design.html) · [键盘来源](../apps/ios/KEYBOARD.md) · [外部材料](../apps/ios/MATERIALS.md) |
| 核心存储 | [文件系统契约](../crates/core/tests/filesystem_port_contract.rs) · [SQLite 恢复](development/core-sqlite-store.md) |
| Android 与 HarmonyOS 构建与升级 | [移动端构建与升级指南](development/future-platforms.md) · [Android 中文](../platforms/android/README.zh.md) / [English](../platforms/android/README.md) · [HarmonyOS 中文](../platforms/harmony/README.zh.md) / [English](../platforms/harmony/README.md) |
| 移动端共享输入法核心（Android / HarmonyOS） | [Mobile IME 中文说明](../platforms/mobile-ime/README.zh.md) · [Mobile IME English](../platforms/mobile-ime/README.md) |

## 发布、署名与许可

| 主题 | 文档入口 |
| --- | --- |
| 第三方 UI 组件署名 | [组件署名说明](ATTRIBUTION.md) |
| 开源许可证（OpenLess 2.0 为 AGPL-3.0-only；已发布 1.x 为 MIT） | [LICENSE](../LICENSE) |
