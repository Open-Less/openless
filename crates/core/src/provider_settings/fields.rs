//! Parse bound values before a change can leave a provider draft.
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;

pub type ProviderFields = BTreeMap<&'static str, SecretValue>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldError {
    MissingInput,
    ContextWindow,
    TokenLimit,
    ThinkingBudget,
    RequestFormat,
    Headers,
    ProtocolHeaderConflict,
    Temperature,
    Endpoint,
    Options,
}

pub(super) fn value<'a>(fields: &'a ProviderFields, key: &str) -> &'a str {
    fields.get(key).map_or("", SecretValue::expose_secret)
}

pub(super) fn validate(
    scope: &ProviderScope,
    fields: &ProviderFields,
) -> Result<Option<u32>, FieldError> {
    let window = if scope.kind() == Some(Kind::Llm) {
        llm_protocol::parse_context_limit(value(fields, llm_protocol::CONTEXT_WINDOW_ACCOUNT))
            .map_err(|_| FieldError::ContextWindow)?
    } else {
        None
    };
    let mut protocol = llm_protocol::LlmProtocolConfig {
        format: llm_protocol::LlmRequestFormat::default_for(scope.provider_id()),
        ..Default::default()
    };
    if scope.kind() == Some(Kind::Llm)
        && llm_protocol::LlmRequestFormat::selectable(scope.provider_id())
    {
        for key in llm_protocol::CONFIG_ACCOUNTS {
            if protocol.apply(key, value(fields, key)).is_err() {
                return Err(match key {
                    "ark.max_tokens" => FieldError::TokenLimit,
                    "ark.thinking_budget" => FieldError::ThinkingBudget,
                    _ => FieldError::RequestFormat,
                });
            }
        }
        protocol
            .validate()
            .map_err(|_| FieldError::ThinkingBudget)?;
    }
    for (&key, raw) in fields {
        let text = raw.expose_secret();
        match key {
            credentials::ASR_ADVANCED_CONFIG_ACCOUNT
            | credentials::OMNI_REALTIME_OPTIONS_ACCOUNT => {
                validate_options(key, text)?;
            }
            credentials::LLM_EXTRA_HEADERS_ACCOUNT | credentials::OMNI_EXTRA_HEADERS_ACCOUNT
                if !text.trim().is_empty() =>
            {
                let headers =
                    provider_rules::parse_extra_headers(text).map_err(|_| FieldError::Headers)?;
                protocol
                    .validate_headers(&headers)
                    .map_err(|_| FieldError::ProtocolHeaderConflict)?;
            }
            credentials::LLM_TEMPERATURE_ACCOUNT | credentials::OMNI_TEMPERATURE_ACCOUNT => {
                crate::parse_temperature(text).map_err(|_| FieldError::Temperature)?;
            }
            credentials::LLM_ENDPOINT_ACCOUNT
            | credentials::ASR_ENDPOINT_ACCOUNT
            | credentials::OMNI_ENDPOINT_ACCOUNT
                if !text.trim().is_empty() =>
            {
                let parsed = url::Url::parse(text.trim()).map_err(|_| FieldError::Endpoint)?;
                if !matches!(parsed.scheme(), "https" | "wss" | "http" | "ws")
                    || parsed.host_str().is_none()
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                {
                    return Err(FieldError::Endpoint);
                }
            }
            _ => {}
        }
    }
    Ok(window)
}

fn validate_options(key: &str, text: &str) -> Result<(), FieldError> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let valid = if key == credentials::OMNI_REALTIME_OPTIONS_ACCOUNT {
        crate::omni::realtime_options::RealtimeOptions::parse(text).is_ok()
    } else {
        serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_object())
    };
    valid.then_some(()).ok_or(FieldError::Options)
}

pub(super) fn option_values(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| serde_json::json!({}))
}

pub(super) fn patch_option(raw: &str, key: &str, value: Value) -> Result<String, FieldError> {
    let mut config = if raw.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(raw).map_err(|_| FieldError::Options)?
    };
    let map = config.as_object_mut().ok_or(FieldError::Options)?;
    map.insert(key.into(), value);
    Ok(config.to_string())
}

pub(super) fn chunk_duration(raw: &str) -> Result<Value, FieldError> {
    if raw.trim().is_empty() {
        return Ok(Value::Null);
    }
    raw.trim()
        .parse::<std::num::NonZeroU32>()
        .map(|n| n.get().into())
        .map_err(|_| FieldError::Options)
}

pub fn volcengine_auth(service: &str, mode: &str) -> (VolcengineService, VolcengineAuthMode) {
    let service = VolcengineService::parse(service).unwrap_or_default();
    (service, service.auth_mode(VolcengineAuthMode::parse(mode)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_advanced_settings_are_not_silently_replaced() {
        for key in [
            credentials::ASR_ADVANCED_CONFIG_ACCOUNT,
            credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
        ] {
            assert!(validate_options(key, "").is_ok());
            assert!(validate_options(key, "{}").is_ok());
            for raw in ["invalid", "[1]", "null", "{"] {
                assert_eq!(validate_options(key, raw), Err(FieldError::Options));
            }
        }
        assert!(validate_options(
            credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
            r#"{"authMode":"unknown"}"#
        )
        .is_err());
        assert!(validate_options(
            credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
            r#"{"authMode":"headers"}"#
        )
        .is_ok());

        assert_eq!(
            patch_option("[]", "ignored", Value::Null),
            Err(FieldError::Options)
        );
        assert_eq!(
            patch_option("bad", "ignored", Value::Null),
            Err(FieldError::Options)
        );
        let updated = patch_option(r#"{"x":1}"#, "y", true.into()).unwrap();
        assert_eq!(option_values(&updated), serde_json::json!({"x":1,"y":true}));
        assert_eq!(chunk_duration(" "), Ok(Value::Null));
        assert_eq!(chunk_duration(" 77 "), Ok(77.into()));
        assert!(chunk_duration("0").is_err());
    }
}
