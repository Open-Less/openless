//! Application service layer decoupling GPUI views from credential vault transactions,
//! provider validation/model fetching, settings persistence, and Core domain error mapping.

use anyhow::{Context, Result};
use openless_core::{
    ChannelKind, CredentialKey, OpenLessBackend, ProviderKind, ProviderRequest, ProviderSlot,
    SecretValue, SettingsUpdateOptions, UserPreferences,
    credential_accounts::credential_key,
    deepseek_suite::DeepSeekSuiteConfig,
    llm_protocol::{self, LlmProtocolConfig, LlmRequestFormat, LlmServiceTier, MessagesThinking},
    omni::realtime_options::RealtimeOptions,
    provider_rules::{self, AdvancedAsrConfig, AuthRequirement, ProviderDescriptor},
    settings::NoopSettingsRuntime,
    shared_types::PipelineMode,
    web_search::{SearchProvider, WebSearchStoredConfig},
};
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::Path,
    time::Instant,
};

pub const VOLCENGINE_DEFAULT_RESOURCE_ID: &str = "volc.seedasr.sauc.duration";
pub const ASR_ADVANCED_CONFIG_ACCOUNT: &str = "asr.advanced_config";
pub const BAILIAN_PROTOCOLS: [&str; 6] = [
    "auto",
    "dashscope-realtime",
    "qwen-realtime",
    "multimodal",
    "qwen-multimodal",
    "async-transcription",
];

#[derive(Clone, Debug, Default)]
pub struct DeepSeekSuiteSnapshot {
    pub api_key: String,
    pub voice: String,
}

impl DeepSeekSuiteSnapshot {
    pub fn configured(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct ChannelCredentialsSnapshot {
    pub values: BTreeMap<String, String>,
    pub failed_accounts: Vec<&'static str>,
    pub volcengine_service: String,
    pub volcengine_auth_mode: String,
    pub llm_protocol: LlmProtocolConfig,
    pub bailian_protocol: String,
    pub asr_advanced: AdvancedAsrConfig,
    pub raw_asr_advanced: Option<String>,
    pub realtime_options: RealtimeOptions,
}

impl Default for ChannelCredentialsSnapshot {
    fn default() -> Self {
        Self {
            values: BTreeMap::new(),
            failed_accounts: Vec::new(),
            volcengine_service: "standard".into(),
            volcengine_auth_mode: "app_id_token".into(),
            llm_protocol: LlmProtocolConfig::default(),
            bailian_protocol: "auto".into(),
            asr_advanced: AdvancedAsrConfig::default(),
            raw_asr_advanced: None,
            realtime_options: RealtimeOptions::default(),
        }
    }
}

pub struct ChannelSaveRequest {
    pub kind: ProviderKind,
    /// Existing channel ID (for ASR/LLM) or provider ID (for Omni). Empty creates a new ASR/LLM channel.
    pub id: String,
    pub provider_type: String,
    pub original_provider_type: String,
    pub name: String,
    /// `(account, new_value_or_remove)` edits to apply atomically.
    pub credential_edits: Vec<(&'static str, Option<String>)>,
}

#[derive(Clone, Debug)]
pub enum ValidationOutcome {
    Passed { latency_ms: u32 },
    Failed { error: String },
}

pub async fn update_preferences(
    backend: &OpenLessBackend,
    edit: impl FnOnce(&mut UserPreferences),
) -> Result<()> {
    let (mut preferences, revision) = backend.settings_snapshot();
    edit(&mut preferences);
    let options = SettingsUpdateOptions::STRICT.at_revision(revision);
    let proxy = preferences.use_system_proxy;
    #[cfg(target_os = "linux")]
    if openless_linux_host::fcitx5_available() {
        let runtime = openless_linux_host::LinuxSettingsRuntime::hotkeys_only();
        backend.update_settings(preferences, options, &runtime)?;
    } else {
        backend.update_settings(preferences, options, &NoopSettingsRuntime)?;
    }
    #[cfg(not(target_os = "linux"))]
    backend.update_settings(preferences, options, &NoopSettingsRuntime)?;
    openless_core::net::set_use_system_proxy(proxy);
    Ok(())
}

pub async fn load_deepseek_suite(backend: &OpenLessBackend) -> Result<DeepSeekSuiteSnapshot> {
    let cfg = backend.load_deepseek_suite_config().await?;
    Ok(DeepSeekSuiteSnapshot {
        api_key: cfg.api_key,
        voice: cfg.voice,
    })
}

pub async fn save_deepseek_suite(
    backend: &OpenLessBackend,
    api_key: String,
    voice: String,
) -> Result<()> {
    let cfg = DeepSeekSuiteConfig { api_key, voice };
    backend.save_deepseek_suite_config(cfg).await?;
    Ok(())
}

pub async fn set_pipeline_mode(backend: &OpenLessBackend, mode: PipelineMode) -> Result<()> {
    if mode == PipelineMode::Deepseek {
        let _ = backend.load_deepseek_suite_config().await;
    }
    update_preferences(backend, |prefs| {
        prefs.pipeline_mode = mode;
        prefs.multimodal_pipeline_enabled = true;
    })
    .await
}

pub async fn load_channel_credentials(
    backend: &OpenLessBackend,
    descriptor: &ProviderDescriptor,
    channel_id: &str,
    accounts: &[&'static str],
) -> ChannelCredentialsSnapshot {
    let mut snap = ChannelCredentialsSnapshot::default();
    snap.llm_protocol.format = LlmRequestFormat::default_for(descriptor.provider_type.as_str());

    for &account in accounts {
        let result = async {
            let key = credential_key(account, Some(channel_id.to_owned()))?;
            backend.read_credential(key).await
        }
        .await;
        match result {
            Ok(Some(value)) => {
                let exposed = value.into_exposed();
                // Extra headers stored as empty `{}` should render cleanly as blank in the form.
                if account.ends_with(".extra_headers") && exposed.trim() == "{}" {
                    snap.values.insert(account.into(), String::new());
                } else {
                    snap.values.insert(account.into(), exposed);
                }
            }
            Ok(None) => {}
            Err(_) => snap.failed_accounts.push(account),
        }
    }

    if descriptor.auth_requirement == AuthRequirement::Volcengine {
        for account in ["volcengine.service", "volcengine.auth_mode"] {
            if let Ok(key) = credential_key(account, Some(channel_id.to_owned())) {
                match backend.read_credential(key).await {
                    Ok(Some(v)) => {
                        let val = v.into_exposed();
                        if account == "volcengine.service" && !val.trim().is_empty() {
                            snap.volcengine_service = val;
                        } else if account == "volcengine.auth_mode" && !val.trim().is_empty() {
                            snap.volcengine_auth_mode = val;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => snap.failed_accounts.push(account),
                }
            }
        }
    }

    if descriptor.kind == ProviderKind::Llm
        && !descriptor.supported_request_formats.is_empty()
    {
        for account in llm_protocol::CONFIG_ACCOUNTS {
            if let Ok(key) = credential_key(account, Some(channel_id.to_owned())) {
                match backend.read_credential(key).await {
                    Ok(Some(v)) => {
                        let _ = snap.llm_protocol.apply(account, v.expose_secret());
                    }
                    Ok(None) => {}
                    Err(_) => snap.failed_accounts.push(account),
                }
            }
        }
    }

    if descriptor.kind == ProviderKind::Asr
        && matches!(
            descriptor.provider_type.as_str(),
            "bailian" | "volcengine" | "openai-compatible" | "zenmux"
        )
    {
        if let Ok(key) = credential_key(ASR_ADVANCED_CONFIG_ACCOUNT, Some(channel_id.to_owned())) {
            match backend.read_credential(key).await {
                Ok(Some(v)) => {
                    let raw = v.into_exposed();
                    snap.bailian_protocol = read_bailian_protocol(Some(&raw));
                    snap.asr_advanced = provider_rules::parse_advanced_asr_config(Some(&raw));
                    snap.raw_asr_advanced = Some(raw);
                }
                Ok(None) => {}
                Err(_) => snap.failed_accounts.push(ASR_ADVANCED_CONFIG_ACCOUNT),
            }
        }
    }

    if descriptor.kind == ProviderKind::Omni
        && provider_rules::is_realtime_omni_provider(descriptor.provider_type.as_str())
    {
        if let Ok(key) = credential_key(
            openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
            Some(channel_id.to_owned()),
        ) {
            match backend.read_credential(key).await {
                Ok(Some(v)) => {
                    if let Ok(opts) = RealtimeOptions::parse(v.expose_secret()) {
                        snap.realtime_options = opts;
                    }
                }
                Ok(None) => {}
                Err(_) => snap
                    .failed_accounts
                    .push(openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT),
            }
        }
    }

    snap
}

pub fn read_bailian_protocol(raw: Option<&str>) -> String {
    let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else {
        return "auto".into();
    };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return "auto".into();
    };
    map.get("bailianProtocol")
        .and_then(serde_json::Value::as_str)
        .filter(|p| BAILIAN_PROTOCOLS.contains(p))
        .unwrap_or("auto")
        .to_owned()
}

pub fn serialize_asr_advanced_config(
    previous_raw: Option<&str>,
    bailian_protocol: Option<&str>,
    advanced: Option<AdvancedAsrConfig>,
) -> String {
    let mut map = previous_raw
        .filter(|s| !s.trim().is_empty())
        .and_then(|raw| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(raw).ok())
        .unwrap_or_default();
    if let Some(proto) = bailian_protocol {
        if proto == "auto" {
            map.remove("bailianProtocol");
        } else {
            map.insert("bailianProtocol".into(), serde_json::json!(proto));
        }
    }
    if let Some(cfg) = advanced {
        if cfg.verbose_json {
            map.insert("verboseJson".into(), serde_json::json!(true));
        } else {
            map.remove("verboseJson");
        }
        if let Some(ms) = cfg.chunk_duration_ms.filter(|&n| n > 0) {
            map.insert("chunkDurationMs".into(), serde_json::json!(ms));
        } else {
            map.remove("chunkDurationMs");
        }
        if cfg.enable_itn {
            map.remove("enableItn");
        } else {
            map.insert("enableItn".into(), serde_json::json!(false));
        }
        if cfg.enable_ddc {
            map.insert("enableDdc".into(), serde_json::json!(true));
        } else {
            map.remove("enableDdc");
        }
        if cfg.enable_nonstream {
            map.insert("enableNonstream".into(), serde_json::json!(true));
        } else {
            map.remove("enableNonstream");
        }
    }
    if map.is_empty() {
        String::new()
    } else {
        serde_json::Value::Object(map).to_string()
    }
}

pub fn format_request_format(format: LlmRequestFormat) -> &'static str {
    match format {
        LlmRequestFormat::ChatCompletions => "chat_completions",
        LlmRequestFormat::Responses => "responses",
        LlmRequestFormat::Messages => "messages",
    }
}

pub fn format_messages_thinking(mode: MessagesThinking) -> &'static str {
    match mode {
        MessagesThinking::Adaptive => "adaptive",
        MessagesThinking::Budget => "budget",
    }
}

pub fn format_service_tier(tier: LlmServiceTier) -> &'static str {
    match tier {
        LlmServiceTier::Off => "off",
        LlmServiceTier::Fast => "fast",
    }
}

pub async fn save_channel(backend: &OpenLessBackend, req: ChannelSaveRequest) -> Result<String> {
    let omni = req.kind == ProviderKind::Omni;
    let channel_kind = match req.kind {
        ProviderKind::Llm => ChannelKind::Llm,
        ProviderKind::Asr | ProviderKind::Omni => ChannelKind::Asr,
    };
    let is_new = !omni && req.id.is_empty();
    let id = if is_new {
        backend
            .create_channel(channel_kind, req.provider_type.clone(), req.name.clone())
            .await?
    } else {
        req.id.clone()
    };

    let result: Result<()> = async {
        if !omni && !is_new && req.provider_type != req.original_provider_type {
            backend
                .set_channel_provider_type(channel_kind, id.clone(), req.provider_type.clone())
                .await?;
        }
        let mut edits = Vec::with_capacity(req.credential_edits.len());
        for (account, value) in req.credential_edits {
            if let Some(headers) = value
                .as_deref()
                .filter(|s| !s.trim().is_empty() && account.ends_with(".extra_headers"))
            {
                if omni && provider_rules::is_realtime_omni_provider(&req.provider_type) {
                    openless_core::omni::realtime_options::parse_headers(headers)
                        .map_err(|e| anyhow::anyhow!("{e}"))?;
                } else {
                    provider_rules::parse_extra_headers(headers)?;
                }
            }
            edits.push((
                credential_key(account, Some(id.clone()))?,
                value.map(SecretValue::new),
            ));
        }
        if !omni && !edits.is_empty() {
            backend.invalidate_channel_test(channel_kind, id.clone()).await?;
        }
        apply_credential_transaction(backend, omni, channel_kind, &id, &req.name, edits).await
    }
    .await;

    if is_new && result.is_err() {
        let _ = backend.delete_channel(channel_kind, id.clone()).await;
    }
    result?;
    Ok(id)
}

async fn apply_credential_transaction(
    backend: &OpenLessBackend,
    omni: bool,
    kind: ChannelKind,
    id: &str,
    name: &str,
    edits: Vec<(CredentialKey, Option<SecretValue>)>,
) -> Result<()> {
    let mut original = Vec::with_capacity(edits.len());
    for (key, _) in &edits {
        original.push((key.clone(), backend.read_credential(key.clone()).await?));
    }
    let mut applied = 0usize;
    let outcome: Result<()> = async {
        for (key, value) in edits {
            applied += 1;
            if let Some(value) = value {
                backend.set_credential(key, value).await?;
            } else {
                backend.remove_credential(key).await?;
            }
        }
        if !omni && !name.is_empty() {
            backend
                .rename_channel(kind, id.to_owned(), name.to_owned())
                .await?;
        }
        Ok(())
    }
    .await;
    if outcome.is_err() {
        for (key, value) in original.into_iter().take(applied).rev() {
            match value {
                Some(previous) => {
                    let _ = backend.set_credential(key, previous).await;
                }
                None => {
                    let _ = backend.remove_credential(key).await;
                }
            }
        }
    }
    outcome
}

pub async fn switch_omni_provider(
    backend: &OpenLessBackend,
    provider_id: String,
    descriptor: &ProviderDescriptor,
) -> Result<()> {
    if provider_id != "custom" {
        if let Some(endpoint) = descriptor.default_endpoint.as_deref() {
            let key = credential_key("omni.endpoint", Some(provider_id.clone()))?;
            let existing = backend
                .read_credential(key.clone())
                .await?
                .map(|s| s.into_exposed())
                .unwrap_or_default();
            if existing.trim().is_empty() {
                backend
                    .set_credential(key, SecretValue::new(endpoint.to_owned()))
                    .await?;
            }
        }
        if let Some(model) = descriptor.default_model.as_deref() {
            let key = credential_key("omni.model", Some(provider_id.clone()))?;
            let existing = backend
                .read_credential(key.clone())
                .await?
                .map(|s| s.into_exposed())
                .unwrap_or_default();
            if existing.trim().is_empty() {
                backend
                    .set_credential(key, SecretValue::new(model.to_owned()))
                    .await?;
            }
        }
    }
    backend
        .set_active_provider(ProviderSlot::Omni, provider_id.clone())
        .await?;
    update_preferences(backend, move |prefs| {
        prefs.active_omni_provider = provider_id;
    })
    .await
}

pub async fn validate_provider(
    backend: &OpenLessBackend,
    kind: ProviderKind,
    channel_id: String,
    thinking_enabled: bool,
) -> Result<ValidationOutcome> {
    let started = Instant::now();
    let result = backend
        .services()
        .provider
        .validate(ProviderRequest {
            kind,
            thinking_enabled,
            channel_id: Some(channel_id.clone()),
        })
        .await;
    let latency_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    let outcome = match result {
        Ok(check) if check.ok => ValidationOutcome::Passed { latency_ms },
        Ok(_) => ValidationOutcome::Failed {
            error: "validateFailed".into(),
        },
        Err(error) => ValidationOutcome::Failed {
            error: error.message,
        },
    };
    if kind != ProviderKind::Omni {
        let channel_kind = match kind {
            ProviderKind::Asr => ChannelKind::Asr,
            ProviderKind::Llm => ChannelKind::Llm,
            ProviderKind::Omni => unreachable!(),
        };
        match &outcome {
            ValidationOutcome::Passed { latency_ms } => {
                backend
                    .record_channel_test(channel_kind, channel_id, true, Some(*latency_ms), None)
                    .await?;
            }
            ValidationOutcome::Failed { error } => {
                backend
                    .record_channel_test(
                        channel_kind,
                        channel_id,
                        false,
                        None,
                        Some(error.clone()),
                    )
                    .await?;
            }
        }
    }
    Ok(outcome)
}

pub async fn fetch_provider_models(
    backend: &OpenLessBackend,
    kind: ProviderKind,
    channel_id: String,
    provider_type: &str,
) -> Result<Vec<String>> {
    let result = backend
        .services()
        .provider
        .list_models(ProviderRequest {
            kind,
            thinking_enabled: false,
            channel_id: Some(channel_id),
        })
        .await?;
    let mut models = result.models;
    if provider_type == "orcarouter" {
        models.sort_by(|left, right| {
            let l_own = left.starts_with("orcarouter/");
            let r_own = right.starts_with("orcarouter/");
            r_own.cmp(&l_own).then_with(|| left.cmp(right))
        });
    }
    Ok(models)
}

pub async fn read_channel_models(
    backend: &OpenLessBackend,
    channels: &[(ChannelKind, openless_core::ChannelSummary)],
) -> HashMap<String, String> {
    let mut models = HashMap::new();
    for (kind, channel) in channels {
        let account = match kind {
            ChannelKind::Asr => "asr.model",
            ChannelKind::Llm => "ark.model_id",
        };
        if let Ok(key) = credential_key(account, Some(channel.id.clone()))
            && let Ok(Some(val)) = backend.read_credential(key).await
        {
            let trimmed = val.expose_secret().trim();
            if !trimmed.is_empty() {
                models.insert(channel.id.clone(), trimmed.to_owned());
            }
        }
    }
    models
}

pub async fn load_web_search(backend: &OpenLessBackend) -> Result<WebSearchStoredConfig> {
    Ok(backend.load_web_search_config().await?)
}

pub async fn save_web_search(
    backend: &OpenLessBackend,
    provider: SearchProvider,
    api_key: String,
    endpoint: String,
) -> Result<WebSearchStoredConfig> {
    let mut cfg = backend.load_web_search_config().await?;
    cfg.select_provider(provider);
    cfg.update_active(api_key.trim().to_owned(), endpoint.trim().to_owned());
    backend.save_web_search_config(&cfg).await?;
    Ok(cfg)
}

pub async fn load_custom_sync_token(backend: &OpenLessBackend) -> Result<String> {
    let key = credential_key(
        openless_core::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
        None,
    )?;
    Ok(backend
        .read_credential(key)
        .await?
        .map(|s| s.into_exposed())
        .unwrap_or_default())
}

pub async fn configure_custom_sync_server(
    backend: &OpenLessBackend,
    origin: Option<String>,
    token: String,
) -> Result<()> {
    let origin = origin.and_then(|s| {
        let trimmed = s.trim().to_owned();
        (!trimmed.is_empty()).then_some(trimmed)
    });
    let token = token.trim().to_owned();
    let has_server = origin.is_some();
    backend
        .cloud_sync_e2ee_configure_server(origin, token)
        .await?;
    if has_server {
        backend.cloud_sync_e2ee_sign_in_with_token().await?;
    }
    Ok(())
}

/// 1:1 mapping from Core snake_case `SyncFailure.code` to `cloudSyncE2ee.errors.<key>`
/// (matches `openless-all/app/src/lib/ipc/cloud-sync-e2ee.ts:232-276`).
pub fn sync_error_key(code: &str) -> &'static str {
    match code {
        "sign_in_required" => "signIn",
        "unlock_required" | "sync_documents_locked" => "unlock",
        "service_unavailable" | "unsupported_protocol" | "sync_documents_unsupported" => {
            "unavailable"
        }
        "weak_password" => "weakPassword",
        "password_confirmation_mismatch" => "passwordMismatch",
        "invalid_password_or_ciphertext" => "invalidPassword",
        "secure_storage_denied" => "secureStorage",
        "revision_conflict"
        | "cloud_deleted"
        | "stale_preview"
        | "sync_documents_source_changed"
        | "stale_task" => "changed",
        "conflict" | "consent_required" | "restore_review_required" => "reviewRequired",
        "account_changed" => "accountChanged",
        "busy" | "runtime_busy" => "busy",
        "revision_rollback"
        | "invalid_response"
        | "sync_documents_invalid"
        | "sync_documents_invalid_reference"
        | "sync_documents_duplicate_id"
        | "sync_documents_excluded_field"
        | "sync_documents_missing_tombstone" => "invalidData",
        "cancelled" => "cancelled",
        "transport_failed" | "service_failed" => "network",
        "rate_limited" => "rateLimited",
        "outcome_unknown" => "outcomeUnknown",
        "delete_pending_operation" => "deletePendingOperation",
        "recovery_required" | "local_storage_unavailable" | "sync_journal_unavailable" => {
            "recovery"
        }
        "sync_restore_rolled_back" => "rolledBack",
        "payload_too_large" => "tooLarge",
        "sync_conflict_choice_required" => "choicesRequired",
        "sync_documents_capture_failed"
        | "secure_random_unavailable"
        | "crypto_worker_failed" => "localData",
        _ => "unknown",
    }
}

pub fn sync_password_valid(password: &str) -> bool {
    let chars = password.chars().count();
    (12..=128).contains(&chars)
        && password.chars().any(|c| c.is_ascii_lowercase())
        && password.chars().any(|c| c.is_ascii_uppercase())
        && password.chars().any(|c| c.is_ascii_digit())
}

pub fn provider_error_key(message: &str) -> Option<&'static str> {
    for (code, key) in [
        ("volcengineServiceInvalid", "settings.providers.volcengineServiceInvalid"),
        ("llmRequestFormatInvalid", "settings.providers.llmRequestFormatInvalid"),
        ("llmThinkingModeInvalid", "settings.providers.llmThinkingModeInvalid"),
        ("llmTokenLimitInvalid", "settings.providers.llmTokenLimitInvalid"),
        ("llmThinkingBudgetInvalid", "settings.providers.llmThinkingBudgetInvalid"),
        ("llmServiceTierInvalid", "settings.providers.llmServiceTierInvalid"),
        ("llmResponseIncomplete", "settings.providers.llmResponseIncomplete"),
        ("llmStreamError", "settings.providers.llmStreamError"),
        ("llmProtocolHeaderConflict", "settings.providers.llmProtocolHeaderConflict"),
        ("llmThinkingRequired", "settings.providers.llmThinkingRequired"),
    ] {
        if message.contains(code) {
            return Some(key);
        }
    }
    match message {
        "validateFailed" => Some("settings.providers.validateFailed"),
        "llmModelMissing" | "asrModelMissing" => Some("settings.providers.modelMissing"),
        "modelsEmpty" => Some("settings.providers.modelsEmpty"),
        "endpointMustUseHttps" => Some("settings.providers.endpointMustUseHttps"),
        "endpointInvalid" => Some("settings.providers.endpointInvalid"),
        "bailianEndpointSchemeInvalid" => Some("settings.providers.bailianEndpointSchemeInvalid"),
        "qwen3EndpointSchemeInvalid" => Some("settings.providers.qwen3EndpointSchemeInvalid"),
        "providerResponseTooLarge" => Some("settings.providers.responseTooLarge"),
        "asrInvalidJson" => Some("settings.providers.asrInvalidJson"),
        "asrMissingTextField" => Some("settings.providers.asrMissingTextField"),
        "providerNetworkError" => Some("common.networkError"),
        "providerRequestTimeout" => Some("settings.providers.requestTimeout"),
        "volcengineAppIdMissing" => Some("settings.providers.volcengineAppIdMissing"),
        "volcengineAccessTokenMissing" => Some("settings.providers.volcengineAccessTokenMissing"),
        "volcengineApiKeyMissing" => Some("settings.providers.apiKeyMissing"),
        _ if message.contains("API Key") => Some("settings.providers.apiKeyMissing"),
        _ if message.contains("Endpoint") => Some("settings.providers.endpointMissing"),
        _ if message.contains("timeout") || message.contains("超时") => {
            Some("settings.providers.requestTimeout")
        }
        _ => None,
    }
}

pub fn delete_history_entry(backend: &OpenLessBackend, id: &str) -> Result<()> {
    backend.delete_history(id)?;
    openless_core::history_retranscription::remove_recording_files(backend.data_dir(), id)?;
    Ok(())
}

pub fn clear_history_entries(backend: &OpenLessBackend) -> Result<()> {
    for id in backend.clear_history_with_removed_ids()? {
        openless_core::history_retranscription::remove_recording_files(backend.data_dir(), &id)?;
    }
    Ok(())
}

pub fn load_entry_settings(root: &Path) -> Result<serde_json::Value> {
    let mut value = match std::fs::read(root.join("ask-entry-settings.json")) {
        Ok(data) => serde_json::from_slice::<serde_json::Value>(&data)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(err) => return Err(err.into()),
    };
    let object = value
        .as_object_mut()
        .context("Invalid Ask settings")?;
    object
        .entry("intentMode")
        .or_insert(serde_json::json!("semanticHybrid"));
    object
        .entry("autoVoiceOnOpen")
        .or_insert(serde_json::json!(true));
    Ok(value)
}

pub fn save_entry_intent_mode(root: &Path, mode: &str) -> Result<()> {
    let mut value = load_entry_settings(root).unwrap_or_else(|_| {
        serde_json::json!({
            "intentMode": "semanticHybrid",
            "autoVoiceOnOpen": true,
        })
    });
    value["intentMode"] = serde_json::json!(mode);
    write_entry_settings(root, &value)
}

pub fn reset_entry_settings(root: &Path) -> Result<()> {
    let defaults = serde_json::json!({
        "intentMode": "semanticHybrid",
        "autoVoiceOnOpen": true,
    });
    write_entry_settings(root, &defaults)
}

fn write_entry_settings(root: &Path, value: &serde_json::Value) -> Result<()> {
    let path = root.join("ask-entry-settings.json");
    let temp = root.join(format!(".ask-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = file
        .write_all(&serde_json::to_vec(value)?)
        .and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|_| std::fs::rename(&temp, &path)) {
        let _ = std::fs::remove_file(temp);
        return Err(error.into());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct FormattedNotice {
    pub title: String,
    pub description: Option<String>,
}

/// Converts raw backend/HTTP/JSON error strings into concise, user-facing title + description
/// matching React's `toUserFacingError` + `ToastPanel` typography so raw JSON never blows up a toast.
pub fn format_error_notice(raw: &str, catalog: &crate::locale::Catalog) -> FormattedNotice {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return FormattedNotice {
            title: catalog.text("common.operationFailed"),
            description: None,
        };
    }

    // Direct provider / sync code mappings first.
    if let Some(key) = provider_error_key(trimmed) {
        return FormattedNotice {
            title: catalog.text(key),
            description: None,
        };
    }
    let sync_key = sync_error_key(trimmed);
    if sync_key != "unknown" {
        return FormattedNotice {
            title: catalog.text(&format!("cloudSyncE2ee.errors.{sync_key}")),
            description: None,
        };
    }

    // Extract embedded JSON `error.message` or `message` when providers return raw HTTP JSON bodies.
    let extracted_json_msg = trimmed.find('{').and_then(|idx| {
        let parsed: serde_json::Value = serde_json::from_str(&trimmed[idx..]).ok()?;
        parsed
            .get("error")
            .and_then(|e| e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str()))
            .or_else(|| parsed.get("message").and_then(|m| m.as_str()))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    });

    let lower = trimmed.to_lowercase();
    let is_auth = lower.contains("401")
        || lower.contains("unauthorized")
        || lower.contains("authentication_error")
        || lower.contains("authentication fails")
        || lower.contains("invalid api key")
        || lower.contains("invalid_api_key");
    let is_forbidden = lower.contains("403") || lower.contains("forbidden");
    let is_rate_limit = lower.contains("429") || lower.contains("rate limit");
    let is_timeout = lower.contains("timed out") || lower.contains("timeout");
    let is_network = lower.contains("dns")
        || lower.contains("econnrefused")
        || lower.contains("connection refused")
        || lower.contains("failed to connect")
        || lower.contains("network")
        || lower.contains("offline");

    let compact = |text: &str, max_chars: usize| -> String {
        let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if single_line.chars().count() <= max_chars {
            single_line
        } else {
            let cut: String = single_line.chars().take(max_chars.saturating_sub(1)).collect();
            format!("{cut}…")
        }
    };

    if is_auth {
        let detail = extracted_json_msg.map(|m| compact(&m, 120));
        return FormattedNotice {
            title: catalog
                .text("settings.providers.providerHttpStatus")
                .replace("{{status}}", "401"),
            description: detail,
        };
    }
    if is_forbidden {
        return FormattedNotice {
            title: catalog
                .text("settings.providers.providerHttpStatus")
                .replace("{{status}}", "403"),
            description: extracted_json_msg.map(|m| compact(&m, 120)),
        };
    }
    if is_rate_limit {
        return FormattedNotice {
            title: catalog.text("cloudSyncE2ee.errors.rateLimited"),
            description: extracted_json_msg.map(|m| compact(&m, 120)),
        };
    }
    if is_timeout {
        return FormattedNotice {
            title: catalog.text("settings.providers.requestTimeout"),
            description: None,
        };
    }
    if is_network {
        return FormattedNotice {
            title: catalog.text("common.networkError"),
            description: None,
        };
    }

    if let Some(json_msg) = extracted_json_msg {
        let prefix = trimmed
            .split('{')
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches(':')
            .trim();
        let title = if !prefix.is_empty() && prefix.chars().count() <= 48 {
            prefix.to_owned()
        } else {
            catalog.text("common.operationFailed")
        };
        return FormattedNotice {
            title,
            description: Some(compact(&json_msg, 120)),
        };
    }

    // Short localized messages render cleanly as a single title line; long errors split or cap cleanly.
    let clean = compact(trimmed, 160);
    if clean.chars().count() <= 64 {
        FormattedNotice {
            title: clean,
            description: None,
        }
    } else {
        FormattedNotice {
            title: catalog.text("common.operationFailed"),
            description: Some(clean),
        }
    }
}
