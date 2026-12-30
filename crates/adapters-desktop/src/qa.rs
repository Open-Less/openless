//! Own desktop recording and context resources for each Core-managed question.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, CredentialStore, DictationContext, DictationStartOptions,
    OpenLessBackend, QaInput, QaProgress, QaProgressSink, QaRuntimeAdapter, QaRuntimeCompletion,
    QaTurnRequest, QaTurnResult, QaVoiceCaptureSession, RecordingProgressSink, SelectionCapture,
    SessionId,
};
use parking_lot::Mutex;

#[cfg(test)]
mod tests;

/// A host retaining its own selection must transfer or release it on the same host.
pub trait NativeSelection: Send + Sync {
    fn capture(&self, question: SessionId) -> Option<String>;
    fn transfer(
        &self,
        voice: &dyn openless_core::SelectionVoiceApi,
        question: SessionId,
        target: SessionId,
        source: String,
    ) -> Result<(), BackendError>;
    fn release(&self, question: SessionId);
}

#[derive(Clone)]
pub enum Targets {
    Prebound,
    Native(Arc<dyn NativeSelection>),
}

#[derive(Clone)]
pub struct DesktopQaRuntime {
    backend: Arc<dyn Fn() -> Option<Arc<OpenLessBackend>> + Send + Sync>,
    credentials: Arc<dyn CredentialStore>,
    targets: Targets,
    sessions: Arc<Mutex<HashMap<SessionId, Slot>>>,
}

// Native selection belongs to an ID. Reserve it through capture and release,
// including when the caller cancels while the host is still acquiring it.
enum Slot {
    Capturing,
    Active(Arc<Session>),
    Closing,
}

struct TargetLease {
    runtime: DesktopQaRuntime,
    id: SessionId,
}

impl Drop for TargetLease {
    fn drop(&mut self) {
        if let Targets::Native(host) = &self.runtime.targets {
            host.release(self.id);
        }
        self.runtime.sessions.lock().remove(&self.id);
    }
}

#[derive(Clone, Copy, Default)]
enum Turn {
    #[default]
    Text,
    SelectionEdit(SessionId),
    Voice,
}

#[derive(Default)]
struct Session {
    context: Mutex<Option<Arc<DictationContext>>>,
    voice_capture: Mutex<Option<Arc<QaVoiceCaptureSession>>>,
    audio_wav: Mutex<Option<Vec<u8>>>,
    selection_text: Option<String>,
    turn: Turn,
    front_app: Option<String>,
    duration_ms: AtomicU64,
    cancelled: Arc<AtomicBool>,
}

impl Session {
    fn context(&self) -> Result<Arc<DictationContext>, BackendError> {
        self.context.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "QA session context is not ready",
            )
        })
    }
}

struct RecordingProgress {
    session_id: SessionId,
    progress: Arc<dyn QaProgressSink>,
}

impl RecordingProgressSink for RecordingProgress {
    fn publish_level(&self, _elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        self.progress.publish(
            self.session_id,
            QaProgress::RecordingLevel(level.clamp(0.0, 1.0)),
        )
    }
}

impl DesktopQaRuntime {
    pub fn new(
        backend: impl Fn() -> Option<Arc<OpenLessBackend>> + Send + Sync + 'static,
        credentials: Arc<dyn CredentialStore>,
        targets: Targets,
    ) -> Self {
        Self {
            backend: Arc::new(backend),
            credentials,
            targets,
            sessions: Arc::default(),
        }
    }

    pub fn active_sessions(&self) -> Vec<SessionId> {
        self.sessions.lock().keys().copied().collect()
    }

    fn backend(&self) -> Result<Arc<OpenLessBackend>, BackendError> {
        (self.backend)().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "core backend state is unavailable",
            )
        })
    }

    fn register(
        &self,
        id: SessionId,
        acquire: impl FnOnce() -> Session,
    ) -> Result<Arc<Session>, BackendError> {
        use std::collections::hash_map::Entry;
        {
            let mut sessions = self.sessions.lock();
            let Entry::Vacant(entry) = sessions.entry(id) else {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "QA runtime session already exists",
                ));
            };
            entry.insert(Slot::Capturing);
        }
        let session = Arc::new(acquire());
        let mut sessions = self.sessions.lock();
        if let Some(slot @ Slot::Capturing) = sessions.get_mut(&id) {
            *slot = Slot::Active(session.clone());
            return Ok(session);
        }
        drop(sessions);
        drop(TargetLease {
            runtime: self.clone(),
            id,
        });
        Err(cancelled())
    }

    fn session(&self, id: SessionId) -> Result<Arc<Session>, BackendError> {
        match self.sessions.lock().get(&id) {
            Some(Slot::Active(session)) => Ok(session.clone()),
            _ => Err(cancelled()),
        }
    }

    // A late completion can reuse the ID of a different owner. Check and publish
    // under the same lock, with no native calls or awaits inside it.
    fn publish<T>(
        &self,
        id: SessionId,
        session: &Arc<Session>,
        apply: impl FnOnce() -> T,
    ) -> Result<T, BackendError> {
        let sessions = self.sessions.lock();
        if session.cancelled.load(Ordering::Acquire)
            || !matches!(sessions.get(&id), Some(Slot::Active(current)) if Arc::ptr_eq(current, session))
        {
            return Err(cancelled());
        }
        Ok(apply())
    }

    fn close(
        &self,
        id: SessionId,
        owner: Option<&Arc<Session>>,
    ) -> Option<(Arc<Session>, TargetLease)> {
        let mut sessions = self.sessions.lock();
        let slot = sessions.get_mut(&id)?;
        match slot {
            Slot::Capturing if owner.is_none() => {
                // The capturing thread must release the ticket once it actually exists.
                *slot = Slot::Closing;
                None
            }
            Slot::Active(current) if owner.is_none_or(|old| Arc::ptr_eq(old, current)) => {
                let session = current.clone();
                *slot = Slot::Closing;
                Some((
                    session,
                    TargetLease {
                        runtime: self.clone(),
                        id,
                    },
                ))
            }
            _ => None,
        }
    }

    fn begin_question(&self, id: SessionId, turn: Turn) -> Result<Arc<Session>, BackendError> {
        self.register(id, || Session {
            turn,
            selection_text: match &self.targets {
                Targets::Prebound => None,
                Targets::Native(host) => host.capture(id),
            },
            ..Default::default()
        })
    }

    async fn prepare_context(
        &self,
        id: SessionId,
        session: &Arc<Session>,
    ) -> Result<(), BackendError> {
        let result = async {
            if matches!(self.targets, Targets::Prebound)
                && matches!(session.turn, Turn::SelectionEdit(_))
            {
                return self.publish(id, session, || ());
            }
            let context = self
                .backend()?
                .capture_host_dictation_context(DictationStartOptions {
                    front_app: session.front_app.clone(),
                    ..Default::default()
                })
                .await?;
            self.publish(id, session, || *session.context.lock() = Some(context))
        }
        .await;
        if result.is_err() {
            drop(self.close(id, Some(session)));
        }
        result
    }

    async fn prepare_input(
        &self,
        id: SessionId,
        input: QaInput,
        turn: Turn,
    ) -> Result<QaInput, BackendError> {
        let session = self.register(id, || Session {
            selection_text: input.selection_text.clone(),
            turn,
            front_app: match self.targets {
                Targets::Prebound => input.selection_source_app.clone(),
                Targets::Native(_) => None,
            },
            ..Default::default()
        })?;
        self.prepare_context(id, &session).await?;
        Ok(input)
    }
}

fn cancelled() -> BackendError {
    BackendError::new(
        BackendErrorCode::Cancelled,
        "QA runtime session was cancelled",
    )
}

impl QaRuntimeAdapter for DesktopQaRuntime {
    fn voice_questions_available(&self) -> bool {
        // Only selection editing has a recording surface on desktop.
        false
    }

    fn prepare_captured_text(
        &self,
        id: SessionId,
        input: QaInput,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let runtime = self.clone();
        Box::pin(async move { runtime.prepare_input(id, input, Turn::Text).await })
    }

    fn prepare_text(
        &self,
        id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let runtime = self.clone();
        Box::pin(async move {
            let session = runtime.begin_question(id, Turn::Text)?;
            runtime.prepare_context(id, &session).await?;
            Ok(QaInput {
                text,
                selection_text: session.selection_text.clone(),
                selection_source_app: None,
            })
        })
    }

    fn prepare_selection_edit(
        &self,
        id: SessionId,
        target: SessionId,
        capture: SelectionCapture,
        instruction: String,
    ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let runtime = self.clone();
        Box::pin(async move {
            let input = QaInput {
                text: instruction,
                selection_text: Some(capture.text),
                selection_source_app: capture.source_app,
            };
            runtime
                .prepare_input(id, input, Turn::SelectionEdit(target))
                .await
        })
    }

    fn start_recording(
        &self,
        id: SessionId,
        progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let runtime = self.clone();
        Box::pin(async move {
            let session = runtime.begin_question(id, Turn::Voice)?;
            let started = async {
                progress.publish(
                    id,
                    QaProgress::SelectionCaptured(session.selection_text.clone()),
                )?;
                runtime
                    .backend()?
                    .start_qa_voice_capture(
                        id,
                        DictationStartOptions::default(),
                        Arc::new(RecordingProgress {
                            session_id: id,
                            progress,
                        }),
                    )
                    .await
            }
            .await;
            let capture = match started {
                Ok(capture) => Arc::new(capture),
                Err(error) => {
                    drop(runtime.close(id, Some(&session)));
                    return Err(error);
                }
            };
            let installed = runtime.publish(id, &session, || {
                *session.context.lock() = Some(capture.context());
                *session.voice_capture.lock() = Some(capture.clone());
            });
            if installed.is_err() {
                let _ = capture.cancel().await;
                return Err(cancelled());
            }
            capture.arm_recording_progress();
            if session.cancelled.load(Ordering::Acquire) {
                let _ = capture.cancel().await;
                return Err(cancelled());
            }
            Ok(())
        })
    }

    fn finish_recording(&self, id: SessionId) -> BoxFuture<'static, Result<QaInput, BackendError>> {
        let runtime = self.clone();
        let session = self.session(id);
        Box::pin(async move {
            let session = session?;
            let capture = session.voice_capture.lock().clone().ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidState, "QA recording is not ready")
            })?;
            let result = capture.finish().await?;
            runtime.publish(id, &session, || {
                session
                    .duration_ms
                    .store(result.duration_ms, Ordering::Release);
                *session.audio_wav.lock() = result.audio_wav;
                QaInput {
                    text: result
                        .transcript
                        .unwrap_or_else(|| "（语音问题）".to_string()),
                    selection_text: session.selection_text.clone(),
                    selection_source_app: session.front_app.clone(),
                }
            })
        })
    }

    fn has_audio_payload(&self, id: SessionId) -> bool {
        self.session(id).is_ok_and(|s| s.audio_wav.lock().is_some())
    }

    fn answer(
        &self,
        request: QaTurnRequest,
        progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<QaTurnResult, BackendError>> {
        let runtime = self.clone();
        let session = self.session(request.session_id);
        Box::pin(async move {
            let session = session?;
            if session.cancelled.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            let context = session.context()?;
            let audio = session.audio_wav.lock().take();
            let answer = openless_core::answer_qa_with_context(
                runtime.credentials.clone(),
                context,
                request.messages,
                audio,
                request.session_id,
                progress,
                session.cancelled.clone(),
            )
            .await?;
            runtime.publish(request.session_id, &session, || QaTurnResult { answer })
        })
    }

    fn bind_selection_voice_target(
        &self,
        id: SessionId,
        target: SessionId,
    ) -> Result<(), BackendError> {
        let session = self.session(id)?;
        if let Turn::SelectionEdit(expected) = session.turn {
            if expected != target {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection edit target belongs to a stale Selection Voice session",
                ));
            }
            return Ok(());
        }
        let Targets::Native(host) = &self.targets else {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "No selection was bound before opening Ask",
            ));
        };
        let source = session.selection_text.clone().ok_or_else(cancelled)?;
        host.transfer(
            self.backend()?.services().selection_voice.as_ref(),
            id,
            target,
            source,
        )
    }

    fn complete(
        &self,
        id: SessionId,
    ) -> BoxFuture<'static, Result<QaRuntimeCompletion, BackendError>> {
        let closing = self.close(id, None);
        Box::pin(async move {
            let (session, lease) = closing.ok_or_else(cancelled)?;
            drop(lease);
            let voice = matches!(session.turn, Turn::Voice);
            let raw_transcript_override = if voice {
                (session.context()?.pipeline_mode
                    == openless_core::shared_types::PipelineMode::Multimodal)
                    .then(String::new)
            } else {
                None
            };
            Ok(QaRuntimeCompletion {
                duration_ms: voice.then(|| session.duration_ms.load(Ordering::Acquire)),
                front_app: session.front_app.clone(),
                raw_transcript_override,
            })
        })
    }

    fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let closing = self.close(id, None);
        if let Some((session, _)) = &closing {
            session.cancelled.store(true, Ordering::Release);
        }
        Box::pin(async move {
            let Some((session, lease)) = closing else {
                return Ok(());
            };
            drop(lease);
            session.context.lock().take();
            session.audio_wav.lock().take();
            let capture = session.voice_capture.lock().take();
            match capture {
                Some(capture) => capture.cancel().await,
                None => Ok(()),
            }
        })
    }
}
