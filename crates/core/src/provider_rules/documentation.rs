//! Settings help targets are independent of the cross-host provider wire format.
//! Never build an external link from user-entered URLs, model IDs or credentials.

use super::{
    ProviderKind, DEEPSEEK_ASR_DOCS_URL_EN, DEEPSEEK_ASR_DOCS_URL_ZH, DEEPSEEK_DOCS_URL_EN,
    DEEPSEEK_DOCS_URL_ZH, VOLCENGINE_ARK_DOCS_URL, VOLCENGINE_SPEECH_DOCS_URL,
};

pub fn provider_docs_url(kind: ProviderKind, id: &str, chinese: bool) -> Option<&'static str> {
    use ProviderKind::{Asr, Llm, Omni};
    Some(match (kind, id) {
        (Asr, "volcengine") => VOLCENGINE_SPEECH_DOCS_URL,
        (Llm, "ark") => VOLCENGINE_ARK_DOCS_URL,
        (Asr, "deepseek") if chinese => DEEPSEEK_ASR_DOCS_URL_ZH,
        (Asr, "deepseek") => DEEPSEEK_ASR_DOCS_URL_EN,
        (_, "deepseek") if chinese => DEEPSEEK_DOCS_URL_ZH,
        (_, "deepseek") => DEEPSEEK_DOCS_URL_EN,
        (Asr, "whisper" | "openai-compatible" | "openai") => {
            "https://developers.openai.com/api/docs/guides/speech-to-text"
        }
        (Omni, "openai" | "custom") => {
            "https://developers.openai.com/api/docs/guides/audio-chat-completions"
        }
        (Omni, "openai-realtime") => "https://developers.openai.com/api/docs/guides/realtime",
        (_, "openai" | "custom" | "openai-compatible") => {
            "https://developers.openai.com/api/docs/quickstart"
        }
        (_, "custom_responses") => {
            "https://developers.openai.com/api/docs/guides/migrate-to-responses"
        }
        (_, "custom_messages" | "anthropic" | "claude") => {
            "https://platform.claude.com/docs/en/build-with-claude/working-with-messages"
        }
        (_, "codex_oauth") => "https://developers.openai.com/codex/auth",
        (_, "chatgpt_siwc") => "https://developers.openai.com/siwc/quickstart",
        (Asr | Omni, "gemini") => "https://ai.google.dev/gemini-api/docs/audio",
        (_, "gemini") => "https://ai.google.dev/gemini-api/docs/api-key",
        (Asr, "siliconflow") => "https://docs.siliconflow.cn/docs/api/audio-transcriptions-post",
        (_, "siliconflow") => "https://docs.siliconflow.cn/docs/userguide/quickstart",
        (Asr, "stepfun") => "https://platform.stepfun.com/docs/zh/api-reference/audio/asr",
        (_, "stepfun") => "https://platform.stepfun.com/docs/zh/quickstart/overview",
        (_, "atlascloud") => "https://www.atlascloud.ai/docs/api-keys",
        (_, "mimo") if chinese => {
            "https://mimo.mi.com/platform/docs/zh-CN/quick-start/first-api-call"
        }
        (_, "mimo") => "https://mimo.mi.com/platform/docs/en-US/quick-start/first-api-call",
        (_, "xiaomi-mimo-asr") if chinese => {
            "https://mimo.mi.com/docs/zh-CN/api/audio/Speech-Recognition"
        }
        (_, "xiaomi-mimo-asr") => {
            "https://mimo.mi.com/platform/docs/en-US/api/audio/Speech-Recognition"
        }
        (_, "cometapi") => "https://apidoc.cometapi.com/overview/quick-start",
        (Asr, "openrouter") => "https://openrouter.ai/docs/guides/overview/multimodal/stt",
        (_, "openrouter" | "openrouterFree") => "https://openrouter.ai/docs/quickstart",
        (_, "requesty") => "https://docs.requesty.ai/quickstart",
        (_, "api-route") => "https://www.api-route.com/docs/quickstart",
        (_, "orcarouter") => "https://docs.orcarouter.ai/getting-started/get-api-key",
        (_, "alibabaCoding") => "https://www.alibabacloud.com/help/en/model-studio/coding-plan",
        (_, "codingPlanX") => "https://codingplanx.ai/docs",
        (_, "minimax") => "https://platform.minimax.cn/docs/guides/quickstart-preparation",
        (_, "opencode") => "https://opencode.ai/docs/console/api",
        (_, "tencentTokenHub") => "https://cloud.tencent.com/document/product/1823/130090",
        (_, "lmstudio") => "https://lmstudio.ai/docs/developer/openai-compat",
        (_, "ollama") => "https://docs.ollama.com/api/openai-chat-completions",
        (_, "elevenlabs") => "https://elevenlabs.io/docs/overview/capabilities/speech-to-text",
        (_, "bailian") => "https://help.aliyun.com/zh/model-studio/fun-asr-realtime",
        (_, "bailian-qwen3-realtime") => {
            "https://help.aliyun.com/zh/model-studio/qwen-asr-realtime-interaction-process"
        }
        (_, "bailian-fun-asr-flash") => "https://help.aliyun.com/zh/model-studio/fun-asr-flash",
        (_, "dashscope-realtime" | "dashscope-realtime-legacy") => {
            "https://help.aliyun.com/zh/model-studio/omni-realtime-api"
        }
        (_, "dashscope-omni") => "https://help.aliyun.com/zh/model-studio/qwen-omni",
        (_, "dashscope") => "https://help.aliyun.com/zh/model-studio/get-api-key",
        (_, "zhipu") => "https://docs.bigmodel.cn/cn/guide/start/quick-start",
        (Asr, "groq") => "https://console.groq.com/docs/speech-to-text",
        (_, "groq") => "https://console.groq.com/docs/quickstart",
        (_, "zenmux") => "https://zenmux.ai/docs/api/openai/create-audio-transcriptions.html",
        (_, "iflytek") => "https://www.xfyun.cn/doc/asr/rtasr/API.html",
        (_, "tencent-cloud") => "https://cloud.tencent.com/document/product/1093/131127",
        (_, "foundry-local-whisper") => {
            "https://learn.microsoft.com/en-us/azure/ai-foundry/foundry-local/get-started"
        }
        (_, "local-whisper" | "apple-whisper") => "https://github.com/openai/whisper",
        (_, "sherpa-onnx-local") => "https://k2-fsa.github.io/sherpa/onnx/",
        (_, "experimental-sensevoice") => "https://github.com/FunAudioLLM/SenseVoice",
        (_, "experimental-embedding-gemma") => "https://ai.google.dev/gemma/docs/embeddinggemma",
        (_, "experimental-textstream" | "local-qwen3" | "local-qwen3-c" | "local-qwen3-mlx") => {
            "https://github.com/QwenLM/Qwen3-ASR"
        }
        (_, "apple-speech") => "https://developer.apple.com/documentation/speech",
        (_, "moonshot" | "kimi") => "https://platform.moonshot.ai/console/api-keys",
        (_, "xai" | "grok") => "https://docs.x.ai/developers/quickstart",
        (_, "azure" | "azure-openai") => {
            "https://learn.microsoft.com/en-us/azure/ai-foundry/openai/how-to/switching-endpoints"
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider_rules::provider_descriptors;
    use ProviderKind::{Asr, Llm, Omni};

    #[test]
    fn every_native_provider_has_static_official_help_in_both_languages() {
        for kind in [Llm, Asr, Omni] {
            for descriptor in provider_descriptors(kind) {
                let id = descriptor.provider_type.as_str();
                for chinese in [true, false] {
                    let target = provider_docs_url(kind, id, chinese)
                        .unwrap_or_else(|| panic!("missing provider help for {kind:?} {id}"));
                    let url = url::Url::parse(target).unwrap();
                    assert_eq!(url.scheme(), "https");
                    assert!(
                        url.has_host() && url.username().is_empty() && url.password().is_none()
                    );
                    assert!(!target.contains("openless.top"));
                    if let Some(links) = &descriptor.console_links {
                        let docs = if chinese {
                            &links.docs_url
                        } else {
                            &links.docs_url_en
                        };
                        if let Some(expected) = docs {
                            assert_eq!(target, expected);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn help_distinguishes_apis_and_never_trusts_arbitrary_provider_ids() {
        for (kind, id, domain) in [
            (Llm, "custom_messages", "platform.claude.com"),
            (Asr, "openai-compatible", "developers.openai.com"),
            (Llm, "ollama", "docs.ollama.com"),
            (Llm, "kimi", "platform.moonshot.ai"),
            (Llm, "azure", "learn.microsoft.com"),
            (Llm, "xai", "docs.x.ai"),
        ] {
            let url = url::Url::parse(provider_docs_url(kind, id, false).unwrap()).unwrap();
            assert_eq!(url.host_str(), Some(domain));
        }
        assert_ne!(
            provider_docs_url(Omni, "openai", false),
            provider_docs_url(Llm, "openai", false)
        );
        assert_ne!(
            provider_docs_url(Asr, "deepseek", true),
            provider_docs_url(Llm, "deepseek", true)
        );
        assert_eq!(
            provider_docs_url(Llm, "https://example.org/?key=private", true),
            None
        );
    }
}
