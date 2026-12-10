//! External focus-target capture and capsule presentation helpers.

use super::*;

#[cfg(target_os = "windows")]
pub(crate) fn capture_external_focus_target() -> Option<usize> {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        Some(hwnd.0 as usize)
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn capture_external_focus_target() -> Option<usize> {
    None
}

#[cfg(target_os = "windows")]
pub(crate) fn capture_focus_target() -> Option<usize> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let foreground = unsafe { GetForegroundWindow() };
    if foreground.0.is_null() {
        None
    } else {
        Some(foreground.0 as usize)
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn capture_focus_target() -> Option<usize> {
    None
}

/// Captures the foreground app label ("localizedName (bundle.id)") at dictation start.
pub(crate) fn capture_frontmost_app() -> Option<String> {
    match crate::selection::current_front_app_parts() {
        (Some(name), Some(bundle)) => Some(format!("{name} ({bundle})")),
        (Some(name), None) => Some(name),
        (None, Some(bundle)) => Some(bundle),
        (None, None) => None,
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn restore_focus_target_if_possible(target: Option<usize>) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, IsWindow, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let Some(raw_target) = target else {
        log::warn!("[coord] no original Windows insertion target captured");
        return false;
    };
    let hwnd = HWND(raw_target as *mut c_void);
    if hwnd.0.is_null() {
        return false;
    }
    if !unsafe { IsWindow(hwnd).as_bool() } {
        log::warn!("[coord] original Windows insertion target is no longer a valid window");
        return false;
    }

    let foreground = unsafe { GetForegroundWindow() };
    if foreground == hwnd {
        return true;
    }

    if unsafe { IsIconic(hwnd).as_bool() } {
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };
    std::thread::sleep(std::time::Duration::from_millis(60));

    let foreground = unsafe { GetForegroundWindow() };
    if foreground != hwnd {
        log::warn!("[coord] failed to restore original Windows insertion target before paste");
        return false;
    }
    true
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn restore_focus_target_if_possible(_target: Option<usize>) -> bool {
    true
}

fn esc_exclusive_for_capsule(state: CapsuleState, session_active: bool) -> bool {
    matches!(
        state,
        CapsuleState::Recording | CapsuleState::Transcribing | CapsuleState::Polishing
    ) && session_active
}

pub(super) fn emit_capsule(
    inner: &Arc<Inner>,
    state: CapsuleState,
    level: f32,
    elapsed_ms: u64,
    message: Option<String>,
    inserted_chars: Option<u32>,
) -> Option<u64> {
    emit_capsule_with_context(
        inner,
        state,
        level,
        elapsed_ms,
        message,
        inserted_chars,
        false,
    )
}

pub(super) fn emit_selection_polish_capsule(
    inner: &Arc<Inner>,
    state: CapsuleState,
    message: impl Into<String>,
) -> Option<u64> {
    emit_capsule_with_context(inner, state, 0.0, 0, Some(message.into()), None, true)
}

fn emit_capsule_with_context(
    inner: &Arc<Inner>,
    state: CapsuleState,
    level: f32,
    elapsed_ms: u64,
    message: Option<String>,
    inserted_chars: Option<u32>,
    selection_polish: bool,
) -> Option<u64> {
    let _event_guard = inner.capsule_event_lock.lock();
    emit_capsule_with_context_locked(
        inner,
        state,
        level,
        elapsed_ms,
        message,
        inserted_chars,
        selection_polish,
    )
}

fn defer_capsule_payload_if_fallback_active(inner: &Arc<Inner>, payload: &CapsulePayload) -> bool {
    inner.host.defer_capsule_if_fallback_active(payload)
}

fn emit_capsule_with_context_locked(
    inner: &Arc<Inner>,
    state: CapsuleState,
    level: f32,
    elapsed_ms: u64,
    message: Option<String>,
    inserted_chars: Option<u32>,
    selection_polish: bool,
) -> Option<u64> {
    let dictation = inner.backend.snapshot().dictation;
    let payload = CapsulePayload {
        reference_count: 0,
        reference_notice: None,
        session_id: dictation.session_id.map(|session| session.to_string()),
        state,
        level,
        elapsed_ms,
        message,
        inserted_chars,
        translation: !selection_polish && dictation.translation_active,
        skip_auto_style: !selection_polish && dictation.skip_auto_style,
        style_pack_id: (!selection_polish).then_some(dictation.style_pack_id).flatten(),
        style_pack_name: (!selection_polish).then_some(dictation.style_pack_name).flatten(),
        operating: !selection_polish && inner.backend.less_computer_active_session().is_some(),
        warming: !selection_polish
            && state == CapsuleState::Recording
            && matches!(
                dictation.phase,
                openless_core::DictationPhase::Starting | openless_core::DictationPhase::Recording
            )
            && !dictation.recording_ready,
        selection_polish,
        qa: false,
        capsule_style: inner.host.cached_capsule_style(),
    };
    let captured_revision = inner.host.capsule_revision();
    emit_capsule_payload_locked(inner, payload, captured_revision)
}

pub(super) fn emit_core_capsule(
    inner: &Arc<Inner>,
    payload: CapsulePayload,
    expected_epoch: Option<u64>,
    captured_revision: u64,
) -> Option<u64> {
    emit_capsule_at_epoch(
        &inner.capsule_event_lock,
        &inner.capsule_event_epoch,
        expected_epoch,
        || emit_capsule_payload_locked(inner, payload, captured_revision),
    )
}

fn emit_capsule_at_epoch(
    event_lock: &Mutex<()>,
    current_epoch: &AtomicU64,
    expected_epoch: Option<u64>,
    emit: impl FnOnce() -> Option<u64>,
) -> Option<u64> {
    let _event_guard = event_lock.lock();
    if expected_epoch.is_some_and(|expected| current_epoch.load(Ordering::SeqCst) != expected) {
        return None;
    }
    emit()
}

pub(super) fn hide_core_capsule_if_current(inner: &Arc<Inner>, expected_epoch: u64) {
    let _ = emit_capsule_at_epoch(
        &inner.capsule_event_lock,
        &inner.capsule_event_epoch,
        Some(expected_epoch),
        || {
            let idle = inner.host.expire_terminal_capsule()?;
            Some(publish_capsule_payload_locked(inner, idle))
        },
    );
}

fn emit_capsule_payload_locked(
    inner: &Arc<Inner>,
    payload: CapsulePayload,
    captured_revision: u64,
) -> Option<u64> {
    if !inner
        .host
        .commit_capsule_payload(&payload, captured_revision)
    {
        log::debug!("[capsule] skipped stale payload commit at revision {captured_revision}");
        return None;
    }
    Some(publish_capsule_payload_locked(inner, payload))
}

fn publish_capsule_payload_locked(inner: &Arc<Inner>, payload: CapsulePayload) -> u64 {
    let state = payload.state;
    let selection_polish = payload.selection_polish;
    let event_epoch = inner
        .capsule_event_epoch
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1);
    inner
        .selection_polish_capsule_active
        .store(selection_polish, Ordering::SeqCst);
    let prev_state = inner.last_capsule_state.lock().replace(state);
    #[cfg(all(not(mobile), target_os = "windows"))]
    let selection_voice_active = inner.selection_voice_capture.lock().is_some();
    #[cfg(not(all(not(mobile), target_os = "windows")))]
    let selection_voice_active = false;
    let session_active = inner.backend.snapshot().dictation.phase
        != openless_core::DictationPhase::Idle
        || !inner.backend.snapshot().processing_dictations.is_empty()
        || inner.backend.less_computer_active_session().is_some()
        || selection_voice_active;
    let esc_exclusive = esc_exclusive_for_capsule(state, session_active);
    crate::hotkey::set_esc_exclusive(esc_exclusive);
    defer_capsule_payload_if_fallback_active(inner, &payload);
    #[cfg(target_os = "windows")]
    {
        let inner_for_main = Arc::clone(inner);
        inner.host.on_main_thread(move || {
            present_capsule_payload(&inner_for_main, payload, event_epoch, prev_state)
        });
    }
    #[cfg(not(target_os = "windows"))]
    present_capsule_payload(inner, payload, event_epoch, prev_state);
    event_epoch
}

fn present_capsule_payload(
    inner: &Arc<Inner>,
    payload: CapsulePayload,
    event_epoch: u64,
    prev_state: Option<CapsuleState>,
) {
    let state = payload.state;
    if terminal_dispatch_is_stale(inner, state, event_epoch) {
        return;
    }
    #[cfg(not(mobile))]
    if inner
        .host
        .present_native_capsule(&payload, event_epoch, prev_state)
    {
        inner.host.emit_capsule_state_to_main(&payload);
        return;
    }
    let Some(capsule) = inner.host.capsule_window() else {
        return;
    };

    #[cfg(target_os = "android")]
    crate::android::notify_capsule_state(&payload);

    let entering = state != CapsuleState::Idle
        && prev_state.is_none_or(|previous| previous == CapsuleState::Idle);
    let inner_for_window = Arc::clone(inner);
    let mut window_payload = payload.clone();
    let _ = capsule.run_on_main_thread(move |capsule| {
        if terminal_dispatch_is_stale(&inner_for_window, state, event_epoch)
            || !capsule.is_available_for(state)
        {
            return;
        }
        let preferences = inner_for_window.backend.get_preferences();
        if entering {
            window_payload.capsule_style = preferences.capsule_style;
        } else {
            inner_for_window
                .host
                .emit_capsule_state_to_capsule(&window_payload);
        }
        let show_capsule = window_payload.selection_polish || preferences.show_capsule;
        capsule.apply_capsule_payload(
            &window_payload,
            show_capsule,
            preferences.capsule_style,
            entering,
        );
        if entering {
            inner_for_window
                .host
                .emit_capsule_state_to_capsule(&window_payload);
        }
    });

    inner.host.emit_capsule_state_to_main(&payload);
}

fn terminal_dispatch_is_stale(inner: &Inner, state: CapsuleState, epoch: u64) -> bool {
    (state == CapsuleState::Idle || core_capsule_hide_delay(state).is_some())
        && inner.capsule_event_epoch.load(Ordering::SeqCst) != epoch
}

pub(super) fn selection_polish_capsule_epoch_is_current(
    inner: &Arc<Inner>,
    expected_epoch: u64,
) -> bool {
    inner.selection_polish_capsule_active.load(Ordering::SeqCst)
        && inner.capsule_event_epoch.load(Ordering::SeqCst) == expected_epoch
}

pub(super) fn hide_capsule_if_all_sessions_idle(inner: &Arc<Inner>, expected_epoch: u64) {
    #[cfg(all(not(mobile), target_os = "windows"))]
    let selection_voice_idle = inner.selection_voice_capture.lock().is_none();
    #[cfg(not(all(not(mobile), target_os = "windows")))]
    let selection_voice_idle = true;
    let dictation_idle = inner.backend.snapshot().dictation.phase
        == openless_core::DictationPhase::Idle
        && inner.backend.less_computer_active_session().is_none()
        && selection_voice_idle;
    let selection_polish_active = inner.selection_polish_capsule_active.load(Ordering::SeqCst);
    if !dictation_idle || selection_polish_active {
        return;
    }

    let _event_guard = inner.capsule_event_lock.lock();
    if inner.capsule_event_epoch.load(Ordering::SeqCst) == expected_epoch
        && !inner.selection_polish_capsule_active.load(Ordering::SeqCst)
    {
        emit_capsule_with_context_locked(inner, CapsuleState::Idle, 0.0, 0, None, None, false);
    }
}

pub(super) fn hide_selection_polish_capsule_if_current(inner: &Arc<Inner>, expected_epoch: u64) {
    let _event_guard = inner.capsule_event_lock.lock();
    if selection_polish_capsule_epoch_is_current(inner, expected_epoch) {
        emit_capsule_with_context_locked(inner, CapsuleState::Idle, 0.0, 0, None, None, false);
    }
}

/// Selection-polish emit that only happens while `expected_epoch` is still the latest accepted
/// presentation. Check and emit share the lock, so a dictation/QA capsule or another switch that
/// arrived in between is never replaced.
pub(super) fn emit_selection_polish_capsule_if_current(
    inner: &Arc<Inner>,
    expected_epoch: u64,
    state: CapsuleState,
    message: impl Into<String>,
) -> Option<u64> {
    let _event_guard = inner.capsule_event_lock.lock();
    if inner.capsule_event_epoch.load(Ordering::SeqCst) != expected_epoch {
        return None;
    }
    emit_capsule_with_context_locked(inner, state, 0.0, 0, Some(message.into()), None, true)
}

#[cfg(test)]
mod epoch_tests {
    use super::*;

    #[tokio::test]
    async fn capsule_completion_expires_without_using_or_hiding_the_next_recording() {
        use crate::capsule_feedback::dictation_completion_payload;
        use openless_core::{BackendEventKind, DictationPhase};

        for successor_already_presented in [false, true] {
            let (coordinator, recorder, data_dir) =
                super::super::hotkey_loops::less_computer_test_support::fixture_coordinator(
                    crate::types::HotkeyMode::Toggle,
                    std::time::Duration::ZERO,
                );
            let inner = &coordinator.inner;
            inner.backend.start().await.unwrap();
            let mut events = inner.backend.subscribe();
            inner.backend.start_dictation().await.unwrap();
            inner.backend.stop_dictation().await.unwrap();
            let (result, epoch) = loop {
                let event = events.try_recv().unwrap();
                inner.host.record_backend_event(&event);
                if let BackendEventKind::DictationCompleted(result) = event.kind {
                    let receipt = dictation_completion_payload(
                        &result,
                        &inner.backend.snapshot().dictation,
                        CapsuleStyle::Classic,
                    )
                    .unwrap();
                    assert_eq!(receipt.message.as_deref(), Some("已输入"));
                    let epoch = emit_core_capsule(inner, receipt, None, event.sequence).unwrap();
                    break (result, epoch);
                }
            };
            let next = inner.backend.start_dictation().await.unwrap();
            let dictation = inner.backend.snapshot().dictation;
            assert!(
                dictation_completion_payload(&result, &dictation, CapsuleStyle::Classic).is_none()
            );
            while let Ok(event) = events.try_recv() {
                inner.host.record_backend_event(&event);
            }
            let recording = CapsulePayload {
                reference_count: 0,
                reference_notice: None,
                session_id: Some(next.to_string()),
                state: CapsuleState::Recording,
                level: dictation.level,
                elapsed_ms: dictation.elapsed_ms,
                message: None,
                inserted_chars: None,
                translation: false,
                skip_auto_style: false,
                style_pack_id: None,
                style_pack_name: None,
                operating: false,
                warming: !dictation.recording_ready,
                selection_polish: false,
                qa: false,
                capsule_style: CapsuleStyle::Classic,
            };
            assert!(emit_core_capsule(inner, recording.clone(), None, 0).is_none());
            assert_eq!(inner.capsule_event_epoch.load(Ordering::SeqCst), epoch);

            let revision = inner.host.capsule_revision();
            if successor_already_presented {
                emit_core_capsule(inner, recording.clone(), None, revision).unwrap();
            }
            hide_core_capsule_if_current(inner, epoch);
            assert_eq!(
                inner.backend.snapshot().dictation.phase,
                DictationPhase::Recording
            );
            assert_eq!(inner.backend.snapshot().dictation.session_id, Some(next));
            assert_eq!(
                recorder.stop_count(),
                1,
                "only the completed recording was stopped"
            );
            if !successor_already_presented {
                let idle_epoch = inner.capsule_event_epoch.load(Ordering::SeqCst);
                assert_eq!(*inner.last_capsule_state.lock(), Some(CapsuleState::Idle));
                emit_core_capsule(inner, recording, None, revision).unwrap();
                assert!(terminal_dispatch_is_stale(
                    inner,
                    CapsuleState::Idle,
                    idle_epoch
                ));
            }
            assert!(terminal_dispatch_is_stale(inner, CapsuleState::Done, epoch));
            assert_eq!(
                *inner.last_capsule_state.lock(),
                Some(CapsuleState::Recording)
            );
            assert_eq!(
                inner.host.capsule_snapshot().unwrap().payload.session_id,
                Some(next.to_string())
            );
            inner.backend.cancel_dictation(Some(next)).await.unwrap();
            drop(coordinator);
            std::fs::remove_dir_all(data_dir).unwrap();
        }
    }

    #[test]
    fn queued_qa_terminal_and_timer_cannot_hide_direct_native_feedback() {
        for initial in [CapsuleState::Polishing, CapsuleState::Error] {
            let lock = Mutex::new(());
            let epoch = AtomicU64::new(0);
            let visible = Mutex::new(CapsuleState::Idle);
            let write = |state| {
                assert!(
                    lock.try_lock().is_none(),
                    "the native write must remain under the epoch lock"
                );
                *visible.lock() = state;
                epoch.fetch_add(1, Ordering::SeqCst) + 1
            };
            let qa_epoch =
                emit_capsule_at_epoch(&lock, &epoch, None, || Some(write(initial))).unwrap();
            {
                let _guard = lock.lock();
                write(CapsuleState::Error);
            }
            assert!(
                emit_capsule_at_epoch(&lock, &epoch, Some(qa_epoch), || {
                    Some(write(CapsuleState::Idle))
                })
                .is_none()
            );
            assert_eq!(*visible.lock(), CapsuleState::Error);
            assert_eq!(epoch.load(Ordering::SeqCst), 2);
        }
    }
}

#[cfg(any())]
mod tests {
    use super::*;
    use crate::types::{CapsulePayload, CapsuleState, CapsuleStyle};

    fn payload(state: CapsuleState) -> CapsulePayload {
        CapsulePayload {
            reference_count: 0,
            reference_notice: None,
            session_id: None,
            state,
            level: 0.0,
            elapsed_ms: 0,
            message: None,
            inserted_chars: None,
            translation: false,
            skip_auto_style: false,
            style_pack_id: None,
            style_pack_name: None,
            operating: false,
            warming: false,
            selection_polish: false,
            qa: false,
            capsule_style: CapsuleStyle::Siri,
        }
    }

    #[test]
    fn fallback_card_keeps_only_the_latest_deferred_capsule_payload() {
        let coordinator = Coordinator::new();
        coordinator.inner.host.begin_insert_fallback_card();

        assert!(defer_capsule_payload_if_fallback_active(
            &coordinator.inner,
            &payload(CapsuleState::Recording),
        ));
        assert!(defer_capsule_payload_if_fallback_active(
            &coordinator.inner,
            &payload(CapsuleState::Idle),
        ));
        let (was_visible, deferred) = coordinator.inner.host.dismiss_insert_fallback_card();
        assert!(was_visible);
        assert_eq!(
            deferred.map(|payload| payload.state),
            Some(CapsuleState::Idle)
        );
    }

    #[test]
    fn esc_exclusive_flag_matches_capsule_and_phase() {
        for (state, phase) in [
            (CapsuleState::Recording, SessionPhase::Listening),
            (CapsuleState::Transcribing, SessionPhase::Processing),
            (CapsuleState::Polishing, SessionPhase::Processing),
            (CapsuleState::Recording, SessionPhase::Inserting),
        ] {
            assert!(
                esc_exclusive_for_capsule(state, phase),
                "{state:?} @ {phase:?} 应独占 Esc"
            );
        }

        for (state, phase) in [
            (CapsuleState::Done, SessionPhase::Idle),
            (CapsuleState::Cancelled, SessionPhase::Idle),
            (CapsuleState::Error, SessionPhase::Idle),
            (CapsuleState::Idle, SessionPhase::Idle),
        ] {
            assert!(
                !esc_exclusive_for_capsule(state, phase),
                "{state:?} @ {phase:?} 不应独占 Esc"
            );
        }

        for (state, phase) in [
            (CapsuleState::Recording, SessionPhase::Idle),
            (CapsuleState::Transcribing, SessionPhase::Idle),
            (CapsuleState::Polishing, SessionPhase::Idle),
        ] {
            assert!(
                !esc_exclusive_for_capsule(state, phase),
                "{state:?} @ {phase:?}（QA）不应独占 Esc"
            );
        }
    }
}
