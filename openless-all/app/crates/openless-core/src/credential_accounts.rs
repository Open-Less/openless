//! Shared credential namespaces and persistent Keychain account names.
use crate::credentials::{CredentialKey, CredentialNamespace};
use crate::{BackendError, BackendErrorCode};

pub const MARKETPLACE_GITHUB_TOKEN_ACCOUNT: &str = "github.oauth_token";

/// Persisted account identifiers must remain stable across upgrades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialAccount {
    VolcengineAppKey,
    VolcengineAccessKey,
    VolcengineResourceId,
    VolcengineService,
    VolcengineAuthMode,
    VolcengineApiKey,
    ArkApiKey,
    ArkModelId,
    ArkEndpoint,
    AsrApiKey,
    AsrEndpoint,
    AsrModel,
    AsrVocabularyId,
    AsrAdvancedConfig,
    XfyunAppId,
    XfyunApiKey,
    TencentCloudAppId,
    TencentCloudSecretId,
    TencentCloudSecretKey,
    OmniApiKey,
    OmniEndpoint,
    OmniModel,
}

impl CredentialAccount {
    pub fn keyring_account(self) -> &'static str {
        match self {
            Self::VolcengineAppKey => "volcengine.app_key",
            Self::VolcengineAccessKey => "volcengine.access_key",
            Self::VolcengineResourceId => "volcengine.resource_id",
            Self::VolcengineService => "volcengine.service",
            Self::VolcengineAuthMode => "volcengine.auth_mode",
            Self::VolcengineApiKey => "volcengine.api_key",
            Self::ArkApiKey => "ark.api_key",
            Self::ArkModelId => "ark.model_id",
            Self::ArkEndpoint => "ark.endpoint",
            Self::AsrApiKey => "asr.api_key",
            Self::AsrEndpoint => "asr.endpoint",
            Self::AsrModel => "asr.model",
            Self::AsrVocabularyId => "asr.vocabulary_id",
            Self::AsrAdvancedConfig => "asr.advanced_config",
            Self::XfyunAppId => "xfyun.app_id",
            Self::XfyunApiKey => "xfyun.api_key",
            Self::TencentCloudAppId => "tencent_cloud.app_id",
            Self::TencentCloudSecretId => "tencent_cloud.secret_id",
            Self::TencentCloudSecretKey => "tencent_cloud.secret_key",
            Self::OmniApiKey => "omni.api_key",
            Self::OmniEndpoint => "omni.endpoint",
            Self::OmniModel => "omni.model",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "volcengine.app_key" => Self::VolcengineAppKey,
            "volcengine.access_key" => Self::VolcengineAccessKey,
            "volcengine.resource_id" => Self::VolcengineResourceId,
            "volcengine.service" => Self::VolcengineService,
            "volcengine.auth_mode" => Self::VolcengineAuthMode,
            "volcengine.api_key" => Self::VolcengineApiKey,
            "ark.api_key" => Self::ArkApiKey,
            "ark.model_id" => Self::ArkModelId,
            "ark.endpoint" => Self::ArkEndpoint,
            "asr.api_key" => Self::AsrApiKey,
            "asr.endpoint" => Self::AsrEndpoint,
            "asr.model" => Self::AsrModel,
            "asr.vocabulary_id" => Self::AsrVocabularyId,
            "asr.advanced_config" => Self::AsrAdvancedConfig,
            "xfyun.app_id" => Self::XfyunAppId,
            "xfyun.api_key" => Self::XfyunApiKey,
            "tencent_cloud.app_id" => Self::TencentCloudAppId,
            "tencent_cloud.secret_id" => Self::TencentCloudSecretId,
            "tencent_cloud.secret_key" => Self::TencentCloudSecretKey,
            "omni.api_key" => Self::OmniApiKey,
            "omni.endpoint" => Self::OmniEndpoint,
            "omni.model" => Self::OmniModel,
            _ => return None,
        })
    }

    fn namespace(self) -> CredentialNamespace {
        match self {
            Self::ArkApiKey | Self::ArkModelId | Self::ArkEndpoint => CredentialNamespace::Llm,
            Self::OmniApiKey | Self::OmniEndpoint | Self::OmniModel => CredentialNamespace::Omni,
            _ => CredentialNamespace::Asr,
        }
    }
}

/// Resolve a stored account name within its provider namespace.
pub fn credential_key(
    account: &str,
    provider: Option<String>,
) -> Result<CredentialKey, BackendError> {
    let namespace = if crate::llm_protocol::CONFIG_ACCOUNTS.contains(&account)
        || account == crate::credentials::LLM_EXTRA_HEADERS_ACCOUNT
        || account == crate::credentials::LLM_TEMPERATURE_ACCOUNT
    {
        CredentialNamespace::Llm
    } else if account == crate::credentials::OMNI_EXTRA_HEADERS_ACCOUNT
        || account == crate::credentials::OMNI_TEMPERATURE_ACCOUNT
        || account == crate::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT
    {
        CredentialNamespace::Omni
    } else if account == MARKETPLACE_GITHUB_TOKEN_ACCOUNT {
        CredentialNamespace::Marketplace
    } else if account == crate::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT
        || account == crate::deepseek_suite::CONFIG_ACCOUNT
        || account == crate::qa_service::standalone::ASK_MODEL_CONFIG_ACCOUNT
        || account == "web_search.config"
    {
        CredentialNamespace::Application
    } else {
        CredentialAccount::parse(account)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    format!("unknown credential account: {account}"),
                )
            })?
            .namespace()
    };
    CredentialKey::new(namespace, provider, account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names_round_trip() {
        for account in [
            "volcengine.app_key",
            "ark.api_key",
            "asr.api_key",
            "xfyun.app_id",
            "tencent_cloud.secret_key",
            "omni.model",
        ] {
            let parsed = CredentialAccount::parse(account).expect(account);
            assert_eq!(parsed.keyring_account(), account);
        }
    }

    #[test]
    fn namespaces_follow_the_account_family() {
        let llm = credential_key("ark.api_key", None).unwrap();
        let asr = credential_key("asr.api_key", None).unwrap();
        let omni = credential_key("omni.api_key", None).unwrap();
        assert_eq!(llm.namespace, CredentialNamespace::Llm);
        assert_eq!(asr.namespace, CredentialNamespace::Asr);
        assert_eq!(omni.namespace, CredentialNamespace::Omni);
        let realtime = credential_key(crate::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT, Some("openai-realtime".into())).unwrap();
        assert_eq!(realtime.namespace, CredentialNamespace::Omni);
        assert_eq!(realtime.provider_id.as_deref(), Some("openai-realtime"));
    }

    #[test]
    fn application_configs_match_their_shared_service_namespace() {
        for account in [
            crate::deepseek_suite::CONFIG_ACCOUNT,
            crate::qa_service::standalone::ASK_MODEL_CONFIG_ACCOUNT,
            "web_search.config",
        ] {
            let key = credential_key(account, None).unwrap();
            assert_eq!(key.namespace, CredentialNamespace::Application);
            assert!(key.provider_id.is_none());
        }
    }

    #[test]
    fn unknown_accounts_are_rejected() {
        assert!(credential_key("nope.nothing", None).is_err());
    }
}
