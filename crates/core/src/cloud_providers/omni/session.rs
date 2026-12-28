use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use futures_util::future::BoxFuture;
use parking_lot::{Mutex, RwLock};

use crate::config::{TaskSpawner, TokioTaskSpawner};
use crate::credentials::CredentialStore;
use crate::dictation_context::{DictationAudioSource, DictationContext, DictationOutputTarget};
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{
    ActiveRecording, AudioConsumer, AudioRecorder, CaptureStartRequest, DictationEngine,
    EngineFailure, EngineFailureStage, EngineProgress, EngineProgressSink, EngineResult,
    EngineStage, PendingAudioCapture, RecordingArchive, RecordingProgressSink, TextStreamChunk,
    TextStreamSink,
};
use crate::types::SessionId;

use super::output::{
    build_realtime_omni_prompt, finalize_omni_output, OmniDictationStream, PromptEcho,
};
use super::{
    attach_omni_usage_observer, build_omni_provider_with_task_spawner, cancelled_omni_error,
    omni_usage_purpose, validate_omni_context,
};
use crate::cloud_providers::{map_asr_error, ProviderCancellation};

pub struct SharedOmniDictationEngine {
    credentials: Arc<dyn CredentialStore>,
    recorder: Arc<dyn AudioRecorder>,
    task_spawner: Arc<dyn TaskSpawner>,
    usage_recorder: Option<Arc<crate::usage_ledger::UsageRecorder>>,
    pub(in crate::cloud_providers) sessions: Arc<Mutex<HashMap<SessionId, Arc<OmniSession>>>>,
}

impl SharedOmniDictationEngine {
    pub fn new(credentials: Arc<dyn CredentialStore>, recorder: Arc<dyn AudioRecorder>) -> Self {
        Self::with_task_spawner(credentials, recorder, Arc::new(TokioTaskSpawner))
    }

    pub fn with_task_spawner(
        credentials: Arc<dyn CredentialStore>,
        recorder: Arc<dyn AudioRecorder>,
        task_spawner: Arc<dyn TaskSpawner>,
    ) -> Self {
        Self {
            credentials,
            recorder,
            task_spawner,
            usage_recorder: None,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_usage_recorder(
        mut self,
        recorder: Arc<crate::usage_ledger::UsageRecorder>,
    ) -> Self {
        self.usage_recorder = Some(recorder);
        self
    }

    fn start_session(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
        capture: Option<Box<dyn PendingAudioCapture>>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let has_capture = capture.is_some();
        let pcm = Arc::new(OmniPcm::default());
        let cancellation = Arc::new(ProviderCancellation::default());
        let session = Arc::new(OmniSession {
            context: RwLock::new(Arc::clone(&context)),
            provider: std::sync::OnceLock::new(),
            pcm: Arc::clone(&pcm),
            recording: Mutex::new(OmniRecordingState {
                pending_capture: capture,
                ..Default::default()
            }),
            cancellation,
            finishing: AtomicBool::new(false),
            retain_failed_recording: AtomicBool::new(false),
            progress: Arc::clone(&progress),
        });
        let duplicate = {
            let mut active = self.sessions.lock();
            match active.entry(session_id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(Arc::clone(&session));
                    false
                }
                std::collections::hash_map::Entry::Occupied(_) => true,
            }
        };
        if duplicate {
            let capture = session.recording.lock().pending_capture.take();
            return Box::pin(async move {
                if let Some(capture) = capture {
                    let _ = capture.discard().await;
                }
                Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "Omni dictation session already exists",
                ))
            });
        }
        let credentials = Arc::clone(&self.credentials);
        let recorder = Arc::clone(&self.recorder);
        let task_spawner = Arc::clone(&self.task_spawner);
        let usage_recorder = self
            .usage_recorder
            .clone()
            .or_else(|| context.usage_recorder());
        let cleanup = OmniSessionGuard::new(&self.sessions, &task_spawner, session_id, &session);
        Box::pin(async move {
            let mut cleanup = cleanup;
            let ready = tokio::select! {
                biased;
                _ = session.cancellation.cancelled() => Err(cancelled_omni_error()),
                result = build_omni_provider_with_task_spawner(
                    credentials.as_ref(), &context, Arc::clone(&task_spawner),
                ) => result,
            };
            let started = match ready {
                Ok(mut provider) if !session.cancellation.is_cancelled() => {
                    if let Some(usage_recorder) = usage_recorder {
                        let weak_session = Arc::downgrade(&session);
                        let fallback_purpose = omni_usage_purpose(&context);
                        attach_omni_usage_observer(
                            &mut provider,
                            usage_recorder,
                            &context.omni.provider_id,
                            Arc::new(move || {
                                weak_session
                                    .upgrade()
                                    .map(|live| omni_usage_purpose(&live.context.read()))
                                    .unwrap_or(fallback_purpose)
                            }),
                        );
                    }
                    let provider = session.provider.get_or_init(|| Arc::new(provider));
                    session.start_live(session_id, provider).await
                }
                Ok(_) => Err(cancelled_omni_error()),
                Err(error) => Err(error),
            };
            if let Err(error) = started {
                let _ = session.discard_pending_capture().await;
                return Err(error);
            }
            if context.audio_source == DictationAudioSource::External {
                session.discard_pending_capture().await?;
                if session.cancellation.is_cancelled() {
                    return Err(cancelled_omni_error());
                }
                cleanup.armed = false;
                return Ok(());
            }
            if session.cancellation.is_cancelled() {
                let _ = session.discard_pending_capture().await;
                return Err(cancelled_omni_error());
            }
            let consumer: Arc<dyn AudioConsumer> = pcm;
            let level_progress: Arc<dyn RecordingProgressSink> = Arc::new(OmniRecordingProgress {
                cancellation: Arc::clone(&session.cancellation),
                session_id,
                progress,
            });
            let recording = if has_capture {
                let capture = {
                    let mut state = session.recording.lock();
                    if session.cancellation.is_cancelled() {
                        None
                    } else {
                        state.pending_capture.take()
                    }
                };
                let Some(capture) = capture else {
                    let _ = session.discard_pending_capture().await;
                    return Err(cancelled_omni_error());
                };
                capture
                    .commit(session_id, context, consumer, level_progress)
                    .await?
            } else {
                recorder
                    .start(session_id, context, consumer, level_progress)
                    .await?
            };
            // An early stop or cancellation can precede a non-cooperative
            // recorder's reply. Attach it once to the same shared stop future.
            let early_stop = session.recording.lock().attach(recording);
            if let Some(stopping) = early_stop {
                let _ = stopping.await;
            }
            if session.cancellation.is_cancelled() {
                let (archive, stopping) = {
                    let mut state = session.recording.lock();
                    (state.archive.clone(), state.request_stop())
                };
                if let Some(stopping) = stopping {
                    let _ = stopping.await;
                }
                if !session.retain_failed_recording.load(Ordering::Acquire)
                    && session.context.read().output_target != DictationOutputTarget::QuickNote
                {
                    if let Some(archive) = archive.filter(|archive| archive.is_available()) {
                        let _ = archive.discard().await;
                    }
                }
                return Err(cancelled_omni_error());
            }
            cleanup.armed = false;
            Ok(())
        })
    }
}

type SharedOmniRecordingStop =
    futures_util::future::Shared<BoxFuture<'static, Result<(), BackendError>>>;

#[derive(Default)]
struct OmniRecordingState {
    pending_capture: Option<Box<dyn PendingAudioCapture>>,
    pending_discarded: Option<SharedOmniRecordingStop>,
    recording: Option<Box<dyn ActiveRecording>>,
    archive: Option<Arc<dyn crate::ports::RecordingArchive>>,
    stopped: Option<SharedOmniRecordingStop>,
    stop_requested: bool,
}

impl OmniRecordingState {
    fn discard_pending_capture(&mut self) -> Option<SharedOmniRecordingStop> {
        if let Some(discarding) = &self.pending_discarded {
            return Some(discarding.clone());
        }
        let capture = self.pending_capture.take()?;
        let discarding = futures_util::FutureExt::shared(capture.discard());
        self.pending_discarded = Some(discarding.clone());
        Some(discarding)
    }

    fn attach(&mut self, recording: Box<dyn ActiveRecording>) -> Option<SharedOmniRecordingStop> {
        self.archive = recording.archive();
        if self.stop_requested {
            let stopping = futures_util::FutureExt::shared(recording.stop());
            self.stopped = Some(stopping.clone());
            Some(stopping)
        } else {
            self.recording = Some(recording);
            None
        }
    }

    fn request_stop(&mut self) -> Option<SharedOmniRecordingStop> {
        self.stop_requested = true;
        if let Some(stopping) = &self.stopped {
            return Some(stopping.clone());
        }
        let recording = self.recording.take()?;
        let stopping = futures_util::FutureExt::shared(recording.stop());
        self.stopped = Some(stopping.clone());
        Some(stopping)
    }
}

pub(in crate::cloud_providers) struct OmniSession {
    context: RwLock<Arc<DictationContext>>,
    provider: std::sync::OnceLock<Arc<crate::omni::OmniProvider>>,
    pcm: Arc<OmniPcm>,
    recording: Mutex<OmniRecordingState>,
    pub(in crate::cloud_providers) cancellation: Arc<ProviderCancellation>,
    finishing: AtomicBool,
    retain_failed_recording: AtomicBool,
    progress: Arc<dyn EngineProgressSink>,
}

#[derive(Default)]
struct OmniPcm {
    bytes: Mutex<Vec<u8>>,
    received_bytes: AtomicU64,
    live: Mutex<Option<Arc<crate::omni::LiveOmniSession>>>,
}

impl OmniPcm {
    fn snapshot(&self) -> Vec<u8> {
        self.bytes.lock().clone()
    }

    fn duration_ms(&self) -> u64 {
        crate::asr::pcm::pcm_duration_ms_from_bytes(self.received_bytes.load(Ordering::Acquire))
    }

    fn append(&self, bytes: &mut Vec<u8>, pcm: &[u8]) {
        self.received_bytes
            .fetch_add(pcm.len() as u64, Ordering::AcqRel);
        if let Some(live) = self.live.lock().as_ref() {
            live.consume_pcm_chunk(pcm);
        } else {
            bytes.extend_from_slice(pcm);
        }
    }
}

impl AudioConsumer for OmniPcm {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        let mut bytes = self.bytes.lock();
        self.append(&mut bytes, pcm);
    }
}

impl OmniSession {
    async fn discard_pending_capture(&self) -> Result<(), BackendError> {
        let discarding = self.recording.lock().discard_pending_capture();
        if let Some(discarding) = discarding {
            discarding.await?;
        }
        Ok(())
    }

    async fn start_live(
        &self,
        session_id: SessionId,
        provider: &crate::omni::OmniProvider,
    ) -> Result<(), BackendError> {
        if self.context.read().recording.transcribe_after_stop {
            return Ok(());
        }
        let partials = Arc::new(OmniLivePreview {
            session_id,
            progress: Arc::clone(&self.progress),
            cancellation: Arc::clone(&self.cancellation),
            composition: provider.is_realtime(),
        });
        let (system_prompt, document_permit) = if provider.is_realtime() {
            let context = self.context.read();
            (
                build_realtime_omni_prompt(&context),
                context.document_request_permit(),
            )
        } else {
            (String::new(), None)
        };
        let live = tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => return Err(cancelled_omni_error()),
            result = crate::host_document::permission::dispatch(
                document_permit,
                provider.start_live_transcription(&system_prompt, partials),
            ) => result?.map_err(crate::polish::LLMError::into_backend)?,
        };
        *self.pcm.live.lock() = live;
        if self.cancellation.is_cancelled() {
            if let Some(live) = self.pcm.live.lock().as_ref() {
                live.cancel();
            }
            return Err(cancelled_omni_error());
        }
        Ok(())
    }
}

struct OmniLivePreview {
    session_id: SessionId,
    progress: Arc<dyn EngineProgressSink>,
    cancellation: Arc<ProviderCancellation>,
    composition: bool,
}

/// Remove a registered Live session even when its caller drops a start/finish future.
struct OmniSessionGuard {
    sessions: Arc<Mutex<HashMap<SessionId, Arc<OmniSession>>>>,
    task_spawner: Arc<dyn TaskSpawner>,
    session_id: SessionId,
    session: Arc<OmniSession>,
    armed: bool,
}

impl OmniSessionGuard {
    fn new(
        sessions: &Arc<Mutex<HashMap<SessionId, Arc<OmniSession>>>>,
        task_spawner: &Arc<dyn TaskSpawner>,
        session_id: SessionId,
        session: &Arc<OmniSession>,
    ) -> Self {
        Self {
            sessions: Arc::clone(sessions),
            task_spawner: Arc::clone(task_spawner),
            session_id,
            session: Arc::clone(session),
            armed: true,
        }
    }
}

impl Drop for OmniSessionGuard {
    fn drop(&mut self) {
        if self.armed {
            self.session.cancellation.cancel();
            let discarding = self
                .session
                .recording
                .lock()
                .discard_pending_capture()
                .filter(|discarding| discarding.peek().is_none());
            if let Some(discarding) = discarding {
                self.task_spawner.spawn(Box::pin(async move {
                    let _ = discarding.await;
                }));
            }
            remove_omni_session(&self.sessions, self.session_id, &self.session);
        }
    }
}

impl TextStreamSink for OmniLivePreview {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
        if self.cancellation.is_cancelled() {
            return Err(cancelled_omni_error());
        }
        let event = if self.composition {
            if !self
                .progress
                .dictation_references(self.session_id)
                .is_empty()
            {
                return Ok(());
            }
            EngineProgress::PolishDelta(crate::PolishDelta {
                text: chunk.text,
                offset: chunk.offset,
                is_final: false,
            })
        } else {
            EngineProgress::TranscriptDelta(crate::TranscriptDelta {
                text: chunk.text,
                offset: chunk.offset,
                is_final: false,
            })
        };
        self.progress.publish(self.session_id, event)
    }
}

struct OmniRecordingProgress {
    cancellation: Arc<ProviderCancellation>,
    session_id: SessionId,
    progress: Arc<dyn EngineProgressSink>,
}

impl RecordingProgressSink for OmniRecordingProgress {
    fn startup_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        self.progress.publish(
            self.session_id,
            EngineProgress::RecordingLevel {
                elapsed_ms,
                level: level.clamp(0.0, 1.0),
            },
        )
    }

    fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
        match event {
            crate::ports::RecordingEvent::Level { elapsed_ms, level } => {
                self.publish_level(elapsed_ms, level)
            }
            crate::ports::RecordingEvent::SmartMic(status) => self
                .progress
                .publish(self.session_id, EngineProgress::SmartMic(status)),
            crate::ports::RecordingEvent::LimitReached => self
                .progress
                .publish(self.session_id, EngineProgress::RecordingLimitReached),
            crate::ports::RecordingEvent::Fatal(error) => self
                .progress
                .publish(self.session_id, EngineProgress::RecordingFault(error)),
        }
    }
}

impl DictationEngine for SharedOmniDictationEngine {
    fn arm_audio_capture(
        &self,
        request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        self.recorder.arm_capture(request)
    }

    fn start_with_audio_capture(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
        capture: Box<dyn PendingAudioCapture>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.start_session(session_id, context, progress, Some(capture))
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.start_session(session_id, context, progress, None)
    }

    fn stop_recording(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let session = self.sessions.lock().get(&session_id).cloned();
        Box::pin(async move {
            let Some(session) = session else {
                return Ok(false);
            };
            let stopping = session.recording.lock().request_stop();
            if let Some(stopping) = stopping {
                stopping.await?;
            }
            Ok(true)
        })
    }

    fn finish(
        &self,
        session_id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        let session = self.sessions.lock().get(&session_id).cloned();
        let sessions = Arc::clone(&self.sessions);
        let task_spawner = Arc::clone(&self.task_spawner);
        Box::pin(async move {
            let Some(session) = session else {
                return Err(EngineFailure::from(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation session is not active",
                )));
            };
            let Some(provider) = session.provider.get().cloned() else {
                return Err(EngineFailure::from(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation session is not active",
                )));
            };
            if session.finishing.swap(true, Ordering::AcqRel) {
                return Err(EngineFailure::from(BackendError::new(
                    BackendErrorCode::Busy,
                    "Omni dictation session is already finishing",
                )));
            }
            let _cleanup = OmniSessionGuard::new(&sessions, &task_spawner, session_id, &session);
            let context = Arc::clone(&session.context.read());
            let (archive, stopping) = {
                let mut state = session.recording.lock();
                (state.archive.clone(), state.request_stop())
            };
            if context.audio_source == DictationAudioSource::Microphone && stopping.is_none() {
                return Err(EngineFailure::from(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni recording is not ready",
                )));
            }
            let duration_ms = session.pcm.duration_ms();
            if let Some(stopping) = stopping {
                if let Err(error) = stopping.await {
                    remove_omni_session(&sessions, session_id, &session);
                    let mut failure = EngineFailure::new(error, EngineFailureStage::Transcribing);
                    failure.duration_ms = Some(duration_ms);
                    failure.has_audio_recording = archive.as_ref().map(|item| item.is_available());
                    return Err(failure);
                }
            }
            let duration_ms = session.pcm.duration_ms();
            if session.cancellation.is_cancelled() {
                remove_omni_session(&sessions, session_id, &session);
                return Err(EngineFailure::from(cancelled_omni_error()));
            }
            let live = session.pcm.live.lock().clone();
            let is_live = live.is_some();
            let live_transcription = is_live && !provider.is_realtime();
            let stage = if live_transcription {
                EngineStage::Transcribing
            } else {
                EngineStage::Polishing
            };
            progress
                .publish(session_id, EngineProgress::Stage(stage))
                .map_err(EngineFailure::from)?;
            let pcm = if is_live {
                Vec::new()
            } else {
                session.pcm.snapshot()
            };
            let wav = if is_live {
                Vec::new()
            } else {
                crate::asr::wav::encode_wav_16k_mono(
                    &pcm.as_chunks::<2>()
                        .0
                        .iter()
                        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]))
                        .collect::<Vec<_>>(),
                )
            };
            let transcription_only = provider.is_transcription_only();
            if !is_live
                && !transcription_only
                && !crate::silence_auto_stop::pcm_contains_speech(&pcm)
            {
                remove_omni_session(&sessions, session_id, &session);
                let error = BackendError::empty_transcript();
                let mut failure = EngineFailure::new(error, EngineFailureStage::Transcribing);
                failure.duration_ms = Some(duration_ms);
                failure.has_audio_recording = archive.as_ref().map(|item| item.is_available());
                return Err(failure);
            }
            let document_permit = if transcription_only {
                None
            } else {
                context.document_request_permit()
            };
            let references = progress.dictation_references(session_id);
            let request_materials = crate::dictation_references::PreparedMaterials::new(
                "",
                references.clone(),
                duration_ms,
            );
            // Live Realtime finalization sends no separate user-text input.
            // Keep captured references on the local placement path in that mode.
            let model_accepts_materials =
                !transcription_only && (!is_live || !provider.is_realtime());
            let sends_materials = model_accepts_materials && !request_materials.is_empty();
            let (system_prompt, omni_user_prompt) = if transcription_only {
                Default::default()
            } else if provider.is_realtime() {
                (build_realtime_omni_prompt(&context), String::new())
            } else {
                context.effective_omni_prompts(sends_materials)
            };
            let user_text = if sends_materials {
                if omni_user_prompt.is_empty() {
                    request_materials.model_input.clone()
                } else {
                    format!("{omni_user_prompt}\n\n{}", request_materials.model_input)
                }
            } else {
                omni_user_prompt.clone()
            };
            let offset = Arc::new(AtomicU64::new(0));
            let publish_error: Arc<Mutex<Option<BackendError>>> = Arc::new(Mutex::new(None));
            let sink = Arc::clone(&progress);
            let stream_offset = Arc::clone(&offset);
            let stream_error = Arc::clone(&publish_error);
            let publish_live = move |text: String| {
                if stream_error.lock().is_some() {
                    return;
                }
                let offset = stream_offset.fetch_add(text.chars().count() as u64, Ordering::AcqRel);
                if let Err(error) = sink.publish(
                    session_id,
                    EngineProgress::PolishDelta(crate::PolishDelta {
                        text,
                        offset,
                        is_final: false,
                    }),
                ) {
                    *stream_error.lock() = Some(error);
                }
            };
            let echo = Arc::new(PromptEcho::new(&[&system_prompt, &omni_user_prompt]));
            let stream = Arc::new(Mutex::new(OmniDictationStream::new(
                context.polish.translation_active,
                Arc::clone(&echo),
            )));
            let on_delta = {
                let publish_live = publish_live.clone();
                let stream = Arc::clone(&stream);
                move |delta: &str| {
                    if sends_materials {
                        return;
                    }
                    let text = stream.lock().push(delta);
                    if !text.is_empty() {
                        publish_live(text);
                    }
                }
            };
            let cancellation_for_stream = Arc::clone(&session.cancellation);
            let stream_error_for_cancel = Arc::clone(&publish_error);
            let should_cancel = move || {
                cancellation_for_stream.is_cancelled() || stream_error_for_cancel.lock().is_some()
            };
            let cancellation = Arc::clone(&session.cancellation);
            let started = Instant::now();
            let result = tokio::select! {
                biased;
                _ = cancellation.cancelled() => Err(cancelled_omni_error()),
                result = async {
                    if let Some(live) = live {
                        crate::host_document::permission::dispatch(
                            document_permit,
                            live.finish(&system_prompt),
                        ).await?.map(|transcript| transcript.text).map_err(|error| match error {
                            crate::omni::LiveOmniError::Transcription(error) => map_asr_error(error),
                            crate::omni::LiveOmniError::Composition(error) => crate::polish::LLMError::into_backend(error),
                        })
                    } else {
                        crate::host_document::permission::dispatch(document_permit, provider.complete_streaming(
                            &system_prompt, &user_text, Some(&wav), on_delta, should_cancel,
                        )).await?.map_err(crate::polish::LLMError::into_backend)
                    }
                } => result,
            };
            let polish_ms = Some(started.elapsed().as_millis() as u64);
            if result.is_ok() && !sends_materials {
                let tail = stream.lock().finish();
                if !tail.is_empty() {
                    publish_live(tail);
                }
            }
            if let Some(error) = publish_error.lock().take() {
                remove_omni_session(&sessions, session_id, &session);
                let mut failure = EngineFailure::new(error, EngineFailureStage::Polishing);
                failure.duration_ms = Some(duration_ms);
                failure.polish_ms = polish_ms;
                failure.has_audio_recording = archive.as_ref().map(|item| item.is_available());
                return Err(failure);
            }
            let live_text = (!sends_materials)
                .then(|| stream.lock().live_text())
                .flatten();
            let result = result.map(|output| {
                if transcription_only {
                    (live_text.unwrap_or_else(|| output.trim().to_string()), None)
                } else {
                    finalize_omni_output(
                        &output,
                        context.polish.translation_active,
                        live_text,
                        &echo,
                    )
                }
            });
            let (output, source_text) = match result {
                Ok((output, source_text)) if !output.trim().is_empty() => (output, source_text),
                Ok(_) => {
                    remove_omni_session(&sessions, session_id, &session);
                    let mut failure = EngineFailure::new(
                        BackendError::empty_transcript(),
                        EngineFailureStage::Transcribing,
                    );
                    failure.duration_ms = Some(duration_ms);
                    failure.polish_ms = polish_ms;
                    failure.has_audio_recording = archive.as_ref().map(|item| item.is_available());
                    return Err(failure);
                }
                Err(error) => {
                    remove_omni_session(&sessions, session_id, &session);
                    let mut failure = EngineFailure::new(error, EngineFailureStage::Polishing);
                    failure.duration_ms = Some(duration_ms);
                    failure.polish_ms = polish_ms;
                    failure.has_audio_recording = archive.as_ref().map(|item| item.is_available());
                    return Err(failure);
                }
            };
            if session.cancellation.is_cancelled() {
                return Err(EngineFailure::from(cancelled_omni_error()));
            }
            if live_transcription {
                progress
                    .publish(session_id, EngineProgress::Stage(EngineStage::Polishing))
                    .map_err(EngineFailure::from)?;
            }
            if !context.recording.archive_successful_recording {
                if let Some(archive) = archive.as_ref() {
                    if archive.is_available() {
                        let _ = archive.discard().await;
                    }
                }
            }
            if session.cancellation.is_cancelled() {
                return Err(EngineFailure::from(cancelled_omni_error()));
            }
            let speech = request_materials.speech_only(&output);
            let materials = crate::dictation_references::PreparedMaterials::new(
                &speech,
                references,
                duration_ms,
            );
            let (polish_failed, output) = if sends_materials {
                let (reconciled, ok) = materials.reconcile_output(output, duration_ms);
                (!ok, reconciled)
            } else {
                (false, materials.raw_fallback_text())
            };
            progress
                .publish(
                    session_id,
                    EngineProgress::PolishDelta(crate::PolishDelta {
                        text: materials.display(&output),
                        offset: 0,
                        is_final: true,
                    }),
                )
                .map_err(EngineFailure::from)?;
            let has_audio_recording = archive.as_ref().map(|item| item.is_available());
            remove_omni_session(&sessions, session_id, &session);
            Ok(EngineResult {
                corrections_applied: false,
                raw_text: source_text.clone().unwrap_or(speech),
                asr_transcript: None,
                polished_text: output,
                polish_source: source_text,
                asr_call_label: None,
                llm_call_label: None,
                duration_ms,
                provider_failure: None,
                polish_failed,
                asr_ms: None,
                polish_ms,
                has_audio_recording,
            })
        })
    }

    fn update_context(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.sessions.lock().get(&session_id).cloned();
        Box::pin(async move {
            let session = session.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation session is not active",
                )
            })?;
            let provider = session.provider.get().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation session is not active",
                )
            })?;
            if session.finishing.load(Ordering::Acquire) || session.cancellation.is_cancelled() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation context can only change before finalization",
                ));
            }
            validate_omni_context(provider, &context)?;
            *session.context.write() = context;
            Ok(())
        })
    }

    fn feed_audio(&self, session_id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
        if pcm.is_empty() || !pcm.len().is_multiple_of(2) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "external PCM must contain complete signed 16-bit samples",
            ));
        }
        let session = self
            .sessions
            .lock()
            .get(&session_id)
            .cloned()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation session is not active",
                )
            })?;
        if session.provider.get().is_none() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "Omni dictation session is not active",
            ));
        }
        if session.context.read().audio_source != DictationAudioSource::External {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "Omni dictation session does not use external audio",
            ));
        }
        let (elapsed_ms, level) = {
            let mut bytes = session.pcm.bytes.lock();
            if session.finishing.load(Ordering::Acquire) || session.cancellation.is_cancelled() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Omni dictation session no longer accepts external audio",
                ));
            }
            session.pcm.append(&mut bytes, pcm);
            (
                session.pcm.duration_ms(),
                crate::external_audio::pcm_i16_le_rms(pcm),
            )
        };
        session.progress.publish(
            session_id,
            EngineProgress::RecordingLevel { elapsed_ms, level },
        )
    }

    fn retain_failed_recording(&self, session_id: SessionId) -> Option<Arc<dyn RecordingArchive>> {
        let session = self.sessions.lock().get(&session_id).cloned()?;
        if session.context.read().output_target == DictationOutputTarget::CloudNote {
            return None;
        }
        session
            .retain_failed_recording
            .store(true, Ordering::Release);
        let archive = session.recording.lock().archive.clone();
        archive
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.sessions.lock().get(&session_id).cloned();
        let sessions = Arc::clone(&self.sessions);
        let task_spawner = Arc::clone(&self.task_spawner);
        Box::pin(async move {
            let Some(session) = session else {
                return Ok(());
            };
            let _cleanup = OmniSessionGuard::new(&sessions, &task_spawner, session_id, &session);
            session.cancellation.cancel();
            if let Some(live) = session.pcm.live.lock().as_ref() {
                live.cancel();
            }
            let (pending_discarding, archive, stopping) = {
                let mut state = session.recording.lock();
                (
                    state.discard_pending_capture(),
                    state.archive.clone(),
                    state.request_stop(),
                )
            };
            if let Some(discarding) = pending_discarding {
                discarding.await?;
            }
            if let Some(stopping) = stopping {
                stopping.await?;
            }
            let output_target = session.context.read().output_target;
            if let Some(archive) = archive {
                if session.retain_failed_recording.load(Ordering::Acquire) {
                    if output_target != DictationOutputTarget::QuickNote
                        && output_target != DictationOutputTarget::CloudNote
                        && archive.is_available()
                    {
                        let _ = archive.demote_to_ordinary_recording().await;
                    }
                } else if output_target != DictationOutputTarget::QuickNote
                    && archive.is_available()
                {
                    let _ = archive.discard().await;
                }
            }
            remove_omni_session(&sessions, session_id, &session);
            Ok(())
        })
    }
}

fn remove_omni_session(
    sessions: &Arc<Mutex<HashMap<SessionId, Arc<OmniSession>>>>,
    session_id: SessionId,
    expected: &Arc<OmniSession>,
) {
    if let Some(live) = expected.pcm.live.lock().as_ref() {
        live.cancel();
    }
    let mut sessions = sessions.lock();
    if sessions
        .get(&session_id)
        .is_some_and(|current| Arc::ptr_eq(current, expected))
    {
        sessions.remove(&session_id);
    }
}

#[cfg(test)]
mod tests;
