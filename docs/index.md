# OpenLess 文档总目录

面向用户的在线手册持续维护于 **OpenLess 官网文档**：<https://openless.top/zh/docs/>（English: <https://openless.top/en/docs/>）。

## 使用与配置

| 目标 | 文档入口 |
| --- | --- |
| 产品介绍、功能与下载入口 | [中文 README](../README.zh.md) · [English README](../README.md) |
| 安装、系统权限、听写、风格包、词典与云同步 | [中文使用指南](../USAGE.zh.md) · [English User Guide](../USAGE.md) |
| 语音与模型配置、远程输入、Homebrew 更新与润色样例 | [语音服务入口](guides/speech-services.md) · [手机远程输入](guides/remote-input.md) · [Homebrew 更新提醒](guides/homebrew.md) · [润色样例（JSONL）](references/polish-reference-examples.sample.jsonl) |

## 架构、构建与平台规格（开发者与 AI 入口）

| 主题 | 文档入口 |
| --- | --- |
| 三层架构、六端形态、模块索引与 Ask 目标适配契约 | [架构与模块索引](architecture.md) |
| 全平台构建、`./build`、单点版本同步、CI/CD 与缓存体系 | [全平台构建与 CI 指南（中文）](../openless-all/README.zh.md) · [Build & CI Guide (EN)](../openless-all/README.md) |
| Linux CLI 模式、多协议回退、双发行版与 Wayland 协议 | [Linux CLI 与回退链路](linux-cli-and-fallbacks.md) |
| iOS 重写架构、前后端、键盘与外部物料权威规格 | [iOS 权威规格书](design/ios-spec.md) · [交互原型真源](design/mobile-ui-wireframe.html) |
| Android 独立原生宿主、录音准入与共享 Mobile Rime | [Android 与 Mobile Rime 规格](../openless-all/android/README.md) |
| Windows Iced 原生框架可行性实验 | [Iced Windows Probe](../experiments/iced-windows/README.md) |

## 署名与许可

- 第三方组件与字体署名：[docs/ATTRIBUTION.md](ATTRIBUTION.md)
- 开源许可证：[LICENSE](../LICENSE)（OpenLess 2.0 为 AGPL-3.0-only；1.x 为 MIT）
