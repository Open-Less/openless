# Set up Realtime voice typing

OpenLess streams microphone audio to the provider configured in your Realtime AI channel. The model returns text for preview and insertion.

1. On desktop, open **Settings → AI & models** and select **Multimodal**.
2. Choose the provider that matches your service's protocol. Enter the model, endpoint, and credentials.
3. Save the channel and click **Validate**. OpenLess connects to the endpoint and checks its session configuration.
4. Make a short recording to check recognition and insertion.

| Provider ID | Models | Audio sent to the provider |
| --- | --- | --- |
| `openai-realtime` | `gpt-realtime-2.1`, `gpt-realtime-2.1-mini` | 24 kHz, mono, 16-bit PCM |
| `dashscope-realtime` | `qwen3.5-omni-flash-realtime`, `qwen3.5-omni-plus-realtime`, `qwen3.8-omni-flash-realtime` | 16 kHz, mono, 16-bit PCM |
| `dashscope-realtime-legacy` | `qwen3-omni-flash-realtime-2025-09-15` | 16 kHz, mono, 16-bit PCM |

Gateways can expose custom model names. Select the provider that matches the gateway's message format.

## Endpoint and authentication

| Service | Endpoint |
| --- | --- |
| OpenAI | `https://api.openai.com/v1` |
| Qwen 3 and 3.5 | `https://dashscope.aliyuncs.com` or the regional shared host |
| Qwen 3.8 | The region-matched workspace host, such as `https://{WorkspaceId}.cn-beijing.maas.aliyuncs.com` |
| Gateway | The HTTP(S) API root or complete WS(S) endpoint |

OpenAI API roots append `/realtime`. Qwen's official hosts use `/api-ws/v1/realtime`. OpenLess preserves gateway path prefixes and routing queries. Enter the complete WebSocket URL for a custom route. See [Qwen endpoint setup](https://help.aliyun.com/zh/model-studio/omni-realtime-websocket-access).

Choose an authentication mode and keep credentials out of the endpoint URL.

| Mode | Credentials |
| --- | --- |
| Bearer | The API key is sent in the `Authorization` header as a bearer token. |
| api-key | The API key is sent in the `api-key` header. |
| Custom headers only | Enter a JSON object in **Extra headers**. The API key field is optional. |

Bearer and api-key modes set their own authentication header. OpenLess manages the WebSocket handshake headers.

## OpenAI reasoning

| Setting | Behavior |
| --- | --- |
| `auto` | Default. Requests `low` for recognized `gpt-realtime-2.x` models and omits reasoning for other names. |
| `omit` | Lets the server apply its default. |
| `minimal`, `low`, `medium`, `high`, `xhigh` | Requests the selected effort level. |
| `none` | Experimental. Requests no reasoning. Support depends on the endpoint. |

Legacy OpenAI models omit reasoning parameters. For gateway model aliases, check which levels the gateway accepts. With reasoning fallback enabled, OpenLess retries session setup once with `low` if the server rejects `reasoning.effort=none`. The retry happens before audio upload.

## Dictation and editing

OpenLess buffers audio until the connection opens, then streams it during recording. Stopping sends the remaining audio and requests the final text. The provider processes the recording with the configured style, vocabulary, and output language. If the corresponding context settings are enabled, OpenLess includes cursor context and up to two recent final texts of at most 2,000 characters each.

Spoken questions in ordinary dictation stay in the text. Clear self-corrections revise the current dictation. Use the translation command to request a translation.

| Action | OpenAI Realtime | Qwen Realtime |
| --- | --- | --- |
| Dictation and speech recognition for selection edits | Realtime model | Realtime model |
| Selection polish, voice editing, and text questions | Realtime model | Configured text LLM channel |
| Questions with audio attachments | Supported | Requires another provider |

To polish a selection, edit by voice, or ask text questions with Qwen, configure a text LLM channel and model. Multimodal history entries use the Omni channel for retranscription. Traditional entries and applicable quick notes use the selected ASR channel.

See the [OpenAI Realtime events reference](https://developers.openai.com/api/reference/resources/realtime/client-events) and the [Qwen Realtime events reference](https://help.aliyun.com/zh/model-studio/client-events).

## OpenAI API credits

Check OpenAI's [subscription API credit eligibility and activation](https://developers.openai.com/api/docs/guides/chatgpt-api-credits) for your account. If you activate credits, use a project API key from the organization where you activated them.
