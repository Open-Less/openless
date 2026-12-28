use super::*;

struct StartGate {
    entered: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    release: Arc<tokio::sync::Notify>,
}

impl StartGate {
    fn pair() -> (Arc<Self>, tokio::sync::oneshot::Receiver<()>, Arc<tokio::sync::Notify>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let release = Arc::new(tokio::sync::Notify::new());
        let gate = Arc::new(Self {
            entered: Mutex::new(Some(tx)),
            release: Arc::clone(&release),
        });
        (gate, rx, release)
    }

    async fn pause(&self) {
        let notified = self.release.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if let Some(tx) = self.entered.lock().take() {
            let _ = tx.send(());
        }
        notified.await;
    }
}

struct GatedOmniCredentialStore {
    inner: Arc<InMemoryCredentialStore>,
    gate: Mutex<Option<Arc<StartGate>>>,
    api_key_reads: std::sync::atomic::AtomicUsize,
}

impl GatedOmniCredentialStore {
    fn new(inner: Arc<InMemoryCredentialStore>) -> Self {
        Self {
            inner,
            gate: Mutex::new(None),
            api_key_reads: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn arm_gate(&self, gate: Arc<StartGate>) {
        *self.gate.lock() = Some(gate);
    }
}

impl CredentialStore for GatedOmniCredentialStore {
    fn status(
        &self,
        preferences: crate::UserPreferences,
    ) -> BoxFuture<'static, Result<crate::CredentialsStatus, BackendError>> {
        self.inner.status(preferences)
    }

    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let gate = if key.namespace == CredentialNamespace::Omni
            && key.account == OMNI_API_KEY_ACCOUNT
        {
            self.api_key_reads.fetch_add(1, Ordering::AcqRel);
            self.gate.lock().take()
        } else {
            None
        };
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.pause().await;
            }
            inner.read(key).await
        })
    }

    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.inner.write(key, value)
    }

    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        self.inner.remove(key)
    }
}

struct CountingRecording {
    stops: Arc<std::sync::atomic::AtomicUsize>,
}

impl ActiveRecording for CountingRecording {
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        self.stops.fetch_add(1, Ordering::AcqRel);
        Box::pin(async { Ok(()) })
    }
}

enum RecorderStartBehavior {
    Succeed,
    FailOnce,
    GateThenRespectCancel(Arc<StartGate>),
    GateThenIgnoreCancel(Arc<StartGate>),
}

struct ControlledAudioRecorder {
    behavior: Mutex<RecorderStartBehavior>,
    start_calls: std::sync::atomic::AtomicUsize,
    active_stops: Arc<std::sync::atomic::AtomicUsize>,
    startup_cancelled_on_entry: Mutex<Vec<bool>>,
    startup_cancelled_after_gate: Arc<Mutex<Vec<bool>>>,
}

impl Default for ControlledAudioRecorder {
    fn default() -> Self {
        Self {
            behavior: Mutex::new(RecorderStartBehavior::Succeed),
            start_calls: std::sync::atomic::AtomicUsize::new(0),
            active_stops: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            startup_cancelled_on_entry: Mutex::new(Vec::new()),
            startup_cancelled_after_gate: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl ControlledAudioRecorder {
    fn set_behavior(&self, behavior: RecorderStartBehavior) {
        *self.behavior.lock() = behavior;
    }
}

impl AudioRecorder for ControlledAudioRecorder {
    fn start(
        &self,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        self.start_calls.fetch_add(1, Ordering::AcqRel);
        let on_entry = progress.startup_cancelled();
        self.startup_cancelled_on_entry.lock().push(on_entry);
        let behavior = std::mem::replace(
            &mut *self.behavior.lock(),
            RecorderStartBehavior::Succeed,
        );
        let stops = Arc::clone(&self.active_stops);
        let after_gate = Arc::clone(&self.startup_cancelled_after_gate);
        Box::pin(async move {
            match behavior {
                RecorderStartBehavior::Succeed => Ok(Box::new(CountingRecording { stops })
                    as Box<dyn ActiveRecording>),
                RecorderStartBehavior::FailOnce => Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "synthetic microphone open failed",
                )),
                RecorderStartBehavior::GateThenRespectCancel(gate) => {
                    gate.pause().await;
                    let cancelled = progress.startup_cancelled();
                    after_gate.lock().push(cancelled);
                    if cancelled {
                        return Err(BackendError::capture_start(
                            openless_domain::recording::CaptureStartError::Cancelled,
                        ));
                    }
                    Ok(Box::new(CountingRecording { stops }) as Box<dyn ActiveRecording>)
                }
                RecorderStartBehavior::GateThenIgnoreCancel(gate) => {
                    gate.pause().await;
                    after_gate.lock().push(progress.startup_cancelled());
                    Ok(Box::new(CountingRecording { stops }) as Box<dyn ActiveRecording>)
                }
            }
        })
    }
}

struct ControlledPendingCapture {
    gate: Option<Arc<StartGate>>,
    commits: Arc<std::sync::atomic::AtomicUsize>,
    discards: Arc<std::sync::atomic::AtomicUsize>,
    stops: Arc<std::sync::atomic::AtomicUsize>,
    startup_cancelled_at_commit: Arc<Mutex<Vec<bool>>>,
    discarded_signal: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl ControlledPendingCapture {
    fn new(
        gate: Option<Arc<StartGate>>,
        commits: Arc<std::sync::atomic::AtomicUsize>,
        discards: Arc<std::sync::atomic::AtomicUsize>,
        stops: Arc<std::sync::atomic::AtomicUsize>,
        startup_cancelled_at_commit: Arc<Mutex<Vec<bool>>>,
        discarded_signal: Option<tokio::sync::oneshot::Sender<()>>,
    ) -> Box<Self> {
        Box::new(Self {
            gate,
            commits,
            discards,
            stops,
            startup_cancelled_at_commit,
            discarded_signal: Mutex::new(discarded_signal),
        })
    }
}

impl PendingAudioCapture for ControlledPendingCapture {
    fn commit(
        self: Box<Self>,
        _session_id: SessionId,
        _context: Arc<DictationContext>,
        _consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        self.commits.fetch_add(1, Ordering::AcqRel);
        Box::pin(async move {
            if let Some(gate) = self.gate {
                gate.pause().await;
            }
            let cancelled = progress.startup_cancelled();
            self.startup_cancelled_at_commit.lock().push(cancelled);
            if cancelled {
                return Err(BackendError::capture_start(
                    openless_domain::recording::CaptureStartError::Cancelled,
                ));
            }
            Ok(Box::new(CountingRecording { stops: self.stops }) as Box<dyn ActiveRecording>)
        })
    }

    fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        self.discards.fetch_add(1, Ordering::AcqRel);
        let signal = self.discarded_signal.lock().take();
        Box::pin(async move {
            if let Some(tx) = signal {
                let _ = tx.send(());
            }
            Ok(())
        })
    }
}

fn omni_mic_context() -> Arc<DictationContext> {
    let mut omni = ProviderInvocation::new("openai", "openai");
    omni.model = Some("gpt-4o-audio-preview".to_string());
    Arc::new(DictationContext {
        audio_source: DictationAudioSource::Microphone,
        pipeline_mode: crate::shared_types::PipelineMode::Multimodal,
        omni,
        ..DictationContext::default()
    })
}

#[tokio::test]
async fn omni_start_cancels_during_provider_init_without_starting_recorder_or_harming_other_sessions()
{
    let inner_store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        inner_store.as_ref(),
        CredentialNamespace::Omni,
        "openai",
        OMNI_API_KEY_ACCOUNT,
        "omni-secret",
    )
    .await;
    let gated_store = Arc::new(GatedOmniCredentialStore::new(inner_store));
    let recorder = Arc::new(ControlledAudioRecorder::default());
    let engine = SharedOmniDictationEngine::new(
        gated_store.clone() as Arc<dyn CredentialStore>,
        recorder.clone() as Arc<dyn AudioRecorder>,
    );
    let context = omni_mic_context();
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);

    // Another independent session stays active while the target session is cancelled.
    let other_id = SessionId::new();
    engine
        .start(other_id, Arc::clone(&context), Arc::clone(&progress))
        .await
        .unwrap();
    assert_eq!(recorder.start_calls.load(Ordering::Acquire), 1);

    let (gate, entered, release) = StartGate::pair();
    gated_store.arm_gate(gate);
    let session_id = SessionId::new();
    let mut first_start = engine.start(session_id, Arc::clone(&context), Arc::clone(&progress));
    tokio::select! {
        result = &mut first_start => panic!("start must wait on provider init gate: {result:?}"),
        res = entered => res.unwrap(),
    }

    // Duplicate start during provider init is Busy and does not disturb the starting session.
    let busy = engine
        .start(session_id, Arc::clone(&context), Arc::clone(&progress))
        .await
        .expect_err("duplicate start during provider init must be Busy");
    assert_eq!(busy.code, BackendErrorCode::Busy);
    assert_eq!(
        engine
            .update_context(session_id, Arc::clone(&context))
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        engine
            .finish(session_id, Arc::clone(&progress))
            .await
            .unwrap_err()
            .error
            .code,
        BackendErrorCode::InvalidState
    );

    // Cancel while provider init is blocked; then immediately reuse session_id before the
    // cancelled start resumes, verifying no dirty table and no cross-session harm.
    engine.cancel(session_id).await.unwrap();
    assert!(!engine.sessions.lock().contains_key(&session_id));

    // Reuse the same session_id while the old start future is still suspended.
    engine
        .start(session_id, Arc::clone(&context), Arc::clone(&progress))
        .await
        .unwrap();
    assert_eq!(recorder.start_calls.load(Ordering::Acquire), 2);
    let replacement = Arc::clone(engine.sessions.lock().get(&session_id).unwrap());

    // Provider init for the cancelled first attempt recovers now; it must NOT touch recorder
    // or remove/cancel the replacement or the unrelated other_id session.
    release.notify_waiters();
    let err = first_start
        .await
        .expect_err("cancelled start must fail even after provider init recovers");
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(
        recorder.start_calls.load(Ordering::Acquire),
        2,
        "cancelled first start must never call recorder.start"
    );
    assert!(Arc::ptr_eq(
        engine.sessions.lock().get(&session_id).unwrap(),
        &replacement
    ));
    assert!(!replacement.cancellation.is_cancelled());
    assert!(engine.sessions.lock().contains_key(&other_id));
    assert!(!engine
        .sessions
        .lock()
        .get(&other_id)
        .unwrap()
        .cancellation
        .is_cancelled());

    engine.cancel(session_id).await.unwrap();
    engine.cancel(other_id).await.unwrap();
    assert!(engine.sessions.lock().is_empty());
}

#[tokio::test]
async fn omni_start_cancels_after_provider_init_during_recorder_start_and_cleans_session_table()
{
    let store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Omni,
        "openai",
        OMNI_API_KEY_ACCOUNT,
        "omni-secret",
    )
    .await;
    let recorder = Arc::new(ControlledAudioRecorder::default());
    let engine = SharedOmniDictationEngine::new(
        store as Arc<dyn CredentialStore>,
        recorder.clone() as Arc<dyn AudioRecorder>,
    );
    let context = omni_mic_context();
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);

    // Cooperative recorder observes startup_cancelled() after provider init completes.
    let (gate, entered, release) = StartGate::pair();
    recorder.set_behavior(RecorderStartBehavior::GateThenRespectCancel(gate));
    let session_id = SessionId::new();
    let mut start = engine.start(session_id, Arc::clone(&context), Arc::clone(&progress));
    tokio::select! {
        result = &mut start => panic!("start must wait on recorder gate: {result:?}"),
        res = entered => res.unwrap(),
    }
    assert_eq!(*recorder.startup_cancelled_on_entry.lock(), vec![false]);

    engine.cancel(session_id).await.unwrap();
    release.notify_waiters();
    let err = start.await.expect_err("recorder cancel must fail start");
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(*recorder.startup_cancelled_after_gate.lock(), vec![true]);
    assert_eq!(recorder.active_stops.load(Ordering::Acquire), 0);
    assert!(engine.sessions.lock().is_empty());

    // Non-cooperative recorder that ignores startup_cancelled() still gets stopped immediately.
    let (gate, entered, release) = StartGate::pair();
    recorder.set_behavior(RecorderStartBehavior::GateThenIgnoreCancel(gate));
    let session_id = SessionId::new();
    let mut start = engine.start(session_id, context, progress);
    tokio::select! {
        result = &mut start => panic!("start must wait on recorder gate: {result:?}"),
        res = entered => res.unwrap(),
    }
    engine.cancel(session_id).await.unwrap();
    release.notify_waiters();
    let err = start
        .await
        .expect_err("late recording after cancel must be stopped and rejected");
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(recorder.active_stops.load(Ordering::Acquire), 1);
    assert!(engine.sessions.lock().is_empty());
}

#[tokio::test]
async fn omni_start_with_audio_capture_handles_cancel_before_and_during_commit_and_manual_early_stop()
{
    let inner_store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        inner_store.as_ref(),
        CredentialNamespace::Omni,
        "openai",
        OMNI_API_KEY_ACCOUNT,
        "omni-secret",
    )
    .await;
    let gated_store = Arc::new(GatedOmniCredentialStore::new(inner_store));
    let recorder = Arc::new(ControlledAudioRecorder::default());
    let engine = SharedOmniDictationEngine::new(
        gated_store.clone() as Arc<dyn CredentialStore>,
        recorder as Arc<dyn AudioRecorder>,
    );
    let context = omni_mic_context();
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);

    // Subcase A: cancel during provider init discards pending capture once and never commits.
    let (gate, entered, release) = StartGate::pair();
    gated_store.arm_gate(gate);
    let commits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let discards = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stops = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen_cancel = Arc::new(Mutex::new(Vec::new()));
    let capture = ControlledPendingCapture::new(
        None,
        Arc::clone(&commits),
        Arc::clone(&discards),
        Arc::clone(&stops),
        Arc::clone(&seen_cancel),
        None,
    );
    let session_id = SessionId::new();
    let mut start = engine.start_with_audio_capture(
        session_id,
        Arc::clone(&context),
        Arc::clone(&progress),
        capture,
    );
    tokio::select! {
        result = &mut start => panic!("start_with_audio_capture must pause in provider init: {result:?}"),
        res = entered => res.unwrap(),
    }

    // Duplicate start_with_audio_capture rejects as Busy and discards only its own capture.
    let dup_discards = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let dup_capture = ControlledPendingCapture::new(
        None,
        Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        Arc::clone(&dup_discards),
        Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        Arc::new(Mutex::new(Vec::new())),
        None,
    );
    let busy = engine
        .start_with_audio_capture(
            session_id,
            Arc::clone(&context),
            Arc::clone(&progress),
            dup_capture,
        )
        .await
        .expect_err("duplicate provisional capture must be Busy");
    assert_eq!(busy.code, BackendErrorCode::Busy);
    assert_eq!(dup_discards.load(Ordering::Acquire), 1);
    assert_eq!(discards.load(Ordering::Acquire), 0);

    engine.cancel(session_id).await.unwrap();
    release.notify_waiters();
    let err = start
        .await
        .expect_err("cancelled start_with_audio_capture must fail");
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(commits.load(Ordering::Acquire), 0);
    assert_eq!(discards.load(Ordering::Acquire), 1);
    assert!(engine.sessions.lock().is_empty());

    // Subcase B: cancel during capture.commit propagates startup_cancelled() and cleans table.
    let (commit_gate, commit_entered, commit_release) = StartGate::pair();
    let commits_b = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let discards_b = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stops_b = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen_cancel_b = Arc::new(Mutex::new(Vec::new()));
    let capture_b = ControlledPendingCapture::new(
        Some(commit_gate),
        Arc::clone(&commits_b),
        Arc::clone(&discards_b),
        Arc::clone(&stops_b),
        Arc::clone(&seen_cancel_b),
        None,
    );
    let session_b = SessionId::new();
    let mut start_b = engine.start_with_audio_capture(
        session_b,
        Arc::clone(&context),
        Arc::clone(&progress),
        capture_b,
    );
    tokio::select! {
        result = &mut start_b => panic!("commit must pause at gate: {result:?}"),
        res = commit_entered => res.unwrap(),
    }
    engine.cancel(session_b).await.unwrap();
    commit_release.notify_waiters();
    let err = start_b.await.expect_err("cancelled commit must fail");
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(commits_b.load(Ordering::Acquire), 1);
    assert_eq!(*seen_cancel_b.lock(), vec![true]);
    assert_eq!(stops_b.load(Ordering::Acquire), 0);
    assert!(engine.sessions.lock().is_empty());

    // Subcase C: manual early stop_recording during provider init commits capture and stops
    // recording immediately without marking startup_cancelled().
    let (gate_c, entered_c, release_c) = StartGate::pair();
    gated_store.arm_gate(gate_c);
    let commits_c = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let discards_c = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stops_c = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen_cancel_c = Arc::new(Mutex::new(Vec::new()));
    let capture_c = ControlledPendingCapture::new(
        None,
        Arc::clone(&commits_c),
        Arc::clone(&discards_c),
        Arc::clone(&stops_c),
        Arc::clone(&seen_cancel_c),
        None,
    );
    let session_c = SessionId::new();
    let mut start_c = engine.start_with_audio_capture(
        session_c,
        Arc::clone(&context),
        Arc::clone(&progress),
        capture_c,
    );
    tokio::select! {
        result = &mut start_c => panic!("start_c must pause at provider init: {result:?}"),
        res = entered_c => res.unwrap(),
    }
    assert!(engine.stop_recording(session_c).await.unwrap());
    release_c.notify_waiters();
    start_c.await.unwrap();
    assert_eq!(commits_c.load(Ordering::Acquire), 1);
    assert_eq!(discards_c.load(Ordering::Acquire), 0);
    assert_eq!(*seen_cancel_c.lock(), vec![false]);
    assert_eq!(stops_c.load(Ordering::Acquire), 1);
    engine.cancel(session_c).await.unwrap();
    assert!(engine.sessions.lock().is_empty());
}

#[tokio::test]
async fn omni_start_failure_rolls_back_and_allows_retry_and_normal_recording() {
    let store = Arc::new(InMemoryCredentialStore::default());
    let recorder = Arc::new(ControlledAudioRecorder::default());
    let engine = SharedOmniDictationEngine::new(
        store.clone() as Arc<dyn CredentialStore>,
        recorder.clone() as Arc<dyn AudioRecorder>,
    );
    let context = omni_mic_context();
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);

    // Missing API key fails both start paths, rolls back sessions, and discards capture.
    let id_start = SessionId::new();
    let err = engine
        .start(id_start, Arc::clone(&context), Arc::clone(&progress))
        .await
        .expect_err("missing API key must fail start");
    assert_eq!(err.code, BackendErrorCode::Provider);
    assert_eq!(recorder.start_calls.load(Ordering::Acquire), 0);
    assert!(engine.sessions.lock().is_empty());

    let id_capture = SessionId::new();
    let commits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let discards = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stops = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen_cancel = Arc::new(Mutex::new(Vec::new()));
    let failed_capture = ControlledPendingCapture::new(
        None,
        Arc::clone(&commits),
        Arc::clone(&discards),
        Arc::clone(&stops),
        Arc::clone(&seen_cancel),
        None,
    );
    let err = engine
        .start_with_audio_capture(
            id_capture,
            Arc::clone(&context),
            Arc::clone(&progress),
            failed_capture,
        )
        .await
        .expect_err("missing API key must fail start_with_audio_capture");
    assert_eq!(err.code, BackendErrorCode::Provider);
    assert_eq!(commits.load(Ordering::Acquire), 0);
    assert_eq!(discards.load(Ordering::Acquire), 1);
    assert!(engine.sessions.lock().is_empty());

    // Restore credentials and retry both paths with the exact same SessionIds -> normal recording.
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Omni,
        "openai",
        OMNI_API_KEY_ACCOUNT,
        "omni-secret",
    )
    .await;

    engine
        .start(id_start, Arc::clone(&context), Arc::clone(&progress))
        .await
        .unwrap();
    assert_eq!(recorder.start_calls.load(Ordering::Acquire), 1);
    assert!(engine.stop_recording(id_start).await.unwrap());
    assert_eq!(recorder.active_stops.load(Ordering::Acquire), 1);
    engine.cancel(id_start).await.unwrap();
    assert!(engine.sessions.lock().is_empty());

    let retry_capture = ControlledPendingCapture::new(
        None,
        Arc::clone(&commits),
        Arc::clone(&discards),
        Arc::clone(&stops),
        Arc::clone(&seen_cancel),
        None,
    );
    engine
        .start_with_audio_capture(
            id_capture,
            Arc::clone(&context),
            Arc::clone(&progress),
            retry_capture,
        )
        .await
        .unwrap();
    assert_eq!(commits.load(Ordering::Acquire), 1);
    assert_eq!(discards.load(Ordering::Acquire), 1);
    assert_eq!(*seen_cancel.lock(), vec![false]);
    assert!(engine.stop_recording(id_capture).await.unwrap());
    assert_eq!(stops.load(Ordering::Acquire), 1);
    engine.cancel(id_capture).await.unwrap();
    assert!(engine.sessions.lock().is_empty());

    // Recorder open failure rolls back sessions and allows immediate retry on the same id.
    let id_rec_fail = SessionId::new();
    recorder.set_behavior(RecorderStartBehavior::FailOnce);
    let err = engine
        .start(id_rec_fail, Arc::clone(&context), Arc::clone(&progress))
        .await
        .expect_err("recorder failure must fail start");
    assert_eq!(err.code, BackendErrorCode::Platform);
    assert!(engine.sessions.lock().is_empty());

    engine
        .start(id_rec_fail, context, progress)
        .await
        .unwrap();
    engine.cancel(id_rec_fail).await.unwrap();
    assert!(engine.sessions.lock().is_empty());
}

#[tokio::test]
async fn omni_start_cancelled_while_unpolled_or_dropped_leaves_no_dirty_session() {
    let inner_store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        inner_store.as_ref(),
        CredentialNamespace::Omni,
        "openai",
        OMNI_API_KEY_ACCOUNT,
        "omni-secret",
    )
    .await;
    let gated_store = Arc::new(GatedOmniCredentialStore::new(inner_store));
    let recorder = Arc::new(ControlledAudioRecorder::default());
    let engine = SharedOmniDictationEngine::new(
        gated_store.clone() as Arc<dyn CredentialStore>,
        recorder.clone() as Arc<dyn AudioRecorder>,
    );
    let context = omni_mic_context();
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);

    // Cancel before the returned start future is even polled once.
    let id_unpolled = SessionId::new();
    let start = engine.start(id_unpolled, Arc::clone(&context), Arc::clone(&progress));
    engine.cancel(id_unpolled).await.unwrap();
    assert!(engine.sessions.lock().is_empty());
    let err = start.await.expect_err("pre-cancelled start must fail");
    assert_eq!(err.code, BackendErrorCode::Cancelled);
    assert_eq!(gated_store.api_key_reads.load(Ordering::Acquire), 0);
    assert_eq!(recorder.start_calls.load(Ordering::Acquire), 0);
    assert!(engine.sessions.lock().is_empty());

    // Dropping an unpolled start_with_audio_capture cleans the table and discards capture.
    let id_dropped = SessionId::new();
    let discards = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (discarded_tx, discarded_rx) = tokio::sync::oneshot::channel();
    let capture = ControlledPendingCapture::new(
        None,
        Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        Arc::clone(&discards),
        Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        Arc::new(Mutex::new(Vec::new())),
        Some(discarded_tx),
    );
    let start = engine.start_with_audio_capture(id_dropped, context, progress, capture);
    assert!(engine.sessions.lock().contains_key(&id_dropped));
    drop(start);
    assert!(engine.sessions.lock().is_empty());
    tokio::time::timeout(Duration::from_secs(2), discarded_rx)
        .await
        .expect("drop guard must discard unpolled pending capture")
        .unwrap();
    assert_eq!(discards.load(Ordering::Acquire), 1);
}
