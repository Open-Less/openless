use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use openless_core::preference_patch::update_fields;
use openless_core::testing::{
    FixtureTextInserter, FixtureTextPolisher, FixtureTranscriptionEngine, RecordingHostActions,
};
use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendConfig, BackendDependencies,
    BackendError, BackendEventKind, DictationContext, InMemoryCredentialStore, InsertOutcome,
    NoopSettingsRuntime, OpenLessBackend, PipelineDictationEngine, RecordingEvent,
    RecordingProgressSink, SessionId, SettingsUpdateOptions, SmartMicFallbackReason, SmartMicMode,
    SmartMicStatus,
};
use serde_json::{json, Value};

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        Self(std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4())))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct RecordingSmartMicProbe {
    seen_contexts: Mutex<Vec<Arc<DictationContext>>>,
    emit_smart_status: Option<SmartMicStatus>,
}

struct NoopActiveRecording;

impl ActiveRecording for NoopActiveRecording {
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

impl AudioRecorder for RecordingSmartMicProbe {
    fn start(
        &self,
        _session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        self.seen_contexts
            .lock()
            .unwrap()
            .push(Arc::clone(&context));
        let status = self.emit_smart_status.clone();
        let enabled = context.recording.smart_microphone.enabled;
        Box::pin(async move {
            if enabled {
                if let Some(status) = status {
                    progress.publish(RecordingEvent::SmartMic(status))?;
                }
            }
            let pcm = openless_core::pcm_f32_to_i16_le(&vec![0.12_f32; 4_000]);
            consumer.consume_pcm_chunk(&pcm);
            progress.publish_level(250, 0.25)?;
            Ok(Box::new(NoopActiveRecording) as Box<dyn ActiveRecording>)
        })
    }
}

fn build_backend(dir: &TempDir, probe: Arc<RecordingSmartMicProbe>, text: &str) -> OpenLessBackend {
    openless_adapters_storage::filesystem::install();
    let engine = Arc::new(PipelineDictationEngine::new(
        probe as Arc<dyn AudioRecorder>,
        Arc::new(FixtureTranscriptionEngine::successful(text, 400)),
        Arc::new(FixtureTextPolisher::successful(text)),
    ));
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    deps.host_actions = Arc::new(RecordingHostActions::default());
    deps.text_inserter = Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
    deps.dictation_engine = engine;
    OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.0.clone(),
            ..BackendConfig::default()
        },
        deps,
    )
    .unwrap()
}

#[tokio::test]
async fn smart_microphone_off_by_default_preserves_single_mic_flow_and_emits_no_smart_events() {
    let dir = TempDir::new("openless-smart-mic-off");
    let probe = Arc::new(RecordingSmartMicProbe {
        seen_contexts: Mutex::new(Vec::new()),
        emit_smart_status: Some(SmartMicStatus {
            mode: SmartMicMode::MultiMic,
            active_device: Some("Living Room".into()),
            healthy_count: 2,
            total_count: 2,
            fallback_reason: None,
        }),
    });
    let backend = build_backend(&dir, Arc::clone(&probe), "hello world");
    backend.start().await.unwrap();

    // Default preferences must keep Smart Microphone OFF.
    let prefs = backend.get_preferences();
    assert!(!prefs.smart_microphone_enabled);
    assert!(prefs.smart_microphone_excluded_devices.is_empty());

    let mut sub = backend.subscribe();
    let _session_id = backend.start_dictation().await.unwrap();
    let result = backend.stop_dictation().await.unwrap();
    assert_eq!(result.raw_text, "hello world");

    let contexts = probe.seen_contexts.lock().unwrap();
    assert_eq!(contexts.len(), 1);
    assert!(!contexts[0].recording.smart_microphone.enabled);
    assert!(backend.latest_smart_mic_status().is_none());

    // Confirm no SmartMicStatusChanged event leaked while feature is off.
    let mut saw_smart = false;
    while let Ok(event) = sub.try_recv() {
        if matches!(event.kind, BackendEventKind::SmartMicStatusChanged(_)) {
            saw_smart = true;
        }
    }
    assert!(!saw_smart, "off-mode must never emit SmartMicStatusChanged");
}

#[tokio::test]
async fn smart_microphone_enabled_via_ui_patch_freezes_config_and_publishes_status_and_fallback() {
    let dir = TempDir::new("openless-smart-mic-on");
    let expected_status = SmartMicStatus {
        mode: SmartMicMode::SingleDeviceFallback,
        active_device: Some("Bedroom USB".into()),
        healthy_count: 1,
        total_count: 2,
        fallback_reason: Some(SmartMicFallbackReason::DeviceDisconnected),
    };
    let probe = Arc::new(RecordingSmartMicProbe {
        seen_contexts: Mutex::new(Vec::new()),
        emit_smart_status: Some(expected_status.clone()),
    });
    let backend = build_backend(&dir, Arc::clone(&probe), "switched cleanly");
    backend.start().await.unwrap();

    // Apply the exact JSON Pointer paths used by the GPUI Experimental settings UI!
    let mut edits = BTreeMap::<String, Value>::new();
    edits.insert("/smartMicrophoneEnabled".into(), json!(true));
    edits.insert(
        "/smartMicrophoneExcludedDevices".into(),
        json!(["BlackHole 2ch"]),
    );
    update_fields(
        &edits,
        || {
            let (prefs, rev) = backend.settings_snapshot();
            (rev, prefs)
        },
        |next, revision| {
            backend.update_settings(
                next,
                SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(revision),
                &NoopSettingsRuntime,
            )
        },
        &openless_core::PlatformProfile::portable(),
    )
    .unwrap();

    let saved = backend.get_preferences();
    assert!(saved.smart_microphone_enabled);
    assert_eq!(
        saved.smart_microphone_excluded_devices,
        vec!["BlackHole 2ch"]
    );

    let mut sub = backend.subscribe();
    let session_id = backend.start_dictation().await.unwrap();
    let result = backend.stop_dictation().await.unwrap();
    assert_eq!(result.raw_text, "switched cleanly");

    let contexts = probe.seen_contexts.lock().unwrap();
    assert_eq!(contexts.len(), 1);
    assert!(contexts[0].recording.smart_microphone.enabled);
    assert_eq!(
        contexts[0].recording.smart_microphone.excluded_devices,
        vec!["BlackHole 2ch"]
    );

    let (latest_session, latest_status) = backend
        .latest_smart_mic_status()
        .expect("latest SmartMicStatus should be cached on EventBus");
    assert_eq!(latest_session, Some(session_id));
    assert_eq!(latest_status, expected_status);

    let mut observed = Vec::new();
    while let Ok(event) = sub.try_recv() {
        if let BackendEventKind::SmartMicStatusChanged(status) = event.kind {
            observed.push((event.session_id, status));
        }
    }
    assert_eq!(observed, vec![(Some(session_id), expected_status)]);
}

#[test]
fn legacy_preferences_and_context_default_to_single_input() {
    let defaults = openless_core::UserPreferences::default();
    assert!(!defaults.smart_microphone_enabled);
    assert!(defaults.smart_microphone_excluded_devices.is_empty());

    // Legacy JSON without Smart Mic fields decodes to off.
    let legacy: openless_core::UserPreferences = serde_json::from_str("{}").unwrap();
    assert!(!legacy.smart_microphone_enabled);
    assert!(legacy.smart_microphone_excluded_devices.is_empty());

    // DictationContext freezes smart_microphone off by default and snapshots when on.
    let default_ctx = openless_core::DictationContext::default();
    assert!(!default_ctx.recording.smart_microphone.enabled);
    assert!(default_ctx
        .recording
        .smart_microphone
        .excluded_devices
        .is_empty());
}
