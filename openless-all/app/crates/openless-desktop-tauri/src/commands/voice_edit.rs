use std::sync::Arc;

use super::CoordinatorOpsState;

/// Opens the desktop Voice Edit panel. The session starts only after the panel
/// invokes `start_voice_edit_session`.
#[tauri::command]
pub async fn voice_edit_window_open(
    window: tauri::Window,
    coord: CoordinatorOpsState<'_>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Voice Edit can only be opened from the main window".to_string());
    }
    if crate::hooks::hooks().voice_edit_open_on_blocking_pool() {
        let coord = Arc::clone(&*coord);
        tauri::async_runtime::spawn_blocking(move || coord.show_voice_edit())
            .await
            .map_err(|error| format!("Voice Edit window task failed: {error}"))?
    } else {
        coord.show_voice_edit()
    }
}

#[tauri::command]
pub fn voice_edit_window_close(
    window: tauri::Window,
    coord: CoordinatorOpsState<'_>,
    session_id: Option<openless_core::SessionId>,
) -> Result<(), String> {
    if window.label() != "voice-edit" && window.label() != "main" {
        return Err("Voice Edit can only be closed from its panel".to_string());
    }
    coord.voice_edit_session_can_close(session_id)?;
    coord.hide_voice_edit();
    Ok(())
}

#[tauri::command]
pub async fn start_voice_edit_session(
    coord: CoordinatorOpsState<'_>,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.start_voice_edit_session().await
}
#[tauri::command]
pub async fn finalize_voice_edit_dictation(
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.finish_voice_edit_dictation(session_id).await
}
#[tauri::command]
pub async fn start_voice_edit_instruction(
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.start_voice_edit_instruction(session_id).await
}
#[tauri::command]
pub async fn finalize_voice_edit_instruction(
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.finish_voice_edit_instruction(session_id).await
}
#[tauri::command]
pub async fn stop_voice_edit_instruction(
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.finish_voice_edit_instruction(session_id).await
}
#[tauri::command]
pub async fn commit_voice_edit_session(
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.commit_voice_edit_session(session_id).await
}
#[tauri::command]
pub async fn commit_voice_edit(
    coord: CoordinatorOpsState<'_>,
    session_id: openless_core::SessionId,
) -> Result<openless_core::VoiceEditSnapshot, String> {
    coord.commit_voice_edit_session(session_id).await
}
#[tauri::command]
pub async fn cancel_voice_edit_session(
    coord: CoordinatorOpsState<'_>,
    session_id: Option<openless_core::SessionId>,
) -> Result<Option<openless_core::VoiceEditSnapshot>, String> {
    coord.cancel_voice_edit_session(session_id).await
}
#[tauri::command]
pub fn get_voice_edit_state(
    coord: CoordinatorOpsState<'_>,
) -> Option<openless_core::VoiceEditSnapshot> {
    coord.voice_edit_session_snapshot()
}
