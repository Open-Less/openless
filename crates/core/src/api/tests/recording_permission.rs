use super::*;
use crate::{
    HotkeyStatus, MicrophoneDevice, PermissionSnapshot, PermissionState, PlatformApi,
    PlatformCapabilities,
};
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

struct RecordingPermission {
    calls: AtomicUsize,
    answer: Mutex<PermissionState>,
    asked: Notify,
    reply: Arc<Notify>,
}

impl RecordingPermission {
    fn new(answer: PermissionState) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            answer: Mutex::new(answer),
            asked: Notify::new(),
            reply: Arc::new(Notify::new()),
        })
    }
}

impl PlatformApi for RecordingPermission {
    fn microphone_access_for_recording(
        &self,
    ) -> BoxFuture<'static, Result<Option<PermissionState>, BackendError>> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        self.asked.notify_one();
        let reply = self.reply.clone();
        let answer = *self.answer.lock().unwrap();
        boxed(async move {
            reply.notified().await;
            Ok(Some(answer))
        })
    }

    fn capabilities(&self) -> BoxFuture<'static, Result<PlatformCapabilities, BackendError>> {
        panic!("capture should not enumerate capabilities")
    }
    fn microphone_devices(
        &self,
    ) -> BoxFuture<'static, Result<Vec<MicrophoneDevice>, BackendError>> {
        panic!("permission admission must not scan devices")
    }
    fn permission_snapshot(&self) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
        panic!("recording does not need an accessibility snapshot")
    }
    fn request_permission(
        &self,
        _: crate::permissions::PermissionTarget,
    ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
        panic!("a recording key must not prompt via Settings or request accessibility")
    }
    fn hotkey_status(&self) -> BoxFuture<'static, Result<HotkeyStatus, BackendError>> {
        panic!("capture should not reconfigure hotkeys")
    }
}

#[tokio::test]
async fn first_hotkey_waits_for_permission_then_starts_once_without_stealing_focus() {
    let (mut test, host) = backend();
    let permission = RecordingPermission::new(PermissionState::Granted);
    test.backend.deps.services.platform = permission.clone();
    let core = Arc::new(test.backend);
    let mut preferences = core.get_preferences();
    preferences.hotkey.mode = crate::HotkeyMode::Hold;
    preferences.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "F11".into(),
        modifiers: vec!["ctrl".into()],
    };
    core.set_preferences(preferences).unwrap();
    core.start().await.unwrap();
    assert_eq!(permission.calls.load(Ordering::Acquire), 0);
    let task = tokio::spawn(core.submit_dictation_hotkey_edge(
        DictationHotkeyEdge::Pressed {
            press_id: 301,
            at: Instant::now(),
        },
        Default::default(),
    ));
    tokio::time::timeout(Duration::from_secs(2), permission.asked.notified())
        .await
        .unwrap();
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Starting);
    assert!(!core.snapshot().dictation.recording_ready);
    assert!(core.hotkey_dispatch_gate.try_lock().is_ok());
    permission.reply.notify_one();
    let CliDispatchOutcome::DictationStarted(id) = task.await.unwrap().unwrap() else {
        panic!("permission grant must resume the original press")
    };
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Recording);
    assert_eq!(permission.calls.load(Ordering::Acquire), 1);
    assert!(!host.0.lock().unwrap().iter().any(|action| matches!(
        action,
        HostAction::FocusMain | HostAction::OpenSystemSettings(_)
    )));
    core.cancel_dictation(Some(id)).await.unwrap();
}

#[tokio::test]
async fn denied_restricted_or_timed_out_ui_start_guides_then_releases_for_retry() {
    for answer in [
        PermissionState::Denied,
        PermissionState::Restricted,
        PermissionState::Unknown,
    ] {
        let (mut core, host) = backend();
        let permission = RecordingPermission::new(answer);
        core.backend.deps.services.platform = permission.clone();
        core.start().await.unwrap();
        permission.reply.notify_one();
        let error = core.start_dictation().await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::PermissionDenied);
        assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
        assert!(core.voice_sessions.microphone_available());
        assert_eq!(
            host.0
                .lock()
                .unwrap()
                .iter()
                .filter(|action| {
                    **action == HostAction::OpenSystemSettings("microphone".into())
                })
                .count(),
            1
        );
        assert!(host
            .0
            .lock()
            .unwrap()
            .contains(&HostAction::HideDictationFeedback));
        assert!(core.list_history().unwrap().is_empty());
        *permission.answer.lock().unwrap() = PermissionState::Granted;
        permission.reply.notify_one();
        let id = core.start_dictation().await.unwrap();
        assert_eq!(permission.calls.load(Ordering::Acquire), 2);
        core.cancel_dictation(Some(id)).await.unwrap();
    }
}

#[tokio::test]
async fn cancelled_prompt_cannot_open_a_late_recording_and_external_pcm_never_prompts() {
    let (mut test, host) = backend();
    let permission = RecordingPermission::new(PermissionState::Granted);
    test.backend.deps.services.platform = permission.clone();
    let core = Arc::new(test.backend);
    core.start().await.unwrap();
    let starting = {
        let core = core.clone();
        tokio::spawn(async move { core.start_dictation().await })
    };
    tokio::time::timeout(Duration::from_secs(2), permission.asked.notified())
        .await
        .unwrap();
    core.cancel_dictation(None).await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), starting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
    permission.reply.notify_one();
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
    let id = core.start_external_dictation().await.unwrap();
    assert_eq!(permission.calls.load(Ordering::Acquire), 1);
    assert!(!host
        .0
        .lock()
        .unwrap()
        .contains(&HostAction::OpenSystemSettings("microphone".into())));
    core.cancel_dictation(Some(id)).await.unwrap();
}

#[tokio::test]
async fn releasing_hold_during_the_os_sheet_cannot_start_a_late_recording() {
    let (mut test, _) = backend();
    let permission = RecordingPermission::new(PermissionState::Granted);
    test.backend.deps.services.platform = permission.clone();
    let core = Arc::new(test.backend);
    let mut preferences = core.get_preferences();
    preferences.hotkey.mode = crate::HotkeyMode::Hold;
    preferences.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "F11".into(),
        modifiers: vec!["ctrl".into()],
    };
    core.set_preferences(preferences).unwrap();
    core.start().await.unwrap();
    let task = tokio::spawn(core.submit_dictation_hotkey_edge(
        DictationHotkeyEdge::Pressed {
            press_id: 302,
            at: Instant::now(),
        },
        Default::default(),
    ));
    tokio::time::timeout(Duration::from_secs(2), permission.asked.notified())
        .await
        .unwrap();
    let release = core.submit_dictation_hotkey_edge(
        DictationHotkeyEdge::Released {
            press_id: 302,
            at: Instant::now(),
        },
        Default::default(),
    );
    let stopped = tokio::time::timeout(Duration::from_secs(2), release)
        .await
        .unwrap();
    assert_eq!(stopped.unwrap_err().code, BackendErrorCode::Cancelled);
    permission.reply.notify_one();
    assert_eq!(
        task.await.unwrap().unwrap_err().code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
    assert!(core.voice_sessions.microphone_available());
    assert!(core.list_history().unwrap().is_empty());
}

#[tokio::test]
async fn modifier_release_arms_once_and_device_denial_does_not_retry_the_microphone() {
    struct DeniedAtOpen(AtomicUsize);
    impl DictationEngine for DeniedAtOpen {
        fn arm_audio_capture(
            &self,
            request: CaptureStartRequest,
        ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
            assert_eq!(request.press_id, 41);
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "device access revoked",
            ))
        }
        fn start(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
            _: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            panic!("permission denied must not fall through to another device open")
        }
        fn finish(
            &self,
            _: SessionId,
            _: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            panic!("a denied recording cannot be finalized")
        }
        fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.cancel(id)
        }
    }
    let (mut test, host) = backend();
    let device = Arc::new(DeniedAtOpen(AtomicUsize::new(0)));
    test.backend.deps.dictation_engine = device.clone();
    let core = Arc::new(test.backend);
    let mut prefs = core.get_preferences();
    prefs.hotkey.mode = crate::HotkeyMode::Toggle;
    prefs.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "ModifierChord".into(),
        modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
    };
    prefs.low_latency_dictation_enabled = true;
    prefs.audio_cue_on_record = false;
    prefs.mute_during_recording = false;
    core.set_preferences(prefs).unwrap();
    core.start().await.unwrap();
    let at = Instant::now();
    let press = DictationHotkeyEdge::Pressed { press_id: 41, at };
    let release = DictationHotkeyEdge::Released { press_id: 41, at };
    assert_eq!(
        core.dispatch_dictation_hotkey_edge(press).await.unwrap(),
        CliDispatchOutcome::Noop
    );
    assert_eq!(device.0.load(Ordering::SeqCst), 0);
    let error = core
        .dispatch_dictation_hotkey_edge(release)
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::PermissionDenied);
    assert_eq!(device.0.load(Ordering::SeqCst), 1);
    assert!(host
        .0
        .lock()
        .unwrap()
        .contains(&HostAction::OpenSystemSettings("microphone".into())));
    assert_eq!(core.snapshot().dictation.phase, DictationPhase::Idle);
}

#[tokio::test]
async fn prompt_decision_and_event_use_the_same_snapshot_without_reprobing() {
    use crate::permissions::{AfterPrompt, PermissionTarget};
    use crate::{BackendEventKind, DesktopPlatform};
    struct PromptOnly;
    impl PlatformApi for PromptOnly {
        fn capabilities(&self) -> BoxFuture<'static, Result<PlatformCapabilities, BackendError>> {
            panic!("a permission action does not need new capabilities")
        }
        fn microphone_devices(
            &self,
        ) -> BoxFuture<'static, Result<Vec<MicrophoneDevice>, BackendError>> {
            panic!("no device scan")
        }
        fn hotkey_status(&self) -> BoxFuture<'static, Result<HotkeyStatus, BackendError>> {
            panic!("no shortcut scan")
        }
        fn permission_snapshot(
            &self,
        ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
            panic!("the native prompt already returned a decision")
        }
        fn request_permission(
            &self,
            target: PermissionTarget,
        ) -> BoxFuture<'static, Result<PermissionSnapshot, BackendError>> {
            boxed(async move {
                assert_eq!(target, PermissionTarget::Microphone);
                Ok(PermissionSnapshot {
                    microphone: PermissionState::Restricted,
                    accessibility: PermissionState::Granted,
                })
            })
        }
    }
    let (mut test, _) = backend();
    test.backend.deps.services.platform = Arc::new(PromptOnly);
    let mut events = test.backend.subscribe();
    let action = test
        .backend
        .request_desktop_permission(DesktopPlatform::MacOs, PermissionTarget::Microphone)
        .await
        .unwrap();
    assert_eq!(action, AfterPrompt::OpenSettings);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PermissionChanged(PermissionSnapshot {
            microphone: PermissionState::Restricted,
            accessibility: PermissionState::Granted,
        })
    ));
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
}
