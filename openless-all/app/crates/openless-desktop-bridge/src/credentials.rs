//! Provider credential field schema and validation decoupled from the egui UI.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldSection {
    Connection,
    Model,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldControl {
    Text,
    Secret,
    Select,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointPreset {
    pub label: String,
    pub endpoint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialField {
    pub account: &'static str,
    pub label: &'static str,
    pub secret: bool,
    pub hint: String,
    pub choices: Vec<String>,
    pub section: FieldSection,
    pub control: FieldControl,
    pub default_value: String,
    pub endpoint_presets: Vec<EndpointPreset>,
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}

pub fn fields(kind: &str, descriptor: &Value) -> Vec<CredentialField> {
    let auth = string(descriptor, "authRequirement");
    if matches!(auth, "none" | "o_auth" | "siwc") {
        return Vec::new();
    }
    if kind == "deepseek" {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut add = |account,
                   label,
                   control,
                   section,
                   hint: &str,
                   default_value: &str,
                   choices: Vec<String>,
                   endpoint_presets: Vec<EndpointPreset>| {
        out.push(CredentialField {
            account,
            label,
            secret: control == FieldControl::Secret,
            hint: hint.to_owned(),
            choices,
            section,
            control,
            default_value: default_value.to_owned(),
            endpoint_presets,
        });
    };

    if auth == "volcengine" {
        add(
            "volcengine.service",
            "settings.providers.volcengineServiceLabel",
            FieldControl::Select,
            FieldSection::Connection,
            "standard",
            "standard",
            vec!["standard".into(), "agent_plan".into()],
            Vec::new(),
        );
        add(
            "volcengine.auth_mode",
            "settings.providers.volcengineAuthModeLabel",
            FieldControl::Select,
            FieldSection::Connection,
            "app_id_token",
            "app_id_token",
            vec!["app_id_token".into(), "api_key".into()],
            Vec::new(),
        );
        add(
            "volcengine.app_key",
            "settings.providers.volcengineAppKeyLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
        add(
            "volcengine.access_key",
            "settings.providers.volcengineAccessKeyLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
        add(
            "volcengine.api_key",
            "settings.providers.volcengineApiKeyLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
        add(
            "volcengine.resource_id",
            "settings.providers.volcengineResourceIdLabel",
            FieldControl::Text,
            FieldSection::Model,
            "volc.seedasr.sauc.duration",
            "volc.seedasr.sauc.duration",
            vec![
                "volc.seedasr.sauc.duration".into(),
                "volc.bigasr.sauc.duration".into(),
            ],
            Vec::new(),
        );
        return out;
    }

    if auth == "xfyun" {
        add(
            "xfyun.app_id",
            "settings.providers.xfyunAppIdLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
        add(
            "xfyun.api_key",
            "settings.providers.xfyunApiKeyLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
        return out;
    }

    // Protocol & service tier appear right above API key in the Connection section (matching React & Image #1).
    let provider_type = string(descriptor, "providerType");
    if kind == "llm" {
        let formats: Vec<String> = items(&descriptor["supportedRequestFormats"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if !formats.is_empty() {
            let default_fmt = string(descriptor, "defaultRequestFormat");
            add(
                "ark.request_format",
                "settings.providers.requestFormatLabel",
                FieldControl::Select,
                FieldSection::Connection,
                default_fmt,
                default_fmt,
                formats,
                Vec::new(),
            );
        }
        if matches!(provider_type, "ark" | "openai") {
            add(
                "ark.service_tier",
                if provider_type == "openai" {
                    "settings.providers.openaiServiceTierLabel"
                } else {
                    "settings.providers.serviceTierLabel"
                },
                FieldControl::Toggle,
                FieldSection::Connection,
                "fast",
                "",
                vec!["fast".into()],
                Vec::new(),
            );
        }
    } else if kind == "asr" && provider_type == "bailian" {
        add(
            "asr.protocol",
            "settings.providers.bailianProtocolLabel",
            FieldControl::Select,
            FieldSection::Connection,
            "auto",
            "auto",
            vec![
                "auto".into(),
                "dashscope-realtime".into(),
                "qwen-realtime".into(),
                "multimodal".into(),
                "qwen-multimodal".into(),
                "async-transcription".into(),
            ],
            Vec::new(),
        );
    }

    if auth == "tencent_cloud" {
        for (account, label) in [
            (
                "tencent_cloud.app_id",
                "settings.providers.tencentCloudAppIdLabel",
            ),
            (
                "tencent_cloud.secret_id",
                "settings.providers.tencentCloudSecretIdLabel",
            ),
            (
                "tencent_cloud.secret_key",
                "settings.providers.tencentCloudSecretKeyLabel",
            ),
        ] {
            add(
                account,
                label,
                FieldControl::Secret,
                FieldSection::Connection,
                "",
                "",
                Vec::new(),
                Vec::new(),
            );
        }
    } else {
        let (key_account, endpoint_account) = match kind {
            "llm" => ("ark.api_key", "ark.endpoint"),
            "omni" => ("omni.api_key", "omni.endpoint"),
            _ => ("asr.api_key", "asr.endpoint"),
        };
        let key_label = if auth == "endpoint_model_optional_api_key" {
            "settings.providers.apiKeyOptionalLabel"
        } else {
            "settings.providers.apiKeyLabel"
        };
        add(
            key_account,
            key_label,
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
        let default_endpoint = string(descriptor, "defaultEndpoint");
        let presets: Vec<EndpointPreset> = items(&descriptor["endpointPresets"])
            .iter()
            .filter_map(|preset| {
                let endpoint = string(preset, "endpoint");
                if endpoint.is_empty() {
                    return None;
                }
                let label = string(preset, "name");
                Some(EndpointPreset {
                    label: if label.is_empty() {
                        endpoint.to_owned()
                    } else {
                        label.to_owned()
                    },
                    endpoint: endpoint.to_owned(),
                })
            })
            .collect();
        let choice_endpoints: Vec<String> = presets.iter().map(|p| p.endpoint.clone()).collect();
        add(
            endpoint_account,
            "settings.providers.baseUrlLabel",
            FieldControl::Text,
            FieldSection::Connection,
            default_endpoint,
            default_endpoint,
            choice_endpoints,
            presets,
        );
    }

    if kind == "llm"
        && matches!(
            provider_type,
            "custom" | "custom_responses" | "custom_messages"
        )
    {
        add(
            "ark.extra_headers",
            "settings.providers.extraHeadersLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
    } else if kind == "omni" {
        add(
            "omni.extra_headers",
            "settings.providers.extraHeadersLabel",
            FieldControl::Secret,
            FieldSection::Connection,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
    }

    // Model section fields
    let default_model = string(descriptor, "defaultModel");
    add(
        match kind {
            "llm" => "ark.model_id",
            "omni" => "omni.model",
            _ => "asr.model",
        },
        "settings.providers.modelLabel",
        FieldControl::Text,
        FieldSection::Model,
        default_model,
        default_model,
        items(&descriptor["staticModels"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Vec::new(),
    );

    if kind == "llm" {
        if matches!(
            provider_type,
            "custom" | "custom_responses" | "custom_messages"
        ) {
            add(
                "ark.temperature",
                "settings.providers.temperatureLabel",
                FieldControl::Text,
                FieldSection::Model,
                "0–2",
                "",
                Vec::new(),
                Vec::new(),
            );
            add(
                "ark.max_tokens",
                "settings.providers.maxTokensLabel",
                FieldControl::Text,
                FieldSection::Model,
                "8192",
                "",
                Vec::new(),
                Vec::new(),
            );
        }
        if provider_type == "custom_messages"
            || items(&descriptor["supportedRequestFormats"])
                .iter()
                .any(|f| f == "messages")
        {
            add(
                "ark.messages_thinking",
                "settings.providers.messagesThinkingLabel",
                FieldControl::Select,
                FieldSection::Model,
                "adaptive",
                "",
                vec!["adaptive".into(), "budget".into()],
                Vec::new(),
            );
            add(
                "ark.thinking_budget",
                "settings.providers.thinkingBudgetLabel",
                FieldControl::Text,
                FieldSection::Model,
                "1024",
                "",
                Vec::new(),
                Vec::new(),
            );
        }
    } else if kind == "omni" {
        add(
            "omni.temperature",
            "settings.providers.temperatureLabel",
            FieldControl::Text,
            FieldSection::Model,
            "0–2",
            "",
            Vec::new(),
            Vec::new(),
        );
        add(
            "omni.realtime_options",
            "settings.providers.realtimeOptions.authLabel",
            FieldControl::Text,
            FieldSection::Model,
            "{}",
            "",
            Vec::new(),
            Vec::new(),
        );
    } else if provider_type == "bailian" {
        add(
            "asr.vocabulary_id",
            "settings.providers.bailianVocabularyIdLabel",
            FieldControl::Text,
            FieldSection::Model,
            "",
            "",
            Vec::new(),
            Vec::new(),
        );
    }
    out
}

/// Validates a credential field draft and returns an i18n error key when invalid.
pub fn validate_field(account: &str, value: &str, choices: &[String]) -> Option<&'static str> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ok = match account {
        "ark.temperature" | "omni.temperature" => trimmed
            .parse::<f64>()
            .is_ok_and(|v| (0.0..=2.0).contains(&v)),
        "ark.max_tokens" => trimmed.parse::<u32>().is_ok_and(|limit| limit > 0),
        "ark.thinking_budget" => trimmed.parse::<u32>().is_ok_and(|limit| limit >= 1024),
        "ark.messages_thinking"
        | "ark.service_tier"
        | "volcengine.service"
        | "volcengine.auth_mode"
        | "asr.protocol" => choices.iter().any(|choice| choice == trimmed),
        "ark.request_format" => matches!(trimmed, "chat_completions" | "responses" | "messages"),
        "omni.realtime_options" => {
            serde_json::from_str::<Value>(trimmed).is_ok_and(|options| options.is_object())
        }
        _ => true,
    };
    if ok {
        return None;
    }
    Some(match account {
        "ark.thinking_budget" => "settings.providers.llmThinkingBudgetInvalid",
        "ark.max_tokens" => "settings.providers.llmTokenLimitInvalid",
        "ark.request_format" => "settings.providers.llmRequestFormatInvalid",
        "ark.messages_thinking" => "settings.providers.llmThinkingModeInvalid",
        "ark.service_tier" => "settings.providers.llmServiceTierInvalid",
        "ark.temperature" | "omni.temperature" => "settings.providers.temperaturePlaceholder",
        _ => "common.operationFailed",
    })
}

/// Friendly display label for protocol / enum option values.
pub fn choice_label(account: &str, value: &str) -> Option<&'static str> {
    match (account, value) {
        ("ark.request_format", "chat_completions") => Some("Chat Completions"),
        ("ark.request_format", "responses") => Some("Responses"),
        ("ark.request_format", "messages") => Some("Messages (Anthropic)"),
        ("volcengine.service", "agent_plan") => Some("Agent Plan"),
        ("asr.protocol", "websocket") => Some("WebSocket"),
        ("asr.protocol", "http") => Some("HTTP"),
        ("asr.protocol", "realtime") => Some("Realtime"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn includes_bailian_protocol_and_skips_local_none_auth() {
        let bailian = json!({ "providerType": "bailian", "authRequirement": "api_key" });
        let f = fields("asr", &bailian);
        assert!(f.iter().any(|item| item.account == "asr.protocol"));
        let local = json!({ "providerType": "apple-speech", "authRequirement": "none" });
        assert!(fields("asr", &local).is_empty());
    }

    #[test]
    fn ark_llm_fields_place_protocol_and_fast_toggle_in_connection_section() {
        let ark = json!({
            "providerType": "ark",
            "authRequirement": "api_key",
            "defaultEndpoint": "https://ark.cn-beijing.volces.com/api/v3",
            "defaultRequestFormat": "chat_completions",
            "supportedRequestFormats": ["chat_completions", "responses"],
            "endpointPresets": [{"name": "Coding Plan", "endpoint": "https://ark.cn-beijing.volces.com/api/coding/v3"}]
        });
        let f = fields("llm", &ark);
        let accounts: Vec<_> = f.iter().map(|i| i.account).collect();
        assert_eq!(
            accounts,
            vec![
                "ark.request_format",
                "ark.service_tier",
                "ark.api_key",
                "ark.endpoint",
                "ark.model_id",
            ]
        );
        assert_eq!(f[0].control, FieldControl::Select);
        assert_eq!(f[1].control, FieldControl::Toggle);
        assert_eq!(f[2].control, FieldControl::Secret);
        assert_eq!(f[3].endpoint_presets.len(), 1);
        assert_eq!(f[4].section, FieldSection::Model);
    }

    #[test]
    fn validates_numeric_and_protocol_constraints() {
        assert_eq!(validate_field("ark.temperature", "0.7", &[]), None);
        assert!(validate_field("ark.temperature", "3.5", &[]).is_some());
        assert_eq!(validate_field("ark.request_format", "responses", &[]), None);
        assert!(validate_field("ark.request_format", "xml", &[]).is_some());
        assert_eq!(choice_label("ark.request_format", "chat_completions"), Some("Chat Completions"));
    }
}
