use super::*;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LessComputerEventReplay {
    pub events: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oldest_sequence: Option<u64>,
    pub latest_sequence: u64,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_state: Option<openless_core::LessComputerEvent>,
}

pub fn less_computer_event_replay_after(
    backend: &openless_core::OpenLessBackend,
    sequence: u64,
) -> LessComputerEventReplay {
    let replay = backend.replay_events_after(sequence);
    let mut events: Vec<serde_json::Value> = replay
        .events
        .into_iter()
        .filter_map(|event| match event.kind {
            openless_core::BackendEventKind::LessComputerEvent(event) => {
                serde_json::to_value(event).ok()
            }
            _ => None,
        })
        .collect();
    if let Some(index) = events.iter().rposition(|event| {
        event.get("kind").and_then(serde_json::Value::as_str) == Some("user")
            && event.get("fresh").and_then(serde_json::Value::as_bool) == Some(true)
    }) {
        events.drain(0..index);
    }
    LessComputerEventReplay {
        events,
        oldest_sequence: replay.oldest_sequence,
        latest_sequence: replay.latest_sequence,
        truncated: replay.truncated,
        voice_state: backend.event_publisher().latest_less_computer_voice_state(),
    }
}


/// User clicks ✕ or presses Esc to close the Less Computer panel.
#[tauri::command]
pub async fn less_computer_window_dismiss(coord: CoordinatorOpsState<'_>) -> Result<(), String> {
    coord.dismiss_less_computer().await
}

/// Gives the non-activating Less Computer panel keyboard focus.
#[tauri::command]
pub fn chat_panel_focus_keyboard(window: Window) -> Result<(), String> {
    if window.label() != "less-computer" {
        return Err("chat_panel_focus_keyboard is only available to chat panels".to_string());
    }
    crate::hooks::hooks().focus_chat_panel_keyboard(&window)
}

/// Panel typed input: a text instruction goes straight into the Less Computer
/// execution chain (skipping recording and ASR).
#[tauri::command]
pub fn less_computer_submit_text(core: CoreState<'_>, coord: CoordinatorOpsState<'_>, text: String) {
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let backend = Arc::clone(&*core);
    coord.spawn_host_task(Box::pin(async move {
        if let Err(error) = backend.submit_less_computer(text).await {
            log::warn!("[less-computer] text submit run failed: {error}");
        }
    }));
}

fn require_less_computer_window(window: &Window) -> Result<(), String> {
    if window.label() != "less-computer" {
        return Err("voice input can only be controlled from the Less Computer window".to_string());
    }
    Ok(())
}

/// Input-box microphone (dictate: transcription only fills the input box) /
/// voice-mode button (submit: same as the hotkey). Start failures return
/// directly to the panel as an inline hint, not into the conversation stream.
#[tauri::command]
pub async fn less_computer_voice_start(
    window: Window,
    coord: CoordinatorOpsState<'_>,
    mode: openless_core::LessComputerVoiceMode,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord.start_less_computer_voice_from_panel(mode).await
}

/// Ends the current recording and finalizes per the session's own mode; the
/// finalize runs in the background without waiting for the Agent to finish.
#[tauri::command]
pub fn less_computer_voice_stop(
    window: Window,
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord.stop_less_computer_voice_from_panel(session_id)
}

/// Cancels only the recording the panel names.
#[tauri::command]
pub async fn less_computer_voice_cancel(
    window: Window,
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord
        .cancel_less_computer_voice_from_panel(session_id)
        .await
}

/// Stops the running Agent task; the panel stays open.
#[tauri::command]
pub async fn less_computer_task_cancel(
    window: Window,
    coord: CoordinatorOpsState<'_>,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord.cancel_less_computer_task().await
}

/// Text testing entry from the main settings page. The panel itself neither
/// needs nor is allowed to call this command in reverse.
#[tauri::command]
pub async fn less_computer_window_open(
    window: Window,
    coord: CoordinatorOpsState<'_>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Less Computer can only be opened from the main window".to_string());
    }
    coord
        .backend()
        .ensure_testing_features_enabled()
        .map_err(|error| error.message)?;
    let coord = Arc::clone(&*coord);
    // Windows WebView creation deadlocks inside a synchronous IPC handler.
    tauri::async_runtime::spawn_blocking(move || coord.show_less_computer())
        .await
        .map_err(|error| format!("Less Computer window task failed: {error}"))?
}

/// Pulls the current session's event buffer (seq ascending) when the panel
/// mounts.
///
/// The panel's webview cold-loads on first creation, so backend events
/// (especially the first `user` — what the user said) are dropped before the
/// frontend registers its listener, showing "the AI is working but the panel
/// lacks what I said". After mounting, the frontend registers the listener
/// first and then calls this command to replay the backlog, deduplicating by
/// seq to join the live stream.
/// Session content is sensitive; only the less-computer window may call this
/// (same tightening as less_computer_approve).
#[tauri::command]
pub fn less_computer_sync(
    window: Window,
    core: CoreState<'_>,
    after_sequence: Option<u64>,
) -> Result<LessComputerEventReplay, String> {
    if window.label() != "less-computer" {
        return Err("sync can only be requested from the Less Computer window".to_string());
    }
    Ok(less_computer_event_replay_after(
        &core,
        after_sequence.unwrap_or(0),
    ))
}

/// Approve / Deny receipt of the inline approval card. The token is bound to
/// the pending interception action.
///
/// Security: the approval UI renders in the less-computer window
/// (LessComputerPanel), so only that window may submit, blocking main /
/// capsule / qa / glow and other windows from forging approvals — narrowing
/// the callable windows from 5 to 1.
#[tauri::command]
pub async fn less_computer_approve(
    window: Window,
    core: CoreState<'_>,
    token: String,
    approved: bool,
) -> Result<(), String> {
    if window.label() != "less-computer" {
        return Err("approval can only be submitted from the Less Computer window".to_string());
    }
    core.services()
        .less_computer
        .approve(token, approved)
        .await
        .map_err(|error| error.to_string())
}
