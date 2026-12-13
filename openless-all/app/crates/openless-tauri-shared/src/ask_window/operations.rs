// Shared by the macOS and Windows chat modules after transport authorization.

fn current(app: &AppHandle, host: AskState<'_>) -> IpcResult {
    let mut status = json!({
        "conversationId": host.current(),
        "themeMode": host.backend.get_preferences().theme_mode,
        "platform": std::env::consts::OS,
    });
    if let Some(desktop) = app.try_state::<Arc<super::Desktop>>() {
        let (epoch, request) = desktop.composer_focus();
        status["focusEpoch"] = json!(epoch);
        status["focusRequest"] = json!(request);
    }
    Ok(status)
}

fn new_conversation(app: &AppHandle, host: AskState<'_>) -> IpcResult {
    host.backend.ensure_runtime_ready().map_err(wire::error)?;
    let _guard = host.attachment_gate.lock();
    let conversation_id = if host.backend.get_preferences().qa_save_history {
        super::session::new_persistent_conversation(&host.service, &host.fence)
    } else {
        host.clear_session();
        host.service.open_transient()
    };
    host.initialize_scope(conversation_id);
    if let Some(desktop) = app.try_state::<Arc<super::Desktop>>() {
        desktop.set_conversation(Some(conversation_id.to_string()));
    }
    Ok(json!({"conversationId": conversation_id}))
}

fn snapshot(app: &AppHandle, host: AskState<'_>, conversation_id: Uuid) -> IpcResult {
    host.require_current(conversation_id).map_err(wire::error)?;
    let mut snapshot = host
        .service
        .snapshot(conversation_id)
        .map(wire::snapshot)
        .map_err(wire::error)?;
    let valid = host.context.submission_guard(conversation_id)();
    if !valid && host.service.current_is_transient() {
        host.invalidate_reference(app);
        return Err(wire::error(BackendError::new(
            BackendErrorCode::Cancelled,
            "askReferenceUnavailable",
        )));
    }
    snapshot["turnReference"] = host
        .context
        .reference_snapshot(conversation_id)
        .unwrap_or(Value::Null);
    Ok(snapshot)
}

fn set_turn_reference(
    app: &AppHandle,
    host: AskState<'_>,
    conversation_id: Uuid,
    text: String,
) -> IpcResult {
    if text.trim().is_empty() {
        return Err(wire::error(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "askReferenceEmpty",
        )));
    }
    if !openless_core::browser_scene::valid_reference_text(&text) {
        return Err(wire::error(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "askReferenceLimit",
        )));
    }
    let _guard = host.attachment_gate.lock();
    host.require_current(conversation_id).map_err(wire::error)?;
    host.clear_session();
    let id = host.service.open_transient();
    host.initialize_scope(id);
    host.context.set_manual_reference(id, text.clone());
    if let Some(desktop) = app.try_state::<Arc<super::Desktop>>() {
        desktop.set_conversation(Some(id.to_string()));
    }
    Ok(
        json!({"conversationId":id,"source":"userProvided","characters":text.chars().count(),"temporary":true}),
    )
}

fn revoke_turn_reference(app: &AppHandle, host: AskState<'_>, conversation_id: Uuid) -> IpcResult {
    let _guard = host.attachment_gate.lock();
    if host.current() == Some(conversation_id) && host.service.current_is_transient() {
        host.clear_session();
        if let Some(desktop) = app.try_state::<Arc<super::Desktop>>() {
            desktop.set_conversation(None);
        }
    }
    Ok(Value::Null)
}

async fn submit(
    app: &AppHandle,
    host: AskState<'_>,
    request: ask::AskSubmit,
    panel_pid: Option<u32>,
) -> IpcResult {
    let desktop = app.try_state::<Arc<super::Desktop>>();
    let conversation_id = request.conversation_id;
    let active_desktop = desktop.as_ref().map(|desktop| Arc::clone(&**desktop));
    let (transient, cancellation, generation) = {
        // Bind the permit to the checked conversation atomically with session
        // changes and permission revocation. Never hold this gate across await.
        let _guard = host.attachment_gate.lock();
        host.require_current(conversation_id).map_err(wire::error)?;
        if !host.context.reference_submission_allowed(conversation_id) {
            return Err(wire::error(BackendError::new(
                BackendErrorCode::InvalidState,
                "askReferenceNewConversationRequired",
            )));
        }
        if panel_pid.is_some_and(|pid| !super::native::is_panel(pid))
            || !host.accepts_submission(conversation_id, active_desktop.as_deref())
        {
            return Err(wire::error(BackendError::new(
                BackendErrorCode::Cancelled,
                "askSessionChanged",
            )));
        }
        let transient = host.service.current_is_transient();
        let backend = host.backend.clone();
        let reference_guard = host.context.submission_guard(conversation_id);
        let cancellation = host.fence.issue().requiring(move || {
            panel_pid.is_none_or(super::native::is_panel)
                && (transient || backend.get_preferences().qa_save_history)
                && reference_guard()
        });
        let generation = desktop
            .as_ref()
            .and_then(|desktop| desktop.external_target_generation());
        (transient, cancellation, generation)
    };
    let current = || host.accepts_policy(transient, active_desktop.as_deref());
    let desktop = desktop.as_ref().map(|desktop| Arc::downgrade(&**desktop));
    let turn_id = host
        .service
        .submit_prepared_guarded(
            request,
            || host.prepare_submission(desktop, generation),
            current,
            cancellation,
        )
        .await
        .map_err(wire::error)?;
    Ok(json!({"turnId":turn_id}))
}

fn cancel(host: AskState<'_>, conversation_id: Uuid, turn_id: Uuid) -> IpcResult {
    host.require_current(conversation_id).map_err(wire::error)?;
    host.service
        .cancel(AskTurnKey {
            conversation_id,
            turn_id,
        })
        .map_err(wire::error)?;
    Ok(Value::Null)
}

async fn add_attachment(
    app: &AppHandle,
    parent: Option<&WebviewWindow>,
    host: AskState<'_>,
    conversation_id: Uuid,
) -> IpcResult {
    host.require_current(conversation_id).map_err(wire::error)?;
    let Some(file) = pick_attachment_file(app, parent)
        .await
        .map_err(attachment_error)
        .map_err(wire::error)?
    else {
        return Ok(Value::Null);
    };
    Ok(json!(host
        .inner()
        .add_file(conversation_id, file)
        .map_err(wire::error)?))
}

async fn add_dropped_image(
    host: AskState<'_>,
    conversation_id: Uuid,
    display_name: String,
    data_base64: String,
) -> IpcResult {
    host.require_current(conversation_id).map_err(wire::error)?;
    let file = decode_dropped_image(&display_name, &data_base64)
        .map_err(attachment_error)
        .map_err(wire::error)?;
    Ok(json!(host
        .inner()
        .add_file(conversation_id, file)
        .map_err(wire::error)?))
}

fn remove_attachment(host: AskState<'_>, conversation_id: Uuid, attachment_id: Uuid) -> IpcResult {
    let _guard = host.attachment_gate.lock();
    let scope = host.scope(conversation_id).map_err(wire::error)?;
    if scope.remove(&attachment_id.to_string()) {
        host.service
            .publish_attachment_removed(conversation_id, attachment_id)
            .map_err(wire::error)?;
    }
    Ok(Value::Null)
}

fn get_attachment_preview(
    host: AskState<'_>,
    conversation_id: Uuid,
    attachment_id: Uuid,
) -> IpcResult {
    let scope = host.scope(conversation_id).map_err(wire::error)?;
    Ok(json!(scope
        .preview(&attachment_id.to_string())
        .map_err(attachment_error)
        .map_err(wire::error)?))
}

fn open_source(
    app: &AppHandle,
    host: AskState<'_>,
    conversation_id: Uuid,
    turn_id: Uuid,
    source_id: String,
) -> IpcResult {
    host.require_current(conversation_id).map_err(wire::error)?;
    let url = host
        .service
        .source_url(
            AskTurnKey {
                conversation_id,
                turn_id,
            },
            &source_id,
        )
        .map_err(wire::error)?;
    #[allow(deprecated)]
    app.shell()
        .open(url, None)
        .map_err(|_| json!({"code":"platform", "message":"Could not open this source."}))?;
    Ok(Value::Null)
}

fn check_expansion(host: AskState<'_>, conversation_id: Uuid, turn_id: Uuid) -> IpcResult {
    host.require_current(conversation_id).map_err(wire::error)?;
    let snapshot = host
        .service
        .snapshot(conversation_id)
        .map_err(wire::error)?;
    if !snapshot.submission.is_some_and(|submission| {
        submission.current_turn_id == turn_id
            && matches!(
                submission.route,
                Some(ask::AskRoute::Answer | ask::AskRoute::SelectionAnswer)
            )
    }) {
        return Err(
            json!({"code":"invalid_state","message":"This request is not an Ask conversation."}),
        );
    }
    Ok(Value::Null)
}

fn sync_editor(
    desktop: State<'_, Arc<super::Desktop>>,
    focus_epoch: u64,
    focus_request: u64,
    editor: super::voice::Editor,
) -> IpcResult {
    if editor.mount_id.len() > 128 || editor.editor_id.len() > 128 {
        return Err(json!({"code":"invalid_argument","message":"Invalid Ask editor state."}));
    }
    Ok(json!(desktop.update_composer(
        focus_epoch,
        focus_request,
        editor
    )))
}

fn ack_voice(
    desktop: State<'_, Arc<super::Desktop>>,
    recording_id: openless_core::SessionId,
) -> IpcResult {
    Ok(json!(desktop.acknowledge_voice_delivery(recording_id)))
}

fn ask_argument<T: serde::de::DeserializeOwned>(args: &Value, name: &str) -> Result<T, String> {
    let value = args
        .get(name)
        .ok_or_else(|| format!("Missing Ask argument {name}"))?;
    T::deserialize(value).map_err(|_| format!("Invalid Ask argument {name}"))
}

// The bridge validates the requesting process and panel allowlist before dispatch.
// Keep the build gate and live owner check here too, before looking up any session data.
fn native_ask(app: &AppHandle, command: &str, args: &Value) -> Result<Value, String> {
    if !crate::build_identity::ask_anything_available() {
        return Err(super::UNAVAILABLE.into());
    }
    let desktop = app
        .try_state::<Arc<super::Desktop>>()
        .ok_or(super::UNAVAILABLE)?;
    if command == "ask_panel_disconnected" {
        let pid = args
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or("Invalid Ask PID")?;
        desktop.panel_disconnected(pid);
        return Ok(Value::Null);
    }
    let pid = super::native::owner(app).ok_or("Ask panel is no longer active")?;
    let host = app.try_state::<Arc<AskHost>>().ok_or(super::UNAVAILABLE)?;
    let conversation = || ask_argument::<Uuid>(args, "conversationId");
    let turn = || ask_argument::<Uuid>(args, "turnId");
    let attachment = || ask_argument::<Uuid>(args, "attachmentId");
    let result = match command {
        "ask_focused" => {
            return desktop.panel_focus(
                pid,
                ask_argument(args, "sequence")?,
                ask_argument(args, "focused")?,
            )
        }
        "ask_window_hide" => return desktop.hide_panel(pid).map(|()| Value::Null),
        "ask_current" => current(app, host).map(|mut status| {
            status["layout"] = desktop.panel_layout();
            status
        }),
        "ask_new_conversation" => new_conversation(app, host),
        "ask_snapshot" => snapshot(app, host, conversation()?),
        "ask_set_turn_reference" => {
            set_turn_reference(app, host, conversation()?, ask_argument(args, "text")?)
        }
        "ask_revoke_turn_reference" => revoke_turn_reference(app, host, conversation()?),
        "ask_submit" => tauri::async_runtime::block_on(submit(
            app,
            host,
            ask_argument(args, "request")?,
            Some(pid),
        )),
        "ask_cancel" => cancel(host, conversation()?, turn()?),
        "ask_add_attachment" => {
            tauri::async_runtime::block_on(add_attachment(app, None, host, conversation()?))
        }
        "ask_add_dropped_image" => tauri::async_runtime::block_on(add_dropped_image(
            host,
            conversation()?,
            ask_argument(args, "displayName")?,
            ask_argument(args, "dataBase64")?,
        )),
        "ask_remove_attachment" => remove_attachment(host, conversation()?, attachment()?),
        "ask_get_attachment_preview" => {
            get_attachment_preview(host, conversation()?, attachment()?)
        }
        "ask_open_source" => open_source(
            app,
            host,
            conversation()?,
            turn()?,
            ask_argument(args, "sourceId")?,
        ),
        "ask_expand_chat" => {
            let id = conversation()?;
            check_expansion(host, id, turn()?).map_err(native_settings_error)?;
            return desktop.expand_panel(pid, id);
        }
        "ask_sync_editor" => {
            let editor: super::voice::Editor = ask_argument(args, "editor")?;
            if editor.mount_id.is_empty()
                || editor.editor_id.is_empty()
                || editor.selection_start > editor.selection_end
            {
                return Err("Invalid Ask editor state".into());
            }
            sync_editor(
                desktop,
                ask_argument(args, "focusEpoch")?,
                ask_argument(args, "focusRequest")?,
                editor,
            )
        }
        "ask_ack_voice" => ack_voice(desktop, ask_argument(args, "recordingId")?),
        _ => return Err("Unsupported native Ask command".into()),
    };
    result.map_err(|error| match error["reason"].as_str() {
        Some(
            reason @ ("askReferenceUnavailable"
            | "askReferenceNewConversationRequired"
            | "askSessionChanged"),
        ) => reason.to_owned(),
        _ => native_settings_error(error),
    })
}
