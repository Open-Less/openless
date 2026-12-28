use super::*;
use crate::api::tests::*;

#[tokio::test]
async fn less_computer_recording_progress_routes_silence_and_faults_inside_core() {
    let data_dir = TestDataDir::new("less-computer-recording-policy");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;
    backend.set_preferences(preferences).unwrap();
    let control = Arc::new(FakeRecordingControl::default());

    let stop_session = SessionId::new();
    backend
        .services()
        .less_computer
        .begin_capture(stop_session)
        .unwrap();
    let started_at = std::time::Instant::now();
    let progress = LessComputerRecordingProgress {
        session_id: stop_session,
        feedback: Arc::new(LessVoiceFeedback::new(
            backend.event_publisher(),
            stop_session,
            crate::events::LessComputerVoiceMode::Submit,
            crate::events::LessComputerVoicePhase::Recording,
        )),
        less_computer: Arc::clone(&backend.services().less_computer),
        control: Arc::clone(&control) as Arc<dyn crate::ports::RecordingControlSink>,
        task_spawner: Arc::new(TokioTaskSpawner),
        started_at,
        silence: Mutex::new(Some(crate::silence_auto_stop::SilenceAutoStop::new(
            std::time::Duration::from_secs(1),
            started_at,
        ))),
    };
    use crate::ports::RecordingProgressSink;
    progress
        .publish(crate::ports::RecordingEvent::LimitReached)
        .unwrap();
    tokio::task::yield_now().await;
    assert_eq!(
        *control.requests.lock().unwrap(),
        vec![(stop_session, crate::events::RecordingControlAction::Stop)]
    );
    control.requests.lock().unwrap().clear();
    progress.publish_level(10, 0.1).unwrap();
    progress.publish_level(20, 0.1).unwrap();
    progress.publish_level(30, 0.1).unwrap();
    progress.publish_level(1_100, 0.0).unwrap();
    tokio::task::yield_now().await;
    assert_eq!(
        *control.requests.lock().unwrap(),
        vec![(stop_session, crate::events::RecordingControlAction::Stop)]
    );
    backend
        .services()
        .less_computer
        .abort_capture(stop_session)
        .unwrap();

    let fault_session = SessionId::new();
    backend
        .services()
        .less_computer
        .begin_capture(fault_session)
        .unwrap();
    let fault_progress = LessComputerRecordingProgress {
        session_id: fault_session,
        feedback: Arc::new(LessVoiceFeedback::new(
            backend.event_publisher(),
            fault_session,
            crate::events::LessComputerVoiceMode::Submit,
            crate::events::LessComputerVoicePhase::Recording,
        )),
        less_computer: Arc::clone(&backend.services().less_computer),
        control: Arc::clone(&control) as Arc<dyn crate::ports::RecordingControlSink>,
        task_spawner: Arc::new(TokioTaskSpawner),
        started_at: std::time::Instant::now(),
        silence: Mutex::new(None),
    };
    fault_progress
        .publish(crate::ports::RecordingEvent::Fatal(BackendError::new(
            BackendErrorCode::Platform,
            "microphone disconnected",
        )))
        .unwrap();
    fault_progress
        .publish(crate::ports::RecordingEvent::Fatal(BackendError::new(
            BackendErrorCode::Platform,
            "duplicate native fault",
        )))
        .unwrap();
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;

    assert_eq!(backend.services().less_computer.active_session(), None);
    assert_eq!(
        *control.requests.lock().unwrap(),
        vec![
            (stop_session, crate::events::RecordingControlAction::Stop),
            (fault_session, crate::events::RecordingControlAction::Cancel),
        ]
    );
}
