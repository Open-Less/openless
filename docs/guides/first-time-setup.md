# Set up your first dictation

[简体中文](first-time-setup.zh.md) · [Installation and permissions](../../USAGE.md) · [Online setup](https://openless.top/en/docs/setup/)

## Choose how to recognize speech

Open **Settings → AI & models**. Choose one pipeline. The onboarding guide can take you to the same setup.

| Pipeline | What to configure |
| --- | --- |
| Traditional | Choose a speech recognition channel. Add a language model only if you want polishing or translation. The two channels can use different providers. |
| Multimodal | Choose a model that accepts audio, such as Gemini, OpenAI Audio or Qwen-Omni. A successful text request alone cannot confirm audio support. |
| DeepSeek suite | Save a DeepSeek key in the suite. It has separate settings from traditional channels. Audio is uploaded after recording stops, so there is no live transcript. |

To recognize speech locally, open the local models list for your platform. Download a supported model and enable its recognition channel. Put it first among enabled channels. On macOS, look under **Experiments & extensions**. On Linux, see [local speech recognition](../linux-cli-and-fallbacks.md#local-speech-recognition). Review cloud polishing, fallback and sync settings separately before dictating private material.

Cloud tests can incur charges. Enter keys only in the app. Keep credentials out of logs, screenshots and issue reports.

## Add a speech channel

In the speech recognition list, choose **Add channel**. Select your provider and use the credentials for that specific service. The first enabled channel takes priority.

### Volcengine Doubao Speech

1. [Activate speech recognition](https://console.volcengine.com/speech/new/setting/activate) in the project you intend to use.
2. Choose the matching authentication method in OpenLess.

| Console | OpenLess selection | Required values |
| --- | --- | --- |
| [API keys](https://console.volcengine.com/speech/new/setting/apikeys) | Standard service, new API key | Project API key. The default resource ID is `volc.seedasr.sauc.duration`. |
| [Legacy applications](https://console.volcengine.com/speech/app) | Standard service, legacy app | `APP ID` and `Access Token` from the same application. Leave the console's `Secret Key` out. |
| Speech Agent Plan | Agent Plan | The dedicated plan key, in a separate channel. |

3. Save and verify the channel. For an authorization error, check the project, application, activation and resource ID against the [console guide](https://docs.volcengine.com/docs/doubao-voice/console-guidance?lang=zh). Volcengine Ark has its own keys.

### DeepSeek

Create a [DeepSeek API key](https://platform.deepseek.com/api_keys). Select the channel or suite you need.

| Use | Setting |
| --- | --- |
| Speech recognition | `deepseek-asr` at `https://api.deepseek.com/v1/tools/asr`. OpenLess limits each upload to 120 seconds and 8 MiB. |
| Text polishing | `deepseek-flash` at `https://api.deepseek.com/v1`. |
| Suite | Save the key under **DeepSeek suite** and verify it there. |

See the provider's [API guide](https://api-docs.deepseek.com/), [speech recognition](https://api-docs.deepseek.com/guides/asr/), [search](https://api-docs.deepseek.com/guides/search/), [readback](https://api-docs.deepseek.com/guides/tts/) and [error codes](https://api-docs.deepseek.com/quick_start/error_codes/).

## Add optional polishing with Volcengine Ark

Choose **Add channel** in the language model list. Select Ark. Match the key to its endpoint and select an available model.

| Account | Endpoint |
| --- | --- |
| [Standard API key](https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey) | `https://ark.cn-beijing.volces.com/api/v3` |
| [Agent Plan](https://console.volcengine.com/ark/subscription/agent-plan) | `https://ark.cn-beijing.volces.com/api/plan/v3` |
| [Coding Plan](https://console.volcengine.com/ark/subscription/coding-plan) | `https://ark.cn-beijing.volces.com/api/coding/v3` |

The standard preset uses `deepseek-v3-2`. Check [Ark documentation](https://docs.volcengine.com/docs/ark?lang=zh) for access to models in your account.

## Verify the full path

1. Select a microphone in OpenLess. Check that the level moves when you speak.
2. In an empty note, use the shortcut in **Settings → Shortcuts**. Say "Tomorrow at two, actually make it three." Stop recording.
3. Check **History** for the transcript. With polishing enabled, check whether the result keeps the corrected time. Verify the actual text in the note before pasting anything.
4. Start a second recording. Press **Esc** to cancel. Check that the cancelled segment produces no text.

For longer instructions, try **Built for Builders**. Say what you want, what happens now, the expected result and what must stay unchanged. Check names and numbers before sending. See [worked examples](../references/polish-reference-examples.sample.jsonl).

## Troubleshoot

| Symptom | Check |
| --- | --- |
| 401 or 403 | The selected service, authentication method, key and resource scope. |
| 402 or 429 | Account balance, quota and concurrent requests. |
| 408, 413, 503 or 504 | Network, service status and audio length. Try a shorter recording. |
| Verification succeeds but dictation fails | Test a spoken sentence. Check the microphone, audio model and selected channel. |
| Earlier text appears in a result | Set the text channel's history window to `0`, or shorten it to 1–60 minutes. Blank inherits the global value. Global off takes precedence. New custom and LM Studio channels start with history off. |
| The model returns reasoning without text | Find the transcript in History. Increase the output limit, disable thinking if supported or try another model. |
| The text field stays empty | Follow [desktop input troubleshooting](../../USAGE.md#troubleshoot-desktop-input). |
