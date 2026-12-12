//! Shared JSON-RPC command dispatchers for non-Tauri hosts (Linux Web, HarmonyOS, Android).
//!
//! Each dispatcher is domain-scoped and returns `Option<Result<Value, String>>` so hosts can:
//! - intercept host-specific commands and policy allowlists first,
//! - keep synchronous domains synchronous (requiring no Tokio runtime), and
//! - compose only the domains they expose.

use std::path::Path;

use serde_json::{json, Value};

use crate::{ChannelKind, OpenLessBackend, ProviderKind, ProviderRequest, ProviderSlot, SessionId};

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing {key}"))
}

fn required_non_empty<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("missing {key}"))
}

fn optional_str(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn required_bool(args: &Value, key: &str) -> Result<bool, String> {
    args.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{key} must be boolean"))
}

fn parse_channel_kind(args: &Value) -> Result<ChannelKind, String> {
    ChannelKind::parse(required_non_empty(args, "kind")?).map_err(|e| e.to_string())
}

fn parse_provider_kind(args: &Value) -> Result<ProviderKind, String> {
    match required_non_empty(args, "kind")? {
        "asr" => Ok(ProviderKind::Asr),
        "llm" => Ok(ProviderKind::Llm),
        "omni" => Ok(ProviderKind::Omni),
        _ => Err("invalid provider kind".into()),
    }
}

fn parse_session_id(args: &Value, key: &str) -> Result<SessionId, String> {
    let raw = required_non_empty(args, key)?;
    uuid::Uuid::parse_str(raw)
        .map(SessionId::from_uuid)
        .map_err(|error| format!("invalid {key}: {error}"))
}

fn from_arg<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null))
        .map_err(|error| error.to_string())
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

/// Sync: provider descriptor catalog (`list_provider_descriptors`).
pub fn dispatch_provider_descriptors(command: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match command {
        "list_provider_descriptors" => (|| {
            let kind = parse_provider_kind(args)?;
            to_value(crate::provider_rules::provider_descriptors(kind))
        })(),
        _ => return None,
    })
}

/// Sync: core vocabulary & read-only correction rules (Android + Harmony + Linux).
pub fn dispatch_vocabulary_basic(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match command {
        "list_vocab" => b
            .list_vocabulary()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "add_vocab" => (|| {
            let entry = b
                .add_vocabulary(
                    required_non_empty(args, "phrase")?.into(),
                    optional_str(args, "note"),
                )
                .map_err(|e| e.to_string())?;
            to_value(entry)
        })(),
        "remove_vocab" => (|| {
            b.remove_vocabulary(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "update_vocab" => (|| {
            b.update_vocabulary_phrase(
                required_non_empty(args, "id")?,
                required_non_empty(args, "phrase")?.into(),
            )
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "set_vocab_enabled" => (|| {
            b.set_vocabulary_enabled(
                required_non_empty(args, "id")?,
                required_bool(args, "enabled")?,
            )
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "list_correction_rules" => b
            .list_correction_rules()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        _ => return None,
    })
}

/// Sync: full vocabulary, presets, groups, correction rules, and pending suggestions.
pub fn dispatch_vocabulary_full(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    if let Some(result) = dispatch_vocabulary_basic(b, command, args) {
        return Some(result);
    }
    Some(match command {
        "add_learned_vocab" => (|| {
            b.add_learned_vocabulary(required_non_empty(args, "phrase")?.into())
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "add_correction_rule" => (|| {
            let rule = b
                .add_correction_rule(
                    required_non_empty(args, "pattern")?.into(),
                    required_non_empty(args, "replacement")?.into(),
                )
                .map_err(|e| e.to_string())?;
            to_value(rule)
        })(),
        "remove_correction_rule" => (|| {
            b.remove_correction_rule(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "set_correction_rule_enabled" => (|| {
            let enabled = args
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled required")?;
            b.set_correction_rule_enabled(required_non_empty(args, "id")?, enabled)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "list_vocab_presets" => b
            .list_vocabulary_presets()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "save_vocab_presets" => (|| {
            let store: crate::VocabPresetStore = from_arg(args, "store")?;
            b.save_vocabulary_presets(&store)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "accept_pending_correction" => (|| {
            b.accept_pending_correction(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "reject_pending_correction" => (|| {
            b.reject_pending_correction(required_non_empty(args, "id")?);
            Ok(Value::Null)
        })(),
        "dismiss_vocab_suggestions" => {
            b.dismiss_pending_corrections();
            Ok(Value::Null)
        }
        "list_vocab_groups" => b
            .vocabulary_groups()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "set_active_vocab_group" => (|| {
            let id: Option<String> = from_arg(args, "id")?;
            b.set_active_vocabulary_group(id.as_deref())
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "write_vocab_group" => (|| {
            let expected = from_arg(args, "expected")?;
            let draft = from_arg(args, "draft")?;
            b.write_vocabulary_group(expected, draft)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "append_vocab_phrases" => (|| {
            let group_id: Option<String> = from_arg(args, "groupId")?;
            let phrases = from_arg(args, "phrases")?;
            b.append_vocabulary_phrases(group_id.as_deref(), phrases)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        _ => return None,
    })
}

/// Sync: read-only style pack list (`list_style_packs`).
pub fn dispatch_style_packs_readonly(
    b: &OpenLessBackend,
    command: &str,
) -> Option<Result<Value, String>> {
    Some(match command {
        "list_style_packs" => b
            .list_style_packs(&b.get_preferences().active_style_pack_id)
            .map_err(|e| e.to_string())
            .and_then(to_value),
        _ => return None,
    })
}

/// Sync: full style-pack CRUD, icons, zip import/export, and default prompts.
pub fn dispatch_style_packs_full(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    if let Some(result) = dispatch_style_packs_readonly(b, command) {
        return Some(result);
    }
    Some(match command {
        "create_style_pack_from_template" => (|| {
            let template: crate::StylePack = from_arg(args, "template")?;
            b.create_style_pack(template)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "save_style_pack" => (|| {
            let pack: crate::StylePack = from_arg(args, "stylePack")?;
            b.update_style_pack(pack)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "preview_style_pack_runtime" => (|| {
            let pack: crate::StylePack = from_arg(args, "stylePack")?;
            to_value(b.preview_style_pack_runtime(&pack))
        })(),
        "set_active_style_pack" => (|| {
            b.activate_style_pack(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "set_style_pack_enabled" => (|| {
            b.set_style_pack_enabled(
                required_non_empty(args, "id")?,
                required_bool(args, "enabled")?,
            )
            .map_err(|e| e.to_string())?;
            b.list_style_packs(&b.get_preferences().active_style_pack_id)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "read_style_pack_icon" => (|| {
            b.read_style_pack_icon(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "set_style_pack_icon" => (|| {
            let png: Option<Vec<u8>> = from_arg(args, "png")?;
            b.set_style_pack_icon(required_non_empty(args, "id")?, png.as_deref())
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "reset_builtin_style_pack" => (|| {
            b.reset_builtin_style_pack(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "delete_style_pack" => (|| {
            b.remove_style_pack(required_non_empty(args, "id")?)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "set_default_polish_mode" => (|| {
            let mode = from_arg(args, "mode")?;
            let id = crate::style_packs::builtin_style_pack_id(mode);
            b.activate_style_pack(id).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "set_style_enabled" => (|| {
            let mode = from_arg(args, "mode")?;
            let id = crate::style_packs::builtin_style_pack_id(mode);
            b.set_style_pack_enabled(id, required_bool(args, "enabled")?)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "import_style_pack_from_zip" => (|| {
            let path = Path::new(required_non_empty(args, "zipPath")?);
            b.import_style_pack_path(path)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "export_style_pack_to_zip" => (|| {
            let target = required_non_empty(args, "targetPath")?;
            b.export_style_pack_path(required_non_empty(args, "id")?, Path::new(target))
                .map_err(|e| e.to_string())?;
            Ok(json!(target))
        })(),
        "get_default_style_system_prompts" => to_value(crate::StyleSystemPrompts::default()),
        _ => return None,
    })
}

/// Sync: basic history & activity queries (Android + Harmony + Linux).
pub fn dispatch_history_basic(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match command {
        "list_history" => b
            .list_history()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "get_history_page" => (|| {
            let offset = args["offset"]
                .as_u64()
                .ok_or("offset must be an unsigned integer")?;
            let limit = args["limit"]
                .as_u64()
                .ok_or("limit must be an unsigned integer")?;
            if limit == 0 || limit > 100 {
                return Err("limit must be between 1 and 100".into());
            }
            let page = b
                .list_history_page_offset(usize::try_from(offset).unwrap_or(usize::MAX), limit as usize)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "total": page.total_count, "items": page.items }))
        })(),
        "get_history_count" => b
            .count_history()
            .map(|count| json!(count))
            .map_err(|e| e.to_string()),
        "get_activity_stats" => b
            .list_activity()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        _ => return None,
    })
}

/// Sync: extended history, activity apps, expression profile, dictation targets, and sync E2EE cancel.
pub fn dispatch_history_and_state_full(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    if let Some(result) = dispatch_history_basic(b, command, args) {
        return Some(result);
    }
    Some(match command {
        "get_activity_apps" => (|| {
            let year = args["year"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or("invalid activity year")?;
            b.list_activity_apps(year)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "apply_quick_note_repolish" => (|| {
            b.apply_history_repolish(
                required_non_empty(args, "sessionId")?,
                required_str(args, "text")?.into(),
                optional_str(args, "stylePackId"),
            )
            .map_err(|e| e.to_string())
            .and_then(to_value)
        })(),
        "get_expression_profile" => b
            .expression_profile_directions()
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "clear_expression_profile" => (|| {
            b.clear_expression_profile().map_err(|e| e.to_string())?;
            Ok(Value::Null)
        })(),
        "get_dictation_style_target" => to_value(b.dictation_style_target()),
        "update_dictation_style" => (|| {
            let session = parse_session_id(args, "sessionId")?;
            let selection = from_arg(args, "selection")?;
            b.update_dictation_style(session, selection)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "get_dictation_translation_target" => to_value(b.dictation_translation_target()),
        "select_dictation_translation_target" => (|| {
            let session = parse_session_id(args, "sessionId")?;
            let target = required_non_empty(args, "targetLanguage")?.into();
            b.select_dictation_translation_target(session, target)
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        _ => return None,
    })
}

/// Async: basic channel CRUD (Android + Harmony + Linux).
pub async fn dispatch_channels_basic(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match command {
        "list_channels" => async {
            let kind = parse_channel_kind(args)?;
            let channels = b.list_channels(kind).await.map_err(|e| e.to_string())?;
            to_value(channels)
        }
        .await,
        "create_channel" => async {
            let kind = parse_channel_kind(args)?;
            let provider = args
                .get("providerType")
                .or_else(|| args.get("provider_type"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or("missing providerType")?;
            let name = args.get("name").and_then(Value::as_str).unwrap_or("");
            let id = b
                .create_channel(kind, provider.into(), name.into())
                .await
                .map_err(|e| e.to_string())?;
            to_value(id)
        }
        .await,
        "rename_channel" => async {
            let kind = parse_channel_kind(args)?;
            let id = required_non_empty(args, "id")?.into();
            let name = required_str(args, "name")?.into();
            b.rename_channel(kind, id, name)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        "delete_channel" => async {
            let kind = parse_channel_kind(args)?;
            let id = required_non_empty(args, "id")?.into();
            b.delete_channel(kind, id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        "delete_channel_if_blank" => async {
            let kind = parse_channel_kind(args)?;
            let id = required_non_empty(args, "id")?.into();
            let deleted = b
                .delete_channel_if_blank(kind, id)
                .await
                .map_err(|e| e.to_string())?;
            to_value(deleted)
        }
        .await,
        "set_channel_enabled" => async {
            let kind = parse_channel_kind(args)?;
            let id = required_non_empty(args, "id")?.into();
            let enabled = required_bool(args, "enabled")?;
            b.set_channel_enabled(kind, id, enabled)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        "reorder_channels" => async {
            let kind = parse_channel_kind(args)?;
            let ids: Vec<String> =
                serde_json::from_value(args.get("ids").cloned().unwrap_or(Value::Null))
                    .map_err(|_| "ids must be a string array".to_string())?;
            b.reorder_channels(kind, ids)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        "record_channel_test" => async {
            let kind = parse_channel_kind(args)?;
            let id = required_non_empty(args, "id")?.into();
            let ok = required_bool(args, "ok")?;
            let raw_latency = args
                .get("latencyMs")
                .or_else(|| args.get("latency_ms"))
                .unwrap_or(&Value::Null);
            let latency = if raw_latency.is_null() {
                None
            } else {
                Some(
                    u32::try_from(raw_latency.as_u64().ok_or("invalid latencyMs")?)
                        .map_err(|_| "invalid latencyMs")?,
                )
            };
            let raw_error = args.get("error").unwrap_or(&Value::Null);
            if !raw_error.is_null() && !raw_error.is_string() {
                return Err("error must be a string or null".into());
            }
            let error = raw_error.as_str().map(str::to_owned);
            b.record_channel_test(kind, id, ok, latency, error)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        _ => return None,
    })
}

/// Async: full channel CRUD + provider type & active slot selection.
pub async fn dispatch_channels_full(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    if let Some(result) = dispatch_channels_basic(b, command, args).await {
        return Some(result);
    }
    Some(match command {
        "set_channel_provider_type" => async {
            let kind = parse_channel_kind(args)?;
            let id = required_non_empty(args, "id")?.into();
            let provider_type = required_non_empty(args, "providerType")?.into();
            b.set_channel_provider_type(kind, id, provider_type)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        "set_active_asr_provider" | "set_active_llm_provider" | "set_active_omni_provider" => {
            async {
                let slot = match command {
                    "set_active_asr_provider" => ProviderSlot::Asr,
                    "set_active_llm_provider" => ProviderSlot::Llm,
                    _ => ProviderSlot::Omni,
                };
                let provider = required_non_empty(args, "provider")?.into();
                let status = b
                    .set_active_provider(slot, provider)
                    .await
                    .map_err(|e| e.to_string())?;
                to_value(status)
            }
            .await
        }
        _ => return None,
    })
}

/// Async: credentials status/read/write, provider model listing & validation, and auxiliary repolish.
pub async fn dispatch_providers(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match command {
        "get_credentials" => b
            .get_credentials_status()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "read_credential" => async {
            let account = required_non_empty(args, "account")?;
            let key = crate::credential_accounts::credential_key(
                account,
                optional_str(args, "provider"),
            )
            .map_err(|e| e.to_string())?;
            let secret = b.read_credential(key).await.map_err(|e| e.to_string())?;
            Ok(json!(secret.map(crate::SecretValue::into_exposed)))
        }
        .await,
        "set_credential" => async {
            let account = required_non_empty(args, "account")?;
            let key = crate::credential_accounts::credential_key(
                account,
                optional_str(args, "provider"),
            )
            .map_err(|e| e.to_string())?;
            let value = args
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let status = b
                .set_credential(key, crate::SecretValue::new(value))
                .await
                .map_err(|e| e.to_string())?;
            to_value(status)
        }
        .await,
        "list_provider_models" => async {
            let request = ProviderRequest {
                kind: parse_provider_kind(args)?,
                channel_id: optional_str(args, "channelId")
                    .or_else(|| optional_str(args, "channel_id")),
                thinking_enabled: b.get_preferences().llm_thinking_enabled,
            };
            b.services().provider.list_models(request)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "validate_provider_credentials" => async {
            let request = ProviderRequest {
                kind: parse_provider_kind(args)?,
                channel_id: optional_str(args, "channelId")
                    .or_else(|| optional_str(args, "channel_id")),
                thinking_enabled: b.get_preferences().llm_thinking_enabled,
            };
            b.services().provider.validate(request)
                .await
                .map_err(|error| {
                    error
                        .details
                        .as_ref()
                        .and_then(|details| details.get("siwc"))
                        .map(|details| format!("siwc:{details}"))
                        .unwrap_or(error.message)
                })
                .and_then(to_value)
        }
        .await,
        "repolish" => async {
            let result = b
                .services()
                .auxiliary
                .repolish(crate::RepolishRequest {
                    raw_text: required_str(args, "rawText")?.into(),
                    style_pack_id: optional_str(args, "stylePackId"),
                    front_app: None,
                })
                .await
                .map_err(|e| e.to_string())?;
            to_value(result)
        }
        .await,
        _ => return None,
    })
}

/// Async: style-pack marketplace & GitHub device-flow auth.
pub async fn dispatch_marketplace(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    let api = &b.services().marketplace;
    Some(match command {
        "marketplace_list" => {
            let query = crate::MarketplaceQuery {
                query: optional_str(args, "query"),
                sort: optional_str(args, "sort"),
                limit: args.get("limit").and_then(Value::as_u64).map(|v| v as u32),
            };
            api.list(query)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        "marketplace_detail" => async {
            api.detail(required_non_empty(args, "packId")?.into())
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "marketplace_install" => async {
            api.install(required_non_empty(args, "packId")?.into())
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "marketplace_like" => async {
            api.toggle_like(required_non_empty(args, "packId")?.into())
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "marketplace_delete" => async {
            api.delete(required_non_empty(args, "packId")?.into())
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        "marketplace_my_likes" => api
            .my_likes()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "marketplace_my_packs" => api
            .my_packs()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "marketplace_auth_status" => api
            .auth_status()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "marketplace_logout" => api
            .logout()
            .await
            .map(|()| Value::Null)
            .map_err(|e| e.to_string()),
        "marketplace_upload" => async {
            api.upload(
                required_non_empty(args, "packId")?.into(),
                optional_str(args, "originPackId"),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "github_device_flow_start" => async {
            // Rename `intervalSecs`/`expiresInSecs` -> `interval`/`expiresIn` for the TS client,
            // and clear a cancelled prior flow automatically on retry.
            let flow = match api.start_device_flow().await {
                Ok(flow) => flow,
                Err(error) => {
                    let message = error.to_string();
                    if message.contains("取消") || message.contains("cancel") {
                        let _ = api.cancel_device_flow(None).await;
                        api.start_device_flow().await.map_err(|e| e.to_string())?
                    } else {
                        return Err(message);
                    }
                }
            };
            Ok(json!({
                "flowId": flow.flow_id,
                "userCode": flow.user_code,
                "verificationUri": flow.verification_uri,
                "interval": flow.interval_secs,
                "expiresIn": flow.expires_in_secs,
            }))
        }
        .await,
        "github_device_flow_poll" => async {
            api.poll_device_flow(required_non_empty(args, "flowId")?.into())
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "github_device_flow_cancel" => async {
            api.cancel_device_flow(optional_str(args, "flowId"))
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        .await,
        _ => return None,
    })
}

/// Async: legacy v1 cloud sync commands (preserved intact).
pub async fn dispatch_cloud_sync_v1(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match command {
        "cloud_sync_status" => b
            .cloud_sync_status()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_upload" => async {
            let base_revision = args
                .get("baseRevision")
                .and_then(Value::as_u64)
                .ok_or("baseRevision required")?;
            let ui_preferences: crate::CloudSyncUiPreferences = from_arg(args, "uiPreferences")?;
            b.cloud_sync_upload(base_revision, ui_preferences)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "cloud_sync_restore" => b
            .cloud_sync_restore()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_delete" => async {
            let base_revision = args
                .get("baseRevision")
                .and_then(Value::as_u64)
                .ok_or("baseRevision required")?;
            b.cloud_sync_delete(base_revision)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        _ => return None,
    })
}

/// Async: E2EE cloud sync commands (`cloud_sync_e2ee_*`, excluding host-cached `status`).
pub async fn dispatch_cloud_sync_e2ee(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    Some(match command {
        "cloud_sync_e2ee_cancel" => (|| {
            b.cloud_sync_e2ee_cancel(required_non_empty(args, "taskId")?.into())
                .map_err(|e| e.to_string())
                .and_then(to_value)
        })(),
        "cloud_sync_e2ee_refresh_backup_metadata" => b
            .cloud_sync_e2ee_refresh_backup_metadata()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_claim_setup_prompt" => b
            .cloud_sync_e2ee_claim_setup_prompt()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_lock" => b
            .cloud_sync_e2ee_lock()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_sync_now" => b
            .cloud_sync_e2ee_sync_now()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_sign_out" => b
            .cloud_sync_e2ee_sign_out()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_sign_in_with_token" => b
            .cloud_sync_e2ee_sign_in_with_token()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_begin_sign_in" => b
            .cloud_sync_e2ee_begin_sign_in()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_get_ui_preferences" => b
            .cloud_sync_e2ee_get_ui_preferences()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_get_ui_preferences_snapshot" => b
            .cloud_sync_e2ee_get_ui_preferences_snapshot()
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value),
        "cloud_sync_e2ee_prepare_enable" => async {
            let consent = required_non_empty(args, "consentVersion")?.into();
            let expected_scope = from_arg(args, "expectedScope")?;
            b.cloud_sync_e2ee_prepare_enable(consent, expected_scope)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_create" => async {
            b.cloud_sync_e2ee_create(
                required_non_empty(args, "password")?.into(),
                required_non_empty(args, "passwordConfirmation")?.into(),
                args.get("rememberKey")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                required_non_empty(args, "consentVersion")?.into(),
                required_non_empty(args, "observedRevision")?.into(),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_unlock" => async {
            b.cloud_sync_e2ee_unlock(
                required_non_empty(args, "password")?.into(),
                args.get("rememberKey")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_set_enabled" => async {
            b.cloud_sync_e2ee_set_enabled(required_bool(args, "enabled")?)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_preview_restore" => async {
            b.cloud_sync_e2ee_preview_restore(required_non_empty(args, "observedRevision")?.into())
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_change_password" => async {
            b.cloud_sync_e2ee_change_password(
                required_non_empty(args, "currentPassword")?.into(),
                required_non_empty(args, "newPassword")?.into(),
                required_non_empty(args, "confirmation")?.into(),
                args.get("rememberKey")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_delete_remote" => async {
            b.cloud_sync_e2ee_delete_remote(
                required_non_empty(args, "expectedVaultId")?.into(),
                required_non_empty(args, "observedRevision")?.into(),
                args.get("confirmed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_configure_server" => async {
            b.cloud_sync_e2ee_configure_server(
                optional_str(args, "origin"),
                required_non_empty(args, "token")?.into(),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_poll_sign_in" => async {
            b.cloud_sync_e2ee_poll_sign_in(
                required_non_empty(args, "authorizationSessionId")?.into(),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_cancel_sign_in" => async {
            b.cloud_sync_e2ee_cancel_sign_in(
                required_non_empty(args, "authorizationSessionId")?.into(),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_set_ui_preferences_checked" => async {
            b.cloud_sync_e2ee_set_ui_preferences_checked(
                required_non_empty(args, "locale")?.into(),
                required_non_empty(args, "fontScale")?.into(),
                optional_str(args, "expectedRevision"),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(to_value)
        }
        .await,
        "cloud_sync_e2ee_apply_restore" => async {
            let preview_id = required_non_empty(args, "previewId")?.into();
            let mode: crate::cloud_sync_e2ee::RestoreMode = from_arg(args, "mode")?;
            let choices: Vec<crate::cloud_sync_e2ee::SyncConflictChoice> =
                serde_json::from_value(
                    args.get("conflictChoices")
                        .cloned()
                        .unwrap_or_else(|| json!([])),
                )
                .map_err(|e| e.to_string())?;
            b.cloud_sync_e2ee_apply_restore(preview_id, mode, choices)
                .await
                .map_err(|e| e.to_string())
                .and_then(to_value)
        }
        .await,
        _ => return None,
    })
}

/// Async: SIWC status, model list, and non-browser actions (`cancel`, `select`, `disconnect`,
/// `acknowledge`, `retry`). Browser-launching sign-in actions remain in host adapters.
pub async fn dispatch_siwc_common(
    b: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    let is_non_browser_action = command == "siwc_action"
        && matches!(
            args.get("action").and_then(Value::as_str),
            Some("cancel" | "select" | "disconnect" | "acknowledge" | "retry")
        );
    if !matches!(command, "siwc_status" | "siwc_models") && !is_non_browser_action {
        return None;
    }
    Some(
        async {
            let channel = required_non_empty(args, "channelId")?.to_string();
            let service = b.siwc_for_channel(&channel).await.map_err(|e| e.to_string())?;
            let result = match command {
                "siwc_status" => {
                    let status = service.status(&channel).await.map_err(|e| e.to_string())?;
                    to_value(status)?
                }
                "siwc_models" => {
                    let models = service
                        .list_models(&channel)
                        .await
                        .map_err(|e| e.to_string())?;
                    return to_value(models);
                }
                _ => {
                    let action = required_non_empty(args, "action")?;
                    if matches!(action, "select" | "disconnect") {
                        b.invalidate_channel_test(ChannelKind::Llm, channel.clone())
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    match action {
                        "cancel" => {
                            service
                                .cancel_sign_in(&channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "select" => {
                            service
                                .select_account(
                                    channel,
                                    required_non_empty(args, "registrationId")?.into(),
                                )
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "disconnect" => to_value(
                            service
                                .disconnect(&channel)
                                .await
                                .map_err(|e| e.to_string())?,
                        )?,
                        "acknowledge" => {
                            service
                                .acknowledge_welcome(channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "retry" => {
                            service
                                .retry_usage(channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        _ => return Err("unsupported SIWC action".into()),
                    }
                }
            };
            b.refresh_and_publish_credentials()
                .await
                .map_err(|e| e.to_string())?;
            Ok(result)
        }
        .await,
    )
}
