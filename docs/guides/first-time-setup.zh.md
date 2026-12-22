# OpenLess 首次配置指引

[English](first-time-setup.md) | [简体中文](first-time-setup.zh.md)

> 在线配置手册：<https://openless.top/zh/docs/setup/> · 语音输入与润色：<https://openless.top/zh/docs/voice-input/>
> 本文档中的服务商控制台与官方文档链接以 [`crates/core/src/provider_rules.rs`](../../crates/core/src/provider_rules.rs)（及其序列化契约 [`provider-descriptors.json`](../../crates/core/tests/fixtures/provider-descriptors.json)）为唯一权威来源。

本指引帮助首次使用 OpenLess 的用户在 5 分钟内完成：**选管线 → 拿凭据 → 快速验证 → 口述长提示词**。

## 1. 先选一条识别管线

打开 OpenLess「设置 → AI 服务与模型」（或首次启动时的入门引导），三选一即可：

| 管线 | 适合场景 | 需要准备的凭据 |
| --- | --- | --- |
| **传统模式（ASR + 可选 LLM）** | 追求低延迟与自由混搭（推荐新手：**火山引擎豆包流式 ASR + DeepSeek Flash**） | 语音识别渠道凭据 + 可选文字模型 API Key（也可使用本地离线 ASR） |
| **多模态模式（单模型）** | 只配一个支持音频输入的模型一步完成转写与整理 | Gemini / OpenAI Audio / Qwen-Omni 的 API Key 与支持音频输入的模型 ID |
| **DeepSeek 大统一** | 一把 DeepSeek 官方 Key 统一承接语音听写、问答、联网搜索与朗读 | DeepSeek 开放平台 API Key（录音结束后整段上传，边说时无实时字属正常现象） |

所有密钥仅存储在操作系统安全凭据库（service = `com.openless.app`：macOS Keychain / Windows Credential Manager / Linux Secret Service / iOS Keychain），切勿写入代码仓库、截图或公开 Issue。

## 2. 火山引擎豆包语音识别（ASR）

### 官方直达入口

- **开通语音识别服务**：<https://console.volcengine.com/speech/new/setting/activate>
- **新版控制台 · API Key 管理**：<https://console.volcengine.com/speech/new/setting/apikeys>
- **旧版控制台 · 应用管理**：<https://console.volcengine.com/speech/app>
- **官方控制台指引**：<https://docs.volcengine.com/docs/doubao-voice/console-guidance?lang=zh>

### 新版控制台 API Key 与旧版凭据的区别

在 OpenLess「设置 → AI 服务与模型 → 语音识别 → 添加渠道」中选择「火山引擎 bigasr」后，请按你在控制台获取的凭据类型选择对应鉴权模式：

| 对比项 | 新版控制台 API Key（推荐） | 旧版应用（APP ID + Access Token） | Agent Plan 套餐 |
| --- | --- | --- | --- |
| **OpenLess 选项** | 服务：`普通服务` · 鉴权模式：`新版控制台 API Key` | 服务：`普通服务` · 鉴权模式：`旧版应用（APP ID + Access Token）` | 服务：`Agent Plan` |
| **必填字段** | `API Key`（`Resource ID` 可留空，默认 `volc.seedasr.sauc.duration`） | `APP ID` + `Access Token`（`Secret Key` 无需填写） | `Agent Plan` 专属 `API Key` |
| **请求头与端点** | `X-Api-Key` + `X-Api-Resource-Id` → `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async` | `X-Api-App-Key` + `X-Api-Access-Key` + `X-Api-Resource-Id` → 同左 | `X-Api-Key` → `wss://openspeech.bytedance.com/api/v3/plan/sauc/bigmodel_async` |
| **资源隔离范围** | 按**项目**隔离（控制台左上角切换项目，默认 `Default`） | 按**应用**隔离（不同应用的服务与鉴权不可混用） | 仅套餐专属资源；与普通服务 Key 不同，建议单独建渠道 |

常见混淆提醒：

1. **豆包语音 API Key ≠ 火山方舟（Ark）API Key**：二者来自不同控制台，火山方舟密钥不能用于豆包语音识别。
2. **Access Token ≠ Secret Key**：旧版控制台页面会同时显示 `Secret Key`，OpenLess 当前只需要 `APP ID` 和 `Access Token`。
3. **项目/应用与服务状态必须一致**：先确认在当前项目/应用下已开通对应的流式语音识别服务，且与 `Resource ID`（按时长计费默认为 `volc.seedasr.sauc.duration`）匹配。

## 3. DeepSeek（LLM 润色 / 独立 ASR / 大统一）

### 官方直达入口

- **DeepSeek API Keys 管理页**：<https://platform.deepseek.com/api_keys>
- **官方文档总览**：<https://api-docs.deepseek.com/zh-cn/>
- **语音识别（ASR）文档**：<https://api-docs.deepseek.com/zh-cn/guides/asr/>
- **网页搜索与抓取文档**：<https://api-docs.deepseek.com/zh-cn/guides/search/>
- **语音合成（TTS）文档**：<https://api-docs.deepseek.com/zh-cn/guides/tts/>
- **错误码说明**：<https://api-docs.deepseek.com/zh-cn/quick_start/error_codes/>

### 所需凭据与配置要点

| 用途 | OpenLess 位置 | 接口 / 模型 | 注意事项 |
| --- | --- | --- | --- |
| **传统模式 · LLM 润色** | 「设置 → AI 服务与模型 → 语言模型」添加 `DeepSeek` | Base URL `https://api.deepseek.com/v1`，默认模型 `deepseek-flash` | 支持切换思考/非思考模式；按当前 DeepSeek 官方文档，`deepseek-flash` 由 DeepSeek-V4.1-Flash-1214 提供服务 |
| **传统模式 · 独立 ASR** | 「设置 → AI 服务与模型 → 语音识别」添加 `DeepSeek` | `POST https://api.deepseek.com/v1/tools/asr`，模型 `deepseek-asr` | 非流式整段上传；自动识别 21 种语种；单次限制 **≤ 120 秒、≤ 8 MiB**（16-bit PCM WAV 或 Ogg Opus） |
| **DeepSeek 大统一** | 「设置 → AI 服务与模型 → 识别管线」切到 `DeepSeek 大统一` | 同一把 Key 接入 `deepseek-asr`、`deepseek-flash`、`tools/search` 与 `tools/tts`（`stella` / `tide`） | 与传统模式 DeepSeek 渠道的凭据**独立保存**，切换到大统一后需在套件页单独填写并保存 API Key |

## 4. 火山方舟（Ark，可选 LLM 润色）

如需用火山方舟替代 DeepSeek 做文字润色，请在方舟控制台创建专属 API Key：

- **火山方舟 API Key 管理（北京）**：<https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey>
- **Agent Plan 订阅管理**：<https://console.volcengine.com/ark/subscription/agent-plan>（端点预设 `https://ark.cn-beijing.volces.com/api/plan/v3`）
- **Coding Plan 订阅管理**：<https://console.volcengine.com/ark/subscription/coding-plan>（端点预设 `https://ark.cn-beijing.volces.com/api/coding/v3`）
- **火山方舟官方文档**：<https://docs.volcengine.com/docs/ark?lang=zh>

普通按量端点默认为 `https://ark.cn-beijing.volces.com/api/v3`（默认模型 `deepseek-v3-2`）。普通按量、Agent Plan 与 Coding Plan 的密钥及端点不可混用。

## 5. 授权失败与常见报错排查

| 现象 / 状态码 | 常见原因 | 处理方式 |
| --- | --- | --- |
| **火山引擎 HTTP 401 / 403**（`AuthRejected`，不会自动重试） | 把方舟 Key 贴进了语音渠道；新版/旧版鉴权模式选反；把 `Secret Key` 当成 `Access Token`；服务未开通或项目/应用与 `Resource ID` 不一致 | 前往对应控制台确认服务已开通、项目一致、字段未混淆；新版用 `/speech/new/setting/apikeys`，旧版用 `/speech/app` |
| **火山引擎 HTTP 429**（`RateLimited`） | 并发或频率超限 | 检查控制台配额/并发包，稍后重试 |
| **DeepSeek 401 / 402** | API Key 无效或账户余额不足 | 在 `platform.deepseek.com/api_keys` 核对或重建 Key，确认余额可用 |
| **DeepSeek 408 / 413 / 429 / 503 / 504** | 上传超时、音频超过 8 MiB 或 120 秒、并发超限（ASR 账号上限 50 并发）或服务繁忙 | 检查网络、缩短单段录音或切回流式 ASR 渠道；详情见 DeepSeek 错误码文档 |
| **文本连通通过，但录音失败** | 多模态模型连通测试仅验证纯文本接口（不代表支持音频输入）；部分 ASR 静音校验仅确认握手连通 | 务必按第 6 节做一次真实短录音验证，并核对模型本身支持音频输入 |
| **快捷键无反应 / 无法落字** | macOS 授予辅助功能后未完全重启应用；Windows 桌面应用麦克风访问或全局热键未就绪；Linux 未启用 Fcitx5 插件或未确认快捷键状态 | macOS 授予辅助功能后**完全退出并重开** OpenLess；Windows 检查「设置 → 权限与数据」；Linux 检查 Fcitx5 插件与快捷键状态 |

## 6. 一分钟麦克风与模型快速验证

按以下顺序逐项确认：

1. **检查麦克风权限与设备**：在入门引导或「设置 → 权限 / 录音」中确认麦克风已授权且已选定真实输入设备（不是“无设备”或系统输出监视源）。
2. **确认渠道启用顺序并点击「验证」**：保存后确认渠道已启用并**拖动到已启用列表最上方**（OpenLess 始终使用排在首位的已启用渠道），点击「验证」确认握手或连通通过。
3. **实录一句带改口的短话**：把光标点进空白笔记或编辑器，按下全局快捷键（默认 macOS 右 Option、Windows 右 Control；Linux 在 Fcitx5 中绑定），说一句：
   > 呃，明天下午两点，不对，三点开会。
   - 核对 **识别**：原始转写是否出现在历史记录或输入框。
   - 核对 **润色**：启用 LLM / 多模态 / 大统一后，最终文本是否修正为“明天下午三点开会”并去掉口癖。
   - 核对 **落字**：文字是否直接落在光标处（若目标应用限制直写，OpenLess 会自动复制到剪贴板，按 `Cmd+V` / `Ctrl+V` 即可）。
   - 若使用 **DeepSeek 大统一**，边说时不显示实时文字、松键后整段返回属正常现象。
4. **确认取消与释放**：试按一次 `Esc` 取消录音，确认系统麦克风指示灯及时熄灭。

## 7. 长提示词起步用法

1. **选对风格包**：给 AI 编程助手或 Agent 口述需求时，切换到 **「清晰结构（AI Prompt）」** 或 **「专为构建而生」**。建议在「风格」页启用**自动风格**，让编程软件自动匹配结构化风格，聊天软件保持轻度润色。
2. **按四要素自然口述，不必背稿**：一口气说清楚即可，中途改口无需重录：
   - **想实现什么（目标）**
   - **现在有什么问题（现状/背景）**
   - **期望怎么工作（行为/顺序）**
   - **不能改变的条件（硬性约束）**
3. **直接试读示例**（按住快捷键一口气说完）：
   > 帮我检查登录表单提交逻辑。现在点提交按钮没有禁用状态，用户连点会发两次请求，报错信息也弹出在页面顶部而不是输入框下面。我希望提交中按钮显示加载并禁用，报错统一显示在对应表单项下面，同时保留现有的空值校验，不要改动后端接口参数。
4. **连续多段输入与长录音**：上一句松键后会自动进入后台异步队列（冻结原目标窗口与光标上下文），你可立刻再按快捷键说下一段，最多连续排队 10～20 段并按序回填。流式引擎亦支持最长 1 小时长录音；使用 DeepSeek 独立 ASR 时，每段上传受 120 秒 / 8 MiB 限制。
5. **维护个人词典**：把项目名、类名、中英混说术语加进「词典」。启用词条会作为支持的渠道热词（如火山引擎每次会话最多下发前 80 条启用词条）并注入润色提示词。

更多前后对比样例见 [polish-reference-examples.sample.jsonl](../references/polish-reference-examples.sample.jsonl) 与 [语音输入与润色文档](https://openless.top/zh/docs/voice-input/)。

## 相关文档

- [语音与模型服务快速入口](speech-services.md)
- [OpenLess 文档总目录](../index.md)
- [完整使用指南](../../USAGE.zh.md)
