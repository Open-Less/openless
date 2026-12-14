//! Provider credential field schema decoupled from the egui UI.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialField {
    pub account: &'static str,
    pub label: &'static str,
    pub secret: bool,
    pub hint: String,
    pub choices: Vec<String>,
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
    let mut out = Vec::new();
    let mut add = |account, label, secret, hint: &str, choices: Vec<String>| {
        out.push(CredentialField {
            account,
            label,
            secret,
            hint: hint.to_owned(),
            choices,
        });
    };
    if kind == "deepseek" {
        return out;
    }
    if auth == "volcengine" {
        for (account, label, secret, choices) in [
            (
                "volcengine.service",
                "settings.providers.volcengineServiceLabel",
                false,
                vec!["standard".into(), "agent_plan".into()],
            ),
            (
                "volcengine.auth_mode",
                "settings.providers.volcengineAuthModeLabel",
                false,
                vec!["app_id_token".into(), "api_key".into()],
            ),
            (
                "volcengine.app_key",
                "settings.providers.volcengineAppKeyLabel",
                true,
                Vec::new(),
            ),
            (
                "volcengine.access_key",
                "settings.providers.volcengineAccessKeyLabel",
                true,
                Vec::new(),
            ),
            (
                "volcengine.api_key",
                "settings.providers.volcengineApiKeyLabel",
                true,
                Vec::new(),
            ),
            (
                "volcengine.resource_id",
                "settings.providers.volcengineResourceIdLabel",
                false,
                vec!["volc.bigasr.sauc.duration".into()],
            ),
        ] {
            add(account, label, secret, "", choices);
        }
        return out;
    }
    if auth == "xfyun" {
        add("xfyun.app_id", "settings.providers.xfyunAppIdLabel", true, "", Vec::new());
        add("xfyun.api_key", "settings.providers.xfyunApiKeyLabel", true, "", Vec::new());
        return out;
    }
    if auth == "tencent_cloud" {
        for (account, label) in [
            ("tencent_cloud.app_id", "settings.providers.tencentCloudAppIdLabel"),
            ("tencent_cloud.secret_id", "settings.providers.tencentCloudSecretIdLabel"),
            ("tencent_cloud.secret_key", "settings.providers.tencentCloudSecretKeyLabel"),
        ] {
            add(account, label, true, "", Vec::new());
        }
    } else {
        let (key, endpoint) = match kind {
            "llm" => ("ark.api_key", "ark.endpoint"),
            "omni" => ("omni.api_key", "omni.endpoint"),
            _ => ("asr.api_key", "asr.endpoint"),
        };
        add(key, "settings.providers.apiKeyLabel", true, "", Vec::new());
        let presets = items(&descriptor["endpointPresets"])
            .iter()
            .map(|preset| string(preset, "endpoint").to_owned())
            .collect();
        add(
            endpoint,
            "settings.providers.baseUrlLabel",
            false,
            string(descriptor, "defaultEndpoint"),
            presets,
        );
    }
    add(
        match kind {
            "llm" => "ark.model_id",
            "omni" => "omni.model",
            _ => "asr.model",
        },
        "settings.providers.modelLabel",
        false,
        string(descriptor, "defaultModel"),
        items(&descriptor["staticModels"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    );
    if kind == "llm" {
        add(
            "ark.request_format",
            "settings.providers.requestFormatLabel",
            false,
            string(descriptor, "defaultRequestFormat"),
            items(&descriptor["supportedRequestFormats"])
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        );
        if matches!(string(descriptor, "providerType"), "ark" | "openai") {
            add(
                "ark.service_tier",
                if string(descriptor, "providerType") == "openai" {
                    "settings.providers.openaiServiceTierLabel"
                } else {
                    "settings.providers.serviceTierLabel"
                },
                false,
                "fast",
                vec!["fast".into()],
            );
        }
        add("ark.extra_headers", "settings.providers.extraHeadersLabel", true, "", Vec::new());
        add("ark.temperature", "settings.providers.temperatureLabel", false, "0–2", Vec::new());
        add("ark.max_tokens", "settings.providers.maxTokensLabel", false, "8192", Vec::new());
        add(
            "ark.messages_thinking",
            "settings.providers.messagesThinkingLabel",
            false,
            "adaptive",
            vec!["adaptive".into(), "budget".into()],
        );
        add("ark.thinking_budget", "settings.providers.thinkingBudgetLabel", false, "1024", Vec::new());
    } else if kind == "omni" {
        add("omni.extra_headers", "settings.providers.extraHeadersLabel", true, "", Vec::new());
        add("omni.temperature", "settings.providers.temperatureLabel", false, "0–2", Vec::new());
        add(
            "omni.realtime_options",
            "settings.providers.realtimeOptions.authLabel",
            false,
            "{}",
            Vec::new(),
        );
    } else {
        if string(descriptor, "providerType") == "bailian" {
            add(
                "asr.protocol",
                "settings.providers.bailianProtocolLabel",
                false,
                "websocket",
                vec!["websocket".into(), "http".into(), "realtime".into()],
            );
        }
        add(
            "asr.vocabulary_id",
            "settings.providers.bailianVocabularyIdLabel",
            false,
            "",
            Vec::new(),
        );
    }
    out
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
}
