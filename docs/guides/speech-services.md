# 语音与模型服务配置指南 / Speech & Model Services Setup

完整的语音识别（ASR）、文字处理（LLM）、多模态听写与 DeepSeek 大统一配置教程、服务商步骤与排查说明已统一维护在 **OpenLess 官方文档站**：

- **仓库新手首次配置指引**：[中文首次配置指引](first-time-setup.zh.md) · [English First-Time Setup Guide](first-time-setup.md)
- **中文配置文档**：<https://openless.top/zh/docs/setup/>
- **English Setup Guide**：<https://openless.top/en/docs/setup/>

## 官方控制台直达 / Official Consoles

> 控制台地址由 [服务商目录](../../crates/core/src/provider_rules.rs) 统一维护。

| 服务商 / Provider | 官方入口 / Direct Links |
| --- | --- |
| **火山引擎豆包语音（ASR）** | [新版 API Key 管理](https://console.volcengine.com/speech/new/setting/apikeys) · [开通管理](https://console.volcengine.com/speech/new/setting/activate) · [旧版应用管理](https://console.volcengine.com/speech/app) · [控制台指引](https://docs.volcengine.com/docs/doubao-voice/console-guidance?lang=zh) |
| **DeepSeek（LLM / ASR / 大统一）** | [API Keys 管理](https://platform.deepseek.com/api_keys) · [中文文档](https://api-docs.deepseek.com/zh-cn/) · [English Docs](https://api-docs.deepseek.com/) |
| **火山方舟（Ark LLM）** | [API Key 管理（北京）](https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey) · [Agent Plan](https://console.volcengine.com/ark/subscription/agent-plan) · [Coding Plan](https://console.volcengine.com/ark/subscription/coding-plan) |

## 快速入口 / Quick Links

打开 OpenLess「设置 → AI 服务与模型」，根据你的使用习惯任选一条识别管线即可：

| 管线 / Pipeline | 说明 / Overview | 官网直达 / Official Docs |
| --- | --- | --- |
| **传统模式 · ASR（语音识别）** | 火山引擎、阿里云百炼、讯飞实时语音转写等，将语音转写为原文。 | [配置你的 ASR](https://openless.top/zh/docs/setup/#配置你的-asr) · [Configure ASR](https://openless.top/en/docs/setup/#configure-asr) |
| **传统模式 · LLM（文字润色）** | DeepSeek、火山方舟等语言模型，按风格包去口癖、改口修正、润色或翻译。 | [配置你的 LLM](https://openless.top/zh/docs/setup/#配置你的-llm) · [Configure LLM](https://openless.top/en/docs/setup/#configure-llm) |
| **多模态模式（单模型听写）** | Google Gemini、OpenAI Audio、阿里云 Qwen-Omni 等支持音频输入的模型一步完成转写与整理。 | [多模态听写](https://openless.top/zh/docs/setup/#多模态) · [Multimodal](https://openless.top/en/docs/setup/#multimodal) |
| **DeepSeek 大统一** | 使用 DeepSeek 官方 API Key 统一承接语音听写、问答、联网搜索与语音朗读。 | [DeepSeek 大统一](https://openless.top/zh/docs/setup/#deepseek-suite) · [DeepSeek suite](https://openless.top/en/docs/setup/#deepseek-suite) |
| **试录与验收** | 保存并验证渠道后，在空白输入框中试录一句话确认转写与光标落字。 | [试录一句](https://openless.top/zh/docs/setup/#试录一句) · [Try a short recording](https://openless.top/en/docs/setup/#test-dictation) |

## 润色结果排查 / Troubleshooting polish

- **上一轮内容混入结果。** 打开这条文字模型渠道的历史设置，填 `0` 关闭或填 `1–60` 分钟缩短窗口。留空继承全局设置。全局关闭时所有渠道都关闭。新建自定义渠道和 LM Studio 渠道默认关闭。已有渠道沿用原设置。若模型明显复述无关历史，客户端会去掉历史重试一次。
- **模型只有思考内容，没有正文。** 听写保留原文，详情见历史记录。可调高输出上限、关闭模型思考或换用非推理模型，再验证渠道并重新润色。未配置模型时，切换到需要它的风格会提示您。
- **A previous turn appears in the output.** Set the channel’s history limit to `0` to disable history, or choose `1–60` minutes to shorten its window. A blank value inherits the global setting. Global off always wins. New custom and LM Studio channels start with history off. Existing channels keep their settings. If the model repeats unrelated history, the client retries once without it.
- **The model returned reasoning without text.** Open History to find your original transcript. Raise the output limit, turn off thinking if supported, or select a non-reasoning model. Verify the channel and retry polishing.

## 安全与延伸阅读

- **凭据存储**：桌面端与移动端的 API Key 保存在操作系统安全凭据库（macOS Keychain / Windows Credential Manager / Linux Secret Service / iOS Keychain）中，不会写入代码仓库。请勿在 Issue、日志或截图中暴露密钥。
- **使用说明**：安装、系统权限、快捷键、风格包与个人词典见 [中文使用指南](../../USAGE.zh.md) · [English User Guide](../../USAGE.md)。
- **润色与改写参考样例**：见 [polish-reference-examples.sample.jsonl](../references/polish-reference-examples.sample.jsonl) 与官网 [语音输入与润色](https://openless.top/zh/docs/voice-input/)。
