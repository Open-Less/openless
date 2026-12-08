use super::*;

#[tauri::command]
pub async fn less_computer_window_dismiss(coord: CoordinatorState<'_>) -> Result<(), String> {
    coord.dismiss_less_computer().await
}

#[tauri::command]
pub fn chat_panel_focus_keyboard(window: Window) -> Result<(), String> {
    let label = window.label();
    if label != "less-computer" {
        return Err("chat_panel_focus_keyboard is only available to chat panels".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let label = label.to_string();
        let app = window.app_handle().clone();
        let _ = window.app_handle().run_on_main_thread(move || {
            use objc2::msg_send;
            use objc2::runtime::AnyObject;
            let Some(w) = app.get_webview_window(&label) else {
                return;
            };
            let Ok(handle) = w.ns_window() else {
                log::warn!("[chat-panel] ns_window unavailable; focus skipped");
                return;
            };
            let ns = handle as *mut AnyObject;
            if ns.is_null() {
                return;
            }
            // SAFETY: closure performs a single void ObjC message send with no Rust destructors.
            let result = unsafe {
                objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
                    let nil: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![ns, makeKeyAndOrderFront: nil];
                }))
            };
            if let Err(e) = result {
                log::warn!("[chat-panel] makeKeyAndOrderFront raised (caught): {e:?}");
            }
        });
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        window.set_focus().map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub fn less_computer_submit_text(core: CoreState<'_>, coord: CoordinatorState<'_>, text: String) {
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let host = coord.tauri_host();
    let backend = Arc::clone(&*core);
    host.spawn(async move {
        if let Err(error) = backend.submit_less_computer(text).await {
            log::warn!("[less-computer] text submit run failed: {error}");
        }
    });
}

fn require_less_computer_window(window: &Window) -> Result<(), String> {
    if window.label() != "less-computer" {
        return Err("voice input can only be controlled from the Less Computer window".to_string());
    }
    Ok(())
}

/// Starts Less Computer voice capture in dictate or submit mode.
#[tauri::command]
pub async fn less_computer_voice_start(
    window: Window,
    coord: CoordinatorState<'_>,
    mode: openless_core::LessComputerVoiceMode,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord.start_less_computer_voice_from_panel(mode).await
}

#[tauri::command]
pub fn less_computer_voice_stop(
    window: Window,
    coord: CoordinatorState<'_>,
    session_id: openless_core::SessionId,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord.stop_less_computer_voice_from_panel(session_id)
}

#[tauri::command]
pub async fn less_computer_voice_cancel(
    window: Window,
    coord: CoordinatorState<'_>,
    session_id: openless_core::SessionId,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord
        .cancel_less_computer_voice_from_panel(session_id)
        .await
}

#[tauri::command]
pub async fn less_computer_task_cancel(
    window: Window,
    coord: CoordinatorState<'_>,
) -> Result<(), String> {
    require_less_computer_window(&window)?;
    coord.cancel_less_computer_task().await
}

#[tauri::command]
pub async fn less_computer_window_open(
    window: Window,
    coord: CoordinatorState<'_>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Less Computer can only be opened from the main window".to_string());
    }
    coord
        .backend()
        .ensure_testing_features_enabled()
        .map_err(|error| error.message)?;
    let host = coord.tauri_host();
    tauri::async_runtime::spawn_blocking(move || host.show_less_computer())
        .await
        .map_err(|error| format!("Less Computer window task failed: {error}"))?
}

/// Returns the current session's event buffer in ascending `seq` order (less-computer window only).
#[tauri::command]
pub fn less_computer_sync(
    window: Window,
    core: CoreState<'_>,
    after_sequence: Option<u64>,
) -> Result<crate::coordinator::LessComputerEventReplay, String> {
    if window.label() != "less-computer" {
        return Err("sync can only be requested from the Less Computer window".to_string());
    }
    Ok(crate::coordinator::less_computer_event_replay_after(
        &core,
        after_sequence.unwrap_or(0),
    ))
}

/// Submits an approval/denial decision for a pending action (less-computer window only).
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
