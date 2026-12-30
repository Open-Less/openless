# 首次配置听写

[English](first-time-setup.md) · [安装与授权](../../USAGE.zh.md) · [官网配置说明](https://openless.top/zh/docs/setup/)

## 选择识别方式

打开「设置 → AI 服务与模型」，选择一条管线。首次启动时也可以从引导进入。

| 管线 | 需要配置什么 |
| --- | --- |
| 传统模式 | 先配置语音识别渠道。需要润色或翻译时，再添加文字模型。两条渠道可以使用不同的供应商。 |
| 多模态 | 选择能接收音频的模型，例如 Gemini、OpenAI Audio 或 Qwen-Omni。文字请求通过后仍要试录。 |
| DeepSeek 大统一 | 在大统一页面单独保存 DeepSeek 密钥。传统渠道和大统一分别保存设置。停止录音后才上传音频，录音中没有实时转写。 |

要在本地识别，请打开当前平台的本地模型列表。下载支持的模型，启用对应的识别渠道，把它拖到已启用渠道的首位。macOS 的本地模型在「实验与扩展」中。Linux 请参阅[本地语音识别](../linux-cli-and-fallbacks.md#local-speech-recognition)。听写敏感内容前，还要分别检查云端润色、备用渠道和同步设置。

云端测试可能产生费用。只在应用内填写密钥，避免将凭据写入日志、截图或公开议题。

## 添加语音识别渠道

在语音识别列表中点击「添加渠道」。选择供应商，填写所选服务对应的凭据。排在首位的已启用渠道优先使用。

### 火山引擎豆包语音

1. 在要使用的项目中[开通语音识别](https://console.volcengine.com/speech/new/setting/activate)。
2. 在 OpenLess 中选择与控制台对应的鉴权方式。

| 控制台 | OpenLess 选项 | 必填内容 |
| --- | --- | --- |
| [新版 API Key](https://console.volcengine.com/speech/new/setting/apikeys) | 普通服务，新版控制台 API Key | 当前项目的 API Key。资源 ID 默认为 `volc.seedasr.sauc.duration`。 |
| [旧版应用管理](https://console.volcengine.com/speech/app) | 普通服务，旧版应用 | 同一个应用的 `APP ID` 和 `Access Token`。此处无需填写 `Secret Key`。 |
| 语音 Agent Plan | Agent Plan | 在单独的渠道填写套餐专用密钥。 |

3. 保存并验证渠道。若授权失败，对照[控制台指引](https://docs.volcengine.com/docs/doubao-voice/console-guidance?lang=zh)核对项目、应用、开通状态和资源 ID。火山方舟使用独立密钥。

### DeepSeek

在 [DeepSeek 控制台](https://platform.deepseek.com/api_keys)创建 API Key。按用途选择渠道或大统一。

| 用途 | 设置 |
| --- | --- |
| 语音识别 | `deepseek-asr`，地址为 `https://api.deepseek.com/v1/tools/asr`。OpenLess 限制每次上传不超过 120 秒且不超过 8 MiB。 |
| 文字润色 | `deepseek-flash`，地址为 `https://api.deepseek.com/v1`。 |
| 大统一 | 进入「DeepSeek 大统一」，在该页面保存并验证密钥。 |

官方文档包括 [API 指南](https://api-docs.deepseek.com/zh-cn/)、[语音识别](https://api-docs.deepseek.com/zh-cn/guides/asr/)、[搜索](https://api-docs.deepseek.com/zh-cn/guides/search/)、[朗读](https://api-docs.deepseek.com/zh-cn/guides/tts/)和[错误码](https://api-docs.deepseek.com/zh-cn/quick_start/error_codes/)。

## 用火山方舟添加可选的文字润色

在文字模型列表中点击「添加渠道」，选择火山方舟。用下表核对密钥和服务地址，再选择账号可用的模型。

| 账号 | 服务地址 |
| --- | --- |
| [普通 API Key](https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey) | `https://ark.cn-beijing.volces.com/api/v3` |
| [Agent Plan](https://console.volcengine.com/ark/subscription/agent-plan) | `https://ark.cn-beijing.volces.com/api/plan/v3` |
| [Coding Plan](https://console.volcengine.com/ark/subscription/coding-plan) | `https://ark.cn-beijing.volces.com/api/coding/v3` |

普通服务预设的模型为 `deepseek-v3-2`。通过[方舟文档](https://docs.volcengine.com/docs/ark?lang=zh)核对账号可用的模型。

## 验证听写全过程

1. 在 OpenLess 中选择麦克风。说话时确认音量指示有变化。
2. 打开空白笔记，使用「设置 → 快捷键」中显示的录音键。说「明天下午两点，改成三点」，然后停止录音。
3. 在「历史」中查看识别原文。开启润色时，检查结果是否保留更正后的三点。手动粘贴前先核对笔记里实际写入的内容。
4. 再录一段，按 **Esc** 取消，确认没有写入这段文字。

口述较长的任务时，可以试用「专为构建而生」。依次说明目标、现状、预期结果和不能改变的条件。发送前核对名称与数字。[查看示例](../references/polish-reference-examples.sample.jsonl)

## 排查问题

| 现象 | 检查方法 |
| --- | --- |
| 401 或 403 | 核对服务、鉴权方式、密钥和资源范围。 |
| 402 或 429 | 检查余额、配额和并发请求数。 |
| 408、413、503 或 504 | 检查网络、服务状态和音频长度，试录更短的一段。 |
| 验证成功，实际听写失败 | 录一句有声内容，核对麦克风、音频模型和当前渠道。 |
| 润色结果混入上一段文字 | 把文字渠道的历史窗口设为 `0`，或缩短到 1 至 60 分钟。留空继承全局设置。全局关闭时所有渠道都关闭。新建自定义渠道和 LM Studio 渠道默认关闭历史。 |
| 模型只返回思考过程 | 去历史记录找回原文。调高输出上限，在支持的模型上关闭思考，或更换模型。 |
| 输入框没有文字 | 按[桌面输入排查步骤](../../USAGE.zh.md#排查桌面输入问题)检查。 |
