use super::*;

#[tauri::command]
pub async fn get_startup_snapshot(
    core: CoreState<'_>,
) -> Result<openless_core::StartupSnapshot, String> {
    core.start().await.map_err(|error| error.to_string())
}

async fn ensure_core_started(core: &openless_core::OpenLessBackend) -> Result<(), String> {
    if !core.snapshot().running {
        core.start().await.map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_dictation_style_target(core: CoreState<'_>) -> Option<openless_core::DictationStyleTarget> {
    core.dictation_style_target()
}

#[tauri::command]
pub fn update_dictation_style(
    core: CoreState<'_>,
    session_id: openless_core::SessionId,
    selection: openless_core::dictation_context::DictationStyleSelection,
) -> Result<openless_core::DictationStyleTarget, String> {
    core.update_dictation_style(session_id, selection).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn start_dictation(core: CoreState<'_>) -> Result<(), String> {
    ensure_core_started(&core).await?;
    core.start_dictation()
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn stop_dictation(
    core: CoreState<'_>,
    coord: CoordinatorState<'_>,
    window: tauri::WebviewWindow,
    session_id: Option<String>,
) -> Result<(), String> {
    let _ = &window;
    ensure_core_started(&core).await?;
    if let Some(id) = session_id {
        let id: openless_core::SessionId = serde_json::from_value(serde_json::Value::String(id))
            .map_err(|_| "invalid session id".to_string())?;
        return core.submit_dictation_session(id, Default::default()).await.map(|_| ()).map_err(|error| error.to_string());
    }
    if coord.stop_less_computer_recording().await? {
        return Ok(());
    }
    let id = core.snapshot().dictation.session_id.ok_or("no active dictation session")?;
    core.submit_dictation_session(id, Default::default())
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cancel_dictation(
    core: CoreState<'_>,
    coord: CoordinatorState<'_>,
    window: tauri::WebviewWindow,
    session_id: Option<String>,
) -> Result<(), String> {
    let _ = &window;
    ensure_core_started(&core).await?;
    let parsed_id = session_id
        .map(|id| {
            serde_json::from_value::<openless_core::SessionId>(serde_json::Value::String(id))
                .map_err(|_| "invalid session id".to_string())
        })
        .transpose()?;
    if let Some(id) = parsed_id.or_else(|| core.dictation_cancel_target()) {
        return core.cancel_dictation(Some(id)).await.map_err(|error| error.to_string());
    }
    coord.cancel_active_voice().await;
    Ok(())
}

#[tauri::command]
pub async fn handle_window_hotkey_event(
    coord: CoordinatorState<'_>,
    event_type: String,
    key: String,
    code: String,
    repeat: bool,
) -> Result<(), String> {
    coord
        .handle_window_hotkey_event(event_type, key, code, repeat)
        .await
}

#[cfg(debug_assertions)]
#[tauri::command]
pub async fn inject_hotkey_click_for_dev(coord: CoordinatorState<'_>) -> Result<(), String> {
    coord.inject_hotkey_click_for_dev().await
}

/// Re-polishes text with `style_pack_id`, or the active style pack if `None`.
#[tauri::command]
pub async fn repolish(
    core: CoreState<'_>,
    raw_text: String,
    mode: PolishMode,
    style_pack_id: Option<String>,
) -> Result<String, String> {
    log::info!(
        "[style-pack] command repolish requested legacy_mode={:?} raw_chars={} style_pack_id={:?}",
        mode,
        raw_text.chars().count(),
        style_pack_id
    );
    core.services()
        .auxiliary
        .repolish(openless_core::RepolishRequest {
            raw_text,
            style_pack_id,
            front_app: crate::coordinator::capture_frontmost_app(),
        })
        .await
        .map_err(|error| error.to_string())
}
