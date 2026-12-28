# OpenLess First-Time Setup Guide

[English](first-time-setup.md) | [简体中文](first-time-setup.zh.md)

> Online setup docs: <https://openless.top/en/docs/setup/> · Voice input & polish guide: <https://openless.top/en/docs/voice-input/>
> Authoritative provider console and documentation URLs live in [`crates/core/src/provider_rules.rs`](../../crates/core/src/provider_rules.rs) and its serialized contract [`provider-descriptors.json`](../../crates/core/tests/fixtures/provider-descriptors.json).

Get from first launch to working long-prompt dictation in about 5 minutes: **pick a pipeline → grab credentials → run a 1-minute check → dictate a structured prompt**.

## 1. Choose a Pipeline

Open **Settings → AI Services & Models** (or follow the first-run onboarding guide) and pick one of three pipelines:

| Pipeline | Best for | Credentials required |
| --- | --- | --- |
| **Traditional (ASR + optional LLM)** | Lowest latency and flexible mixing (recommended starter: **Volcengine Doubao streaming ASR + DeepSeek Flash**) | An ASR provider credential + optional LLM API key (or local offline ASR) |
| **Multimodal (single model)** | One audio-capable model handling transcription and rewriting in a single step | API key and audio-capable model ID for Gemini, OpenAI Audio, or Qwen-Omni |
| **DeepSeek Suite** | One official DeepSeek key for dictation, Ask, web search, and readback | DeepSeek Platform API key (uploads after you release the hotkey; no live partial text while speaking) |

All secrets are stored in your OS credential vault (service = `com.openless.app`: macOS Keychain, Windows Credential Manager, Linux Secret Service, iOS Keychain). Never commit keys or paste them into screenshots or public issues.

## 2. Volcengine Doubao Speech ASR (`volcengine`)

### Official Direct Links

- **Activate speech services**: <https://console.volcengine.com/speech/new/setting/activate>
- **New console · API Key management**: <https://console.volcengine.com/speech/new/setting/apikeys>
- **Legacy console · App management**: <https://console.volcengine.com/speech/app>
- **Official console guidance (Chinese)**: <https://docs.volcengine.com/docs/doubao-voice/console-guidance?lang=zh>

### New Console API Key vs Legacy Credentials

In **Settings → AI Services & Models → ASR → Add channel**, select **Volcengine bigasr**, then match the auth mode to the credentials shown in your console:

| Item | New Console API Key (Recommended) | Legacy App (`APP ID + Access Token`) | Agent Plan |
| --- | --- | --- | --- |
| **OpenLess setting** | Service: `Standard service` · Auth mode: `API Key (new console)` | Service: `Standard service` · Auth mode: `Legacy app (APP ID + Access Token)` | Service: `Agent Plan` |
| **Required fields** | `API Key` (`Resource ID` optional; defaults to `volc.seedasr.sauc.duration`) | `APP ID` + `Access Token` (`Secret Key` is not needed) | Dedicated `Agent Plan` API Key |
| **Headers & endpoint** | `X-Api-Key` + `X-Api-Resource-Id` → `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async` | `X-Api-App-Key` + `X-Api-Access-Key` + `X-Api-Resource-Id` → same endpoint | `X-Api-Key` → `wss://openspeech.bytedance.com/api/v3/plan/sauc/bigmodel_async` |
| **Isolation scope** | Per **Project** (switch projects at top-left; default is `Default`) | Per **App** (resources and credentials cannot be shared across apps) | Plan-only; separate from Standard keys — create a separate channel |

Common mix-ups:

1. **Doubao Speech API Key ≠ Volcengine Ark API Key**: they come from different consoles; Ark keys cannot authenticate Doubao Speech ASR.
2. **Access Token ≠ Secret Key**: the legacy console also displays a `Secret Key`, which OpenLess does not use here.
3. **Scope and activation must match**: confirm streaming ASR is activated inside the exact Project/App whose key you copied and matches your `Resource ID` (`volc.seedasr.sauc.duration` for duration billing).

## 3. DeepSeek (LLM Polish / Standalone ASR / Suite)

### Official Direct Links

- **DeepSeek API Keys console**: <https://platform.deepseek.com/api_keys>
- **Official API docs**: <https://api-docs.deepseek.com/>
- **Speech-to-Text (ASR) guide**: <https://api-docs.deepseek.com/guides/asr/>
- **Search & Fetch guide**: <https://api-docs.deepseek.com/guides/search/>
- **Text-to-Speech (TTS) guide**: <https://api-docs.deepseek.com/guides/tts/>
- **Error codes reference**: <https://api-docs.deepseek.com/quick_start/error_codes/>

### Credentials & Configuration

| Use case | Where in OpenLess | Endpoint / model | Notes |
| --- | --- | --- | --- |
| **Traditional · LLM polish** | **Settings → AI Services & Models → LLM** → add `DeepSeek` | Base URL `https://api.deepseek.com/v1`, default model `deepseek-flash` | Supports thinking toggle; per current DeepSeek docs, `deepseek-flash` is served by DeepSeek-V4.1-Flash-1214 |
| **Traditional · Standalone ASR** | **Settings → AI Services & Models → ASR** → add `DeepSeek` | `POST https://api.deepseek.com/v1/tools/asr`, model `deepseek-asr` | Non-streaming upload after stop; auto-detects 21 languages; capped at **120 s / 8 MiB** per request (16-bit PCM WAV or Ogg Opus) |
| **DeepSeek Suite** | **Settings → AI Services & Models → Pipeline** → `DeepSeek suite` | Same key powers `deepseek-asr`, `deepseek-flash`, `tools/search`, and `tools/tts` (`stella` / `tide`) | Stored **independently** from Traditional DeepSeek channels — save your key inside the Suite view after switching |

## 4. Volcengine Ark (Optional LLM Polish)

To use Volcengine Ark instead of DeepSeek for text polishing, create a separate Ark API key:

- **Ark API Keys console (Beijing)**: <https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey>
- **Agent Plan subscription**: <https://console.volcengine.com/ark/subscription/agent-plan> (preset `https://ark.cn-beijing.volces.com/api/plan/v3`)
- **Coding Plan subscription**: <https://console.volcengine.com/ark/subscription/coding-plan> (preset `https://ark.cn-beijing.volces.com/api/coding/v3`)
- **Official Ark docs (Chinese)**: <https://docs.volcengine.com/docs/ark?lang=zh>

The standard pay-as-you-go endpoint defaults to `https://ark.cn-beijing.volces.com/api/v3` (default model `deepseek-v3-2`). Standard, Agent Plan, and Coding Plan keys/endpoints are not interchangeable.

## 5. Authorization Failures & Troubleshooting

| Symptom / Status | Likely cause | Fix |
| --- | --- | --- |
| **Volcengine HTTP 401 / 403** (`AuthRejected`, non-retryable) | Ark key pasted into Speech ASR; wrong auth mode selected; `Secret Key` used as `Access Token`; service not activated or wrong Project/App/`Resource ID` | Verify activation and scope in the matching console (`/speech/new/setting/apikeys` for new API Key, `/speech/app` for legacy) |
| **Volcengine HTTP 429** (`RateLimited`) | Rate or concurrency limit reached | Check console quota/concurrency and retry later |
| **DeepSeek 401 / 402** | Invalid API key or insufficient balance | Confirm or recreate the key at `platform.deepseek.com/api_keys` and verify available balance |
| **DeepSeek 408 / 413 / 429 / 503 / 504** | Upload timeout, audio > 8 MiB or > 120 s, concurrency cap (50 concurrent ASR requests), or busy service | Check network, record shorter segments, or switch to a streaming ASR channel; see DeepSeek error codes docs |
| **Validation passes, real dictation fails** | Multimodal connectivity checks only test text endpoints; short-silence ASR checks only confirm the handshake | Always run the 1-minute spoken test below and confirm the model accepts audio input |
| **Hotkey does nothing / text not inserted** | macOS Accessibility was granted without a full quit & relaunch; Windows desktop microphone access or listener not active; Linux Fcitx5 addon or shortcut status missing | **Quit and relaunch** OpenLess on macOS after enabling Accessibility; check **Settings → Permissions & data** on Windows; verify Fcitx5 addon & shortcut status on Linux |

## 6. One-Minute Microphone & Model Check

1. **Confirm microphone permission and device**: in onboarding or **Settings → Permissions / Recording**, verify microphone access is granted and a real input device is selected (not “No device” or an output monitor).
2. **Enable, prioritize, and verify**: save the channel, make sure it is enabled and **dragged to the top** of the enabled list (OpenLess always routes to the first enabled channel), then click **Verify**.
3. **Dictate one short self-correction**: place your cursor in a blank note or editor, trigger your hotkey (defaults: macOS Right Option, Windows Right Control; Linux via Fcitx5), and say:
   > Uh, tomorrow at 2 PM — actually make it 3 PM.
   - **ASR**: confirm the raw transcript appears in History or your editor.
   - **Polish**: with an LLM, Multimodal, or Suite pipeline active, confirm the final text updates to 3 PM without filler words.
   - **Insertion**: confirm text lands at the cursor (if the target app blocks direct injection, OpenLess copies it to the clipboard — press `Cmd+V` / `Ctrl+V`).
   - In **DeepSeek Suite**, waiting until key release with no live partial text is expected.
4. **Check cancellation and release**: press `Esc` once during a test recording and confirm the OS microphone indicator turns off immediately.

## 7. Getting Started with Long Prompts

1. **Pick a prompt style**: select **Structured (AI Prompt)** or **Built for Building**. Enable **Auto Style** under Styles so coding apps automatically switch to structured prompts while chat apps stay light.
2. **Speak four pieces in one natural pass** (mid-sentence corrections are fine — no need to start over):
   - **Goal** (what you want to build or change)
   - **Current issue / context**
   - **Expected behavior**
   - **Hard constraints** (what must not change)
3. **Starter prompt to read aloud**:
   > Help me review the login form submit handler. Right now the submit button stays enabled during submission, so double-clicking sends two requests, and validation errors appear at the top of the page instead of below the field. I want the button to show loading and stay disabled while submitting, errors rendered under each field, existing empty-input checks kept, and no changes to backend API parameters.
4. **Queue multiple segments back to back**: after releasing the hotkey, OpenLess queues that clip in the background while freezing its target app and cursor context. Immediately press the hotkey again to speak the next segment (10–20 clips in a row). Streaming engines also support up to 1-hour continuous recordings; DeepSeek standalone ASR enforces 120 s / 8 MiB per upload.
5. **Add technical terms to your Dictionary**: enabled terms are passed as hotwords where supported (for example, up to 80 enabled entries per Volcengine session) and injected into polish prompts.

See more before/after examples in [polish-reference-examples.sample.jsonl](../references/polish-reference-examples.sample.jsonl) and the [Voice Input & Polish guide](https://openless.top/en/docs/voice-input/).

## Related Docs

- [Speech & Model Services Quick Links](speech-services.md)
- [Repository Documentation Index](../index.md)
- [Full User Guide](../../USAGE.md)
