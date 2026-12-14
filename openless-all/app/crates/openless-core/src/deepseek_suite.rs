//! Dedicated credentials and routing for the DeepSeek pipeline.
use crate::credentials::{CredentialKey, CredentialNamespace, CredentialStore};
use crate::dictation_context::ProviderInvocation;
use crate::errors::{BackendError, BackendErrorCode};
use crate::shared_types::{CredentialsStatus, PipelineMode, UserPreferences};
use serde::{Deserialize, Serialize};

pub const CONFIG_ACCOUNT: &str = "deepseek_suite.config";
pub const CHANNEL_ID: &str = "__deepseek_suite__";
pub const ENDPOINT: &str = "https://api.deepseek.com/v1";
pub const MODEL: &str = "deepseek-flash";
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeepSeekSuiteConfig {
    pub api_key: String,
    pub voice: String,
}
impl Default for DeepSeekSuiteConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            voice: "stella".into(),
        }
    }
}
impl DeepSeekSuiteConfig {
    pub fn parse(raw: &str) -> Result<Self, BackendError> {
        let value: Self = serde_json::from_str(raw).map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "Invalid DeepSeek suite configuration",
            )
        })?;
        if !matches!(value.voice.as_str(), "stella" | "tide") {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "Unknown DeepSeek voice",
            ));
        }
        Ok(value)
    }
    pub async fn load(store: &dyn CredentialStore) -> Result<Self, BackendError> {
        let key = CredentialKey::new(CredentialNamespace::Application, None, CONFIG_ACCOUNT)?;
        match store.read(key).await? {
            Some(raw) => Self::parse(raw.expose_secret()),
            None => Ok(Self::default()),
        }
    }
    pub fn configured(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    pub fn validate(&self) -> Result<(), BackendError> {
        if !matches!(self.voice.as_str(), "stella" | "tide") {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "Unknown DeepSeek voice",
            ));
        }
        Ok(())
    }

    pub async fn save(&self, store: &dyn CredentialStore) -> Result<(), BackendError> {
        self.validate()?;
        let key = CredentialKey::new(CredentialNamespace::Application, None, CONFIG_ACCOUNT)?;
        let serialized = serde_json::to_string(self).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "Failed to serialize DeepSeek suite configuration",
            )
        })?;
        store.write(key, crate::SecretValue::new(serialized)).await
    }

    /// Loads `deepseek_suite.config`, or migrates an active official DeepSeek LLM channel key
    /// on first access (matching React `ensureDeepSeekSuiteConfig`). Returns `(config, migrated)`.
    pub async fn load_or_migrate(
        store: &dyn CredentialStore,
    ) -> Result<(Self, bool), BackendError> {
        let key = CredentialKey::new(CredentialNamespace::Application, None, CONFIG_ACCOUNT)?;
        if let Some(raw) = store.read(key.clone()).await? {
            return Ok((Self::parse(raw.expose_secret())?, false));
        }
        let mut channels = store.list_channels(crate::ChannelKind::Llm).await?;
        channels.retain(|c| c.enabled && c.provider_type == "deepseek");
        channels.sort_by_key(|c| c.order);
        for channel in channels {
            let endpoint_key = CredentialKey::new(
                CredentialNamespace::Llm,
                Some(channel.id.clone()),
                "ark.endpoint",
            )?;
            let endpoint = store
                .read(endpoint_key.clone())
                .await?
                .map(|v| v.into_exposed())
                .unwrap_or_default();
            if !is_official_endpoint(&endpoint) {
                continue;
            }
            let api_key_key = CredentialKey::new(
                CredentialNamespace::Llm,
                Some(channel.id.clone()),
                "ark.api_key",
            )?;
            let Some(secret) = store.read(api_key_key).await? else {
                continue;
            };
            let trimmed = secret.expose_secret().trim().to_owned();
            if trimmed.is_empty() {
                continue;
            }
            // Re-check before persisting in case another caller saved concurrently.
            if let Some(existing) = store.read(key.clone()).await? {
                return Ok((Self::parse(existing.expose_secret())?, false));
            }
            let migrated = Self {
                api_key: trimmed,
                ..Self::default()
            };
            migrated.save(store).await?;
            return Ok((migrated, true));
        }
        Ok((Self::default(), false))
    }
}

pub fn is_official_endpoint(endpoint: &str) -> bool {
    let raw = if endpoint.trim().is_empty() {
        ENDPOINT
    } else {
        endpoint.trim()
    };
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str() == Some("api.deepseek.com")
        && url.port_or_known_default() == Some(443)
        && matches!(url.path().trim_end_matches('/'), "" | "/v1")
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}
pub fn invocation(asr: bool) -> ProviderInvocation {
    let mut provider = ProviderInvocation::new(CHANNEL_ID, "deepseek");
    provider.model = Some(if asr { "deepseek-asr" } else { MODEL }.into());
    provider
}
pub async fn credentials_status(
    store: &dyn CredentialStore,
    preferences: UserPreferences,
) -> Result<CredentialsStatus, BackendError> {
    if preferences.pipeline_mode != PipelineMode::Deepseek {
        return store.status(preferences).await;
    }
    let configured = DeepSeekSuiteConfig::load(store).await?.configured();
    Ok(CredentialsStatus {
        pipeline_mode: PipelineMode::Deepseek,
        active_asr_provider: "deepseek".into(),
        active_llm_provider: "deepseek".into(),
        asr_configured: configured,
        llm_configured: configured,
        ark_configured: configured,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemoryCredentialStore, SecretValue};
    #[tokio::test]
    async fn suite_configuration_is_independent_of_traditional_channels() {
        let store = InMemoryCredentialStore::default();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some("deepseek".into()),
                    "ark.api_key",
                )
                .unwrap(),
                SecretValue::new("traditional-key"),
            )
            .await
            .unwrap();
        assert!(!DeepSeekSuiteConfig::load(&store)
            .await
            .unwrap()
            .configured());
        let key =
            CredentialKey::new(CredentialNamespace::Application, None, CONFIG_ACCOUNT).unwrap();
        store
            .write(
                key,
                SecretValue::new(r#"{"apiKey":"suite-key","voice":"tide"}"#),
            )
            .await
            .unwrap();
        let suite = DeepSeekSuiteConfig::load(&store).await.unwrap();
        assert_eq!(suite.api_key, "suite-key");
        assert_eq!(suite.voice, "tide");
        let prefs = UserPreferences {
            pipeline_mode: PipelineMode::Deepseek,
            ..Default::default()
        };
        let status = credentials_status(&store, prefs).await.unwrap();
        assert!(status.asr_configured && status.llm_configured && !status.omni_configured);
        assert_eq!(status.pipeline_mode, PipelineMode::Deepseek);
        assert_eq!(invocation(true).provider_id, CHANNEL_ID);
    }
    #[test]
    fn selected_pipeline_survives_a_store_reopen() {
        let directory =
            std::env::temp_dir().join(format!("openless-pipeline-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&directory).unwrap();
        let path = directory.join("preferences.json");
        for mode in [
            PipelineMode::Traditional,
            PipelineMode::Multimodal,
            PipelineMode::Deepseek,
        ] {
            let store =
                crate::PreferencesStore::open(&path, &crate::PlatformProfile::portable()).unwrap();
            store
                .set(UserPreferences {
                    pipeline_mode: mode,
                    multimodal_pipeline_enabled: true,
                    ..Default::default()
                })
                .unwrap();
            drop(store);
            assert_eq!(
                crate::PreferencesStore::open(&path, &crate::PlatformProfile::portable())
                    .unwrap()
                    .get()
                    .pipeline_mode,
                mode
            );
        }
        let _ = crate::fs_ops::remove_dir_all(directory);
    }
    #[test]
    fn all_three_pipeline_choices_survive_preferences_roundtrip() {
        for mode in [
            PipelineMode::Traditional,
            PipelineMode::Multimodal,
            PipelineMode::Deepseek,
        ] {
            let prefs = UserPreferences {
                pipeline_mode: mode,
                multimodal_pipeline_enabled: true,
                ..Default::default()
            };
            let restored: UserPreferences =
                serde_json::from_value(serde_json::to_value(prefs).unwrap()).unwrap();
            assert_eq!(
                crate::shared_types::effective_pipeline_mode(
                    restored.multimodal_pipeline_enabled,
                    restored.pipeline_mode
                ),
                mode
            );
        }
        assert_eq!(
            crate::shared_types::effective_pipeline_mode(false, PipelineMode::Deepseek),
            PipelineMode::Deepseek
        );
    }
}
