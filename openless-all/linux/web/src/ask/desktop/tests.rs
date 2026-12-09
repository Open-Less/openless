use super::*;
fn editor(id: Uuid, revision: u64) -> Editor {
    Editor {
        conversation_id: id.to_string(),
        mount_id: "mount".into(),
        editor_id: "editor".into(),
        revision,
        editable: true,
        selection_start: 2,
        selection_end: 3,
    }
}
fn ready(id: Uuid) -> State {
    let mut state = State {
        visible: true,
        focused: true,
        heartbeat: Some(Instant::now()),
        conversation: Some(id),
        epoch: 2,
        request: 4,
        ..Default::default()
    };
    assert_eq!(state.sync(2, 4, editor(id, 1)), Some(false));
    state
}
#[test]
fn editor_ack_rejects_old_focus_revisions_changed_caret_and_replaced_mounts() {
    let id = Uuid::new_v4();
    let mut state = ready(id);
    assert_eq!(state.sync(1, 4, editor(id, 2)), None);
    assert_eq!(state.sync(2, 3, editor(id, 2)), None);
    assert_eq!(state.sync(2, 4, editor(Uuid::new_v4(), 2)), None);
    let mut changed = editor(id, 1);
    changed.selection_end += 1;
    assert_eq!(state.sync(2, 4, changed), None);
    let mut changed = editor(id, 2);
    changed.mount_id = "new".into();
    assert_eq!(state.sync(2, 4, changed), None);
    assert_eq!(state.sync(2, 4, editor(id, 2)), Some(false));
    assert_eq!(state.sync(2, 4, editor(id, 1)), None);
}
#[test]
fn autostart_requires_editable_ack_and_is_one_shot_and_bounded() {
    let id = Uuid::new_v4();
    let mut state = ready(id);
    state.autostart = Some(Instant::now() + Duration::from_secs(3));
    let mut blurred = editor(id, 2);
    blurred.editable = false;
    assert_eq!(state.sync(2, 4, blurred), Some(false));
    assert_eq!(state.sync(2, 4, editor(id, 3)), Some(true));
    assert_eq!(state.sync(2, 4, editor(id, 3)), Some(false));
    state.autostart = Some(Instant::now() - Duration::from_secs(1));
    assert_eq!(state.sync(2, 4, editor(id, 4)), Some(false));
    assert!(state.autostart.is_none());
}
pub(super) fn desktop_with_engine(
    engine: Option<Arc<dyn openless_core::ports::DictationEngine>>,
) -> (tempfile::TempDir, tokio::runtime::Runtime, Arc<Desktop>) {
    let directory = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut dependencies = openless_core::BackendDependencies::unsupported();
    if let Some(engine) = engine {
        dependencies.dictation_engine = engine;
    }
    let backend = Arc::new(
        OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: directory.path().to_owned(),
                ..Default::default()
            },
            dependencies,
        )
        .unwrap(),
    );
    runtime.block_on(backend.start()).unwrap();
    let desktop = Desktop::new(backend, runtime.handle().clone());
    *desktop.state.lock().unwrap() = ready(Uuid::new_v4());
    (directory, runtime, desktop)
}
fn desktop() -> (tempfile::TempDir, tokio::runtime::Runtime, Arc<Desktop>) {
    desktop_with_engine(None)
}
fn recording(desktop: &Desktop, press: Option<u64>) -> SessionId {
    let id = SessionId::new();
    let reservation = Arc::new(desktop.backend.reserve_ask_voice(id).unwrap());
    let mut state = desktop.state.lock().unwrap();
    let target = state.editor.clone().unwrap();
    state.recent.push_back(id);
    state.recording = Some(Recording {
        reservation,
        capture: None,
        finishing: false,
        finish_started: false,
        target,
        press,
        started: Instant::now(),
        last_meter: 0,
    });
    id
}
#[test]
fn transcription_delivery_is_acknowledged_once_and_never_submits_chat() {
    let (_directory, _runtime, desktop) = desktop();
    let mut events = desktop.subscribe();
    let id = recording(&desktop, None);
    // A stop during asynchronous capture startup is retained, not lost.
    desktop.stop();
    assert!(
        desktop
            .state
            .lock()
            .unwrap()
            .recording
            .as_ref()
            .unwrap()
            .finishing
    );
    desktop.finished(id, Ok("voice draft".into()));
    assert_eq!(
        desktop
            .state
            .lock()
            .unwrap()
            .delivery
            .as_ref()
            .unwrap()
            .text,
        "voice draft"
    );
    assert!(!desktop.acknowledge(SessionId::new()));
    assert!(desktop.acknowledge(id));
    assert!(!desktop.acknowledge(id));
    assert!(desktop.backend.snapshot().dictation.session_id.is_none());
    let mut transcribed = false;
    while let Ok((name, value)) = events.try_recv() {
        if name == "ask:voice"
            && serde_json::from_str::<Value>(&value).unwrap()["type"] == "transcribed"
        {
            transcribed = true;
        }
    }
    assert!(transcribed);
}
#[test]
fn explicit_voice_retry_revokes_an_unacknowledged_network_delivery() {
    let (_directory, _runtime, desktop) = desktop();
    let id = recording(&desktop, None);
    desktop.finished(id, Ok("unacknowledged text".into()));
    assert!(desktop.state.lock().unwrap().delivery.is_some());
    assert!(desktop.route_edge(
        DictationHotkeyEdge::Pressed {
            press_id: 37,
            at: Instant::now()
        },
        HotkeyMode::Toggle
    ));
    assert!(!desktop.acknowledge(id));
    assert!(desktop.state.lock().unwrap().delivery.is_none());
    desktop.cancel();
}

#[test]
fn changed_editor_cancels_owner_and_late_results_cannot_cross_conversations() {
    let (_directory, _runtime, desktop) = desktop();
    let id = recording(&desktop, None);
    let (epoch, request, conversation) = {
        let s = desktop.state.lock().unwrap();
        (s.epoch, s.request, s.conversation.unwrap())
    };
    assert!(desktop.sync_editor(epoch, request, editor(conversation, 2)));
    assert!(desktop.state.lock().unwrap().recording.is_none());
    desktop.finished(id, Ok("late transcript".into()));
    assert!(desktop.state.lock().unwrap().delivery.is_none());
    // Cancellation returned the shared Core voice ownership; dictation/another
    // Ask recording is no longer blocked by a leaked reservation.
    assert!(desktop.backend.reserve_ask_voice(SessionId::new()).is_ok());
    let id = recording(&desktop, None);
    desktop.session(Some(Uuid::new_v4()));
    desktop.finished(id, Ok("wrong conversation".into()));
    assert!(!desktop.acknowledge(id));
}
#[test]
fn sequenced_native_focus_and_heartbeat_expiry_revoke_pending_results() {
    let (_directory, _runtime, desktop) = desktop();
    assert!(desktop.native_focus(10, true));
    assert!(desktop.native_focus(12, false));
    assert!(!desktop.native_focus(11, true));
    assert!(!desktop.is_focused());
    assert!(desktop.native_focus(13, true));
    {
        let mut state = desktop.state.lock().unwrap();
        state.heartbeat = Some(Instant::now() - FOCUS_LEASE);
    }
    desktop.revalidate();
    assert!(!desktop.is_focused());
    assert!(desktop.state.lock().unwrap().editor.is_none());
}
#[test]
fn routed_release_cannot_fall_through_after_focus_loss_or_cancel_another_session() {
    let (_directory, _runtime, desktop) = desktop();
    let id = recording(&desktop, Some(7));
    desktop.state.lock().unwrap().routed.insert(7);
    desktop.native_focus(1, false);
    let release = DictationHotkeyEdge::Released {
        press_id: 7,
        at: Instant::now(),
    };
    assert!(desktop.route_edge(release, HotkeyMode::Hold));
    assert!(!desktop.route_edge(release, HotkeyMode::Hold));
    assert!(desktop.capsule_action(Some(&id.to_string()), true));
    assert!(!desktop.capsule_action(Some(&SessionId::new().to_string()), true));
    assert!(desktop.state.lock().unwrap().recording.is_none());
}
#[test]
fn matching_physical_hold_stops_only_its_own_capture_and_combined_cancels() {
    let (_directory, _runtime, desktop) = desktop();
    let _id = recording(&desktop, Some(9));
    desktop.state.lock().unwrap().routed.insert(9);
    assert!(desktop.route_edge(
        DictationHotkeyEdge::Released {
            press_id: 9,
            at: Instant::now()
        },
        HotkeyMode::Hold
    ));
    assert!(
        desktop
            .state
            .lock()
            .unwrap()
            .recording
            .as_ref()
            .unwrap()
            .finishing
    );
    desktop.state.lock().unwrap().routed.insert(9);
    assert!(desktop.route_edge(
        DictationHotkeyEdge::Combined {
            press_id: 9,
            at: Instant::now()
        },
        HotkeyMode::Hold
    ));
    assert!(desktop.state.lock().unwrap().recording.is_none());
}
