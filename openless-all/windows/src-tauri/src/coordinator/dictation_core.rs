use std::sync::Arc;

use super::Inner;

pub(super) async fn dispatch(
    inner: &Arc<Inner>,
    edge: openless_core::DictationHotkeyEdge,
) -> Result<openless_core::CliDispatchOutcome, openless_core::BackendError> {
    dispatch_edge(inner, edge, None).await
}

pub(super) async fn dispatch_arbitrated_press(
    inner: &Arc<Inner>,
    edge: openless_core::DictationHotkeyEdge,
    still_held: impl Fn() -> bool + Send + Sync + 'static,
) -> Result<openless_core::CliDispatchOutcome, openless_core::BackendError> {
    dispatch_edge(inner, edge, Some(Box::new(still_held))).await
}

async fn dispatch_edge(
    inner: &Arc<Inner>,
    edge: openless_core::DictationHotkeyEdge,
    still_held: Option<Box<dyn Fn() -> bool + Send + Sync>>,
) -> Result<openless_core::CliDispatchOutcome, openless_core::BackendError> {
    if !inner.backend.snapshot().running {
        inner.backend.start().await?;
    }
    if let Some(changed) = inner.backend.accept_voice_activation_hotkey_edge(edge) {
        if changed {
            inner.voice_activation_feedback.lock().request(
                inner.backend.voice_activation_hotkey_intent(),
            );
            let backend = Arc::clone(&inner.backend);
            inner.host.spawn(async move {
                if let Err(error) = backend.reconcile_voice_activation_hotkey().await {
                    log::warn!("[voice-activation] linked hotkey failed: {error}");
                }
            });
        }
        return Ok(openless_core::CliDispatchOutcome::Noop);
    }
    // Preserve FIFO through admission/device release, then let this segment's
    // result continue in its owned task instead of blocking the hotkey reader.
    let previous = inner.backend.snapshot().dictation.session_id;
    let backend = Arc::clone(&inner.backend);
    let (send, mut receive) = tokio::sync::oneshot::channel();
    inner.host.spawn(async move {
        let result = match still_held {
            Some(check) => {
                backend
                    .dispatch_arbitrated_dictation_hotkey_press(edge, move || check())
                    .await
            }
            None => backend.dispatch_dictation_hotkey_edge(edge).await,
        };
        if let Err(error) = &result { log::warn!("[dictation] hotkey task failed: {error}"); }
        let _ = send.send(result);
    });
    if let Some(id) = previous {
        tokio::select! {
                result = &mut receive => return result.unwrap_or_else(|_| Err(openless_core::BackendError::new(
                    openless_core::BackendErrorCode::Cancelled, "hotkey task stopped"))),
                _ = inner.backend.wait_for_dictation_submission(id) => return Ok(openless_core::CliDispatchOutcome::Noop),
        }
    }
    receive.await.unwrap_or_else(|_| Err(openless_core::BackendError::new(
        openless_core::BackendErrorCode::Cancelled, "hotkey task stopped")))
}

pub(super) async fn handle_pressed_edge(
    inner: &Arc<Inner>,
    pressed_at: std::time::Instant,
    press_id: u64,
) {
    match dispatch(
        inner,
        openless_core::DictationHotkeyEdge::Pressed {
            press_id,
            at: pressed_at,
        },
    )
    .await
    {
        Ok(_) => {}
        Err(error) => log::warn!("[coord] core dictation press failed: {error}"),
    }
}

pub(super) async fn handle_released_edge(
    inner: &Arc<Inner>,
    released_at: std::time::Instant,
    press_id: u64,
) {
    match dispatch(
        inner,
        openless_core::DictationHotkeyEdge::Released {
            press_id,
            at: released_at,
        },
    )
    .await
    {
        Ok(_) => {}
        Err(error) => log::warn!("[coord] core dictation release failed: {error}"),
    }
}

pub(super) async fn handle_trigger_combined_async(
    inner: &Arc<Inner>,
    edge: crate::hotkey::HotkeyCombinedEdge,
) {
    match dispatch(
        inner,
        openless_core::DictationHotkeyEdge::Combined {
            press_id: edge.press_id,
            at: edge.at,
        },
    )
    .await
    {
        Ok(_) => {}
        Err(error) => log::warn!("[coord] core dictation combo cancel failed: {error}"),
    }
}

pub(super) fn handle_trigger_combined(inner: &Arc<Inner>, edge: crate::hotkey::HotkeyCombinedEdge) {
    inner
        .host
        .block_on(handle_trigger_combined_async(inner, edge));
}

#[cfg(any(debug_assertions, test))]
pub(super) async fn handle_pressed(
    inner: &Arc<Inner>,
    pressed_at: std::time::Instant,
    press_id: u64,
) {
    handle_pressed_edge(inner, pressed_at, press_id).await;
}

#[cfg(any(debug_assertions, test))]
pub(super) async fn handle_released(
    inner: &Arc<Inner>,
    released_at: std::time::Instant,
    press_id: u64,
) {
    handle_released_edge(inner, released_at, press_id).await;
}

pub(super) async fn cancel_active_session(inner: &Arc<Inner>) -> bool {
    match super::hotkey_loops::cancel_active_less_computer(inner).await {
        Ok(true) => return true,
        Ok(false) => {}
        Err(error) => {
            log::warn!("[coord] Less Computer cancel failed: {error}");
            return false;
        }
    }
    let result = if let Some(id) = inner.backend.dictation_cancel_target() {
        inner.backend.cancel_dictation(Some(id)).await
    } else {
        inner.backend.cancel_active_voice_session(None).await
    };
    match result {
        Ok(()) => {
            inner.host.hide_less_computer_glow();
            true
        }
        Err(error) if error.code == openless_core::BackendErrorCode::InvalidState => false,
        Err(error) => {
            log::warn!("[coord] core dictation cancel failed: {error}");
            false
        }
    }
}

pub(super) fn windows_sendinput_options_from_prefs(
    preferences: &crate::types::UserPreferences,
) -> crate::unicode_keystroke::WindowsSendInputOptions {
    crate::unicode_keystroke::WindowsSendInputOptions {
        newline_mode: preferences.windows_sendinput_newline_mode,
    }
}
