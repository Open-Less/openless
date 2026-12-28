use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result};

use super::accounts::{
    normalize_llm_context_window, parse_extra_headers_json, parse_llm_temperature,
    parse_omni_extra_headers_for_type, parse_omni_realtime_options,
};
use super::schema::{
    ChannelMeta, CredsAsrEntry, CredsLlmEntry, CredsOmniEntry, CredsRoot, CHANNELS_SCHEMA_VERSION,
};
use super::storage::sync_capture_read_error_code;

pub(super) fn install_sync_write_gate(
    installed: &mut Option<std::sync::Arc<openless_core::credentials::SyncWriteGate>>,
    gate: std::sync::Arc<openless_core::credentials::SyncWriteGate>,
) -> Result<()> {
    if let Some(current) = installed.as_ref() {
        anyhow::ensure!(
            std::sync::Arc::ptr_eq(current, &gate),
            "credential vault already has a different encrypted sync gate"
        );
    } else {
        *installed = Some(gate);
    }
    Ok(())
}

pub(super) fn sync_access_error(
    error: openless_core::local_documents::DocumentError,
) -> anyhow::Error {
    use openless_core::local_documents::DocumentError;
    use openless_core::{BackendError, BackendErrorCode};
    let code = if error == DocumentError::SourceChanged {
        BackendErrorCode::Busy
    } else {
        BackendErrorCode::OutcomeUnknown
    };
    BackendError::new(
        code,
        if code == BackendErrorCode::Busy {
            "credential store is busy with encrypted sync"
        } else {
            "credential store requires encrypted sync recovery"
        },
    )
    .into()
}

pub(super) fn is_replaceable_secret(
    account: &openless_core::credentials::SyncSecretAccount,
) -> bool {
    matches!(
        account.as_str(),
        "sync.device_seed" | "sync.dav_password" | "sync.session_token"
    )
}

pub(super) fn validate_sync_key(
    account: &openless_core::credentials::SyncSecretAccount,
    value: &openless_core::SecretValue,
) -> Result<()> {
    if is_replaceable_secret(account) {
        return Ok(());
    }
    use base64::Engine;
    let encoded = value.expose_secret();
    anyhow::ensure!(encoded.len() == 43, "invalid encrypted sync key encoding");
    let decoded = zeroize::Zeroizing::new(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| anyhow::anyhow!("invalid encrypted sync key encoding"))?,
    );
    anyhow::ensure!(
        decoded.len() == 32
            && base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&*decoded) == encoded,
        "invalid encrypted sync key encoding"
    );
    Ok(())
}

fn canonical_headers(headers: &Option<HashMap<String, String>>) -> Result<Option<String>> {
    headers
        .as_ref()
        .map(|values| {
            let ordered = values.iter().collect::<BTreeMap<_, _>>();
            serde_json::to_string(&ordered).context("encode sync provider headers")
        })
        .transpose()
}

fn sync_channel(
    id: &str,
    namespace: openless_core::credentials::SyncNamespace,
    meta: &ChannelMeta,
    name: &Option<String>,
    active: &str,
) -> openless_core::credentials::SyncChannel {
    openless_core::credentials::SyncChannel {
        id: id.into(),
        namespace,
        provider_type: meta.providerType.clone().unwrap_or_else(|| id.into()),
        name: name.clone().unwrap_or_default(),
        enabled: meta.enabled,
        order: meta.order.unwrap_or(u32::MAX),
        active: id == active,
        configuration: BTreeMap::new(),
    }
}

pub(super) fn export_sync_credentials_root(
    root: &CredsRoot,
) -> Result<openless_core::credentials::SyncCredentials> {
    use openless_core::credentials::{SyncCredentialRecord, SyncCredentials, SyncNamespace};
    let mut snapshot = SyncCredentials {
        channels: Vec::new(),
        credentials: Vec::new(),
    };
    macro_rules! accounts {
        ($entry:expr, $( $name:literal => $field:ident ),+ $(,)?) => {{
            let mut values = BTreeMap::new();
            $(if let Some(value) = &$entry.$field { values.insert($name.into(), value.clone()); })+
            values
        }};
    }
    for (id, entry) in &root.providers.asr {
        snapshot.channels.push(sync_channel(
            id,
            SyncNamespace::Asr,
            &entry.channel,
            &entry.displayName,
            &root.active.asr,
        ));
        snapshot.credentials.push(SyncCredentialRecord {
            channel_id: id.clone(),
            namespace: SyncNamespace::Asr,
            accounts: accounts!(entry,
                "asr.api_key"=>apiKey, "asr.endpoint"=>baseURL, "asr.model"=>model,
                "asr.vocabulary_id"=>vocabularyId, "asr.advanced_config"=>advancedConfig,
                "volcengine.app_key"=>appKey, "volcengine.access_key"=>accessKey,
                "volcengine.resource_id"=>resourceId, "volcengine.service"=>volcengineService,
                "volcengine.auth_mode"=>authMode, "volcengine.api_key"=>volcengineApiKey,
                "xfyun.app_id"=>xfyunAppId, "xfyun.api_key"=>xfyunApiKey,
                "tencent_cloud.app_id"=>tencentCloudAppId, "tencent_cloud.secret_id"=>tencentCloudSecretId,
                "tencent_cloud.secret_key"=>tencentCloudSecretKey),
        });
    }
    for (id, entry) in &root.providers.llm {
        snapshot.channels.push(sync_channel(
            id,
            SyncNamespace::Llm,
            &entry.channel,
            &entry.displayName,
            &root.active.llm,
        ));
        let mut values = accounts!(entry,
            "ark.api_key"=>apiKey, "ark.endpoint"=>baseURL, "ark.model_id"=>model,
            "ark.request_format"=>requestFormat, "ark.messages_thinking"=>messagesThinking,
            "ark.max_tokens"=>maxTokens, "ark.thinking_budget"=>thinkingBudget,
            "ark.service_tier"=>serviceTier);
        if let Some(value) = entry.temperature {
            values.insert("ark.temperature".into(), value.to_string());
        }
        if let Some(value) =
            normalize_llm_context_window(entry.polishContextWindowMinutes.as_deref())
        {
            values.insert(
                openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT.into(),
                value,
            );
        }
        if let Some(value) = canonical_headers(&entry.extraHeaders)? {
            values.insert("ark.extra_headers".into(), value);
        }
        snapshot.credentials.push(SyncCredentialRecord {
            channel_id: id.clone(),
            namespace: SyncNamespace::Llm,
            accounts: values,
        });
    }
    let mut omni_ids = root.omni.providers.keys().cloned().collect::<Vec<_>>();
    if !root.omni.active.is_empty() && !omni_ids.contains(&root.omni.active) {
        omni_ids.push(root.omni.active.clone());
    }
    omni_ids.sort();
    for (index, id) in omni_ids.iter().enumerate() {
        let empty = CredsOmniEntry::default();
        let entry = root.omni.providers.get(id).unwrap_or(&empty);
        let mut channel = sync_channel(
            id,
            SyncNamespace::Omni,
            &entry.channel,
            &entry.displayName,
            &root.omni.active,
        );
        if entry.channel.order.is_none() {
            channel.order = u32::try_from(index).context("too many Omni providers")?;
        }
        snapshot.channels.push(channel);
        let mut values = accounts!(entry,
            "omni.api_key"=>apiKey, "omni.endpoint"=>baseURL, "omni.model"=>model);
        if let Some(value) = entry.temperature {
            values.insert("omni.temperature".into(), value.to_string());
        }
        if let Some(value) = canonical_headers(&entry.extraHeaders)? {
            values.insert("omni.extra_headers".into(), value);
        }
        if let Some(options) = entry.realtimeOptions.as_ref() {
            values.insert(
                openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT.into(),
                serde_json::to_string(options)?,
            );
        }
        snapshot.credentials.push(SyncCredentialRecord {
            channel_id: id.clone(),
            namespace: SyncNamespace::Omni,
            accounts: values,
        });
    }
    snapshot
        .channels
        .sort_by(|a, b| (a.namespace, a.order, &a.id).cmp(&(b.namespace, b.order, &b.id)));
    snapshot
        .credentials
        .sort_by(|a, b| (a.namespace, &a.channel_id).cmp(&(b.namespace, &b.channel_id)));
    snapshot.validate().map_err(|error| {
        if let Err(cause) = openless_core::local_documents::validate_credential_set(
            &snapshot.channels,
            &snapshot.credentials,
        ) {
            log::warn!("[e2ee-capture] stage=credential_validation code={cause}");
        }
        anyhow::Error::new(error)
    })?;
    Ok(snapshot)
}

fn sync_identity_error_code(value: &str) -> Option<&'static str> {
    if value.is_empty() {
        Some("empty")
    } else if value.len() > 512 {
        Some("too_long")
    } else if matches!(value, "." | "..") {
        Some("dot_segment")
    } else if value.chars().any(char::is_control) {
        Some("control_character")
    } else if value.contains(['/', '\\']) {
        Some("path_separator")
    } else {
        None
    }
}

pub(super) fn capture_sync_credentials_with(
    load: impl FnOnce() -> Result<CredsRoot>,
) -> Result<openless_core::credentials::SyncCredentials> {
    let root = load().inspect_err(|error| {
        let code = sync_capture_read_error_code(error);
        log::warn!("[e2ee-capture] stage=credential_load code={code}");
    })?;
    export_sync_credentials_root(&root).inspect_err(|_| {
        let disabled_active = usize::from(
            root.providers
                .asr
                .get(&root.active.asr)
                .is_some_and(|entry| !entry.channel.enabled),
        ) + usize::from(
            root.providers
                .llm
                .get(&root.active.llm)
                .is_some_and(|entry| !entry.channel.enabled),
        ) + usize::from(
            root.omni
                .providers
                .get(&root.omni.active)
                .is_some_and(|entry| !entry.channel.enabled),
        );
        let mismatched_omni = root
            .omni
            .providers
            .iter()
            .filter(|(id, entry)| {
                entry
                    .channel
                    .providerType
                    .as_ref()
                    .is_some_and(|provider| provider != *id)
            })
            .count();
        let identities = root
            .providers
            .asr
            .iter()
            .map(|(id, entry)| ("asr", id, &entry.channel))
            .chain(
                root.providers
                    .llm
                    .iter()
                    .map(|(id, entry)| ("llm", id, &entry.channel)),
            )
            .chain(
                root.omni
                    .providers
                    .iter()
                    .map(|(id, entry)| ("omni", id, &entry.channel)),
            );
        for (namespace, id, meta) in identities {
            for (field, value) in [
                ("channel_id", Some(id.as_str())),
                ("provider_type", meta.providerType.as_deref()),
            ] {
                if let Some(code) = value.and_then(sync_identity_error_code) {
                    log::warn!(
                        "[e2ee-capture] stage=credential_identity namespace={namespace} field={field} code={code}"
                    );
                }
            }
        }
        let invalid_id = |value: &str| sync_identity_error_code(value).is_some();
        let invalid_identities = root
            .providers
            .asr
            .iter()
            .filter(|(id, entry)| {
                invalid_id(id) || entry.channel.providerType.as_deref().is_some_and(invalid_id)
            })
            .count()
            + root
                .providers
                .llm
                .iter()
                .filter(|(id, entry)| {
                    invalid_id(id) || entry.channel.providerType.as_deref().is_some_and(invalid_id)
                })
                .count()
            + root
                .omni
                .providers
                .iter()
                .filter(|(id, entry)| {
                    invalid_id(id) || entry.channel.providerType.as_deref().is_some_and(invalid_id)
                })
                .count();
        log::warn!(
            "[e2ee-capture] stage=credential_projection code=invalid_snapshot disabled_active={disabled_active} mismatched_omni={mismatched_omni} invalid_identities={invalid_identities}"
        );
    })
}

fn restored_channel_meta(channel: &openless_core::credentials::SyncChannel) -> ChannelMeta {
    ChannelMeta {
        providerType: Some(channel.provider_type.clone()),
        order: Some(channel.order),
        enabled: channel.enabled,
        lastTest: None,
    }
}

pub(super) fn apply_sync_credentials_root(
    root: &CredsRoot,
    snapshot: &openless_core::credentials::SyncCredentials,
) -> Result<CredsRoot> {
    use openless_core::credentials::SyncNamespace;
    snapshot.validate().map_err(anyhow::Error::new)?;
    let accounts = snapshot
        .credentials
        .iter()
        .map(|record| {
            (
                (record.namespace, record.channel_id.as_str()),
                &record.accounts,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut next = root.clone();
    next.version = CHANNELS_SCHEMA_VERSION;
    next.providers.asr.clear();
    next.providers.llm.clear();
    next.omni.providers.clear();
    next.active.asr.clear();
    next.active.llm.clear();
    next.omni.active.clear();
    for channel in &snapshot.channels {
        let values = accounts
            .get(&(channel.namespace, channel.id.as_str()))
            .context("missing sync credential channel")?;
        let value = |name: &str| values.get(name).cloned();
        let name = (!channel.name.is_empty()).then(|| channel.name.clone());
        match channel.namespace {
            SyncNamespace::Asr => {
                next.providers.asr.insert(
                    channel.id.clone(),
                    CredsAsrEntry {
                        channel: restored_channel_meta(channel),
                        displayName: name,
                        apiKey: value("asr.api_key"),
                        baseURL: value("asr.endpoint"),
                        model: value("asr.model"),
                        vocabularyId: value("asr.vocabulary_id"),
                        advancedConfig: value("asr.advanced_config"),
                        appKey: value("volcengine.app_key"),
                        accessKey: value("volcengine.access_key"),
                        resourceId: value("volcengine.resource_id"),
                        volcengineService: value("volcengine.service"),
                        authMode: value("volcengine.auth_mode"),
                        volcengineApiKey: value("volcengine.api_key"),
                        xfyunAppId: value("xfyun.app_id"),
                        xfyunApiKey: value("xfyun.api_key"),
                        tencentCloudAppId: value("tencent_cloud.app_id"),
                        tencentCloudSecretId: value("tencent_cloud.secret_id"),
                        tencentCloudSecretKey: value("tencent_cloud.secret_key"),
                        extra: BTreeMap::new(),
                    },
                );
                if channel.active {
                    next.active.asr = channel.id.clone();
                }
            }
            SyncNamespace::Llm => {
                let mut protocol = openless_core::llm_protocol::LlmProtocolConfig {
                    format: openless_core::llm_protocol::LlmRequestFormat::default_for(
                        &channel.provider_type,
                    ),
                    ..Default::default()
                };
                for key in openless_core::llm_protocol::CONFIG_ACCOUNTS {
                    if let Some(value) = values.get(key) {
                        protocol.apply(key, value)?;
                    }
                }
                let temperature = values
                    .get("ark.temperature")
                    .map(|value| parse_llm_temperature(value))
                    .transpose()?
                    .flatten();
                let polish_context_window_minutes = values
                    .get(openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT)
                    .map(|value| openless_core::llm_protocol::parse_context_limit(value))
                    .transpose()?
                    .flatten()
                    .map(|minutes| minutes.to_string());
                let headers = values
                    .get("ark.extra_headers")
                    .map(|value| parse_extra_headers_json(value))
                    .transpose()?;
                protocol.validate()?;
                if let Some(headers) = &headers {
                    protocol.validate_headers(headers)?;
                }
                next.providers.llm.insert(
                    channel.id.clone(),
                    CredsLlmEntry {
                        channel: restored_channel_meta(channel),
                        displayName: name,
                        apiKey: value("ark.api_key"),
                        baseURL: value("ark.endpoint"),
                        model: value("ark.model_id"),
                        temperature,
                        extraHeaders: headers,
                        requestFormat: value("ark.request_format"),
                        messagesThinking: value("ark.messages_thinking"),
                        maxTokens: value("ark.max_tokens"),
                        thinkingBudget: value("ark.thinking_budget"),
                        serviceTier: value("ark.service_tier"),
                        polishContextWindowMinutes: polish_context_window_minutes,
                        extra: BTreeMap::new(),
                    },
                );
                if channel.active {
                    next.active.llm = channel.id.clone();
                }
            }
            SyncNamespace::Omni => {
                anyhow::ensure!(
                    channel.id == channel.provider_type,
                    "Omni provider identity cannot be remapped"
                );
                let temperature = values
                    .get("omni.temperature")
                    .map(|value| parse_llm_temperature(value))
                    .transpose()?
                    .flatten();
                let headers = values
                    .get("omni.extra_headers")
                    .map(|value| parse_omni_extra_headers_for_type(&channel.provider_type, value))
                    .transpose()?;
                let realtime_options = values
                    .get(openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT)
                    .map(|value| parse_omni_realtime_options(value))
                    .transpose()?
                    .flatten();
                next.omni.providers.insert(
                    channel.id.clone(),
                    CredsOmniEntry {
                        channel: restored_channel_meta(channel),
                        displayName: name,
                        apiKey: value("omni.api_key"),
                        baseURL: value("omni.endpoint"),
                        model: value("omni.model"),
                        temperature,
                        extraHeaders: headers,
                        realtimeOptions: realtime_options,
                        extra: BTreeMap::new(),
                    },
                );
                if channel.active {
                    next.omni.active = channel.id.clone();
                }
            }
        }
    }
    Ok(next)
}
