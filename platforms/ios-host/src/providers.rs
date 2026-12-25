//! ASR, LLM, Omni, and Local provider management + runtime capability summary.

use std::collections::BTreeMap;

use openless_core::cloud_sync_e2ee_documents::SyncNamespace;
use openless_core::credentials::{
    ChannelKind, CredentialKey, CredentialNamespace, CredentialStore, ProviderSlot, SecretValue,
};
use openless_core::domains::{ProviderKind, ProviderRequest};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::llm_protocol::{default_channel_context_limit, CONTEXT_WINDOW_ACCOUNT};
use openless_core::provider_rules;
use openless_core::shared_types::{effective_pipeline_mode, PipelineMode};
use openless_core::types::PolishMode;
use openless_core::{OpenLessBackend, SettingsUpdateOptions};
use serde_json::{json, Value};

use crate::credentials::{
    IosCredentialStore, OmniChannelRecord, APPLE_SPEECH_CHANNEL_ID, IOS_SENSEVOICE_CHANNEL_ID,
    IOS_SENSEVOICE_PROVIDER_TYPE,
};
use crate::voice::evaluate_polish_translate_capabilities;

/// Ensures cold-boot default ASR initialization ONLY when no active ASR channel
/// exists yet. Any user-selected local or cloud ASR channel persists across
/// restarts untouched.
pub async fn ensure_initial_provider_defaults(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
) -> Result<(), BackendError> {
    credentials.ensure_local_asr_channels().await?;
    let selected = backend.active_provider(ProviderSlot::Asr).await?;
    let (mut prefs, revision) = backend.settings_snapshot();
    // Local channels are seeded by the vault. An empty selection after seeding
    // means the user explicitly disabled every row, including Apple Speech.
    if !selected.is_empty() && prefs.active_asr_provider != selected {
        prefs.active_asr_provider = selected;
        backend.update_settings(
            prefs,
            SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
            &openless_core::NoopSettingsRuntime,
        )?;
    }
    Ok(())
}

pub async fn resolve_asr_channel_id(
    credentials: &IosCredentialStore,
    requested: &str,
) -> Result<String, BackendError> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "channelId must not be blank",
        ));
    }
    if trimmed == IOS_SENSEVOICE_CHANNEL_ID || trimmed == IOS_SENSEVOICE_PROVIDER_TYPE {
        credentials.ensure_local_asr_channels().await?;
        return Ok(IOS_SENSEVOICE_CHANNEL_ID.into());
    }
    if trimmed == APPLE_SPEECH_CHANNEL_ID {
        credentials.ensure_local_asr_channels().await?;
        return Ok(APPLE_SPEECH_CHANNEL_ID.into());
    }
    let channels = credentials.list_channels(ChannelKind::Asr).await?;
    if channels.iter().any(|c| c.id == trimmed) {
        return Ok(trimmed.to_owned());
    }
    if let Some(found) = channels.iter().find(|c| c.provider_type == trimmed) {
        return Ok(found.id.clone());
    }
    Err(BackendError::new(
        BackendErrorCode::InvalidArgument,
        format!("unknown ASR channel: {trimmed}"),
    ))
}

fn parse_provider_slot(kind: &str) -> Result<ProviderSlot, BackendError> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "asr" => Ok(ProviderSlot::Asr),
        "llm" => Ok(ProviderSlot::Llm),
        "omni" => Ok(ProviderSlot::Omni),
        other => Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("unknown provider kind: {other}"),
        )),
    }
}

fn parse_credential_namespace(kind: &str) -> Result<CredentialNamespace, BackendError> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "asr" => Ok(CredentialNamespace::Asr),
        "llm" => Ok(CredentialNamespace::Llm),
        "omni" => Ok(CredentialNamespace::Omni),
        other => Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("unknown provider kind: {other}"),
        )),
    }
}

fn invalid_context_window_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        "polishContextWindowInvalid",
    )
}

fn validate_context_window_value(val: &Value) -> Result<Option<String>, BackendError> {
    match val {
        Value::Null => Ok(None),
        Value::String(raw) => openless_core::llm_protocol::parse_context_limit(raw)
            .map(|value| value.map(|minutes| minutes.to_string()))
            .map_err(|_| invalid_context_window_error()),
        _ => Err(invalid_context_window_error()),
    }
}

fn normalize_credential_entry(
    ns: CredentialNamespace,
    account: &str,
    val: &Value,
) -> Result<Option<String>, BackendError> {
    if account == CONTEXT_WINDOW_ACCOUNT {
        if ns != CredentialNamespace::Llm {
            return Err(invalid_context_window_error());
        }
        validate_context_window_value(val)
    } else {
        Ok(val
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned))
    }
}

fn default_llm_context_windows() -> BTreeMap<String, u32> {
    provider_rules::provider_descriptors(ProviderKind::Llm)
        .into_iter()
        .filter_map(|descriptor| {
            let provider_type = descriptor.provider_type.as_str();
            default_channel_context_limit(provider_type)
                .map(|limit| (provider_type.to_owned(), limit))
        })
        .collect()
}

fn auto_polish_enabled_for_preferences(backend: &OpenLessBackend) -> bool {
    let prefs = backend.get_preferences();
    if let Ok(pack) = backend.get_active_style_pack(&prefs.active_style_pack_id) {
        if pack.base_mode != PolishMode::Raw {
            return true;
        }
        let default_raw =
            openless_core::style_packs::default_style_system_prompt_for_mode(PolishMode::Raw);
        !pack.prompt.trim().is_empty() && pack.prompt.trim() != default_raw.trim()
    } else {
        prefs.default_mode != PolishMode::Raw
    }
}

pub async fn list_providers(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
) -> Result<Value, BackendError> {
    credentials.ensure_local_asr_channels().await?;
    let prefs = backend.get_preferences();
    let active_asr = backend.active_provider(ProviderSlot::Asr).await?;
    let active_llm = backend.active_provider(ProviderSlot::Llm).await?;
    let active_omni = backend.active_provider(ProviderSlot::Omni).await?;

    let asr_channels = credentials.list_channels(ChannelKind::Asr).await?;
    let llm_channels = credentials.list_channels(ChannelKind::Llm).await?;
    let omni_channels = credentials.list_omni_channels();

    let asr_json: Vec<Value> = asr_channels
        .iter()
        .map(|ch| {
            let (public_cfg, has_secret) =
                credentials.channel_public_summary(SyncNamespace::Asr, &ch.id);
            let local = crate::voice::native_provider_wire_name(&ch.provider_type).is_some();
            let cfg = credentials.credential_configuration(CredentialNamespace::Asr, &ch.id);
            let configured =
                provider_rules::asr_configured(&ch.provider_type, &cfg, local.then_some(true));
            json!({
                "id": ch.id,
                "kind": "asr",
                "name": ch.name,
                "providerType": ch.provider_type,
                "enabled": ch.enabled,
                "order": ch.order,
                "active": ch.id == active_asr,
                "isLocal": local,
                "configured": configured,
                "hasSecret": has_secret,
                "configuration": public_cfg,
                "lastTest": ch.last_test,
            })
        })
        .collect();

    let llm_json: Vec<Value> = llm_channels
        .iter()
        .map(|ch| {
            let (public_cfg, has_secret) =
                credentials.channel_public_summary(SyncNamespace::Llm, &ch.id);
            let cfg = credentials.credential_configuration(CredentialNamespace::Llm, &ch.id);
            let configured = provider_rules::llm_configured(&ch.provider_type, &cfg);
            json!({
                "id": ch.id,
                "kind": "llm",
                "name": ch.name,
                "providerType": ch.provider_type,
                "enabled": ch.enabled,
                "order": ch.order,
                "active": ch.id == active_llm,
                "isLocal": false,
                "configured": configured,
                "hasSecret": has_secret,
                "configuration": public_cfg,
                "lastTest": ch.last_test,
            })
        })
        .collect();

    let omni_json: Vec<Value> = omni_channels
        .iter()
        .map(|ch| {
            let (public_cfg, has_secret) =
                credentials.channel_public_summary(SyncNamespace::Omni, &ch.id);
            let ptype = if ch.provider_type.is_empty() {
                ch.id.as_str()
            } else {
                ch.provider_type.as_str()
            };
            let cfg = credentials.credential_configuration(CredentialNamespace::Omni, &ch.id);
            let configured = provider_rules::omni_configured(ptype, &cfg);
            json!({
                "id": ch.id,
                "kind": "omni",
                "name": if ch.name.is_empty() { ch.id.clone() } else { ch.name.clone() },
                "providerType": ptype,
                "enabled": ch.enabled,
                "order": ch.order,
                "active": ch.id == active_omni,
                "isLocal": false,
                "configured": configured,
                "hasSecret": has_secret,
                "configuration": public_cfg,
            })
        })
        .collect();

    let pipeline_mode =
        effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode);
    let (can_polish, can_translate) = evaluate_polish_translate_capabilities(backend).await;
    let auto_polish = auto_polish_enabled_for_preferences(backend);

    Ok(json!({
        "asr": asr_json,
        "llm": llm_json,
        "omni": omni_json,
        "activeAsrProvider": active_asr,
        "activeLlmProvider": active_llm,
        "activeOmniProvider": active_omni,
        "pipelineMode": pipeline_mode,
        "autoPolishEnabled": auto_polish,
        "canPolish": can_polish,
        "canTranslate": can_translate,
        "polishContextWindowMinutes": prefs.polish_context_window_minutes,
        "llmDefaultContextWindowMinutes": default_llm_context_windows(),
    }))
}

pub async fn get_provider_summary(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
) -> Result<Value, BackendError> {
    credentials.ensure_local_asr_channels().await?;
    let prefs = backend.get_preferences();
    let active_asr_id = backend.active_provider(ProviderSlot::Asr).await?;
    let active_llm_id = backend.active_provider(ProviderSlot::Llm).await?;
    let active_omni_id = backend.active_provider(ProviderSlot::Omni).await?;

    let asr_channels = credentials.list_channels(ChannelKind::Asr).await?;
    let llm_channels = credentials.list_channels(ChannelKind::Llm).await?;
    let omni_channels = credentials.list_omni_channels();

    let pipeline_mode =
        effective_pipeline_mode(prefs.multimodal_pipeline_enabled, prefs.pipeline_mode);
    let uses_omni = pipeline_mode == PipelineMode::Multimodal;
    let (can_polish, can_translate) = evaluate_polish_translate_capabilities(backend).await;
    let auto_polish = auto_polish_enabled_for_preferences(backend);

    let active_asr = asr_channels
        .iter()
        .find(|c| c.id == active_asr_id)
        .map(|ch| {
            let (cfg, _) = credentials.channel_public_summary(SyncNamespace::Asr, &ch.id);
            json!({
                "channelID": ch.id,
                "providerType": ch.provider_type,
                "name": ch.name,
                "model": cfg.get("asr.model").cloned().unwrap_or_default(),
                "isLocal": crate::voice::native_provider_wire_name(&ch.provider_type).is_some(),
            })
        });
    let active_llm = llm_channels
        .iter()
        .find(|c| c.id == active_llm_id)
        .map(|ch| {
            let (cfg, _) = credentials.channel_public_summary(SyncNamespace::Llm, &ch.id);
            json!({
                "channelID": ch.id,
                "providerType": ch.provider_type,
                "name": ch.name,
                "model": cfg.get("ark.model_id").cloned().unwrap_or_default(),
            })
        });
    let active_omni = omni_channels
        .iter()
        .find(|c| c.id == active_omni_id)
        .map(|ch| {
            let (cfg, _) = credentials.channel_public_summary(SyncNamespace::Omni, &ch.id);
            json!({
                "channelID": ch.id,
                "providerType": if ch.provider_type.is_empty() { ch.id.clone() } else { ch.provider_type.clone() },
                "name": if ch.name.is_empty() { ch.id.clone() } else { ch.name.clone() },
                "model": cfg.get("omni.model").cloned().unwrap_or_default(),
            })
        });

    let (active_provider_id, active_provider_title, is_local_provider) = if uses_omni {
        let title = active_omni
            .as_ref()
            .and_then(|v| v["name"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(active_omni_id.as_str())
            .to_owned();
        (active_omni_id.clone(), title, false)
    } else if let Some(ch) = asr_channels.iter().find(|c| c.id == active_asr_id) {
        let title = if ch.name.trim().is_empty() {
            ch.id.clone()
        } else {
            ch.name.clone()
        };
        (
            ch.id.clone(),
            title,
            crate::voice::native_provider_wire_name(&ch.provider_type).is_some(),
        )
    } else {
        (String::new(), String::new(), false)
    };

    let styles = backend
        .list_style_packs(&prefs.active_style_pack_id)
        .unwrap_or_default();
    let active_style = styles
        .iter()
        .find(|s| s.id == prefs.active_style_pack_id)
        .or_else(|| styles.iter().find(|s| s.active))
        .or_else(|| styles.first());
    let active_style_id = active_style.map(|s| s.id.clone()).unwrap_or_default();
    let active_style_title = active_style.map(|s| s.name.clone()).unwrap_or_default();
    let available_styles: Vec<Value> = styles
        .iter()
        .filter(|s| s.enabled)
        .map(|s| {
            json!({
                "id": s.id,
                "title": s.name,
                "baseMode": s.base_mode,
            })
        })
        .collect();
    let (translation_targets, default_translation_language) = backend.list_translation_targets();

    Ok(json!({
        "activeProviderID": active_provider_id,
        "activeProviderTitle": active_provider_title,
        "isLocalProvider": is_local_provider,
        "canPolish": can_polish,
        "canTranslate": can_translate,
        "activeASR": active_asr,
        "activeLLM": active_llm,
        "activeOmni": active_omni,
        "usesOmni": uses_omni,
        "requiresHostProcessing": !is_local_provider || can_polish,
        "autoPolishEnabled": auto_polish,
        "activeStyleID": active_style_id,
        "activeStyleTitle": active_style_title,
        "availableStyles": available_styles,
        "defaultTranslationLanguage": default_translation_language,
        "translationTargets": translation_targets,
        "pipelineMode": pipeline_mode,
    }))
}

pub async fn set_active_provider(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
    args: Value,
) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let slot = parse_provider_slot(kind_str)?;
    let raw_id = args["channelId"]
        .as_str()
        .or_else(|| args["channelID"].as_str())
        .or_else(|| args["providerId"].as_str())
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "channelId is required")
        })?;

    let resolved_id = match slot {
        ProviderSlot::Asr => resolve_asr_channel_id(credentials, raw_id).await?,
        ProviderSlot::Llm | ProviderSlot::Omni => raw_id.trim().to_owned(),
    };
    backend
        .set_active_provider(slot, resolved_id.clone())
        .await?;
    get_provider_summary(backend, credentials).await
}

pub async fn set_pipeline_mode(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
    args: Value,
) -> Result<Value, BackendError> {
    let mode_str = args["mode"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "mode is required"))?;
    let multimodal = match mode_str.trim().to_ascii_lowercase().as_str() {
        "multimodal" | "omni" => true,
        "traditional" | "asr_llm" => false,
        other => {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                format!("unknown pipeline mode: {other}"),
            ))
        }
    };
    let (mut prefs, revision) = backend.settings_snapshot();
    prefs.multimodal_pipeline_enabled = multimodal;
    prefs.pipeline_mode = if multimodal {
        PipelineMode::Multimodal
    } else {
        PipelineMode::Traditional
    };
    backend.update_settings(
        prefs,
        SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
        &openless_core::NoopSettingsRuntime,
    )?;
    get_provider_summary(backend, credentials).await
}

pub async fn set_auto_polish(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
    args: Value,
) -> Result<Value, BackendError> {
    let enabled = args["enabled"].as_bool().ok_or_else(|| {
        BackendError::new(BackendErrorCode::InvalidArgument, "enabled is required")
    })?;
    let (prefs, revision) = backend.settings_snapshot();
    let styles = backend.list_style_packs(&prefs.active_style_pack_id)?;
    let target_style_id = if enabled {
        // Choose current style if it's already a polish style, otherwise default to builtin light.
        if styles
            .iter()
            .any(|s| s.id == prefs.active_style_pack_id && s.base_mode != PolishMode::Raw)
        {
            prefs.active_style_pack_id.clone()
        } else {
            styles
                .iter()
                .find(|s| s.enabled && s.base_mode == PolishMode::Light)
                .or_else(|| {
                    styles
                        .iter()
                        .find(|s| s.enabled && s.base_mode != PolishMode::Raw)
                })
                .map(|s| s.id.clone())
                .unwrap_or_else(|| prefs.active_style_pack_id.clone())
        }
    } else {
        styles
            .iter()
            .find(|s| s.base_mode == PolishMode::Raw)
            .map(|s| s.id.clone())
            .unwrap_or_else(|| "builtin.raw".into())
    };
    if !target_style_id.is_empty() && styles.iter().any(|s| s.id == target_style_id) {
        backend.activate_style_pack(&target_style_id)?;
    } else {
        let mut next = prefs;
        next.default_mode = if enabled {
            PolishMode::Light
        } else {
            PolishMode::Raw
        };
        backend.update_settings(
            next,
            SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
            &openless_core::NoopSettingsRuntime,
        )?;
    }
    get_provider_summary(backend, credentials).await
}

pub async fn upsert_channel(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
    args: Value,
) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let slot = parse_provider_slot(kind_str)?;
    let requested_id = args["id"]
        .as_str()
        .or_else(|| args["channelId"].as_str())
        .or_else(|| args["channelID"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let provider_type = args["providerType"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let name = args["name"].as_str().map(str::trim).map(str::to_owned);
    let enabled = args["enabled"].as_bool();

    // Validate optional inline credential map before mutating any channel so
    // invalid values (e.g. out-of-range polish context window) never leave partial state.
    let normalized_credentials = if let Some(creds) = args["credentials"].as_object() {
        let ns = parse_credential_namespace(kind_str)?;
        let mut entries = Vec::with_capacity(creds.len());
        for (account, val) in creds {
            let normalized = normalize_credential_entry(ns, account, val)?;
            entries.push((account.clone(), normalized));
        }
        Some((ns, entries))
    } else {
        None
    };

    let channel_id = match slot {
        ProviderSlot::Asr | ProviderSlot::Llm => {
            let ch_kind = match slot {
                ProviderSlot::Asr => ChannelKind::Asr,
                ProviderSlot::Llm => ChannelKind::Llm,
                ProviderSlot::Omni => unreachable!(),
            };
            let existing = credentials.list_channels(ch_kind).await?;
            let id = if let Some(existing_id) =
                requested_id.filter(|id| existing.iter().any(|c| c.id == *id))
            {
                if let Some(new_type) = provider_type {
                    backend
                        .set_channel_provider_type(ch_kind, existing_id.clone(), new_type)
                        .await?;
                }
                if let Some(new_name) = name {
                    backend
                        .rename_channel(ch_kind, existing_id.clone(), new_name)
                        .await?;
                }
                if let Some(flag) = enabled {
                    backend
                        .set_channel_enabled(ch_kind, existing_id.clone(), flag)
                        .await?;
                }
                existing_id
            } else {
                let ptype = provider_type.ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "providerType is required to create a channel",
                    )
                })?;
                let display_name = name.unwrap_or_else(|| ptype.clone());
                backend.create_channel(ch_kind, ptype, display_name).await?
            };
            id
        }
        ProviderSlot::Omni => {
            let ptype = provider_type.clone().unwrap_or_else(|| {
                requested_id
                    .clone()
                    .unwrap_or_else(|| "openai-realtime".into())
            });
            let id = requested_id.unwrap_or_else(|| ptype.clone());
            let existing = credentials.list_omni_channels();
            let order = existing
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.order)
                .unwrap_or(existing.len() as u32);
            credentials
                .upsert_omni_channel(OmniChannelRecord {
                    id: id.clone(),
                    provider_type: ptype,
                    name: name.unwrap_or_else(|| id.clone()),
                    enabled: enabled.unwrap_or(true),
                    order,
                })
                .await?;
            id
        }
    };

    // Optional inline credential map (`credentials: { "ark.api_key": "...", ... }`).
    if let Some((ns, entries)) = normalized_credentials {
        for (account, val) in entries {
            let key = CredentialKey::new(ns, Some(channel_id.clone()), account)?;
            match val {
                Some(secret) => {
                    backend
                        .set_credential(key, SecretValue::new(secret))
                        .await?;
                }
                None => {
                    backend.remove_credential(key).await?;
                }
            }
        }
    }

    if args["activate"].as_bool().unwrap_or(false) {
        backend
            .set_active_provider(slot, channel_id.clone())
            .await?;
    }

    Ok(json!({
        "channelId": channel_id,
        "providers": list_providers(backend, credentials).await?,
    }))
}

pub async fn delete_channel(
    backend: &OpenLessBackend,
    credentials: &IosCredentialStore,
    args: Value,
) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let slot = parse_provider_slot(kind_str)?;
    let channel_id = args["channelId"]
        .as_str()
        .or_else(|| args["channelID"].as_str())
        .or_else(|| args["id"].as_str())
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "channelId is required")
        })?;

    if matches!(
        channel_id,
        IOS_SENSEVOICE_CHANNEL_ID | APPLE_SPEECH_CHANNEL_ID
    ) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "built-in on-device speech providers cannot be deleted",
        ));
    }

    match slot {
        ProviderSlot::Asr => {
            backend
                .delete_channel(ChannelKind::Asr, channel_id.into())
                .await?;
        }
        ProviderSlot::Llm => {
            backend
                .delete_channel(ChannelKind::Llm, channel_id.into())
                .await?;
        }
        ProviderSlot::Omni => {
            credentials.delete_omni_channel(channel_id).await?;
        }
    }
    list_providers(backend, credentials).await
}

pub async fn set_channel_credential(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let ns = parse_credential_namespace(kind_str)?;
    let channel_id = args["channelId"]
        .as_str()
        .or_else(|| args["channelID"].as_str())
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "channelId is required")
        })?;
    let account = args["account"].as_str().ok_or_else(|| {
        BackendError::new(BackendErrorCode::InvalidArgument, "account is required")
    })?;
    let normalized = normalize_credential_entry(ns, account, &args["value"])?;
    let key = CredentialKey::new(ns, Some(channel_id.to_owned()), account)?;
    match normalized {
        Some(value) => backend.set_credential(key, SecretValue::new(value)).await?,
        None => backend.remove_credential(key).await?,
    };
    Ok(json!({ "ok": true }))
}

pub async fn delete_channel_credential(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let ns = parse_credential_namespace(kind_str)?;
    let channel_id = args["channelId"]
        .as_str()
        .or_else(|| args["channelID"].as_str())
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "channelId is required")
        })?;
    let account = args["account"].as_str().ok_or_else(|| {
        BackendError::new(BackendErrorCode::InvalidArgument, "account is required")
    })?;
    let key = CredentialKey::new(ns, Some(channel_id.to_owned()), account)?;
    backend.remove_credential(key).await?;
    Ok(json!({ "ok": true }))
}

fn provider_kind_from_str(kind: &str) -> Result<ProviderKind, BackendError> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "asr" => Ok(ProviderKind::Asr),
        "llm" => Ok(ProviderKind::Llm),
        "omni" => Ok(ProviderKind::Omni),
        other => Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("unknown provider kind: {other}"),
        )),
    }
}

pub async fn test_channel(backend: &OpenLessBackend, args: Value) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let kind = provider_kind_from_str(kind_str)?;
    let channel_id = args["channelId"]
        .as_str()
        .or_else(|| args["channelID"].as_str())
        .map(str::to_owned);

    if matches!(
        channel_id.as_deref(),
        Some(IOS_SENSEVOICE_CHANNEL_ID | APPLE_SPEECH_CHANNEL_ID)
    ) {
        return Ok(json!({ "ok": true }));
    }

    let request = ProviderRequest {
        kind,
        thinking_enabled: args["thinkingEnabled"].as_bool().unwrap_or(false),
        channel_id: channel_id.clone(),
    };
    let started = std::time::Instant::now();
    let outcome = backend.services().provider.validate(request).await;
    let latency_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
    if let (Some(id), Some(ch_kind)) = (
        channel_id,
        match kind {
            ProviderKind::Asr => Some(ChannelKind::Asr),
            ProviderKind::Llm => Some(ChannelKind::Llm),
            ProviderKind::Omni => None,
        },
    ) {
        let _ = backend
            .record_channel_test(
                ch_kind,
                id,
                outcome.as_ref().is_ok_and(|res| res.ok),
                Some(latency_ms),
                outcome.as_ref().err().map(|e| e.message.clone()),
            )
            .await;
    }
    let result = outcome?;
    Ok(json!({ "ok": result.ok, "latencyMs": latency_ms }))
}

pub async fn fetch_channel_models(
    backend: &OpenLessBackend,
    args: Value,
) -> Result<Value, BackendError> {
    let kind_str = args["kind"]
        .as_str()
        .ok_or_else(|| BackendError::new(BackendErrorCode::InvalidArgument, "kind is required"))?;
    let kind = provider_kind_from_str(kind_str)?;
    let channel_id = args["channelId"]
        .as_str()
        .or_else(|| args["channelID"].as_str())
        .map(str::to_owned);
    let result = backend
        .services()
        .provider
        .list_models(ProviderRequest {
            kind,
            thinking_enabled: false,
            channel_id,
        })
        .await?;
    Ok(json!({ "models": result.models }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::credentials::MemoryVaultStorage;
    use crate::{CoreHost, CoreHostHandle, InitConfig, NativeCallbacks};

    fn make_provider_test_host() -> (std::path::PathBuf, CoreHostHandle) {
        let root =
            std::env::temp_dir().join(format!("openless-ios-providers-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let storage = Arc::new(MemoryVaultStorage::default());
        let creds = Arc::new(IosCredentialStore::with_storage(storage, None).unwrap());
        let cfg = InitConfig {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            locale: "zh-CN".into(),
            app_version: "2.0.3-test".into(),
            developer_mode: false,
            sync_origin: None,
        };
        let callbacks = NativeCallbacks {
            event: None,
            audio: None,
            context: 0,
        };
        let host = CoreHost::create_with_credentials(cfg, callbacks, creds).unwrap();
        (root, host)
    }

    async fn read_context_window(
        credentials: &IosCredentialStore,
        channel_id: &str,
    ) -> Option<String> {
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some(channel_id.to_owned()),
            CONTEXT_WINDOW_ACCOUNT,
        )
        .unwrap();
        credentials
            .read(key)
            .await
            .unwrap()
            .map(|secret| secret.expose_secret().to_owned())
    }

    #[test]
    fn context_window_validation_allows_blank_and_0_to_60_only() {
        assert_eq!(validate_context_window_value(&Value::Null).unwrap(), None);
        assert_eq!(validate_context_window_value(&json!("")).unwrap(), None);
        assert_eq!(validate_context_window_value(&json!("   ")).unwrap(), None);
        assert_eq!(
            validate_context_window_value(&json!("0")).unwrap(),
            Some("0".into())
        );
        assert_eq!(
            validate_context_window_value(&json!(" 05 ")).unwrap(),
            Some("5".into())
        );
        assert_eq!(
            validate_context_window_value(&json!("60")).unwrap(),
            Some("60".into())
        );

        for invalid in [
            json!("61"),
            json!("-1"),
            json!("+5"),
            json!("1.5"),
            json!("abc"),
            json!("999999999999999999"),
            json!(5),
            json!(true),
        ] {
            assert!(
                validate_context_window_value(&invalid).is_err(),
                "expected invalid value {invalid:?}"
            );
        }

        assert!(normalize_credential_entry(
            CredentialNamespace::Asr,
            CONTEXT_WINDOW_ACCOUNT,
            &json!("5"),
        )
        .is_err());
        assert!(normalize_credential_entry(
            CredentialNamespace::Omni,
            CONTEXT_WINDOW_ACCOUNT,
            &json!(""),
        )
        .is_err());
    }

    #[test]
    fn upsert_channel_uses_core_defaults_and_respects_explicit_inherit_and_validation() {
        let (root, host) = make_provider_test_host();

        host.runtime.block_on(async {
            let backend = &host.inner.backend;
            let credentials = &host.inner.credentials;

            // Invalid value on create must fail without creating a channel.
            let bad = upsert_channel(
                backend,
                credentials,
                json!({
                    "kind": "llm",
                    "providerType": "custom",
                    "name": "Invalid Custom",
                    "credentials": {
                        CONTEXT_WINDOW_ACCOUNT: "61"
                    }
                }),
            )
            .await;
            assert!(bad.is_err());
            assert!(credentials
                .list_channels(ChannelKind::Llm)
                .await
                .unwrap()
                .is_empty());

            // Omitting the key on create lets Core seed default 0 for custom/lmstudio.
            let created_custom = upsert_channel(
                backend,
                credentials,
                json!({
                    "kind": "llm",
                    "providerType": "custom",
                    "name": "Custom Default",
                    "credentials": {
                        "ark.endpoint": "http://localhost:1234/v1",
                        "ark.model_id": "small-model"
                    }
                }),
            )
            .await
            .unwrap();
            let custom_id = created_custom["channelId"].as_str().unwrap().to_owned();
            assert_eq!(
                read_context_window(credentials, &custom_id)
                    .await
                    .as_deref(),
                Some("0")
            );
            let custom_row = created_custom["providers"]["llm"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == custom_id)
                .unwrap();
            assert_eq!(custom_row["configuration"][CONTEXT_WINDOW_ACCOUNT], "0");
            assert_eq!(
                created_custom["providers"]["llmDefaultContextWindowMinutes"]["custom"],
                0
            );
            assert_eq!(
                created_custom["providers"]["llmDefaultContextWindowMinutes"]["lmstudio"],
                0
            );
            assert_eq!(
                created_custom["providers"]["polishContextWindowMinutes"],
                backend.get_preferences().polish_context_window_minutes
            );

            // Explicit blank on create deletes Core's seeded default so the channel inherits global.
            let created_inherit = upsert_channel(
                backend,
                credentials,
                json!({
                    "kind": "llm",
                    "providerType": "custom",
                    "name": "Custom Inherit",
                    "credentials": {
                        "ark.endpoint": "http://localhost:1234/v1",
                        "ark.model_id": "large-model",
                        CONTEXT_WINDOW_ACCOUNT: ""
                    }
                }),
            )
            .await
            .unwrap();
            let inherit_id = created_inherit["channelId"].as_str().unwrap().to_owned();
            assert_eq!(read_context_window(credentials, &inherit_id).await, None);

            // OpenAI without explicit value remains unset (inherits global).
            let created_openai = upsert_channel(
                backend,
                credentials,
                json!({
                    "kind": "llm",
                    "providerType": "openai",
                    "name": "OpenAI",
                    "credentials": {
                        "ark.model_id": "gpt-4o-mini"
                    }
                }),
            )
            .await
            .unwrap();
            let openai_id = created_openai["channelId"].as_str().unwrap().to_owned();
            assert_eq!(read_context_window(credentials, &openai_id).await, None);

            // set_channel_credential rejects invalid values and updates/clears valid ones.
            assert!(set_channel_credential(
                backend,
                json!({
                    "kind": "llm",
                    "channelId": custom_id,
                    "account": CONTEXT_WINDOW_ACCOUNT,
                    "value": "99"
                })
            )
            .await
            .is_err());
            assert_eq!(
                read_context_window(credentials, &custom_id)
                    .await
                    .as_deref(),
                Some("0")
            );

            set_channel_credential(
                backend,
                json!({
                    "kind": "llm",
                    "channelId": custom_id,
                    "account": CONTEXT_WINDOW_ACCOUNT,
                    "value": "12"
                }),
            )
            .await
            .unwrap();
            assert_eq!(
                read_context_window(credentials, &custom_id)
                    .await
                    .as_deref(),
                Some("12")
            );

            set_channel_credential(
                backend,
                json!({
                    "kind": "llm",
                    "channelId": custom_id,
                    "account": CONTEXT_WINDOW_ACCOUNT,
                    "value": ""
                }),
            )
            .await
            .unwrap();
            assert_eq!(read_context_window(credentials, &custom_id).await, None);
        });

        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }
}
