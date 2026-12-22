use super::*;

pub(super) fn control_error(error: openless_core::BackendError) -> Value {
    json!({"ok":false,"error":error.message,"errorCode":error.code,"retryable":error.retryable})
}

pub(super) fn dispatch_control(
    host: &Host,
    command: &str,
    args: &Value,
) -> Result<Value, openless_core::BackendError> {
    use openless_core::{BackendError, BackendErrorCode};
    let invalid = |message: &str| BackendError::new(BackendErrorCode::InvalidState, message);
    if host.shutdown.is_requested() {
        return Err(invalid("Backend is shutting down"));
    }
    if let Some(result) = ask::dispatch(host, command, args) {
        return result;
    }
    let backend = || {
        host.backend
            .as_deref()
            .ok_or_else(|| invalid("Backend unavailable"))
    };
    let runtime = || {
        host.runtime
            .as_ref()
            .ok_or_else(|| invalid("Runtime unavailable"))
    };
    match command {
        "copy_text_to_clipboard" => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            if !text.is_empty() {
                let destination = openless_linux_host::copy_to_system_clipboard(text)?;
                log::info!(
                    "Copied {} characters to {}",
                    text.chars().count(),
                    destination.as_str()
                );
            }
            Ok(json!({"copied":!text.is_empty()}))
        }
        "stop_dictation" | "cancel_dictation" => {
            let session: Option<openless_core::SessionId> = args
                .get("sessionId")
                .map(|id| serde_json::from_value(id.clone()))
                .transpose()
                .map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "Invalid recording session ID",
                    )
                })?;
            if command == "cancel_dictation" {
                runtime()?.block_on(backend()?.cancel_dictation(session))?;
                Ok(json!({"cancelled":true}))
            } else {
                if let Some(session) = session {
                    runtime()?.block_on(backend()?.stop_dictation_session(session))?;
                } else {
                    runtime()?.block_on(backend()?.stop_dictation())?;
                }
                Ok(json!({"stopped":true}))
            }
        }
        "finalize_voice_edit_dictation"
        | "start_voice_edit_instruction"
        | "stop_voice_edit_instruction"
        | "finalize_voice_edit_instruction"
        | "commit_voice_edit"
        | "commit_voice_edit_session"
        | "cancel_voice_edit_session"
        | "revert_voice_edit" => {
            let runtime = runtime()?;
            let Some(id) = args.get("sessionId").and_then(Value::as_str) else {
                if command == "cancel_voice_edit_session"
                    && runtime.block_on(host.voice_edit.snapshot()).is_none()
                {
                    runtime.block_on(host.voice_edit.revoke(backend()?));
                    return Ok(Value::Null);
                }
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "Missing voice edit session ID",
                ));
            };
            if command == "start_voice_edit_instruction" {
                hotkeys::stop_monitor(&host.mic_monitor);
            }
            if openless_linux_host::session_lifecycle::capture_blocked()
                && command != "cancel_voice_edit_session"
            {
                return Err(invalid("Login session is suspended"));
            }
            let result = runtime.block_on(
                host.voice_edit.action(
                    host.backend
                        .as_ref()
                        .ok_or_else(|| invalid("Backend unavailable"))?,
                    command,
                    id,
                ),
            );
            let _ = host.host_events.try_send(DesktopEvent::VoiceEdit);
            result.map(json_value)
        }
        "revert_selection_voice_preview" if args.get("qaSessionId").is_some() => {
            let turn = parse_session_arg(args, "qaSessionId")
                .map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
            runtime()?.block_on(backend()?.services().qa.revert_edit_preview(turn))?;
            Ok(json!({"reverted":true}))
        }
        "confirm_selection_polish_preview"
        | "revert_selection_polish_preview"
        | "revert_selection_voice_preview" => {
            let runtime = runtime()?;
            let selection = &backend()?.services().selection;
            let session_id = runtime
                .block_on(selection.snapshot())?
                .session_id
                .ok_or_else(|| invalid("selection preview is not active"))?;
            if command == "confirm_selection_polish_preview" {
                host.selection_preview_pending
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                let text = required_str(args, "text").map_err(|message| {
                    BackendError::new(BackendErrorCode::InvalidArgument, message)
                })?;
                runtime.block_on(selection.confirm(session_id, Some(text.to_owned())))?;
                Ok(json!({"confirmed":true}))
            } else {
                runtime.block_on(selection.revert(session_id))?;
                Ok(json!({"reverted":true}))
            }
        }
        _ => dispatch(host, command, args)
            .map_err(|message| BackendError::new(BackendErrorCode::Platform, message)),
    }
}

pub(super) fn dispatch(host: &Host, command: &str, _args: &Value) -> Result<Value, String> {
    if host.shutdown.is_requested() {
        return Err("Backend is shutting down; no new operation was accepted".into());
    }
    if let Some(result) = ask::dispatch(host, command, _args) {
        return result.map_err(|error| error.to_string());
    }
    if let Some(result) = siwc_api::dispatch(host, command, _args) {
        return result;
    }
    if let Some(result) = local_asr::dispatch(host, command, _args) {
        return result;
    }
    let dir = data_dir();
    let backend = host.backend.as_deref();
    if let Some(result) = system::dispatch(host, command, _args) {
        return result;
    }
    match command {
        "desktop_ready" => Ok(json!({
            "requested": !host.headless && openless_linux_host::linux_access::request_desktop_unlock()
        })),
        "get_startup_snapshot" => Ok(json!({
            "contractVersion": "2.0.0",
            "backend": { "running": backend.is_some() }
        })),
        "get_active_app" => Ok(if host.headless {
            Value::Null
        } else {
            json_value(openless_linux_host::active_app_metadata(&host.text_access))
        }),
        "get_platform_capabilities" => {
            let backend = backend.ok_or("Backend is not ready")?;
            let runtime = host
                .runtime
                .as_ref()
                .ok_or("Backend runtime is not ready")?;
            let capabilities = runtime
                .block_on(backend.services().platform.capabilities())
                .map_err(|error| error.to_string())?;
            serde_json::to_value(capabilities).map_err(|error| error.to_string())
        }
        "get_settings" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(serde_json::to_value(backend.get_preferences()).unwrap_or(Value::Null))
        }
        "get_settings_snapshot" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let (preferences, revision) = backend.settings_snapshot();
            Ok(json!({
                "preferences": serde_json::to_value(preferences).unwrap_or(Value::Null),
                "revision": revision,
            }))
        }
        "get_credentials" => {
            let (backend, runtime) = match (backend, host.runtime.as_ref()) {
                (Some(backend), Some(runtime)) => (backend, runtime),
                _ => return Err("后端未就绪".to_string()),
            };
            let status = runtime
                .block_on(backend.get_credentials_status())
                .map_err(|error| error.to_string())?;
            Ok(serde_json::to_value(status).unwrap_or(Value::Null))
        }

        "set_settings" | "save_settings" | "update_setting_fields" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .settings_runtime
                .as_deref()
                .ok_or_else(|| "设置运行时未就绪".to_string())?;
            let edits: std::collections::BTreeMap<String, Value> = _args
                .get("edits")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default();
            let (previous, revision) = backend.settings_snapshot();
            let draft = openless_core::preference_patch::patch_preferences_with_profile(
                &previous,
                &edits,
                backend.platform_profile(),
            )
            .map_err(|error| error.to_string())?;
            backend
                .update_settings(
                    draft,
                    openless_core::SettingsUpdateOptions {
                        expected_preferences_revision: Some(revision),
                        ..openless_core::SettingsUpdateOptions::STRICT
                    },
                    runtime,
                )
                .map_err(|error| error.to_string())?;
            let updated = backend.get_preferences();

            if let Ok(manager) = openless_linux_host::AutostartManager::detect_gui() {
                if manager.is_enabled().unwrap_or(false) {
                    if let Err(error) = manager.sync_minimized(updated.start_minimized) {
                        log::warn!("[linux] update autostart minimized flag failed: {error}");
                    }
                }
            }
            Ok(json!({
                "preferences": serde_json::to_value(updated).unwrap_or(Value::Null),
                "revision": backend.snapshot().preferences_revision,
            }))
        }
        "get_linux_typography" => {
            let dir = backend.ok_or("Backend unavailable")?.data_dir();
            Ok(json!(typography::get(dir)?))
        }
        "set_linux_typography" => {
            let dir = backend.ok_or("Backend unavailable")?.data_dir();
            let saved = typography::set(dir, &_args["typography"])?;
            let _ = host.host_events.try_send(DesktopEvent::Refresh);
            Ok(json!(saved))
        }
        "list_history" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let entries = backend.list_history().map_err(|error| error.to_string())?;
            serde_json::to_value(entries).map_err(|error| error.to_string())
        }
        "get_activity_stats" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let days = backend.list_activity().map_err(|error| error.to_string())?;
            serde_json::to_value(days).map_err(|error| error.to_string())
        }
        "get_activity_apps" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let year = _args.get("year").and_then(Value::as_u64).unwrap_or(0) as u32;
            let apps = backend
                .list_activity_apps(year)
                .map_err(|error| error.to_string())?;
            serde_json::to_value(apps).map_err(|error| error.to_string())
        }

        "qa_stop_recording" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().qa.snapshot())
                .map_err(|error| error.to_string())?;
            if snapshot.phase == openless_core::QaPhase::Recording {
                if let Some(session_id) = snapshot.session_id {
                    runtime
                        .block_on(backend.services().qa.stop_recording(session_id))
                        .map_err(|error| error.to_string())?;
                }
            }
            Ok(Value::Null)
        }
        "qa_cancel_turn" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().qa.cancel(None))
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }

        "get_selection_voice_intent_prompt" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().selection_voice.snapshot())
                .map_err(|error| error.to_string())?;
            Ok(snapshot.intent_prompt.map_or(Value::Null, |prompt| {
                json!({ "instruction": prompt.instruction, "sourceText": prompt.source_text })
            }))
        }
        "confirm_selection_voice_intent_prompt" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let intent = required_str(_args, "intent")?.to_string();
            let service = &backend.services().selection_voice;
            let snapshot = runtime
                .block_on(service.snapshot())
                .map_err(|error| error.to_string())?;
            let session_id = snapshot
                .intent_prompt
                .map(|prompt| prompt.session_id)
                .ok_or_else(|| "selectionVoiceIntentPromptUnavailable".to_string())?;
            let disposition = runtime
                .block_on(service.confirm_intent(session_id, intent))
                .map_err(|error| error.message)?;
            let route = runtime
                .block_on(service.route_disposition(disposition))
                .map_err(|error| error.message)?;
            if let openless_core::SelectionVoiceRoute::ReadyToApply { preview } = route {
                let ticket = service
                    .begin_preview_apply(preview.owner_session_id, preview.text)
                    .map_err(|error| error.message)?;
                runtime
                    .block_on(service.apply_at_focus(ticket.ticket_id))
                    .map_err(|error| error.message)?;
            }
            Ok(Value::Null)
        }
        "cancel_selection_voice_intent_prompt" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let service = &backend.services().selection_voice;
            let session_id = runtime
                .block_on(service.snapshot())
                .map_err(|error| error.to_string())?
                .session_id;
            if let Some(session_id) = session_id {
                runtime
                    .block_on(service.cancel(Some(session_id)))
                    .map_err(|error| error.message)?;
            }
            Ok(Value::Null)
        }
        "get_selection_voice_preview" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let qa_turn = parse_session_arg(_args, "qaSessionId")?;
            let qa = runtime
                .block_on(backend.services().qa.snapshot())
                .map_err(|error| error.to_string())?;
            if qa.session_id != Some(qa_turn) {
                return Err("selectionVoicePreviewUnavailable".into());
            }
            let owner = qa
                .conversation_id
                .ok_or_else(|| "selectionVoicePreviewUnavailable".to_string())?;
            let preview = runtime
                .block_on(backend.services().selection_voice.preview(Some(owner)))
                .map_err(|error| error.message)?;
            Ok(preview.map_or(Value::Null, |preview| {
                json!({
                    "text": preview.text,
                    "sourceText": preview.source_text,
                    "summary": preview.summary,
                })
            }))
        }
        "confirm_selection_voice_preview" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let text = required_str(_args, "text")?.to_string();
            let qa_turn = parse_session_arg(_args, "qaSessionId")?;
            let qa = backend.services().qa.as_ref();
            let ticket = runtime
                .block_on(qa.begin_edit_preview_apply(qa_turn, text))
                .map_err(|error| error.message)?;
            let outcome = runtime
                .block_on(
                    backend
                        .services()
                        .selection_voice
                        .apply_at_focus(ticket.ticket_id),
                )
                .map_err(|error| error.message)?;
            if let Err(error) = runtime.block_on(qa.dismiss_session(qa_turn)) {
                if error.code != openless_core::BackendErrorCode::Cancelled {
                    return Err(error.message);
                }
            }
            serde_json::to_value(outcome).map_err(|error| error.to_string())
        }
        "list_provider_descriptors" => {
            let kind = match _args.get("kind").and_then(|value| value.as_str()) {
                Some("asr") => openless_core::ProviderKind::Asr,
                Some("llm") => openless_core::ProviderKind::Llm,
                Some("omni") => openless_core::ProviderKind::Omni,
                _ => return Err("kind 必须是 asr / llm".to_string()),
            };
            serde_json::to_value(openless_core::provider_rules::provider_descriptors(kind))
                .map_err(|error| error.to_string())
        }

        "list_channels" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let channels = runtime
                .block_on(backend.list_channels(kind))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(channels).map_err(|error| error.to_string())
        }
        "create_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let name = _args
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("新渠道")
                .to_string();
            let provider_type = _args
                .get("providerType")
                .or_else(|| _args.get("provider_type"))
                .and_then(|value| value.as_str())
                .unwrap_or("custom")
                .to_string();
            let channel = runtime
                .block_on(backend.create_channel(kind, provider_type, name))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(channel).map_err(|error| error.to_string())
        }
        "delete_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let id = _args
                .get("id")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 id".to_string())?
                .to_string();
            runtime
                .block_on(backend.delete_channel(kind, id))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "deleted": true }))
        }
        "set_channel_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let id = _args
                .get("id")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 id".to_string())?
                .to_string();
            let enabled = _args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            runtime
                .block_on(backend.set_channel_enabled(kind, id, enabled))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }

        "read_credential" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let account = _args
                .get("account")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 account".to_string())?;
            let provider = _args
                .get("provider")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let key = openless_core::credential_accounts::credential_key(account, provider)
                .map_err(|error| error.to_string())?;
            let value = runtime
                .block_on(backend.read_credential(key))
                .map_err(|error| error.to_string())?;
            Ok(json!(value.map(|secret| secret.into_exposed())))
        }
        "set_credential" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let account = _args
                .get("account")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 account".to_string())?;
            let provider = _args
                .get("provider")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let value = _args
                .get("value")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();
            let key = openless_core::credential_accounts::credential_key(account, provider)
                .map_err(|error| error.to_string())?;
            runtime
                .block_on(backend.set_credential(key, openless_core::SecretValue::new(value)))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "saved": true }))
        }
        "validate_provider_credentials" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = _args
                .get("kind")
                .and_then(|value| value.as_str())
                .and_then(|kind| match kind {
                    "asr" => Some(openless_core::ProviderKind::Asr),
                    "llm" => Some(openless_core::ProviderKind::Llm),
                    "omni" => Some(openless_core::ProviderKind::Omni),
                    _ => None,
                })
                .ok_or_else(|| "kind 必须是 asr / llm / omni".to_string())?;
            let channel_id = _args
                .get("channelId")
                .or_else(|| _args.get("channel_id"))
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let thinking_enabled = backend.get_preferences().llm_thinking_enabled;
            let result =
                runtime
                    .block_on(backend.services().provider.validate(
                        openless_core::ProviderRequest {
                            kind,
                            channel_id,
                            thinking_enabled,
                        },
                    ))
                    .map_err(|error| {
                        error
                            .details
                            .as_ref()
                            .and_then(|details| details.get("siwc"))
                            .map(|details| format!("siwc:{details}"))
                            .unwrap_or(error.message)
                    })?;
            serde_json::to_value(result).map_err(|error| error.to_string())
        }

        "list_vocab_groups" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend
                    .vocabulary_groups()
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "set_active_vocab_group" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id: Option<String> =
                serde_json::from_value(_args.get("id").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            backend
                .set_active_vocabulary_group(id.as_deref())
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "write_vocab_group" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let expected =
                serde_json::from_value(_args.get("expected").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            let draft = serde_json::from_value(_args.get("draft").cloned().unwrap_or(Value::Null))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(
                backend
                    .write_vocabulary_group(expected, draft)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "append_vocab_phrases" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let group_id: Option<String> =
                serde_json::from_value(_args.get("groupId").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            let phrases =
                serde_json::from_value(_args.get("phrases").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            serde_json::to_value(
                backend
                    .append_vocabulary_phrases(group_id.as_deref(), phrases)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "list_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend
                    .list_vocabulary()
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "add_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let phrase = required_str(_args, "phrase")?;
            let note = _args
                .get("note")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            serde_json::to_value(
                backend
                    .add_vocabulary(phrase.to_string(), note)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "remove_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .remove_vocabulary(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "removed": true }))
        }
        "update_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .update_vocabulary_phrase(
                    required_str(_args, "id")?,
                    required_str(_args, "phrase")?.to_string(),
                )
                .map_err(|error| error.to_string())?;
            Ok(json!({ "updated": true }))
        }
        "list_vocab_presets" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend
                    .list_vocabulary_presets()
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "save_vocab_presets" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let store: openless_core::VocabPresetStore =
                serde_json::from_value(_args.get("store").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            backend
                .save_vocabulary_presets(&store)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "saved": true }))
        }
        "list_correction_rules" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend
                    .list_correction_rules()
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "add_correction_rule" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let rule = backend
                .add_correction_rule(
                    required_str(_args, "pattern")?.to_string(),
                    required_str(_args, "replacement")?.to_string(),
                )
                .map_err(|error| error.to_string())?;
            serde_json::to_value(rule).map_err(|error| error.to_string())
        }
        "remove_correction_rule" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .remove_correction_rule(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "removed": true }))
        }
        "set_correction_rule_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let enabled = _args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            backend
                .set_correction_rule_enabled(required_str(_args, "id")?, enabled)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "accept_pending_correction" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .accept_pending_correction(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "accepted": true }))
        }
        "reject_pending_correction" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend.reject_pending_correction(required_str(_args, "id")?);
            Ok(json!({ "rejected": true }))
        }
        "dismiss_vocab_suggestions" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend.dismiss_pending_corrections();
            Ok(json!({ "dismissed": true }))
        }

        "list_style_packs" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let active = backend.get_preferences().active_style_pack_id;
            serde_json::to_value(
                backend
                    .list_style_packs(&active)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "save_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let pack: openless_core::StylePack =
                serde_json::from_value(_args.get("stylePack").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            serde_json::to_value(
                backend
                    .update_style_pack(pack)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "delete_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .remove_style_pack(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "removed": true }))
        }
        "set_style_pack_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let enabled = _args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            serde_json::to_value(
                backend
                    .set_style_pack_enabled(required_str(_args, "id")?, enabled)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "reset_builtin_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend
                    .reset_builtin_style_pack(required_str(_args, "id")?)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "preview_style_pack_runtime" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let pack: openless_core::StylePack =
                serde_json::from_value(_args.get("stylePack").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            serde_json::to_value(backend.preview_style_pack_runtime(&pack))
                .map_err(|error| error.to_string())
        }
        "get_default_style_system_prompts" => {
            serde_json::to_value(openless_core::StyleSystemPrompts::default())
                .map_err(|error| error.to_string())
        }
        "import_style_pack_from_zip" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let path = std::path::PathBuf::from(required_str(_args, "zipPath")?);
            serde_json::to_value(
                backend
                    .import_style_pack_path(&path)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "export_style_pack_to_zip" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let path = std::path::PathBuf::from(required_str(_args, "targetPath")?);
            backend
                .export_style_pack_path(required_str(_args, "id")?, &path)
                .map_err(|error| error.to_string())?;
            Ok(json!(path.to_string_lossy()))
        }
        "set_style_pack_hotkeys" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime_settings = host
                .settings_runtime
                .as_deref()
                .ok_or_else(|| "设置运行时未就绪".to_string())?;
            let hotkeys: Vec<openless_core::shared_types::StylePackHotkey> =
                serde_json::from_value(_args.get("hotkeys").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            let (mut draft, revision) = backend.settings_snapshot();
            draft.style_pack_hotkeys = hotkeys;
            backend
                .update_settings(
                    draft,
                    openless_core::SettingsUpdateOptions {
                        expected_preferences_revision: Some(revision),
                        ..openless_core::SettingsUpdateOptions::STRICT
                    },
                    runtime_settings,
                )
                .map_err(|error| error.to_string())?;
            Ok(json!({ "saved": true }))
        }

        "start_dictation" => {
            hotkeys::stop_monitor(&host.mic_monitor);
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.start_dictation())
                .map_err(|error| error.to_string())?;
            Ok(json!({ "started": true }))
        }
        "cancel_dictation" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let session = backend.snapshot().dictation.session_id;
            runtime
                .block_on(backend.cancel_dictation(session))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "cancelled": true }))
        }
        "list_microphone_devices" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let devices = runtime
                .block_on(backend.services().platform.microphone_devices())
                .map_err(|error| error.to_string())?;
            serde_json::to_value(devices).map_err(|error| error.to_string())
        }
        "record_channel_test" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let ok = _args.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            let latency_ms = _args
                .get("latencyMs")
                .or_else(|| _args.get("latency_ms"))
                .and_then(|v| v.as_u64())
                .map(|value| value as u32);
            let error = _args
                .get("error")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            host.runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?
                .block_on(backend.record_channel_test(kind, id, ok, latency_ms, error))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "recorded": true }))
        }

        "set_dictation_hotkey"
        | "set_qa_hotkey"
        | "set_quick_note_hotkey"
        | "set_selection_polish_hotkey"
        | "set_translation_hotkey"
        | "set_switch_style_hotkey"
        | "set_skip_auto_style_hotkey"
        | "set_open_app_hotkey" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let optional = command != "set_dictation_hotkey";
            let binding = shortcut_arg(_args, optional)?;
            persist_preferences(host, backend, |prefs| match command {
                "set_dictation_hotkey" => {
                    if let Some(binding) = binding.clone() {
                        prefs.dictation_hotkey = binding;
                    }
                }
                "set_qa_hotkey" => prefs.qa_hotkey = binding.clone(),
                "set_quick_note_hotkey" => prefs.quick_note_hotkey = binding.clone(),
                "set_selection_polish_hotkey" => prefs.selection_polish_hotkey = binding.clone(),
                "set_translation_hotkey" => {
                    prefs.translation_hotkey = binding
                        .clone()
                        .unwrap_or_else(openless_core::shared_types::ShortcutBinding::unassigned);
                }
                "set_skip_auto_style_hotkey" => {
                    prefs.skip_auto_style_hotkey = binding
                        .clone()
                        .unwrap_or_else(openless_core::shared_types::ShortcutBinding::unassigned)
                }
                "set_switch_style_hotkey" => prefs.switch_style_hotkey = binding.clone(),
                "set_open_app_hotkey" => prefs.open_app_hotkey = binding.clone(),
                _ => {}
            })?;
            Ok(json!({ "saved": true }))
        }
        "cloud_sync_e2ee_refresh_backup_metadata" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_refresh_backup_metadata())
                    .map_err(|error| error.to_string())?,
            ))
        }

        "pick_style_pack_zip" => Ok(json!(system::pick(system::Picker::OpenZip)?)),
        "pick_style_pack_zip_target" => {
            let file_name = _args
                .get("fileName")
                .and_then(Value::as_str)
                .unwrap_or("style-pack.zip");
            Ok(json!(system::pick(system::Picker::Save {
                file_name,
                filter: "Style Pack ZIP (*.zip)",
            })?))
        }

        "cloud_sync_e2ee_status" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(host.cloud_sync_status_cached(backend))
        }
        "cloud_sync_e2ee_cancel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(
                backend
                    .cloud_sync_e2ee_cancel(required_str(_args, "taskId")?.to_string())
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_claim_setup_prompt"
        | "cloud_sync_e2ee_lock"
        | "cloud_sync_e2ee_sync_now"
        | "cloud_sync_e2ee_sign_out"
        | "cloud_sync_e2ee_sign_in_with_token"
        | "cloud_sync_e2ee_begin_sign_in"
        | "cloud_sync_e2ee_get_ui_preferences"
        | "cloud_sync_e2ee_get_ui_preferences_snapshot"
        | "cloud_sync_status"
        | "cloud_sync_restore" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            match command {
                "cloud_sync_e2ee_claim_setup_prompt" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_claim_setup_prompt())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_lock" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_lock())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_sync_now" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_sync_now())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_sign_out" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_sign_out())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_sign_in_with_token" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_sign_in_with_token())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_begin_sign_in" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_begin_sign_in())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_get_ui_preferences" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_get_ui_preferences())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_get_ui_preferences_snapshot" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_get_ui_preferences_snapshot())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_status" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_status())
                        .map_err(|error| error.to_string())?,
                )),
                _ => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_restore())
                        .map_err(|error| error.to_string())?,
                )),
            }
        }
        "cloud_sync_e2ee_prepare_enable" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let consent = required_str(_args, "consentVersion")?.to_string();
            let expected_scope =
                serde_json::from_value(_args.get("expectedScope").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_prepare_enable(consent, expected_scope))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_create" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let password = required_str(_args, "password")?.to_string();
            let confirmation = required_str(_args, "passwordConfirmation")?.to_string();
            let remember = _args
                .get("rememberKey")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let consent = required_str(_args, "consentVersion")?.to_string();
            let observed_revision = required_str(_args, "observedRevision")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_create(
                        password,
                        confirmation,
                        remember,
                        consent,
                        observed_revision,
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_unlock" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let password = required_str(_args, "password")?.to_string();
            let remember = _args
                .get("rememberKey")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_unlock(password, remember))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_set_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let enabled = _args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| "缺少参数 enabled".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_set_enabled(enabled))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_preview_restore" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let revision = required_str(_args, "observedRevision")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_preview_restore(revision))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_change_password" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let current = required_str(_args, "currentPassword")?.to_string();
            let next = required_str(_args, "newPassword")?.to_string();
            let confirmation = required_str(_args, "confirmation")?.to_string();
            let remember = _args
                .get("rememberKey")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_change_password(
                        current,
                        next,
                        confirmation,
                        remember,
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_delete_remote" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let vault = required_str(_args, "expectedVaultId")?.to_string();
            let revision = required_str(_args, "observedRevision")?.to_string();
            let confirmed = _args
                .get("confirmed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_delete_remote(vault, revision, confirmed))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_configure_server" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let origin = _args
                .get("origin")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let token = required_str(_args, "token")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_configure_server(origin, token))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_poll_sign_in" | "cloud_sync_e2ee_cancel_sign_in" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let session = required_str(_args, "authorizationSessionId")?.to_string();
            if command == "cloud_sync_e2ee_poll_sign_in" {
                Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_poll_sign_in(session))
                        .map_err(|error| error.to_string())?,
                ))
            } else {
                Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_cancel_sign_in(session))
                        .map_err(|error| error.to_string())?,
                ))
            }
        }
        "cloud_sync_e2ee_set_ui_preferences_checked" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let locale = required_str(_args, "locale")?.to_string();
            let font_scale = required_str(_args, "fontScale")?.to_string();
            let expected = _args
                .get("expectedRevision")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            Ok(json_value(
                runtime
                    .block_on(
                        backend.cloud_sync_e2ee_set_ui_preferences_checked(
                            locale, font_scale, expected,
                        ),
                    )
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_delete" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let revision = _args
                .get("baseRevision")
                .and_then(|value| value.as_u64())
                .ok_or_else(|| "缺少参数 baseRevision".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_delete(revision))
                    .map_err(|error| error.to_string())?,
            ))
        }

        "check_network" => {
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let (state, latency) =
                runtime.block_on(openless_linux_host::linux_access::probe_network());
            Ok(json!({
                "online": matches!(state, openless_linux_host::linux_access::CheckState::Ready),
                "latencyMs": latency,
            }))
        }
        "list_local_ips" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let ips = runtime
                .block_on(backend.services().remote_input.list_local_ips())
                .map_err(|error| error.message)?;
            Ok(json_value(ips))
        }

        "export_error_log" => {
            let mut file_name = required_str(_args, "fileName")?.to_string();
            file_name.retain(|c| c != '/' && c != '\\');
            if file_name.trim().is_empty() {
                file_name = String::from("openless.log");
            }
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            let downloads = PathBuf::from(home).join("Downloads");
            std::fs::create_dir_all(&downloads)
                .map_err(|error| format!("创建 Downloads 目录失败：{error}"))?;
            let destination = downloads.join(file_name);
            let dir = data_dir();
            openless_linux_host::export_error_logs(&dir, &destination)
                .map_err(|error| format!("{error}"))?;
            Ok(json!({ "written": destination.display().to_string() }))
        }
        "debug_asr_hotwords" => {
            let action = required_str(_args, "action")?;
            let capture_id = required_str(_args, "captureId")?;
            openless_core::asr::hotword_trace::control(action, capture_id).map(json_value)
        }
        "debug_read_cursor_context" => {
            let started = std::time::Instant::now();
            match openless_linux_host::fcitx5_surrounding_text() {
                Ok(Some(surrounding)) => Ok(json!({
                    "status": "ok",
                    "reason": null,
                    "window": {
                        "text": surrounding.text,
                        "cursor": surrounding.cursor,
                    },
                    "appName": surrounding.program,
                    "bundleId": null,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                })),
                Ok(None) => Ok(json!({
                    "status": "unsupported",
                    "reason": "应用没有提供光标上下文（fcitx5 surrounding text 不可用）",
                    "window": null,
                    "appName": null,
                    "bundleId": null,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                })),
                Err(error) => Ok(json!({
                    "status": "unavailable",
                    "reason": error.to_string(),
                    "window": null,
                    "appName": null,
                    "bundleId": null,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                })),
            }
        }
        "log_client_error" => {
            let message = _args
                .get("message")
                .and_then(|value| value.as_str())
                .unwrap_or("(no message)");
            eprintln!("[linux][client] {message}");
            Ok(Value::Null)
        }
        "is_wayland_cli_mode" => Ok(json!(std::env::var_os("WAYLAND_DISPLAY").is_some())),
        "restart_app" => {
            host.host_events
                .try_send(DesktopEvent::Action(HostAction::RequestRestart))
                .map_err(|_| "No desktop shell is connected".to_string())?;
            Ok(Value::Null)
        }

        "read_audio_recording" => {
            let session_id = required_str(_args, "sessionId")?.to_string();
            let path = find_recording(
                backend.ok_or("Backend unavailable")?.data_dir(),
                &session_id,
            )
            .ok_or_else(|| "找不到这次录音".to_string())?;
            let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
            Ok(json!(format!(
                "data:audio/wav;base64,{}",
                base64_encode(&bytes)
            )))
        }
        "retranscribe_recording" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let session_id = required_str(_args, "sessionId")?.to_string();
            let entry = backend
                .list_history()
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|entry| entry.id == session_id)
                .ok_or_else(|| "history entry not found".to_string())?;
            let dictation = backend.snapshot().dictation;
            if dictation
                .session_id
                .is_some_and(|active| active.to_string() == session_id)
                && matches!(
                    dictation.phase,
                    openless_core::DictationPhase::Starting
                        | openless_core::DictationPhase::Recording
                        | openless_core::DictationPhase::Transcribing
                        | openless_core::DictationPhase::Polishing
                        | openless_core::DictationPhase::Inserting
                )
            {
                return Err("录音还在进行，先停掉再重新转录".to_string());
            }
            if entry.has_audio_recording != Some(true) {
                return Err("这条历史没有归档录音".to_string());
            }
            let path = find_recording(backend.data_dir(), &session_id)
                .ok_or_else(|| "找不到这次录音".to_string())?;
            let wav = std::fs::read(&path).map_err(|error| error.to_string())?;
            let pcm = openless_linux_host::recording_pcm(&wav)
                .map_err(|e| e.to_string())?
                .to_vec();
            let started = std::time::Instant::now();
            let retranscription = runtime
                .block_on(backend.services().auxiliary.retranscribe_pcm(pcm))
                .map_err(|error| error.into_message())?;
            finish_retranscription(
                backend,
                &entry,
                retranscription,
                started.elapsed().as_millis() as u64,
            )
        }

        "get_service_usage" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let recorder = backend
                .services()
                .usage_recorder
                .clone()
                .ok_or_else(|| "服务用量不可用".to_string())?;
            let (records, dropped) = recorder.snapshot().map_err(|error| error.to_string())?;
            Ok(json!({ "records": records, "droppedOrFailed": dropped }))
        }
        "clear_service_usage" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let recorder = backend
                .services()
                .usage_recorder
                .clone()
                .ok_or_else(|| "服务用量不可用".to_string())?;
            recorder.clear().map_err(|error| error.to_string())?;
            Ok(json!({ "cleared": true }))
        }

        "set_combo_hotkey" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let binding = combo_binding(_args)?;
            validate_combo(&binding)?;
            let binding = Some(binding);
            persist_preferences(host, backend, |prefs| {
                prefs.custom_combo_hotkey = binding;
            })?;
            Ok(json!({ "saved": true }))
        }

        "set_active_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let pack = backend
                .activate_style_pack(&id)
                .map_err(|error| error.to_string())?;

            Ok(json_value(pack))
        }
        "read_style_pack_icon" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            Ok(json_value(
                backend
                    .read_style_pack_icon(&id)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "reset_accessibility_permission_and_restart_app" => {
            Err("Linux 没有辅助功能授权流程".to_string())
        }

        "validate_combo_hotkey" => {
            let binding = combo_binding(_args)?;
            validate_combo(&binding)?;
            Ok(json!({ "valid": true }))
        }
        "cloud_sync_e2ee_apply_restore" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let preview_id = required_str(_args, "previewId")?.to_string();
            let mode: openless_core::cloud_sync_e2ee::RestoreMode =
                serde_json::from_value(_args.get("mode").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            let choices: Vec<openless_core::cloud_sync_e2ee::SyncConflictChoice> =
                serde_json::from_value(
                    _args
                        .get("conflictChoices")
                        .cloned()
                        .unwrap_or_else(|| json!([])),
                )
                .map_err(|error| error.to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_apply_restore(preview_id, mode, choices))
                    .map_err(|error| error.to_string())?,
            ))
        }

        "clear_history" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            if backend.snapshot().dictation.session_id.is_some() {
                return Err("录音进行中，先停止再清空历史".to_string());
            }
            let entries = backend.list_history().map_err(|error| error.to_string())?;
            backend.clear_history().map_err(|error| error.to_string())?;

            for entry in entries {
                if entry.source != openless_core::HistorySource::QuickNote {
                    remove_recording_files(backend.data_dir(), &entry.id)?;
                }
            }
            Ok(json!({ "cleared": true }))
        }
        "delete_history_entry" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            if backend
                .snapshot()
                .dictation
                .session_id
                .is_some_and(|active| active.to_string() == id)
            {
                return Err("这条正在录音，先停止或取消再删除".to_string());
            }
            openless_linux_host::recording_path(backend.data_dir(), &id)
                .map_err(|e| e.to_string())?;
            backend
                .delete_history(&id)
                .map_err(|error| error.to_string())?;
            remove_recording_files(backend.data_dir(), &id)?;
            Ok(json!({ "deleted": true }))
        }
        "set_vocab_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let enabled = arg_bool(_args, "enabled")?;
            backend
                .set_vocabulary_enabled(&id, enabled)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "set_style_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let mode = polish_mode(_args)?;
            let enabled = arg_bool(_args, "enabled")?;
            let pack_id = openless_core::style_packs::builtin_style_pack_id(mode);
            backend
                .set_style_pack_enabled(pack_id, enabled)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "set_default_polish_mode" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let mode = polish_mode(_args)?;
            let pack_id = openless_core::style_packs::builtin_style_pack_id(mode);
            let pack = backend
                .activate_style_pack(pack_id)
                .map_err(|error| error.to_string())?;
            Ok(json_value(pack))
        }
        "set_style_pack_icon" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let png: Option<Vec<u8>> = match _args.get("png") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    serde_json::from_value(value.clone())
                        .map_err(|error| format!("png 参数不是字节数组：{error}"))?,
                ),
            };
            Ok(json_value(
                backend
                    .set_style_pack_icon(&id, png.as_deref())
                    .map_err(|error| error.to_string())?,
            ))
        }
        "rename_channel" | "reorder_channels" | "set_channel_provider_type" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|value| value.as_str()))
                .ok_or_else(|| "未知的频道类型".to_string())?;
            let result = match command {
                "rename_channel" => runtime.block_on(backend.rename_channel(
                    kind,
                    required_str(_args, "id")?.to_string(),
                    required_str(_args, "name")?.to_string(),
                )),
                "reorder_channels" => runtime.block_on(
                    backend.reorder_channels(
                        kind,
                        serde_json::from_value(
                            _args.get("ids").cloned().unwrap_or_else(|| json!([])),
                        )
                        .map_err(|error| error.to_string())?,
                    ),
                ),
                _ => runtime.block_on(backend.set_channel_provider_type(
                    kind,
                    required_str(_args, "id")?.to_string(),
                    required_str(_args, "providerType")?.to_string(),
                )),
            };
            result.map_err(|error| error.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "list_provider_models" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let kind: openless_core::ProviderKind = match required_str(_args, "kind")? {
                "asr" => openless_core::ProviderKind::Asr,
                "llm" => openless_core::ProviderKind::Llm,
                "omni" => openless_core::ProviderKind::Omni,
                other => return Err(format!("未知的供应商类型：{other}")),
            };
            let thinking_enabled = backend.get_preferences().llm_thinking_enabled;
            Ok(json_value(
                runtime
                    .block_on(
                        backend
                            .services()
                            .provider
                            .list_models(openless_core::ProviderRequest {
                                kind,
                                thinking_enabled,
                                channel_id: _args
                                    .get("channelId")
                                    .and_then(|value| value.as_str())
                                    .map(str::to_string),
                            }),
                    )
                    .map_err(|error| error.to_string())?,
            ))
        }
        "validate_shortcut_binding" => {
            let binding = shortcut_arg(_args, false)?.ok_or_else(|| "缺少 binding".to_string())?;
            openless_core::validate_shortcut_binding(
                &binding,
                &openless_linux_host::default_linux_platform_profile(),
            )
            .map_err(|error| error.to_string())?;
            Ok(json!({ "valid": true }))
        }

        "get_qa_hotkey_label" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let prefs = backend.get_preferences();
            if prefs.qa_companion_key.is_empty() {
                return Ok(json!(""));
            }
            Ok(json!(format!(
                "{} + {}",
                prefs
                    .dictation_hotkey
                    .display_label(backend.platform_profile()),
                prefs.qa_companion_key
            )))
        }
        "get_update_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let prefs = backend.get_preferences();

            let channel = if prefs.update_channel_explicit {
                prefs.update_channel
            } else if env!("CARGO_PKG_VERSION").contains('-') {
                openless_core::shared_types::UpdateChannel::Beta
            } else {
                openless_core::shared_types::UpdateChannel::Stable
            };
            Ok(json_value(channel))
        }
        "set_update_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let channel: openless_core::shared_types::UpdateChannel =
                serde_json::from_value(_args.get("channel").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("未知的更新通道：{error}"))?;
            persist_preferences(host, backend, |prefs| {
                prefs.update_channel = channel;
                prefs.update_channel_explicit = true;
            })?;
            Ok(json_value(channel))
        }
        "open_system_settings" => {
            let pane = _args
                .get("pane")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            let runtime = host
                .runtime
                .as_ref()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let outcome = runtime
                .block_on(openless_linux_host::open_permission_settings_async(
                    pane,
                    host.headless,
                ))
                .map_err(|error| error.to_string())?;
            Ok(json!({
                "opened": outcome.program,
                "args": outcome.args,
                "pane": outcome.pane,
                "launched": true,
            }))
        }
        "delete_channel_if_blank" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|value| value.as_str()))
                .ok_or_else(|| "未知的频道类型".to_string())?;
            let deleted = runtime
                .block_on(
                    backend.delete_channel_if_blank(kind, required_str(_args, "id")?.to_string()),
                )
                .map_err(|error| error.to_string())?;
            Ok(json!(deleted))
        }
        "create_style_pack_from_template" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let template: openless_core::StylePack =
                serde_json::from_value(_args.get("template").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json_value(
                backend
                    .create_style_pack(template)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "get_expression_profile" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(
                backend
                    .expression_profile_directions()
                    .map_err(|error| error.to_string())?,
            ))
        }
        "clear_expression_profile" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .clear_expression_profile()
                .map_err(|error| error.to_string())?;
            Ok(json!({ "cleared": true }))
        }
        "get_dictation_style_target" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(backend.dictation_style_target()))
        }
        "update_dictation_style" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session = uuid::Uuid::parse_str(required_str(_args, "sessionId")?)
                .map(openless_core::SessionId::from_uuid)
                .map_err(|error| error.to_string())?;
            let selection =
                serde_json::from_value(_args.get("selection").cloned().ok_or("缺少 selection")?)
                    .map_err(|error| error.to_string())?;
            Ok(json_value(
                backend
                    .update_dictation_style(session, selection)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "get_dictation_translation_target" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(backend.dictation_translation_target()))
        }
        "select_dictation_translation_target" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session = required_str(_args, "sessionId")?;
            let session = uuid::Uuid::parse_str(session)
                .map(openless_core::SessionId::from_uuid)
                .map_err(|error| format!("session id 不合法：{error}"))?;
            let target = required_str(_args, "targetLanguage")?.to_string();
            Ok(json_value(
                backend
                    .select_dictation_translation_target(session, target)
                    .map_err(|error| error.to_string())?,
            ))
        }

        "cloud_sync_upload" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let base_revision = _args
                .get("baseRevision")
                .and_then(|value| value.as_u64())
                .ok_or_else(|| "缺少参数 baseRevision".to_string())?;
            let ui_preferences: openless_core::CloudSyncUiPreferences =
                serde_json::from_value(_args.get("uiPreferences").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_upload(base_revision, ui_preferences))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "add_learned_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let phrase = required_str(_args, "phrase")?.to_string();
            backend
                .add_learned_vocabulary(phrase)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "added": true }))
        }
        "check_microphone_permission" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().platform.permission_snapshot())
                .map_err(|error| error.to_string())?;
            Ok(json!(permission_status(snapshot.microphone)))
        }
        "request_microphone_permission" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let platform = &backend.services().platform;
            runtime
                .block_on(platform.request_microphone_permission())
                .map_err(|error| error.to_string())?;
            let snapshot = runtime
                .block_on(platform.permission_snapshot())
                .map_err(|error| error.to_string())?;
            Ok(json!(permission_status(snapshot.microphone)))
        }
        "get_remote_input_status" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let remote = &backend.services().remote_input;
            let status = remote.status().map_err(|error| error.message)?;
            let running = status.running;
            let mut snapshot = json_value(status);
            if running {
                let pin = runtime
                    .block_on(remote.read_pairing_pin())
                    .map_err(|error| error.message)?;
                snapshot["pin"] = json!(pin.expose_secret());
            }
            Ok(snapshot)
        }
        "revoke_remote_devices" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.as_ref().ok_or_else(|| "运行时未就绪".to_string())?;
            runtime.block_on(backend.services().remote_input.revoke_paired_browsers())
                .map_err(|error| error.message)?;
            Ok(json!({ "ok": true }))
        }
        "set_remote_locale" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let locale = required_str(_args, "locale")?.to_string();
            runtime
                .block_on(backend.services().remote_input.set_locale(locale))
                .map_err(|error| error.message)?;
            Ok(json!({ "ok": true }))
        }

        "set_active_asr_provider" | "set_active_llm_provider" | "set_active_omni_provider" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let slot = if command == "set_active_asr_provider" {
                openless_core::ProviderSlot::Asr
            } else if command == "set_active_llm_provider" {
                openless_core::ProviderSlot::Llm
            } else {
                openless_core::ProviderSlot::Omni
            };

            let provider = required_str(_args, "provider")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.set_active_provider(slot, provider))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "app_check_update_with_channel" | "fetch_latest_beta_release" => {
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let channel = if command == "fetch_latest_beta_release" {
                openless_linux_host::update_check::UpdateChannel::Beta
            } else {
                match _args.get("channel").and_then(|value| value.as_str()) {
                    Some("beta") => openless_linux_host::update_check::UpdateChannel::Beta,
                    Some("stable") | None => {
                        openless_linux_host::update_check::UpdateChannel::Stable
                    }
                    Some(other) => return Err(format!("未知的更新通道：{other}")),
                }
            };

            let manifest = runtime
                .block_on(fetch_update_manifest(channel))
                .map_err(|error| error.to_string())?;
            Ok(json_value(manifest))
        }

        "repolish" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let raw_text = required_str(_args, "rawText")?.to_string();
            let style_pack_id = _args
                .get("stylePackId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            Ok(json_value(
                runtime
                    .block_on(backend.services().auxiliary.repolish(
                        openless_core::RepolishRequest {
                            raw_text,
                            style_pack_id,

                            front_app: None,
                        },
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }

        "voice_edit_window_open" => {
            let backend = backend.ok_or("Backend unavailable")?;
            let prefs = backend.get_preferences();
            if openless_linux_host::session_lifecycle::capture_blocked() {
                return Err("Login session is suspended".into());
            }
            if !prefs.voice_edit_enabled {
                return Err("Enable voice editing first".into());
            }
            if host.text_access.status()["enabled"] == true {
                let _ = host.host_events.try_send(DesktopEvent::VoiceEdit);
                return Ok(Value::Null);
            }
            if prefs.selection_polish_hotkey.is_none() {
                return Err("Enable accessibility text capture or configure the selection polish shortcut first".into());
            }
            host.voice_edit.arm();
            Ok(Value::Null)
        }
        "get_voice_edit_state" | "voice_edit_window_close" => {
            let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
            let snapshot = runtime.block_on(host.voice_edit.snapshot());
            if command == "get_voice_edit_state" {
                return Ok(json_value(snapshot));
            }
            if snapshot
                .as_ref()
                .is_some_and(|s| !voice_edit::terminal(s.phase))
            {
                return Err("Finish or cancel voice editing before closing".into());
            }
            if snapshot.is_none() {
                runtime.block_on(
                    host.voice_edit
                        .revoke(backend.ok_or("Backend unavailable")?),
                );
            }
            let _ = host.host_events.try_send(DesktopEvent::HideVoiceEdit);
            Ok(Value::Null)
        }
        "start_voice_edit_session" | "capture_voice_edit_field" => {
            let backend = host.backend.as_ref().ok_or("Backend unavailable")?;
            let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
            hotkeys::stop_monitor(&host.mic_monitor);
            if openless_linux_host::session_lifecycle::capture_blocked() {
                return Err("Login session is suspended".into());
            }
            let snapshot = runtime.block_on(host.voice_edit.start_full_field(
                backend,
                host.text_access.clone(),
                command == "start_voice_edit_session",
            ))?;
            let _ = host.host_events.try_send(DesktopEvent::VoiceEdit);
            Ok(json_value(snapshot))
        }
        "get_selection_polish_preview" => {
            if !host
                .selection_preview_pending
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                return Ok(Value::Null);
            }
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().selection.snapshot())
                .map_err(|error| error.to_string())?;
            match (snapshot.preview_text, snapshot.source_text) {
                (Some(text), Some(source_text)) => {
                    Ok(json!({ "text": text, "sourceText": source_text }))
                }
                _ => Ok(Value::Null),
            }
        }
        "cancel_selection_polish_preview" => {
            host.selection_preview_pending
                .store(false, std::sync::atomic::Ordering::SeqCst);
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().selection.cancel(None))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "cancelled": true }))
        }
        "apply_quick_note_repolish" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session_id = required_str(_args, "sessionId")?.to_string();
            let text = required_str(_args, "text")?.to_string();
            let style_pack_id = _args
                .get("stylePackId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            Ok(json_value(
                backend
                    .apply_history_repolish(&session_id, text, style_pack_id)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "plugin:autostart|is_enabled" | "plugin:autostart|enable" | "plugin:autostart|disable" => {
            let manager = openless_linux_host::AutostartManager::detect_gui()
                .map_err(|error| error.to_string())?;
            if command == "plugin:autostart|is_enabled" {
                return manager
                    .is_enabled()
                    .map(json_value)
                    .map_err(|error| error.to_string());
            }
            manager
                .set_enabled(command == "plugin:autostart|enable")
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "get_linux_capability_matrix" => Ok(host.platform_state().matrix()),
        "get_linux_global_shortcuts_status" => {
            Ok(host.platform_state().shortcuts())
        }
        "enable_linux_global_shortcuts" => {
            if host.platform_state().x11_hotkeys_active() {
                return Err("X11 already owns the desktop shortcuts for this session".into());
            }
            let backend = backend.ok_or("Backend unavailable")?;
            let idle = || {
                matches!(
                    backend.snapshot().dictation.phase,
                    openless_core::DictationPhase::Idle
                        | openless_core::DictationPhase::Completed
                        | openless_core::DictationPhase::Failed
                        | openless_core::DictationPhase::Cancelled
                )
            };
            if !idle() {
                return Err("Stop recording before authorizing desktop shortcuts".into());
            }
            host.global_shortcuts
                .enable(&backend.get_preferences())
                .map_err(|error| error.to_string())?;
            if !idle() {
                host.global_shortcuts.disable();
                return Err(
                    "Recording started during authorization; desktop shortcuts were not enabled"
                        .into(),
                );
            }
            if let Err(error) = remember_input_adapter(backend, "global-shortcuts", true) {
                host.global_shortcuts.disable();
                return Err(error);
            }
            Ok(host.global_shortcuts.status())
        }
        "disable_linux_global_shortcuts" => {
            let backend = backend.ok_or("Backend unavailable")?;
            remember_input_adapter(backend, "global-shortcuts", false)?;
            host.global_shortcuts.disable();
            Ok(host.global_shortcuts.status())
        }
        "get_linux_remote_desktop_status" => Ok(openless_linux_host::remote_desktop::status()),
        "enable_linux_remote_desktop" => {
            let backend = backend.ok_or("Backend unavailable")?;
            if backend.snapshot().dictation.session_id.is_some() {
                return Err("Stop recording before authorizing keyboard access".into());
            }
            openless_linux_host::remote_desktop::enable().map_err(|error| error.to_string())
        }
        "disable_linux_remote_desktop" => {
            openless_linux_host::remote_desktop::disable().map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "get_linux_ibus_status" => Ok(openless_linux_host::ibus::status()),
        "enable_linux_ibus" => {
            openless_linux_host::ibus::enable().map_err(|error| error.to_string())
        }
        "disable_linux_ibus" => {
            openless_linux_host::ibus::disable();
            Ok(Value::Null)
        }
        "get_linux_window_inventory" => Ok(json_value(openless_linux_host::window_inventory())),
        "get_linux_text_access_status" => Ok(host.text_access.status()),
        "enable_linux_text_access" => {
            let backend = backend.ok_or("Backend unavailable")?;
            host.text_access
                .enable()
                .map_err(|error| error.to_string())?;
            if let Err(error) = remember_input_adapter(backend, "text-access", true) {
                host.text_access.disable();
                return Err(error);
            }
            Ok(host.text_access.status())
        }
        "disable_linux_text_access" => {
            let backend = backend.ok_or("Backend unavailable")?;
            remember_input_adapter(backend, "text-access", false)?;
            host.text_access.disable();
            Ok(host.text_access.status())
        }
        "get_linux_runtime_status" => ctl::runtime_status(host),
        "get_linux_input_plugin_status" => Ok(host.platform_state().plugin()),
        "get_hotkey_status" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let status = runtime
                .block_on(backend.services().platform.hotkey_status())
                .map_err(|error| error.to_string())?;
            Ok(json_value(status))
        }
        "get_desktop_onboarding_state" => {
            let finished = read_json(&data_dir().join("desktop-onboarding.json"))
                .and_then(|value| value.get("finished").and_then(Value::as_bool))
                .unwrap_or(false);
            Ok(json!({ "finished": finished }))
        }
        "set_desktop_onboarding_finished" => {
            let finished = arg_bool(_args, "finished")?;

            let path = data_dir().join("desktop-onboarding.json");
            let payload = serde_json::to_vec_pretty(&json!({ "finished": finished }))
                .map_err(|error| error.to_string())?;
            let temp = path.with_extension("json.tmp");
            std::fs::write(&temp, payload).map_err(|error| error.to_string())?;
            std::fs::rename(&temp, &path).map_err(|error| error.to_string())?;
            Ok(json!({ "finished": finished }))
        }

        "qa_get_snapshot" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.services().qa.snapshot())
                    .map_err(|error| error.to_string())?,
            ))
        }
        "qa_toggle_recording" => {
            hotkeys::stop_monitor(&host.mic_monitor);
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().qa.toggle_recording())
                .map_err(|error| error.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "qa_window_dismiss" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().qa.dismiss())
                .map_err(|error| error.to_string())?;
            Ok(json!({ "dismissed": true }))
        }
        "qa_set_edit_instruction_mode" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let enabled = arg_bool(_args, "enabled")?;
            runtime
                .block_on(backend.services().qa.set_edit_instruction_mode(enabled))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "qa_submit_text" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let text = required_str(_args, "text")?.to_string();
            let expected = match _args
                .get("expectedSessionId")
                .and_then(|value| value.as_str())
            {
                Some(raw) => Some(
                    uuid::Uuid::parse_str(raw)
                        .map(openless_core::SessionId::from_uuid)
                        .map_err(|error| format!("session id 不合法：{error}"))?,
                ),
                None => None,
            };

            runtime
                .block_on(backend.services().qa.submit_text_in_context(text, expected))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "qa_window_set_expanded"
        | "chat_panel_focus_keyboard"
        | "get_capsule_snapshot"
        | "get_capsule_auxiliary_snapshot"
        | "set_capsule_transcript_visible"
        | "set_capsule_language_menu"
        | "set_capsule_style_menu"
        | "dismiss_insert_fallback_card"
        | "report_insert_fallback_card_height" => capsule::dispatch(host, command, _args),
        "main_caption_trace_enabled" => Ok(json!(
            backend.is_some_and(|v| v.main_dictation_trace_enabled())
        )),
        "set_shortcut_recording_active" => {
            let active = arg_bool(_args, "active")?;
            let owner = uuid::Uuid::parse_str(required_str(_args, "owner")?)
                .map_err(|_| "Invalid shortcut editor id")?;
            host.shortcut_recording_active
                .set(active, crate::shortcut_capture::Owner::Client(owner))?;
            Ok(json!({ "active": active }))
        }

        "keyring_state" => {
            let (keyring, input) = openless_linux_host::linux_access::probe_session();
            Ok(json!({
                "keyring": json_value(keyring),
                "input": json_value(input),
            }))
        }
        "unlock_keyring" => {
            let timeout = openless_linux_host::linux_access::VAULT_UNLOCK_TIMEOUT;
            let runtime = host
                .runtime
                .as_ref()
                .ok_or("Backend runtime is not ready")?;
            match runtime
                .block_on(openless_linux_host::linux_access::unlock_default_vault_async(timeout))
            {
                Ok(()) => Ok(json!({ "unlocked": true })),
                Err(error) => Err(error.to_string()),
            }
        }

        "check_accessibility_permission" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().platform.permission_snapshot())
                .map_err(|error| error.to_string())?;
            Ok(json!(permission_status(snapshot.accessibility)))
        }
        "request_accessibility_permission" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let platform = &backend.services().platform;
            runtime
                .block_on(platform.request_accessibility_permission())
                .map_err(|error| error.to_string())?;
            let snapshot = runtime
                .block_on(platform.permission_snapshot())
                .map_err(|error| error.to_string())?;
            Ok(json!(permission_status(snapshot.accessibility)))
        }

        "get_ime_backend_status" => {
            let status = openless_linux_host::plugin_diagnostics();
            let plugin_installed = status["installed"].as_bool().unwrap_or(false);
            let daemon_running = status["daemonRunning"].as_bool().unwrap_or(false);
            Ok(json!({
                "backend": "fcitx5",
                "pluginInstalled": plugin_installed,
                "daemonRunning": daemon_running,
                "ready": status["insertionReady"] == true && status["hotkeysReady"] == true,
            }))
        }

        "get_windows_ime_status" => Ok(json!({
            "state": "notWindows",
            "usingTsfBackend": false,
            "message": null,
            "dllPath": null,
        })),
        "get_hotkey_capability" => Ok(json_value(
            openless_core::shared_types::HotkeyCapability::for_profile(
                &openless_linux_host::default_linux_platform_profile(),
            ),
        )),

        "marketplace_list" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;

            let query = openless_core::MarketplaceQuery {
                query: _args
                    .get("query")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                sort: _args
                    .get("sort")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                limit: _args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32),
            };
            Ok(json_value(
                runtime
                    .block_on(backend.services().marketplace.list(query))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "marketplace_detail"
        | "marketplace_install"
        | "marketplace_like"
        | "marketplace_delete"
        | "marketplace_my_likes"
        | "marketplace_my_packs"
        | "marketplace_auth_status"
        | "marketplace_logout"
        | "github_device_flow_start" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let api = &backend.services().marketplace;
            let pack_id = _args
                .get("packId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let outcome = match command {
                "marketplace_detail" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    json_value(
                        runtime
                            .block_on(api.detail(id))
                            .map_err(|e| e.to_string())?,
                    )
                }
                "marketplace_install" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    json_value(
                        runtime
                            .block_on(api.install(id))
                            .map_err(|e| e.to_string())?,
                    )
                }
                "marketplace_like" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    json_value(
                        runtime
                            .block_on(api.toggle_like(id))
                            .map_err(|e| e.to_string())?,
                    )
                }
                "marketplace_delete" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    runtime
                        .block_on(api.delete(id))
                        .map_err(|e| e.to_string())?;
                    Value::Null
                }
                "marketplace_my_likes" => json_value(
                    runtime
                        .block_on(api.my_likes())
                        .map_err(|e| e.to_string())?,
                ),
                "marketplace_my_packs" => json_value(
                    runtime
                        .block_on(api.my_packs())
                        .map_err(|e| e.to_string())?,
                ),
                "marketplace_auth_status" => json_value(
                    runtime
                        .block_on(api.auth_status())
                        .map_err(|e| e.to_string())?,
                ),
                "marketplace_logout" => {
                    runtime.block_on(api.logout()).map_err(|e| e.to_string())?;
                    Value::Null
                }

                _ => {
                    let start = |runtime: &std::sync::Arc<tokio::runtime::Runtime>| {
                        runtime.block_on(api.start_device_flow())
                    };

                    let flow = match start(&runtime) {
                        Ok(flow) => flow,
                        Err(error) => {
                            let message = error.to_string();
                            if message.contains("取消") || message.contains("cancel") {
                                let _ = runtime.block_on(api.cancel_device_flow(None));
                                start(&runtime).map_err(|retry| retry.to_string())?
                            } else {
                                return Err(message);
                            }
                        }
                    };
                    json!({
                        "flowId": flow.flow_id,
                        "userCode": flow.user_code,
                        "verificationUri": flow.verification_uri,
                        "interval": flow.interval_secs,
                        "expiresIn": flow.expires_in_secs,
                    })
                }
            };
            Ok(outcome)
        }
        "marketplace_download" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let pack_id = required_str(_args, "packId")?.to_string();
            let target = required_str(_args, "targetPath")?.to_string();
            let bytes = runtime
                .block_on(backend.services().marketplace.download_archive(pack_id))
                .map_err(|error| error.to_string())?;
            if let Some(parent) = PathBuf::from(&target).parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::write(&target, &bytes).map_err(|error| error.to_string())?;
            Ok(json!({ "written": target, "bytes": bytes.len() }))
        }
        "marketplace_upload" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let pack_id = required_str(_args, "packId")?.to_string();
            let origin = _args
                .get("originPackId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            Ok(json_value(
                runtime
                    .block_on(backend.services().marketplace.upload(pack_id, origin))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "github_device_flow_poll" | "github_device_flow_cancel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?;
            let api = &backend.services().marketplace;

            let flow_id = _args
                .get("flowId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            if command == "github_device_flow_poll" {
                let flow_id = flow_id.ok_or_else(|| "缺少参数 flowId".to_string())?;
                let polled = runtime
                    .block_on(api.poll_device_flow(flow_id))
                    .map_err(|error| error.to_string())?;

                if matches!(polled, openless_core::OAuthPollResult::Authorized { .. }) {
                    if let Some(arc) = host.backend.as_ref().map(std::sync::Arc::clone) {
                        runtime.spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                            match arc.cloud_sync_e2ee_sync_now().await {
                                Ok(status) => println!(
                                    "[linux] 登录后云同步已重连：auth={:?} account={:?}",
                                    status.auth_state, status.account
                                ),
                                Err(error) => {
                                    println!("[linux] 登录后云同步重连失败：{error}")
                                }
                            }
                        });
                    }
                }
                Ok(json_value(polled))
            } else {
                runtime
                    .block_on(api.cancel_device_flow(flow_id))
                    .map_err(|error| error.to_string())?;
                Ok(json!(null))
            }
        }
        "get_history" | "history_list" => {
            let history = read_json(&dir.join("history.json")).unwrap_or_else(|| json!([]));
            Ok(json!({ "entries": history, "revision": 0 }))
        }
        other => Err(format!("未实现的命令：{other}")),
    }
}

#[cfg(test)]
mod remote_input_command_tests {
    use super::*;
    use openless_core::{
        BackendConfig, BackendDependencies, RemoteAuthResult, RemoteInputConfig,
        RemoteInputService, SessionId,
    };
    use std::sync::Arc;
    use std::time::Duration;

    fn host_with_remote_input(ttl: Duration) -> (Host, std::path::PathBuf) {
        openless_adapters_storage::filesystem::install();
        let dir = std::env::temp_dir().join(format!(
            "openless-linux-remote-cmd-{}",
            uuid::Uuid::new_v4()
        ));
        let runtime = Arc::new(openless_core::testing::RecordingRemoteInputRuntime::default());
        let mut deps = BackendDependencies::unsupported();
        deps.services.remote_input = Arc::new(
            RemoteInputService::new(runtime, 8443, "en")
                .unwrap()
                .with_pairing_code_ttl(ttl)
                .unwrap(),
        );
        let backend = openless_core::OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.clone(),
                ..BackendConfig::for_profile(openless_linux_host::default_linux_platform_profile())
            },
            deps,
        )
        .unwrap();
        let (host_events, _) = mpsc::channel(16);
        let host = Host {
            headless: true,
            shutdown: Default::default(),
            backend: Some(Arc::new(backend)),
            runtime: Some(Arc::new(tokio::runtime::Runtime::new().unwrap())),
            settings_runtime: None,
            cloud_sync_status_cache: Default::default(),
            shortcut_recording_active: Default::default(),
            host_events,
            selection_preview_pending: Default::default(),
            ask: None,
            voice_edit: Default::default(),
            text_access: Default::default(),
            global_shortcuts: Default::default(),
            tray_active: Default::default(),
            discovery: Default::default(),
            mic_monitor: Default::default(),
        };
        (host, dir)
    }

    #[test]
    fn remote_input_status_tracks_auto_rotated_short_codes_and_removes_manual_regenerate() {
        let (host, dir) = host_with_remote_input(Duration::from_millis(60));
        assert!(
            dispatch(&host, "regenerate_remote_pin", &json!({})).is_err(),
            "manual regenerate_remote_pin runtime command must be removed"
        );

        let stopped = dispatch(&host, "get_remote_input_status", &json!({})).unwrap();
        assert_eq!(stopped["running"], false);
        assert!(stopped.get("pin").is_none());

        let backend = host.backend.as_ref().unwrap();
        let runtime = host.runtime.as_ref().unwrap();
        runtime
            .block_on(backend.services().remote_input.configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            }))
            .unwrap();

        let first = dispatch(&host, "get_remote_input_status", &json!({})).unwrap();
        assert_eq!(first["running"], true);
        let first_pin = first["pin"].as_str().unwrap().to_owned();
        assert_eq!(first_pin.len(), 6);

        // Consuming the short code automatically rotates it for subsequent status reads.
        let auth = runtime
            .block_on(backend.services().remote_input.authenticate(
                SessionId::new(),
                "192.168.1.50".into(),
                openless_core::SecretValue::new(first_pin.clone()), None))
            .unwrap();
        assert_eq!(auth, RemoteAuthResult::Ok);
        let after_use = dispatch(&host, "get_remote_input_status", &json!({})).unwrap();
        let after_use_pin = after_use["pin"].as_str().unwrap().to_owned();
        assert_ne!(after_use_pin, first_pin);

        // Letting the short code time out automatically rotates it again.
        std::thread::sleep(Duration::from_millis(120));
        let after_timeout = dispatch(&host, "get_remote_input_status", &json!({})).unwrap();
        let after_timeout_pin = after_timeout["pin"].as_str().unwrap().to_owned();
        assert_ne!(after_timeout_pin, after_use_pin);

        runtime
            .block_on(backend.services().remote_input.configure(RemoteInputConfig {
                enabled: false,
                port: 8443,
            }))
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
