//! Presentation text for capabilities supplied by the provider catalog.

use openless_core::provider_settings::ProviderCapability;

pub(super) fn capability_label(capability: ProviderCapability, chinese: bool) -> &'static str {
    match (capability, chinese) {
        (ProviderCapability::Local, true) => "本地运行",
        (ProviderCapability::Local, false) => "On-device",
        (ProviderCapability::Realtime, true) => "实时流式",
        (ProviderCapability::Realtime, false) => "Realtime",
        (ProviderCapability::MultiProtocol, true) => "多协议",
        (ProviderCapability::MultiProtocol, false) => "Multi-protocol",
        (ProviderCapability::ApiKeyOptional, true) => "密钥可选",
        (ProviderCapability::ApiKeyOptional, false) => "Key optional",
        (ProviderCapability::AccountSignIn, true) => "账号登录",
        (ProviderCapability::AccountSignIn, false) => "Account sign-in",
    }
}

pub(super) fn field_error(issue: super::FieldError) -> &'static str {
    use super::FieldError::*;
    match issue {
        MissingInput => "channelEditor.saveFailed",
        ContextWindow => "settings.providers.contextWindowInvalid",
        TokenLimit => "settings.providers.llmTokenLimitInvalid",
        ThinkingBudget => "settings.providers.llmThinkingBudgetInvalid",
        RequestFormat => "settings.providers.llmRequestFormatInvalid",
        Headers => "settings.channels.headersInvalid",
        ProtocolHeaderConflict => "settings.providers.llmProtocolHeaderConflict",
        Temperature => "settings.providers.temperaturePlaceholder",
        Endpoint => "settings.providers.endpointInvalid",
        Options => "settings.channels.optionsInvalid",
    }
}
