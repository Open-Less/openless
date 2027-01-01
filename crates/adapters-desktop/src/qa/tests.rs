use super::*;

#[tokio::test]
async fn cancellation_during_selection_context_capture_cannot_reinstall_the_turn() {
    struct PendingContext {
        entered: Arc<tokio::sync::Semaphore>,
        gate: Arc<tokio::sync::Semaphore>,
    }
    impl openless_core::HostContextAdapter for PendingContext {
        fn capture(
            &self,
            _include_cursor: bool,
        ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
            let entered = self.entered.clone();
            let gate = self.gate.clone();
            Box::pin(async move {
                entered.add_permits(1);
                gate.acquire().await.unwrap().forget();
                Ok(openless_core::HostContextCapture::default())
            })
        }
    }
    let pending = Arc::new(PendingContext {
        entered: Arc::new(tokio::sync::Semaphore::new(0)),
        gate: Arc::new(tokio::sync::Semaphore::new(0)),
    });
    openless_adapters_storage::filesystem::install();
    let data_dir = std::env::temp_dir().join(format!("openless-qa-prepare-{}", SessionId::new()));
    let mut dependencies = openless_core::BackendDependencies::unsupported();
    dependencies.services.host_context = pending.clone();
    let backend = Arc::new(
        openless_core::OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: data_dir.clone(),
                ..Default::default()
            },
            dependencies,
        )
        .unwrap(),
    );
    let mut preferences = backend.get_preferences();
    preferences.cursor_context_enabled = true;
    backend
        .update_settings(
            preferences,
            openless_core::SettingsUpdateOptions::STRICT,
            &openless_core::NoopSettingsRuntime,
        )
        .unwrap();
    let weak = Arc::downgrade(&backend);
    let adapter = DesktopQaRuntime::new(
        move || weak.upgrade(),
        Arc::new(openless_core::UnsupportedCredentialStore),
        Targets::Prebound,
    );
    let session_id = SessionId::new();
    let preparing = tokio::spawn(adapter.prepare_text(session_id, "question".into()));
    tokio::time::timeout(std::time::Duration::from_secs(5), pending.entered.acquire())
        .await
        .expect("host context capture must begin")
        .unwrap()
        .forget();
    assert!(adapter.sessions.lock().contains_key(&session_id));
    adapter.cancel(session_id).await.unwrap();
    let next_target = SessionId::new();
    adapter
        .prepare_selection_edit(
            session_id,
            next_target,
            SelectionCapture {
                text: "next selection".into(),
                source_app: Some("Editor".into()),
            },
            "shorten".into(),
        )
        .await
        .unwrap();
    pending.gate.add_permits(1);
    assert_eq!(
        preparing.await.unwrap().unwrap_err().code,
        BackendErrorCode::Cancelled
    );
    adapter
        .bind_selection_voice_target(session_id, next_target)
        .unwrap();
    let completed = adapter.complete(session_id).await.unwrap();
    assert_eq!(completed.front_app.as_deref(), Some("Editor"));
    assert!(adapter.sessions.lock().is_empty());
    drop(backend);
    let _ = std::fs::remove_dir_all(data_dir);
}

fn unbound() -> DesktopQaRuntime {
    DesktopQaRuntime::new(
        || None,
        Arc::new(openless_core::UnsupportedCredentialStore),
        Targets::Prebound,
    )
}

#[test]
fn duplicate_session_is_rejected_without_replacing_the_original_owner() {
    let runtime = unbound();
    let id = SessionId::new();
    let original = runtime.register(id, Session::default).unwrap();
    let error = runtime.register(id, Session::default).err().unwrap();
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert!(Arc::ptr_eq(&runtime.session(id).unwrap(), &original));
}

#[test]
fn prebound_selection_voice_target_is_preserved_and_stale_ids_are_rejected() {
    let adapter = unbound();
    let qa_session_id = SessionId::new();
    let selection_voice_session_id = SessionId::new();
    adapter
        .register(qa_session_id, || Session {
            context: Mutex::new(Some(Arc::new(DictationContext::default()))),
            selection_text: Some("original selection".into()),
            turn: Turn::SelectionEdit(selection_voice_session_id),
            front_app: Some("Editor".into()),
            ..Default::default()
        })
        .unwrap();

    adapter
        .bind_selection_voice_target(qa_session_id, selection_voice_session_id)
        .unwrap();
    let error = adapter
        .bind_selection_voice_target(qa_session_id, SessionId::new())
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
}

#[tokio::test]
async fn prebound_selection_edit_skips_host_context_capture_and_keeps_cancel_isolation() {
    struct CountingHostContext {
        calls: Arc<AtomicU64>,
    }
    impl openless_core::HostContextAdapter for CountingHostContext {
        fn capture(
            &self,
            _include_cursor: bool,
        ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
            let calls = Arc::clone(&self.calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::AcqRel);
                Ok(openless_core::HostContextCapture::default())
            })
        }
    }

    let capture_calls = Arc::new(AtomicU64::new(0));
    openless_adapters_storage::filesystem::install();
    let data_dir = std::env::temp_dir().join(format!("openless-qa-edit-ctx-{}", SessionId::new()));
    let mut dependencies = openless_core::BackendDependencies::unsupported();
    let credentials = Arc::new(openless_core::InMemoryCredentialStore::default());
    dependencies.credential_store = credentials.clone();
    dependencies.services.host_context = Arc::new(CountingHostContext {
        calls: Arc::clone(&capture_calls),
    });
    let backend = Arc::new(
        openless_core::OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: data_dir.clone(),
                ..Default::default()
            },
            dependencies,
        )
        .unwrap(),
    );
    let llm = backend
        .create_channel(
            openless_core::ChannelKind::Llm,
            "openai-compatible".into(),
            "Disabled text".into(),
        )
        .await
        .unwrap();
    backend
        .set_channel_enabled(openless_core::ChannelKind::Llm, llm, false)
        .await
        .unwrap();
    backend
        .set_active_provider(
            openless_core::ProviderSlot::Omni,
            openless_core::provider_rules::DASHSCOPE_REALTIME_OMNI_PROVIDER_ID.into(),
        )
        .await
        .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.cursor_context_enabled = true;
    preferences.multimodal_pipeline_enabled = true;
    preferences.pipeline_mode = openless_core::shared_types::PipelineMode::Multimodal;
    backend
        .update_settings(
            preferences,
            openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT,
            &openless_core::NoopSettingsRuntime,
        )
        .unwrap();

    let weak = Arc::downgrade(&backend);
    let adapter = DesktopQaRuntime::new(move || weak.upgrade(), credentials, Targets::Prebound);
    let text_err = adapter
        .prepare_text(SessionId::new(), "question".into())
        .await
        .unwrap_err();
    assert_eq!(text_err.code, BackendErrorCode::InvalidState);
    assert_eq!(capture_calls.load(Ordering::Acquire), 1);

    let qa_id = SessionId::new();
    let sel_id = SessionId::new();
    let prepared = adapter
        .prepare_selection_edit(
            qa_id,
            sel_id,
            SelectionCapture {
                text: "original".into(),
                source_app: None,
            },
            "shorten".into(),
        )
        .await
        .unwrap();
    assert_eq!(capture_calls.load(Ordering::Acquire), 1);
    assert_eq!(prepared.selection_text.as_deref(), Some("original"));
    assert_eq!(prepared.selection_source_app, None);
    adapter.bind_selection_voice_target(qa_id, sel_id).unwrap();

    struct DiscardProgress;
    impl QaProgressSink for DiscardProgress {
        fn publish(&self, _: SessionId, _: QaProgress) -> Result<(), BackendError> {
            Ok(())
        }
    }
    let answer_err = adapter
        .answer(
            QaTurnRequest {
                session_id: qa_id,
                conversation_id: qa_id,
                input: prepared,
                messages: Vec::new(),
            },
            Arc::new(DiscardProgress),
        )
        .await
        .unwrap_err();
    assert_eq!(answer_err.code, BackendErrorCode::InvalidState);

    let completion = adapter.complete(qa_id).await.unwrap();
    assert_eq!(completion.front_app, None);
    assert_eq!(completion.duration_ms, None);

    let cancelled_id = SessionId::new();
    let cancelled_session = Arc::new(Session {
        selection_text: Some("original".into()),
        front_app: Some("EditorA".into()),
        turn: Turn::SelectionEdit(sel_id),
        ..Default::default()
    });
    cancelled_session.cancelled.store(true, Ordering::Release);
    adapter
        .sessions
        .lock()
        .insert(cancelled_id, Slot::Active(Arc::clone(&cancelled_session)));
    assert_eq!(
        adapter
            .prepare_context(cancelled_id, &cancelled_session)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert!(adapter.sessions.lock().is_empty());
    assert_eq!(capture_calls.load(Ordering::Acquire), 1);

    drop(backend);
    let _ = std::fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn a_busy_question_must_not_recapture_the_native_target() {
    struct Selection;
    impl NativeSelection for Selection {
        fn capture(&self, _: SessionId) -> Option<String> {
            panic!("duplicate request captured a new native target")
        }

        fn transfer(
            &self,
            _: &dyn openless_core::SelectionVoiceApi,
            _: SessionId,
            _: SessionId,
            _: String,
        ) -> Result<(), BackendError> {
            panic!("duplicate request transferred the native target")
        }

        fn release(&self, _: SessionId) {
            panic!("duplicate request released the native target")
        }
    }

    let runtime = DesktopQaRuntime::new(
        || None,
        Arc::new(openless_core::UnsupportedCredentialStore),
        Targets::Native(Arc::new(Selection)),
    );
    let id = SessionId::new();
    let first = runtime.register(id, Session::default).unwrap();
    let error = runtime
        .prepare_text(id, "another".into())
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert!(Arc::ptr_eq(&runtime.session(id).unwrap(), &first));
}

#[tokio::test]
async fn cancellation_before_native_acquisition_cannot_leak_the_late_ticket() {
    use std::{sync::mpsc, time::Duration};
    struct Native {
        entered: mpsc::Sender<()>,
        gate: Mutex<mpsc::Receiver<()>>,
        live: AtomicBool,
        releases: AtomicU64,
    }
    impl NativeSelection for Native {
        fn capture(&self, _: SessionId) -> Option<String> {
            self.entered.send(()).unwrap();
            self.gate
                .lock()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            self.live.store(true, Ordering::Release);
            Some("selection".into())
        }
        fn release(&self, _: SessionId) {
            self.live.store(false, Ordering::Release);
            self.releases.fetch_add(1, Ordering::Relaxed);
        }
        fn transfer(
            &self,
            _: &dyn openless_core::SelectionVoiceApi,
            _: SessionId,
            _: SessionId,
            _: String,
        ) -> Result<(), BackendError> {
            panic!("no transfer is expected")
        }
    }
    let (entered, wait) = mpsc::channel();
    let (resume, gate) = mpsc::channel();
    let native = Arc::new(Native {
        entered,
        gate: Mutex::new(gate),
        live: AtomicBool::new(false),
        releases: AtomicU64::new(0),
    });
    let runtime = DesktopQaRuntime::new(
        || None,
        Arc::new(openless_core::UnsupportedCredentialStore),
        Targets::Native(native.clone()),
    );
    let id = SessionId::new();
    let preparing = runtime.prepare_text(id, "question".into());
    let handle = tokio::runtime::Handle::current();
    let task = std::thread::spawn(move || handle.block_on(preparing));
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    runtime.cancel(id).await.unwrap();
    assert_eq!(native.releases.load(Ordering::Relaxed), 0);
    let duplicate = runtime.prepare_text(id, "again".into()).await.unwrap_err();
    assert_eq!(duplicate.code, BackendErrorCode::Busy);
    resume.send(()).unwrap();
    assert_eq!(
        task.join().unwrap().unwrap_err().code,
        BackendErrorCode::Cancelled
    );
    runtime.cancel(id).await.unwrap();
    assert!(runtime.active_sessions().is_empty());
    assert!(
        !native.live.load(Ordering::Acquire),
        "late native ticket was never released"
    );
    assert_eq!(native.releases.load(Ordering::Relaxed), 1);
}
