use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, DictationContext, DictationStartOptions, QaInput, QaProgress,
    QaProgressSink, QaRuntimeAdapter, QaRuntimeCompletion, QaTurnRequest, QaTurnResult,
    RecordingProgressSink, SelectionCapture, SessionId,
};
use parking_lot::Mutex;

use crate::core_adapters::BackendSlot;

#[derive(Default)]
pub(crate) struct QaHostContext {
    pending: Mutex<Option<QaHostCapture>>,
    open: AtomicBool,
}

impl QaHostContext {
    #[allow(dead_code)]
    pub(crate) fn prepare_show(&self) {
        if self.open.swap(true, Ordering::AcqRel) {
            return;
        }
        let selection = crate::selection::capture_explicit_qa_selection();
        *self.pending.lock() = Some(QaHostCapture {
            front_app: selection.as_ref().and_then(|v| v.source_app.clone()),
            selection_text: selection.map(|v| v.text),
        });
    }

    pub(crate) fn clear(&self) {
        self.open.store(false, Ordering::Release);
        self.pending.lock().take();
    }

    fn capture_turn(&self) -> QaHostCapture {
        self.pending.lock().take().unwrap_or_default()
    }
}

#[derive(Default)]
struct QaHostCapture {
    selection_text: Option<String>,
    front_app: Option<String>,
}

#[derive(Clone)]
pub(crate) struct NativeQaRuntimeAdapter {
    backend: BackendSlot,
    credentials: Arc<dyn openless_core::CredentialStore>,
    host_context: Arc<QaHostContext>,
    sessions: Arc<Mutex<HashMap<SessionId, Arc<QaRuntimeSession>>>>,
}

struct QaRuntimeSession {
    context: Mutex<Option<Arc<DictationContext>>>,
    voice_capture: Mutex<Option<Arc<openless_core::QaVoiceCaptureSession>>>,
    audio_wav: Mutex<Option<Vec<u8>>>,
    selection_text: Option<String>,
    prebound_target: Option<SessionId>,
    front_app: Option<String>,
    duration_ms: AtomicU64,
    voice_turn: bool,
    cancelled: Arc<AtomicBool>,
}

impl QaRuntimeSession {
    fn new(
        selection_text: Option<String>,
        front_app: Option<String>,
        prebound_target: Option<SessionId>,
        voice_turn: bool,
    ) -> Self {
        Self {
            context: Mutex::new(None),
            voice_capture: Mutex::new(None),
            audio_wav: Mutex::new(None),
            selection_text,
            prebound_target,
            front_app,
            voice_turn,
            duration_ms: AtomicU64::new(0),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    fn context(&self) -> Result<Arc<DictationContext>, BackendError> {
        self.context.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "QA session context is not ready",
            )
        })
    }
}

struct QaRecordingProgress {
    session_id: SessionId,
    progress: Arc<dyn QaProgressSink>,
}

impl RecordingProgressSink for QaRecordingProgress {
    fn publish_level(&self, _elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        self.progress.publish(
            self.session_id,
            QaProgress::RecordingLevel(level.clamp(0.0, 1.0)),
        )
    }
}

impl NativeQaRuntimeAdapter {
    pub(crate) fn new(
        backend: BackendSlot,
        credentials: Arc<dyn openless_core::CredentialStore>,
        host_context: Arc<QaHostContext>,
    ) -> Self {
        Self {
            backend,
            credentials,
            host_context,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn backend(&self) -> Result<Arc<openless_core::OpenLessBackend>, BackendError> {
        self.backend
            .lock()
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "core backend state is unavailable",
                )
            })
    }

    fn insert_session(
        sessions: &Arc<Mutex<HashMap<SessionId, Arc<QaRuntimeSession>>>>,
        session_id: SessionId,
        session: Arc<QaRuntimeSession>,
    ) -> Result<(), BackendError> {
        let mut sessions = sessions.lock();
        if sessions.contains_key(&session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "QA runtime session already exists",
            ));
        }
        sessions.insert(session_id, session);
        Ok(())
    }

    fn remove_if_current(
        sessions: &Arc<Mutex<HashMap<SessionId, Arc<QaRuntimeSession>>>>,
        session_id: SessionId,
        expected: &Arc<QaRuntimeSession>,
    ) {
        let mut sessions = sessions.lock();
        if sessions
            .get(&session_id)
            .is_some_and(|current| Arc::ptr_eq(current, expected))
        {
            sessions.remove(&session_id);
        }
    }

    fn prepare_input(
        &self,
        session_id: SessionId,
        input: QaInput,
        target: Option<SessionId>,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let adapter = self.clone();
        Box::pin(async move {
            adapter.host_context.pending.lock().take();
            let session = Arc::new(QaRuntimeSession::new(
                input.selection_text.clone(),
                input.selection_source_app.clone(),
                target,
                false,
            ));
            Self::insert_session(&adapter.sessions, session_id, Arc::clone(&session))?;
            adapter.prepare_context(session_id, &session).await?;
            Ok(input)
        })
    }

    fn ensure_session_current(
        &self,
        session_id: SessionId,
        session: &Arc<QaRuntimeSession>,
    ) -> Result<(), BackendError> {
        let sessions = self.sessions.lock();
        if session.cancelled.load(Ordering::Acquire)
            || !sessions
                .get(&session_id)
                .is_some_and(|current| Arc::ptr_eq(current, session))
        {
            return Err(Self::cancelled_error());
        }
        Ok(())
    }

    async fn prepare_context(
        &self,
        session_id: SessionId,
        session: &Arc<QaRuntimeSession>,
    ) -> Result<(), BackendError> {
        let result = async {
            if session.prebound_target.is_some() {
                return self.ensure_session_current(session_id, session);
            }
            let context = self
                .backend()?
                .capture_host_dictation_context(DictationStartOptions {
                    front_app: session.front_app.clone(),
                    ..DictationStartOptions::default()
                })
                .await?;
            self.ensure_session_current(session_id, session)?;
            *session.context.lock() = Some(context);
            Ok(())
        }
        .await;
        if result.is_err() {
            let _ = self.cancel(session_id).await;
        }
        result
    }

    fn cancelled_error() -> BackendError {
        BackendError::new(
            BackendErrorCode::Cancelled,
            "QA runtime session was cancelled",
        )
    }
}

impl QaRuntimeAdapter for NativeQaRuntimeAdapter {
    fn voice_questions_available(&self) -> bool {
        // The desktop has no question panel to own or cancel a recording.
        // Selection editing has its own visible surface and permission path.
        false
    }

    fn clear_pending_input(&self) {
        self.host_context.pending.lock().take();
    }

    fn prepare_captured_text(
        &self,
        session_id: SessionId,
        input: QaInput,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        self.prepare_input(session_id, input, None)
    }

    fn prepare_text(
        &self,
        session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let capture = self.host_context.capture_turn();
        self.prepare_input(
            session_id,
            QaInput {
                text,
                selection_text: capture.selection_text,
                selection_source_app: capture.front_app,
            },
            None,
        )
    }

    fn prepare_selection_edit(
        &self,
        session_id: SessionId,
        selection_voice_session_id: SessionId,
        capture: SelectionCapture,
        instruction: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        self.prepare_input(
            session_id,
            QaInput {
                text: instruction,
                selection_text: Some(capture.text),
                selection_source_app: capture.source_app,
            },
            Some(selection_voice_session_id),
        )
    }

    fn start_recording(
        &self,
        session_id: SessionId,
        progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let adapter = self.clone();
        Box::pin(async move {
            let capture = adapter.host_context.capture_turn();
            let session = Arc::new(QaRuntimeSession::new(
                capture.selection_text,
                capture.front_app.clone(),
                None,
                true,
            ));
            Self::insert_session(&adapter.sessions, session_id, Arc::clone(&session))?;
            if let Err(error) = progress.publish(
                session_id,
                QaProgress::SelectionCaptured(session.selection_text.clone()),
            ) {
                Self::remove_if_current(&adapter.sessions, session_id, &session);
                return Err(error);
            }
            let backend = match adapter.backend() {
                Ok(backend) => backend,
                Err(error) => {
                    Self::remove_if_current(&adapter.sessions, session_id, &session);
                    return Err(error);
                }
            };
            let voice_capture = match backend
                .start_qa_voice_capture(
                    session_id,
                    DictationStartOptions {
                        front_app: capture.front_app,
                        ..DictationStartOptions::default()
                    },
                    Arc::new(QaRecordingProgress {
                        session_id,
                        progress,
                    }),
                )
                .await
            {
                Ok(capture) => capture,
                Err(error) => {
                    Self::remove_if_current(&adapter.sessions, session_id, &session);
                    return Err(error);
                }
            };
            let voice_capture = Arc::new(voice_capture);
            let installed = {
                let sessions = adapter.sessions.lock();
                if session.cancelled.load(Ordering::Acquire)
                    || !sessions
                        .get(&session_id)
                        .is_some_and(|current| Arc::ptr_eq(current, &session))
                {
                    false
                } else {
                    *session.context.lock() = Some(voice_capture.context());
                    *session.voice_capture.lock() = Some(Arc::clone(&voice_capture));
                    true
                }
            };
            if !installed {
                let _ = voice_capture.cancel().await;
                return Err(Self::cancelled_error());
            }
            voice_capture.arm_recording_progress();
            if session.cancelled.load(Ordering::Acquire) {
                let _ = voice_capture.cancel().await;
                return Err(Self::cancelled_error());
            }
            Ok(())
        })
    }

    fn finish_recording(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let session = self.sessions.lock().get(&session_id).cloned();
        let sessions = Arc::clone(&self.sessions);
        Box::pin(async move {
            let session = session.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "QA runtime session is no longer active",
                )
            })?;
            let voice_capture = session.voice_capture.lock().clone().ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidState, "QA recording is not ready")
            })?;
            let result = voice_capture.finish().await?;
            let sessions = sessions.lock();
            if session.cancelled.load(Ordering::Acquire)
                || !sessions
                    .get(&session_id)
                    .is_some_and(|current| Arc::ptr_eq(current, &session))
            {
                return Err(Self::cancelled_error());
            }
            session
                .duration_ms
                .store(result.duration_ms, Ordering::Release);
            *session.audio_wav.lock() = result.audio_wav;
            Ok(QaInput {
                text: result
                    .transcript
                    .unwrap_or_else(|| "（语音问题）".to_string()),
                selection_text: session.selection_text.clone(),
                selection_source_app: session.front_app.clone(),
            })
        })
    }

    fn has_audio_payload(&self, session_id: SessionId) -> bool {
        self.sessions
            .lock()
            .get(&session_id)
            .is_some_and(|s| s.audio_wav.lock().is_some())
    }

    fn answer(
        &self,
        request: QaTurnRequest,
        progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<QaTurnResult, BackendError>> {
        let session = self.sessions.lock().get(&request.session_id).cloned();
        let credentials = Arc::clone(&self.credentials);
        let sessions = Arc::clone(&self.sessions);
        Box::pin(async move {
            let session = session.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "QA runtime session is no longer active",
                )
            })?;
            if session.cancelled.load(Ordering::Acquire) {
                return Err(Self::cancelled_error());
            }
            let context = session.context()?;
            let audio_wav = session.audio_wav.lock().take();
            let answer = openless_core::answer_qa_with_context(
                credentials,
                context,
                request.messages,
                audio_wav,
                request.session_id,
                progress,
                Arc::clone(&session.cancelled),
            )
            .await?;
            let sessions = sessions.lock();
            if session.cancelled.load(Ordering::Acquire)
                || !sessions
                    .get(&request.session_id)
                    .is_some_and(|current| Arc::ptr_eq(current, &session))
            {
                return Err(Self::cancelled_error());
            }
            Ok(QaTurnResult { answer })
        })
    }

    fn bind_selection_voice_target(
        &self,
        qa_session_id: SessionId,
        selection_voice_session_id: SessionId,
    ) -> Result<(), BackendError> {
        let session = self
            .sessions
            .lock()
            .get(&qa_session_id)
            .cloned()
            .ok_or_else(Self::cancelled_error)?;
        if let Some(expected) = session.prebound_target {
            return if expected == selection_voice_session_id {
                Ok(())
            } else {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection edit target belongs to a stale Selection Voice session",
                ))
            };
        }
        Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "No selection was bound before opening Ask",
        ))
    }

    fn complete(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<QaRuntimeCompletion, BackendError>> {
        let session = self.sessions.lock().remove(&session_id);
        Box::pin(async move {
            let session = session.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "QA runtime session is no longer active",
                )
            })?;
            let raw_transcript_override = if session.voice_turn {
                let context = session.context()?;
                (context.pipeline_mode == openless_core::shared_types::PipelineMode::Multimodal)
                    .then(String::new)
            } else {
                None
            };
            Ok(QaRuntimeCompletion {
                duration_ms: session
                    .voice_turn
                    .then(|| session.duration_ms.load(Ordering::Acquire)),
                front_app: session.front_app.clone(),
                raw_transcript_override,
            })
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = {
            let mut sessions = self.sessions.lock();
            let session = sessions.remove(&session_id);
            if let Some(session) = &session {
                session.cancelled.store(true, Ordering::Release);
            }
            session
        };
        Box::pin(async move {
            let Some(session) = session else {
                return Ok(());
            };
            session.context.lock().take();
            session.audio_wav.lock().take();
            let voice_capture = session.voice_capture.lock().take();
            match voice_capture {
                Some(voice_capture) => voice_capture.cancel().await,
                None => Ok(()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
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
            ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>>
            {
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
        crate::filesystem::install();
        let data_dir =
            std::env::temp_dir().join(format!("openless-qa-prepare-{}", SessionId::new()));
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
        let adapter = NativeQaRuntimeAdapter::new(
            Arc::new(Mutex::new(Some(Arc::downgrade(&backend)))),
            Arc::new(openless_core::UnsupportedCredentialStore),
            Arc::new(QaHostContext::default()),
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
        pending.gate.add_permits(1);
        assert_eq!(
            preparing.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert!(adapter.sessions.lock().is_empty());
        drop(backend);
        let _ = std::fs::remove_dir_all(data_dir);
    }

    fn runtime_session() -> Arc<QaRuntimeSession> {
        Arc::new(QaRuntimeSession {
            context: Mutex::new(Some(Arc::new(DictationContext::default()))),
            voice_capture: Mutex::new(None),
            audio_wav: Mutex::new(None),
            selection_text: None,

            prebound_target: None,
            front_app: None,
            duration_ms: AtomicU64::new(0),
            voice_turn: false,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    #[test]
    fn duplicate_session_is_rejected_without_replacing_the_original_owner() {
        let sessions = Arc::new(Mutex::new(HashMap::new()));
        let session_id = SessionId::new();
        let original = runtime_session();
        let replacement = runtime_session();

        NativeQaRuntimeAdapter::insert_session(&sessions, session_id, Arc::clone(&original))
            .unwrap();
        let error =
            NativeQaRuntimeAdapter::insert_session(&sessions, session_id, replacement).unwrap_err();

        assert_eq!(error.code, BackendErrorCode::Busy);
        assert!(Arc::ptr_eq(
            sessions.lock().get(&session_id).unwrap(),
            &original
        ));
    }

    #[test]
    fn prebound_selection_voice_target_is_preserved_and_stale_ids_are_rejected() {
        let host_context = Arc::new(QaHostContext::default());
        let adapter = NativeQaRuntimeAdapter::new(
            Arc::new(Mutex::new(None)),
            Arc::new(openless_core::UnsupportedCredentialStore),
            host_context,
        );
        let qa_session_id = SessionId::new();
        let selection_voice_session_id = SessionId::new();
        let session = Arc::new(QaRuntimeSession {
            context: Mutex::new(Some(Arc::new(DictationContext::default()))),
            voice_capture: Mutex::new(None),
            audio_wav: Mutex::new(None),
            selection_text: Some("original selection".to_string()),
            prebound_target: Some(selection_voice_session_id),

            front_app: Some("Editor".to_string()),
            duration_ms: AtomicU64::new(0),
            voice_turn: false,
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        adapter.sessions.lock().insert(qa_session_id, session);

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
            ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>>
            {
                let calls = Arc::clone(&self.calls);
                Box::pin(async move {
                    calls.fetch_add(1, Ordering::AcqRel);
                    Ok(openless_core::HostContextCapture::default())
                })
            }
        }

        let capture_calls = Arc::new(AtomicU64::new(0));
        crate::filesystem::install();
        let data_dir =
            std::env::temp_dir().join(format!("openless-qa-edit-ctx-{}", SessionId::new()));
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

        let adapter = NativeQaRuntimeAdapter::new(
            Arc::new(Mutex::new(Some(Arc::downgrade(&backend)))),
            credentials,
            Arc::new(QaHostContext::default()),
        );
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
        let cancelled_session = Arc::new(QaRuntimeSession::new(
            Some("original".into()),
            Some("EditorA".into()),
            Some(sel_id),
            false,
        ));
        cancelled_session.cancelled.store(true, Ordering::Release);
        adapter
            .sessions
            .lock()
            .insert(cancelled_id, Arc::clone(&cancelled_session));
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
}
