//! Shared dictation pipeline orchestration.
//!
//! The pipeline owns provider/recorder ordering, terminal progress events and
//! cancellation guards. Native hosts only implement the narrow ports from
//! [`crate::ports`]; they never duplicate session or fallback decisions.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use futures_util::future::{BoxFuture, Shared};
use futures_util::FutureExt;

use crate::dictation_context::{DictationContext, DictationOutputTarget};
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{
    ActiveRecording, AudioCapture, AudioConsumer, AudioRecorder, CaptureStartRequest, CapturedPcm,
    DictationEngine, EngineFailure, EngineFailureStage, EngineProgress, EngineProgressSink,
    EngineResult, EngineStage, PendingAudioCapture, PreparedTranscription, RecordingArchive,
    RecordingProgressSink, TextPolisher, TextStreamChunk, TextStreamSink, TranscriptionEngine,
    TranscriptionSession, VoiceCapture,
};
use crate::types::{PolishDelta, SessionId, TranscriptDelta};

// Keep one MiB for PCM callbacks that arrive while the host handles the stop request.
const MAX_BUFFERED_TRANSCRIPTION_PCM_BYTES: usize = 128 * 1024 * 1024;
const BUFFERED_TRANSCRIPTION_STOP_HEADROOM_BYTES: usize = 1024 * 1024;
const BUFFERED_TRANSCRIPTION_STOP_THRESHOLD_BYTES: usize =
    MAX_BUFFERED_TRANSCRIPTION_PCM_BYTES - BUFFERED_TRANSCRIPTION_STOP_HEADROOM_BYTES;
const BUFFERED_TRANSCRIPTION_FORWARD_CHUNK_BYTES: usize = 64 * 1024;
const MIN_VALID_PCM_BYTES: u64 = 3_200;
const STABLE_SPILL_THRESHOLD_BYTES: usize = 8 * 1024 * 1024;

#[cfg(test)]
mod long_recording_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolishFailurePolicy {
    Fail,
    UseRawText,
}

pub struct PipelineDictationEngine {
    recorder: Arc<dyn AudioRecorder>,
    transcription: Arc<dyn TranscriptionEngine>,
    polisher: Arc<dyn TextPolisher>,
    polish_failure_policy: PolishFailurePolicy,
    local_startup_spawner: Option<Arc<dyn crate::TaskSpawner>>,
    async_startup_spawner: Option<Arc<dyn crate::TaskSpawner>>,
    sessions: Arc<Mutex<HashMap<SessionId, Arc<PipelineSession>>>>,
    pending_captures: Arc<Mutex<HashMap<u64, Box<dyn PendingAudioCapture>>>>,
    #[cfg(test)]
    replay_pacing: bool,
}

// A partially polled credential read must survive a faster microphone open.
// All attach/finish callers share this session's single preparation.
type PreparingTranscription =
    Shared<BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>>>;

struct CaptureFirstPreparation {
    ready: PreparingTranscription,
}

impl CaptureFirstPreparation {
    fn prepare(&self) -> PreparingTranscription {
        self.ready.clone()
    }
}

impl PreparedTranscription for CaptureFirstPreparation {
    fn start(
        &self,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let ready = self.prepare();
        Box::pin(async move { ready.await?.start(partials).await })
    }
}

struct PipelineSession {
    context: RwLock<Arc<DictationContext>>,
    cancelled: AtomicBool,
    finishing: AtomicBool,
    transcription_finished: AtomicBool,
    transcription_cancelled: AtomicBool,
    polishing: AtomicBool,
    polisher_cancelled: AtomicBool,
    recording_fault: Mutex<Option<BackendError>>,
    retain_failed_recording: AtomicBool,
    resources: Mutex<PipelineResources>,
}

type RecordingStop = Shared<BoxFuture<'static, Result<(), BackendError>>>;

// Early stop, finalization and cancellation must join the same native close.
struct PipelineRecording {
    recording: Option<Box<dyn ActiveRecording>>,
    archive: Option<Arc<dyn RecordingArchive>>,
    stopped: Option<RecordingStop>,
}

impl PipelineRecording {
    fn new(recording: Box<dyn ActiveRecording>) -> Self {
        Self {
            archive: recording.archive(),
            recording: Some(recording),
            stopped: None,
        }
    }

    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive.clone()
    }

    fn stop_recording(&mut self) -> RecordingStop {
        self.stopped
            .get_or_insert_with(|| {
                self.recording
                    .take()
                    .expect("pipeline recording is available until stop begins")
                    .stop()
                    .shared()
            })
            .clone()
    }

    fn stop(mut self) -> RecordingStop {
        self.stop_recording()
    }
}

#[derive(Default)]
struct PipelineResources {
    recording: Option<PipelineRecording>,
    stop_recording_requested: bool,
    transcription: Option<Arc<dyn TranscriptionSession>>,
    buffered: Option<Arc<BufferedTranscriptionSession>>,
    prepared: Option<Arc<dyn PreparedTranscription>>,
}

impl PipelineSession {
    fn new(context: Arc<DictationContext>) -> Self {
        Self {
            context: RwLock::new(context),
            cancelled: AtomicBool::new(false),
            finishing: AtomicBool::new(false),
            transcription_finished: AtomicBool::new(false),
            transcription_cancelled: AtomicBool::new(false),
            polishing: AtomicBool::new(false),
            polisher_cancelled: AtomicBool::new(false),
            recording_fault: Mutex::new(None),
            retain_failed_recording: AtomicBool::new(false),
            resources: Mutex::new(PipelineResources::default()),
        }
    }

    fn context(&self) -> Arc<DictationContext> {
        Arc::clone(&self.context.read().expect("pipeline context lock poisoned"))
    }

    fn update_context(&self, context: Arc<DictationContext>) -> Result<(), BackendError> {
        if self.finishing.load(Ordering::Acquire) || self.cancelled.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "dictation pipeline context can only change before finalization",
            ));
        }
        *self
            .context
            .write()
            .expect("pipeline context lock poisoned") = context;
        Ok(())
    }
}

impl PipelineDictationEngine {
    pub fn new(
        recorder: Arc<dyn AudioRecorder>,
        transcription: Arc<dyn TranscriptionEngine>,
        polisher: Arc<dyn TextPolisher>,
    ) -> Self {
        Self {
            recorder,
            transcription,
            polisher,
            polish_failure_policy: PolishFailurePolicy::UseRawText,
            local_startup_spawner: None,
            async_startup_spawner: None,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            pending_captures: Arc::new(Mutex::new(HashMap::new())),
            #[cfg(test)]
            replay_pacing: true,
        }
    }

    #[cfg(test)]
    fn without_replay_pacing(mut self) -> Self {
        self.replay_pacing = false;
        self
    }

    fn replay_pacing_enabled(&self) -> bool {
        #[cfg(test)]
        {
            self.replay_pacing
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    /// Once capture is running, local model loading or waiting for its native
    /// executor must not hold the public session in Starting: Stop must release
    /// the microphone before inference is ready.
    /// Cloud routes and stable (record-first) mode keep their existing behavior.
    pub fn with_local_startup_spawner(mut self, spawner: Arc<dyn crate::TaskSpawner>) -> Self {
        self.local_startup_spawner = Some(spawner);
        self
    }

    /// Once microphone capture is live, move both local and cloud streaming ASR
    /// preparation/connection to a background task so the session enters
    /// `Recording` immediately while `BufferedTranscriptionSession` buffers
    /// incoming PCM losslessly.
    pub fn with_async_startup_spawner(mut self, spawner: Arc<dyn crate::TaskSpawner>) -> Self {
        self.async_startup_spawner = Some(Arc::clone(&spawner));
        self.local_startup_spawner = Some(spawner);
        self
    }

    pub fn with_polish_failure_policy(mut self, policy: PolishFailurePolicy) -> Self {
        self.polish_failure_policy = policy;
        self
    }
}

impl DictationEngine for PipelineDictationEngine {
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
        let generation = context.recording.capture_generation;
        let external_audio =
            context.audio_source == crate::dictation_context::DictationAudioSource::External;
        let pending_captures = Arc::clone(&self.pending_captures);
        let start = self.start(session_id, context, progress);
        Box::pin(async move {
            if external_audio {
                let _ = capture.discard().await;
                return start.await;
            }
            let Some(generation) = generation else {
                let _ = capture.discard().await;
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "provisional capture is missing its physical generation",
                ));
            };
            let replaced = pending_captures
                .lock()
                .expect("pending capture lock poisoned")
                .insert(generation, capture);
            if let Some(replaced) = replaced {
                let _ = replaced.discard().await;
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "a provisional capture already owns this physical generation",
                ));
            }
            let result = start.await;
            if result.is_err() {
                let _ = discard_pending_capture(&pending_captures, generation).await;
            }
            result
        })
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let recorder = Arc::clone(&self.recorder);
        let transcription_engine = Arc::clone(&self.transcription);
        let sessions = Arc::clone(&self.sessions);
        let pending_captures = Arc::clone(&self.pending_captures);
        let async_startup_spawner = self.async_startup_spawner.clone();
        let local_startup_spawner = self.local_startup_spawner.clone().filter(|_| {
            crate::dictation_context::is_local_asr_provider(&context.asr.provider_type)
        });
        Box::pin(async move {
            let session = Arc::new(PipelineSession::new(Arc::clone(&context)));
            {
                let mut active = sessions.lock().expect("pipeline session lock poisoned");
                match active.entry(session_id) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(Arc::clone(&session));
                    }
                    std::collections::hash_map::Entry::Occupied(_) => {
                        return Err(BackendError::new(
                            BackendErrorCode::Busy,
                            "dictation pipeline session already exists",
                        ));
                    }
                }
            }

            let preparing_context = Arc::clone(&context);
            let preparation = Arc::new(CaptureFirstPreparation {
                ready: async move {
                    transcription_engine
                        .prepare(session_id, preparing_context)
                        .await
                }
                .boxed()
                .shared(),
            });
            let prepared: Arc<dyn PreparedTranscription> = preparation.clone();
            if session.cancelled.load(Ordering::Acquire) {
                remove_session(&sessions, session_id, &session);
                return Err(cancelled_error(
                    "dictation cancelled while preparing the provider",
                ));
            }
            let stable = context.recording.transcribe_after_stop;
            let spill_to_archive = stable && context.recording.archive_processed;
            let has_local_fallback = context.asr_fallback.is_some();
            let has_asr_backups = context.recording.archive_processed && context.can_retry_asr();
            let primary_asr_type = context.asr.provider_type.clone();
            let backup_handles = move |error: &BackendError| {
                has_asr_backups
                    && crate::channel_failover::asr_failure_allows_backup(&primary_asr_type, error)
            };
            let transcript_partials: Arc<dyn TextStreamSink> = if stable {
                Arc::new(DiscardTextStream)
            } else {
                Arc::new(TranscriptProgressForwarder {
                    session_id,
                    progress: Arc::clone(&progress),
                })
            };
            let recording_progress: Arc<dyn RecordingProgressSink> =
                Arc::new(RecordingProgressForwarder {
                    session_id,
                    session: Arc::downgrade(&session),
                    progress: Arc::clone(&progress),
                });
            let buffered = Arc::new(BufferedTranscriptionSession::new(
                prepared,
                transcript_partials,
                Arc::clone(&recording_progress),
            ));
            let registered = {
                let mut resources = session
                    .resources
                    .lock()
                    .expect("pipeline resource lock poisoned");
                if session.cancelled.load(Ordering::Acquire) {
                    false
                } else {
                    let transcription: Arc<dyn TranscriptionSession> = buffered.clone();
                    resources.transcription = Some(transcription);
                    resources.buffered = Some(Arc::clone(&buffered));
                    resources.prepared = Some(buffered.prepared());
                    true
                }
            };
            if !registered {
                let _ = buffered.cancel().await;
                remove_session(&sessions, session_id, &session);
                return Err(cancelled_error(
                    "dictation cancelled before the recorder started",
                ));
            }

            let audio_consumer: Arc<dyn AudioConsumer> = buffered.clone();
            let pending = context.recording.capture_generation.and_then(|generation| {
                pending_captures
                    .lock()
                    .expect("pending capture lock poisoned")
                    .remove(&generation)
            });
            let pending = if context.audio_source
                == crate::dictation_context::DictationAudioSource::External
            {
                if let Some(capture) = pending {
                    let _ = capture.discard().await;
                }
                None
            } else {
                pending
            };
            let connect = |spawner: &dyn crate::TaskSpawner| {
                let backup_handles = backup_handles.clone();
                let started = std::time::Instant::now();
                let attaching = buffered.attach();
                let session = Arc::clone(&session);
                spawner.spawn(Box::pin(async move {
                    let result = attaching.await;
                    log::info!("[audio-startup] session={session_id} phase=asr_attached ok={} duration_us={}",
                        result.is_ok(), started.elapsed().as_micros());
                    if let Err(error) = result {
                        if (has_local_fallback || backup_handles(&error))
                            && !session.cancelled.load(Ordering::Acquire)
                        {
                            log::warn!(
                                "[dictation] cloud ASR startup failed; keeping capture for replay: {error}"
                            );
                        } else if !session.cancelled.load(Ordering::Acquire)
                            && !session.finishing.load(Ordering::Acquire)
                        {
                            // Keep capture alive so stop -> finish can retry from the WAV
                            // archive or persist a recoverable failed history entry instead
                            // of locking the hotkey in DictationPhase::Failed.
                            log::warn!(
                                "[dictation] async ASR startup failed; retaining capture for stop/recovery: {error}"
                            );
                        }
                    }
                }));
            };
            let warm_cloud = async_startup_spawner.is_some()
                && !stable
                && context.audio_source
                    == crate::dictation_context::DictationAudioSource::Microphone
                && crate::SHARED_CLOUD_ASR_PROVIDER_TYPES
                    .contains(&context.asr.provider_type.as_str());
            // A staged capture already owns the open microphone. Start its
            // connection while the recorder installs the archive and sinks.
            let connecting = warm_cloud
                && pending.is_some()
                && context
                    .recording
                    .feedback
                    .allows_early_capture(context.recording.low_latency);
            let mut opening = match pending {
                Some(capture) => capture.commit(
                    session_id,
                    Arc::clone(&context),
                    Arc::clone(&audio_consumer),
                    Arc::clone(&recording_progress),
                ),
                None => recorder.start(session_id, context, audio_consumer, recording_progress),
            };
            let opening_at = std::time::Instant::now();
            let recording = if connecting {
                connect(
                    async_startup_spawner
                        .as_deref()
                        .expect("asynchronous cloud start"),
                );
                opening.await
            } else if warm_cloud {
                // Cold open gets the first poll. Only the read-only provider
                // snapshot can overlap it. A failed open never connects.
                tokio::select! {
                    biased;
                    result = &mut opening => result,
                    _ = preparation.prepare() => opening.await,
                }
            } else {
                opening.await
            };
            log::info!(
                "[audio-startup] session={session_id} phase=capture_open ok={} duration_us={}",
                recording.is_ok(),
                opening_at.elapsed().as_micros()
            );
            let recording = match recording {
                Ok(recording) => recording,
                Err(error) => {
                    let _ = cancel_transcription_once(&session, Arc::clone(&buffered)).await;
                    remove_session(&sessions, session_id, &session);
                    return Err(error);
                }
            };
            if spill_to_archive {
                if let Some(archive) = recording
                    .archive()
                    .filter(|archive| archive.is_available() && archive.write_error().is_none())
                {
                    buffered.enable_archive_spill(archive);
                }
            }

            let mut recording = Some(PipelineRecording::new(recording));
            let stopping = {
                let mut resources = session
                    .resources
                    .lock()
                    .expect("pipeline resource lock poisoned");
                if !session.cancelled.load(Ordering::Acquire) {
                    resources.recording = recording.take();
                }
                if resources.stop_recording_requested {
                    resources
                        .recording
                        .as_mut()
                        .map(PipelineRecording::stop_recording)
                } else {
                    None
                }
            };
            if let Some(recording) = recording {
                let stop_result = recording.stop().await;
                let cancel_result =
                    cancel_transcription_once(&session, Arc::clone(&buffered)).await;
                remove_session(&sessions, session_id, &session);
                stop_result?;
                cancel_result?;
                return Err(cancelled_error(
                    "dictation cancelled while the recorder was starting",
                ));
            }
            // No provider preparation, configuration I/O or network work may
            // delay opening/promoting the microphone. The existing bounded
            // transcription buffer retains the captured prefix during prepare/attach.
            if let Err(error) = progress.publish(session_id, EngineProgress::CaptureReady) {
                let recording = session
                    .resources
                    .lock()
                    .expect("pipeline resource lock poisoned")
                    .recording
                    .take();
                if let Some(recording) = recording {
                    let _ = recording.stop().await;
                }
                let _ = cancel_transcription_once(&session, Arc::clone(&buffered)).await;
                remove_session(&sessions, session_id, &session);
                return Err(error);
            }
            if let Some(stopping) = stopping {
                // finish() retains the archive and reports any native stop failure.
                let _ = stopping.await;
            }
            if let Some(spawner) = async_startup_spawner {
                if !stable {
                    if !connecting {
                        connect(spawner.as_ref());
                    }
                } else {
                    let preparation = Arc::clone(&preparation);
                    spawner.spawn(Box::pin(async move {
                        let _ = preparation.prepare().await;
                    }));
                }
            } else {
                let preparation_result = preparation.prepare().await;
                let recoverable = preparation_result.as_ref().is_err_and(&backup_handles);
                if (preparation_result.is_err() && !recoverable)
                    || session.cancelled.load(Ordering::Acquire)
                {
                    let recording = session
                        .resources
                        .lock()
                        .expect("pipeline resource lock poisoned")
                        .recording
                        .take();
                    if let Some(recording) = recording {
                        let _ = recording.stop().await;
                    }
                    let _ = cancel_transcription_once(&session, Arc::clone(&buffered)).await;
                    remove_session(&sessions, session_id, &session);
                    return Err(if session.cancelled.load(Ordering::Acquire) {
                        cancelled_error("dictation cancelled while preparing the provider")
                    } else {
                        preparation_result.err().expect("preparation failed")
                    });
                }
                if let Some(spawner) = local_startup_spawner.filter(|_| !stable) {
                    let attaching = buffered.attach();
                    let session = Arc::clone(&session);
                    spawner.spawn(Box::pin(async move {
                        if let Err(error) = attaching.await {
                            if !session.cancelled.load(Ordering::Acquire)
                                && !session.finishing.load(Ordering::Acquire)
                            {
                                log::warn!(
                                    "[dictation] local ASR startup failed; retaining capture for stop/recovery: {error}"
                                );
                            }
                        }
                    }));
                } else if !stable {
                    if let Err(error) = buffered.attach().await {
                        // Keep capturing for replay; the buffer retains the cloud error.
                        if (has_local_fallback || backup_handles(&error))
                            && !session.cancelled.load(Ordering::Acquire)
                        {
                            log::warn!(
                                "[dictation] cloud ASR startup failed; keeping capture for replay: {error}"
                            );
                        } else {
                            let recording = session
                                .resources
                                .lock()
                                .expect("pipeline resource lock poisoned")
                                .recording
                                .take();
                            if let Some(recording) = recording {
                                let _ = recording.stop().await;
                            }
                            let _ = cancel_transcription_once(&session, Arc::clone(&buffered)).await;
                            remove_session(&sessions, session_id, &session);
                            return Err(error);
                        }
                    }
                }
            }
            if session.cancelled.load(Ordering::Acquire) {
                let recording = session
                    .resources
                    .lock()
                    .expect("pipeline resource lock poisoned")
                    .recording
                    .take();
                if let Some(recording) = recording {
                    let _ = recording.stop().await;
                }
                let _ = cancel_transcription_once(&session, Arc::clone(&buffered)).await;
                remove_session(&sessions, session_id, &session);
                return Err(cancelled_error("dictation cancelled while starting"));
            }
            Ok(())
        })
    }

    fn stop_recording(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let session = self
            .sessions
            .lock()
            .expect("pipeline session lock poisoned")
            .get(&session_id)
            .cloned();
        let Some(session) = session else {
            return Box::pin(async { Ok(false) });
        };
        let stopping = {
            let mut resources = session
                .resources
                .lock()
                .expect("pipeline resource lock poisoned");
            resources.stop_recording_requested = true;
            resources
                .recording
                .as_mut()
                .map(PipelineRecording::stop_recording)
        };
        Box::pin(async move {
            if let Some(stopping) = stopping {
                stopping.await?;
            }
            Ok(true)
        })
    }

    fn start_transcription(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        self.transcription.start(session_id, context, partials)
    }

    fn prepare_transcription(
        self: Arc<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
        Arc::clone(&self.transcription).prepare(session_id, context)
    }

    fn start_voice_capture(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
        progress: Arc<dyn RecordingProgressSink>,
        cancel: crate::CancellationToken,
    ) -> BoxFuture<'static, Result<VoiceCapture, BackendError>> {
        let recorder = Arc::clone(&self.recorder);
        let transcription_engine = Arc::clone(&self.transcription);
        Box::pin(async move {
            let progress = CancellableRecordingProgress::wrap(progress, &cancel);
            if progress.startup_cancelled() {
                return Err(cancelled_error(
                    "voice capture cancelled before recorder startup",
                ));
            }
            let prepared = transcription_engine
                .prepare(session_id, Arc::clone(&context))
                .await?;
            if progress.startup_cancelled() {
                return Err(cancelled_error(
                    "voice capture cancelled while preparing the provider",
                ));
            }
            let stable = context.recording.transcribe_after_stop;
            let spill_to_archive = stable && context.recording.archive_processed;
            let partials = if stable {
                Arc::new(DiscardTextStream) as Arc<dyn TextStreamSink>
            } else {
                partials
            };
            let buffered = Arc::new(BufferedTranscriptionSession::new(
                prepared,
                partials,
                Arc::clone(&progress),
            ));
            let consumer: Arc<dyn AudioConsumer> = buffered.clone();
            let recording = recorder
                .start(session_id, context, consumer, Arc::clone(&progress))
                .await?;
            if spill_to_archive {
                if let Some(archive) = recording
                    .archive()
                    .filter(|archive| archive.is_available() && archive.write_error().is_none())
                {
                    buffered.enable_archive_spill(archive);
                }
            }
            let transcription: Arc<dyn TranscriptionSession> = buffered.clone();
            if progress.startup_cancelled() {
                let (stop_result, cancel_result) =
                    futures_util::future::join(recording.stop(), transcription.cancel()).await;
                stop_result?;
                cancel_result?;
                return Err(cancelled_error(
                    "voice capture cancelled while recorder was starting",
                ));
            }
            if !stable {
                let attaching = buffered.attach();
                tokio::pin!(attaching);
                tokio::select! {
                    result = &mut attaching => {
                        if let Err(error) = result {
                            let (stop_result, _) = futures_util::future::join(
                                recording.stop(),
                                transcription.cancel(),
                            ).await;
                            let _ = stop_result;
                            return Err(error);
                        }
                    }
                    _ = cancel.cancelled() => {
                        let (stop_result, cancel_result, _) = tokio::join!(
                            recording.stop(),
                            transcription.cancel(),
                            &mut attaching,
                        );
                        stop_result?;
                        cancel_result?;
                        return Err(cancelled_error(
                            "voice capture cancelled while ASR was starting",
                        ));
                    }
                }
            }
            if progress.startup_cancelled() {
                let (stop_result, cancel_result) =
                    futures_util::future::join(recording.stop(), transcription.cancel()).await;
                stop_result?;
                cancel_result?;
                return Err(cancelled_error("voice capture cancelled while starting"));
            }
            Ok(VoiceCapture {
                recording,
                transcription,
            })
        })
    }

    fn start_audio_capture(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn RecordingProgressSink>,
        cancel: crate::CancellationToken,
    ) -> BoxFuture<'static, Result<AudioCapture, BackendError>> {
        let recorder = Arc::clone(&self.recorder);
        Box::pin(async move {
            let progress = CancellableRecordingProgress::wrap(progress, &cancel);
            if progress.startup_cancelled() {
                return Err(cancelled_error(
                    "voice capture cancelled before recorder startup",
                ));
            }
            let pcm = Arc::new(CapturedPcm::default());
            let consumer: Arc<dyn AudioConsumer> = pcm.clone();
            let recording = recorder
                .start(session_id, context, consumer, Arc::clone(&progress))
                .await?;
            if progress.startup_cancelled() {
                let _ = recording.stop().await;
                return Err(cancelled_error(
                    "voice capture cancelled while recorder was starting",
                ));
            }
            Ok(AudioCapture { recording, pcm })
        })
    }

    fn finish(
        &self,
        session_id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        self.finish_inner(session_id, progress, None)
    }

    fn finish_with_polish_gate(
        self: Arc<Self>,
        session_id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
        before_polish: crate::ports::BeforePolishHook,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        self.finish_inner(session_id, progress, Some(before_polish))
    }

    fn update_context(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self
            .sessions
            .lock()
            .expect("pipeline session lock poisoned")
            .get(&session_id)
            .cloned();
        Box::pin(async move {
            let session = session.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "dictation pipeline session is not active",
                )
            })?;
            session.update_context(context)
        })
    }

    fn feed_audio(&self, session_id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
        self.recorder.feed_pcm(session_id, pcm)
    }

    fn retain_failed_recording(&self, session_id: SessionId) -> Option<Arc<dyn RecordingArchive>> {
        let session = self
            .sessions
            .lock()
            .expect("pipeline session lock poisoned")
            .get(&session_id)
            .cloned()?;
        if session.context().output_target == DictationOutputTarget::CloudNote {
            return None;
        }
        session
            .retain_failed_recording
            .store(true, Ordering::Release);
        let resources = session
            .resources
            .lock()
            .expect("pipeline resource lock poisoned");
        resources
            .recording
            .as_ref()
            .and_then(PipelineRecording::archive)
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let sessions = Arc::clone(&self.sessions);
        let polisher = Arc::clone(&self.polisher);
        let pending_captures = Arc::clone(&self.pending_captures);
        Box::pin(async move {
            let Some(session) = sessions
                .lock()
                .expect("pipeline session lock poisoned")
                .get(&session_id)
                .cloned()
            else {
                return Ok(());
            };
            if session.cancelled.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
            let preserve_quick_note_archive = session.context().output_target
                == crate::dictation_context::DictationOutputTarget::QuickNote;
            let capture_generation = session.context().recording.capture_generation;

            let (recording, transcription, buffered) = {
                let mut resources = session
                    .resources
                    .lock()
                    .expect("pipeline resource lock poisoned");
                (
                    resources.recording.take(),
                    resources.transcription.clone(),
                    resources.buffered.take(),
                )
            };
            let mut first_error = None;
            if let Some(generation) = capture_generation {
                retain_first_error(
                    &mut first_error,
                    discard_pending_capture(&pending_captures, generation).await,
                );
            }
            if let Some(recording) = recording {
                let archive = recording.archive();
                retain_first_error(&mut first_error, recording.stop().await);
                if session.retain_failed_recording.load(Ordering::Acquire) {
                    let mut available = None;
                    demote_failed_archive(
                        archive.as_ref(),
                        session.context().output_target,
                        &mut available,
                    )
                    .await;
                } else if !preserve_quick_note_archive {
                    if let Some(archive) = archive {
                        retain_first_error(&mut first_error, archive.discard().await);
                    }
                } else if let Some(archive) = archive {
                    if matches!(
                        inspect_archive_audio(&archive).await,
                        ArchiveAudioState::Empty
                    ) {
                        retain_first_error(&mut first_error, archive.discard().await);
                    }
                }
            }
            if let Some(buffered) = buffered {
                retain_first_error(
                    &mut first_error,
                    buffered.cancel_without_waiting_for_start().await,
                );
            } else if let Some(transcription) = transcription {
                retain_first_error(
                    &mut first_error,
                    cancel_transcription_once(&session, transcription).await,
                );
            }
            if session.polishing.load(Ordering::Acquire) {
                retain_first_error(
                    &mut first_error,
                    cancel_polisher_once(&session, &polisher, session_id).await,
                );
            }
            remove_session(&sessions, session_id, &session);
            match first_error {
                Some(error) => Err(error),
                None => Ok(()),
            }
        })
    }
}

impl PipelineDictationEngine {
    fn finish_inner(
        &self,
        session_id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
        before_polish: Option<crate::ports::BeforePolishHook>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        let sessions = Arc::clone(&self.sessions);
        let polisher = Arc::clone(&self.polisher);
        let transcription_engine = Arc::clone(&self.transcription);
        let policy = self.polish_failure_policy;
        let replay_pacing = self.replay_pacing_enabled();
        Box::pin(async move {
            let session = find_session(&sessions, session_id)?;
            if session.finishing.swap(true, Ordering::AcqRel) {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "dictation pipeline is already finishing",
                )
                .into());
            }
            if session.cancelled.load(Ordering::Acquire) {
                remove_session(&sessions, session_id, &session);
                return Err(cancelled_error("dictation was cancelled before finishing").into());
            }
            let mut context = session.context();

            let (recording, transcription, prepared, buffered) = {
                let mut resources = session
                    .resources
                    .lock()
                    .expect("pipeline resource lock poisoned");
                (
                    resources.recording.take(),
                    resources.transcription.clone(),
                    resources.prepared.clone(),
                    resources.buffered.clone(),
                )
            };
            let recording = recording.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "dictation recorder has not started",
                )
            })?;
            let transcription = transcription.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "transcription session has not started",
                )
            })?;

            let archive = recording.archive();
            if let Err(error) = recording.stop().await {
                // A disconnected input can still have buffered audio worth transcribing.
                log::warn!(
                    "[dictation] recorder stop failed; transcribing the captured audio anyway: {error}"
                );
            }
            let archive_state = match archive.as_ref() {
                Some(archive) => inspect_archive_audio(archive).await,
                None => ArchiveAudioState::Unavailable,
            };
            let mut has_audio_recording = archive.as_ref().map(|_| {
                matches!(
                    archive_state,
                    ArchiveAudioState::HasAudio | ArchiveAudioState::Unknown
                )
            });
            let captured_pcm_bytes = buffered
                .as_ref()
                .map_or(0, |buffer| buffer.received_pcm_bytes());
            let captured_duration_ms = crate::long_recording::duration_ms(captured_pcm_bytes);
            let long_recording = crate::long_recording::is_long(captured_pcm_bytes)
                && matches!(
                    context.output_target,
                    DictationOutputTarget::ForegroundApp
                        | DictationOutputTarget::QuickNote
                        | DictationOutputTarget::Undecided
                );
            let mut archive_retained = false;
            match archive_state {
                ArchiveAudioState::Empty => {
                    if let Some(archive) = archive.as_ref() {
                        discard_empty_archive(archive, &mut has_audio_recording).await;
                    }
                }
                ArchiveAudioState::Unavailable | ArchiveAudioState::WriteError => {}
                ArchiveAudioState::HasAudio | ArchiveAudioState::Unknown => {
                    if context.output_target
                        == crate::dictation_context::DictationOutputTarget::QuickNote
                    {
                        if let Some(archive) = archive.as_ref() {
                            if let Err(error) = archive.promote_to_quick_note().await {
                                log::error!(
                                    "[quick-note] failed to move the archive into permanent storage: {error}"
                                );
                            }
                        }
                    } else if context.recording.archive_successful_recording || long_recording {
                        if let Some(archive) = archive.as_ref() {
                            if let Err(error) = archive.demote_to_ordinary_recording().await {
                                log::warn!(
                                    "[recording] failed to move retained debug archive to ordinary storage: {error}"
                                );
                            } else {
                                archive_retained = true;
                            }
                        }
                    }
                }
            }
            if session.cancelled.load(Ordering::Acquire) {
                let _ = cancel_transcription_once(&session, transcription).await;
                remove_session(&sessions, session_id, &session);
                return Err(cancelled_error(
                    "dictation was cancelled before transcription finished",
                )
                .into());
            }

            publish_progress(
                &session,
                session_id,
                &progress,
                EngineProgress::CapturedDurationMs(captured_duration_ms),
            )?;
            publish_progress(
                &session,
                session_id,
                &progress,
                EngineProgress::Stage(EngineStage::Transcribing),
            )?;
            let asr_started = std::time::Instant::now();
            let mut asr_call_label = transcription.asr_call_label();
            // With a local fallback configured, the local model stands by on
            // the same recording in case the cloud is slow or fails.
            let standby = context
                .asr_fallback
                .is_some()
                .then(|| {
                    archive
                        .clone()
                        .filter(|archive| archive.is_available() && archive.write_error().is_none())
                })
                .flatten()
                .map(|archive| {
                    LocalStandby::new(
                        Arc::clone(&transcription_engine),
                        Arc::clone(&context),
                        Arc::clone(&session),
                        session_id,
                        archive,
                    )
                });
            let stable_chunked_archive = if context.recording.transcribe_after_stop
                && context.recording.archive_processed
                && crate::long_recording::chunks_initial_stable_replay(
                    &context.asr.provider_type,
                    captured_pcm_bytes,
                ) {
                validate_retry_archive_bytes(archive.as_ref(), true, captured_pcm_bytes).await
            } else {
                None
            };
            let mut ran_chunked_from_archive = false;
            let primary_cloud: BoxFuture<'static, Result<AsrAttempt, AsrReplayFailure>> =
                if let (Some((chunk_archive, chunk_bytes)), Some(chunk_prepared)) =
                    (stable_chunked_archive, prepared.clone())
                {
                    ran_chunked_from_archive = true;
                    // The deferred buffered session never opened a provider stream in stable mode.
                    let _ = cancel_transcription_once(&session, Arc::clone(&transcription)).await;
                    let session_for_chunks = Arc::clone(&session);
                    let progress_for_chunks = Arc::clone(&progress);
                    let provider_type = context.asr.provider_type.clone();
                    Box::pin(async move {
                        retry_transcription_from_archive(
                            chunk_prepared,
                            session_for_chunks,
                            session_id,
                            progress_for_chunks,
                            chunk_archive,
                            chunk_bytes,
                            &provider_type,
                            ReplayPlan::ChunkedInitial,
                            replay_pacing,
                        )
                        .await
                    })
                } else {
                    let primary = Arc::clone(&transcription);
                    Box::pin(async move {
                        let result = primary.finish().await;
                        let label = primary.asr_call_label();
                        match result {
                            Ok(output) => Ok((output, label, primary.transcript_metadata())),
                            Err(error) => Err(AsrReplayFailure::new(error, label)),
                        }
                    })
                };
            let race = match standby {
                Some(standby) => race_cloud_with_local_standby(primary_cloud, standby).await,
                None => AsrRace::Cloud {
                    result: primary_cloud.await,
                    standby: None,
                },
            };
            let mut asr_metadata;
            for notification in transcription.take_progress_notifications() {
                publish_progress(
                    &session,
                    session_id,
                    &progress,
                    EngineProgress::Notification(notification),
                )?;
            }
            // Set when the cloud ASR failed or was too slow and the local
            // fallback produced the transcript: the network is most likely down
            // or weak, so polish is skipped.
            let mut local_fallback_used = false;
            // Set when the local standby simply answered first: the cloud may be
            // healthy, so polish still runs.
            let mut local_won_race = false;
            // The approved backup channel that produced the transcript after
            // the primary failed, if any. Everything after recognition follows
            // the channel that actually answered, not the failed primary.
            let mut backup_asr: Option<crate::dictation_context::ProviderInvocation> = None;
            let mut transcript = match race {
                AsrRace::Local((transcript, label, metadata)) => {
                    log::info!(
                        "[dictation] local {} answered before cloud ASR {}; using the local transcript",
                        context.asr_fallback.as_ref().map_or("", |fallback| fallback.provider_type.as_str()),
                        context.asr.provider_type,
                    );
                    let active = session
                        .resources
                        .lock()
                        .expect("pipeline resource lock poisoned")
                        .transcription
                        .clone()
                        .unwrap_or_else(|| Arc::clone(&transcription));
                    let _ = cancel_transcription_once(&session, active).await;
                    asr_call_label = label;
                    asr_metadata = metadata;
                    local_won_race = true;
                    transcript
                }
                AsrRace::Cloud {
                    result: Ok((transcript, label, metadata)),
                    standby,
                } => {
                    asr_call_label = label.or(asr_call_label);
                    asr_metadata = metadata;
                    session
                        .transcription_finished
                        .store(true, Ordering::Release);
                    if transcript.text.trim().is_empty() {
                        if let Some(standby) = standby {
                            if let Some((local, label, metadata)) = standby.result().await {
                                log::warn!(
                                    "[dictation] cloud ASR returned an empty transcript; using the local fallback"
                                );
                                asr_call_label = label;
                                asr_metadata = metadata;
                                local_fallback_used = true;
                                local
                            } else {
                                transcript
                            }
                        } else {
                            transcript
                        }
                    } else {
                        if let Some(standby) = standby {
                            standby.abandon().await;
                        }
                        transcript
                    }
                }
                AsrRace::Cloud {
                    result: Err(failure),
                    standby,
                } => {
                    let (first_error, label) = failure.into_parts();
                    asr_call_label = label.or(asr_call_label);
                    let cancelled = session.cancelled.load(Ordering::Acquire);
                    let prepared = prepared.clone().ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Internal,
                            "transcription provider preparation is unavailable",
                        )
                    })?;
                    // A failed provider can be replaced only with explicit consent
                    // and a verified copy of exactly the processed audio it received.
                    let use_backups = context.asr_error_allows_backup(&first_error)
                        && context.recording.archive_processed
                        && context.can_retry_asr();
                    // A long stream may need replay when an older adapter cannot classify its
                    // failure. Never override a provider's explicit terminal decision.
                    let recover_long = long_recording
                        && first_error.provider_reason().is_none()
                        && !matches!(
                            first_error.code,
                            BackendErrorCode::InvalidArgument
                                | BackendErrorCode::PermissionDenied
                                | BackendErrorCode::Cancelled
                        );
                    let chunks_on_retry = crate::long_recording::is_long(captured_pcm_bytes)
                        || crate::long_recording::chunks_initial_stable_replay(
                            &context.asr.provider_type,
                            captured_pcm_bytes,
                        );
                    let retry_archive = if !cancelled
                        && (use_backups
                            || (!ran_chunked_from_archive
                                && (first_error.retryable || recover_long)))
                    {
                        validate_retry_archive_bytes(
                            archive.as_ref(),
                            use_backups || long_recording || chunks_on_retry,
                            captured_pcm_bytes,
                        )
                        .await
                    } else {
                        None
                    };
                    let active = session
                        .resources
                        .lock()
                        .expect("pipeline resource lock poisoned")
                        .transcription
                        .clone()
                        .unwrap_or_else(|| Arc::clone(&transcription));
                    let _ = cancel_transcription_once(&session, active).await;
                    // Local first, on any cloud error — an expired key or
                    // exhausted quota is as much a reason to go local as a dead
                    // network, and on a weak or absent network the cloud retry
                    // would only add its backoff and timeouts before failing.
                    let local = match standby {
                        Some(standby) if !cancelled => {
                            log::warn!(
                                "[dictation] cloud ASR {} failed ({:?}: {}); using the local fallback",
                                context.asr.provider_type,
                                first_error.code,
                                first_error.message,
                            );
                            standby.result().await
                        }
                        Some(standby) => {
                            standby.abandon().await;
                            None
                        }
                        None => None,
                    };
                    if let Some((transcript, label, metadata)) = local {
                        asr_call_label = label;
                        asr_metadata = metadata;
                        local_fallback_used = true;
                        transcript
                    } else {
                        match retry_archive {
                            Some((retry_archive, retry_bytes)) => {
                                let result = if use_backups {
                                    transcribe_with_backups(
                                        &transcription_engine,
                                        &session,
                                        session_id,
                                        &progress,
                                        retry_archive,
                                        retry_bytes,
                                        first_error,
                                        replay_pacing,
                                    )
                                    .await
                                    .map(|(attempt, provider)| {
                                        backup_asr = Some(provider);
                                        attempt
                                    })
                                } else {
                                    retry_transcription_from_archive(
                                        prepared,
                                        Arc::clone(&session),
                                        session_id,
                                        Arc::clone(&progress),
                                        retry_archive,
                                        retry_bytes,
                                        &context.asr.provider_type,
                                        CLOUD_RETRY,
                                        replay_pacing,
                                    )
                                    .await
                                };
                                match result {
                                    Ok((transcript, label, metadata)) => {
                                        asr_call_label = label;
                                        asr_metadata = metadata;
                                        transcript
                                    }
                                    Err(failure) => {
                                        let (error, label) = failure.into_parts();
                                        asr_call_label = label.or(asr_call_label);
                                        demote_failed_archive(
                                            archive.as_ref().filter(|_| {
                                                !archive_retained
                                                    || context.output_target
                                                        == DictationOutputTarget::CloudNote
                                            }),
                                            context.output_target,
                                            &mut has_audio_recording,
                                        )
                                        .await;
                                        remove_session(&sessions, session_id, &session);
                                        let mut failure = EngineFailure::new(
                                            error,
                                            EngineFailureStage::Transcribing,
                                        );
                                        failure.duration_ms = Some(captured_duration_ms);
                                        failure.asr_ms =
                                            Some(asr_started.elapsed().as_millis() as u64);
                                        failure.has_audio_recording = has_audio_recording;
                                        failure.asr_call_label = asr_call_label;
                                        return Err(failure);
                                    }
                                }
                            }
                            None => {
                                demote_failed_archive(
                                    archive.as_ref().filter(|_| {
                                        !archive_retained
                                            || context.output_target
                                                == DictationOutputTarget::CloudNote
                                    }),
                                    context.output_target,
                                    &mut has_audio_recording,
                                )
                                .await;
                                remove_session(&sessions, session_id, &session);
                                let error = if cancelled {
                                    cancelled_error(
                                        "dictation was cancelled while transcription was finishing",
                                    )
                                } else {
                                    first_error
                                };
                                let mut failure =
                                    EngineFailure::new(error, EngineFailureStage::Transcribing);
                                failure.duration_ms = Some(captured_duration_ms);
                                failure.asr_ms = Some(asr_started.elapsed().as_millis() as u64);
                                failure.has_audio_recording = has_audio_recording;
                                failure.asr_call_label = asr_call_label;
                                return Err(failure);
                            }
                        }
                    }
                }
            };
            if long_recording
                && !ran_chunked_from_archive
                && transcript.text.trim().is_empty()
                && !session.cancelled.load(Ordering::Acquire)
            {
                if let Some(prepared) = prepared {
                    if let Some((retry_archive, retry_bytes)) =
                        validate_retry_archive_bytes(archive.as_ref(), true, captured_pcm_bytes)
                            .await
                    {
                        match retry_transcription_from_archive(
                            prepared,
                            Arc::clone(&session),
                            session_id,
                            Arc::clone(&progress),
                            retry_archive,
                            retry_bytes,
                            &context.asr.provider_type,
                            CLOUD_RETRY,
                            replay_pacing,
                        )
                        .await
                        {
                            Ok((recovered, label, metadata)) => {
                                transcript = recovered;
                                asr_call_label = label.or(asr_call_label);
                                asr_metadata = metadata;
                                // The primary answered this time: an empty
                                // backup no longer speaks for the transcript.
                                backup_asr = None;
                            }
                            Err(failure) => {
                                let (error, label) = failure.into_parts();
                                remove_session(&sessions, session_id, &session);
                                let mut failure =
                                    EngineFailure::new(error, EngineFailureStage::Transcribing);
                                failure.duration_ms = Some(captured_duration_ms);
                                failure.has_audio_recording = has_audio_recording;
                                failure.asr_call_label = label.or(asr_call_label);
                                return Err(failure);
                            }
                        }
                    }
                }
            }
            let asr_elapsed_ms = asr_started.elapsed().as_millis() as u64;
            let asr_ms = Some(asr_elapsed_ms);
            log::info!(
                "[asr] session_id={} provider={} label={:?} elapsed_ms={} chars={}",
                session_id,
                asr_call_label.as_ref().map_or(&context.asr.provider_type, |label| &label.provider),
                asr_call_label,
                asr_elapsed_ms,
                transcript.text.chars().count(),
            );
            if session.cancelled.load(Ordering::Acquire) {
                if !context.recording.archive_successful_recording && !long_recording {
                    discard_ephemeral_archive(archive.as_ref(), &mut has_audio_recording).await;
                }
                remove_session(&sessions, session_id, &session);
                return Err(cancelled_error(
                    "dictation was cancelled after transcription finished",
                )
                .into());
            }
            if let Some(commands) = context.voice_activation.as_ref() {
                transcript.text = commands.clean(&transcript.text);
            }
            let original_asr_text = transcript.text.clone();
            transcript.text = crate::correction::apply_correction_rules(
                &transcript.text,
                &context.correction_rules,
            );
            log::info!(
                "[asr-diagnostics] session_id={} asr_chars={} asr_hash={} asr_near_duplicates={} corrected_chars={} corrected_hash={} corrected_near_duplicates={}",
                session_id,
                original_asr_text.chars().count(),
                crate::output_cleaning::privacy_text_hash(&original_asr_text),
                crate::output_cleaning::find_adjacent_near_duplicates(&original_asr_text).len(),
                transcript.text.chars().count(),
                crate::output_cleaning::privacy_text_hash(&transcript.text),
                crate::output_cleaning::find_adjacent_near_duplicates(&transcript.text).len(),
            );
            let asr_transcript =
                (transcript.text != original_asr_text).then_some(original_asr_text);
            if long_recording {
                transcript.duration_ms = captured_duration_ms;
                // Validate the saved whole recording before claiming recoverability.
                // The archive starts with capture, not with the five-minute transition.
                let saved = match archive.as_ref() {
                    Some(archive) => {
                        if let Some(write_err) = archive.write_error() {
                            log::warn!(
                                "[long-recording] archive write failed before completeness verification: {write_err}"
                            );
                            Err(BackendError::new(
                                BackendErrorCode::Persistence,
                                "longRecordingArchiveIncomplete",
                            ))
                        } else if !archive.is_available() {
                            Err(BackendError::new(
                                BackendErrorCode::Persistence,
                                "longRecordingArchiveUnavailable",
                            ))
                        } else {
                            archive.pcm_byte_len().await
                        }
                    }
                    None => Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "longRecordingArchiveUnavailable",
                    )),
                };
                if !saved
                    .as_ref()
                    .is_ok_and(|bytes| *bytes == captured_pcm_bytes)
                {
                    remove_session(&sessions, session_id, &session);
                    let error = saved.err().unwrap_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Persistence,
                            "longRecordingArchiveIncomplete",
                        )
                    });
                    let mut failure = EngineFailure::new(error, EngineFailureStage::Transcribing);
                    failure.raw_text = Some(transcript.text);
                    failure.duration_ms = Some(captured_duration_ms);
                    failure.asr_ms = asr_ms;
                    failure.has_audio_recording = has_audio_recording;
                    failure.asr_call_label = asr_call_label;
                    return Err(failure);
                }
            }
            if !context.recording.archive_successful_recording && !long_recording {
                if transcript.text.trim().is_empty() {
                    demote_failed_archive(
                        archive.as_ref(),
                        context.output_target,
                        &mut has_audio_recording,
                    )
                    .await;
                } else {
                    discard_ephemeral_archive(archive.as_ref(), &mut has_audio_recording).await;
                }
            }
            let final_delta = EngineProgress::TranscriptDelta(TranscriptDelta {
                text: transcript.text.clone(),
                offset: 0,
                is_final: true,
            });
            let published = if long_recording {
                // A long final includes a durable checkpoint. Do not park a Tokio
                // worker (including single-thread hosts) on the history file lock.
                let session = Arc::clone(&session);
                let progress = Arc::clone(&progress);
                tokio::task::spawn_blocking(move || {
                    publish_progress(&session, session_id, &progress, final_delta)
                })
                .await
                .unwrap_or_else(|_| {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "recording checkpoint task interrupted",
                    ))
                })
            } else {
                publish_progress(&session, session_id, &progress, final_delta)
            };
            if let Err(error) = published {
                // A failed durable checkpoint must not start polishing or strand the
                // session. Keep the recognized text and verified audio for recovery.
                remove_session(&sessions, session_id, &session);
                let mut failure = EngineFailure::new(error, EngineFailureStage::Transcribing);
                failure.raw_text = Some(transcript.text);
                failure.duration_ms = Some(transcript.duration_ms);
                failure.has_audio_recording = has_audio_recording;
                failure.asr_ms = asr_ms;
                failure.asr_call_label = asr_call_label;
                return Err(failure);
            }
            // Issue #1225: evaluate the optional policy only after correction and
            // final transcript publication, so the script sees what the user will
            // actually receive and cannot affect raw ASR diagnostics.
            // Missing provider metadata must fall back to the winning invocation,
            // never the cloud route that lost to the local standby.
            let strategy_asr = if let Some(backup) = backup_asr.as_ref() {
                backup
            } else if local_fallback_used || local_won_race {
                context.asr_fallback.as_ref().unwrap_or(&context.asr)
            } else {
                &context.asr
            };
            let strategy_input = crate::polish_strategy::PolishStrategyInput {
                char_count: transcript
                    .text
                    .chars()
                    .filter(|character| !character.is_whitespace())
                    .count(),
                text: transcript.text.clone(),
                audio_duration_ms: transcript.duration_ms,
                language: asr_metadata
                    .language
                    .clone()
                    .or_else(|| strategy_asr.language.clone()),
                confidence: asr_metadata.confidence,
                asr_provider: asr_call_label
                    .as_ref()
                    .map(|label| label.provider.clone())
                    .unwrap_or_else(|| strategy_asr.provider_type.clone()),
                asr_model: asr_call_label
                    .as_ref()
                    .and_then(|label| label.model.clone())
                    .or_else(|| strategy_asr.model.clone()),
            };
            let strategy_decision = (context.output_target
                != crate::dictation_context::DictationOutputTarget::Qa)
                .then(|| {
                    crate::polish_strategy::evaluate(
                        &context.polish.polish_strategy,
                        &strategy_input,
                    )
                })
                .flatten();
            let strategy_overrides = match &strategy_decision {
                Some(crate::polish_strategy::PolishStrategyDecision::Request(overrides)) => {
                    Some(overrides.clone())
                }
                _ => None,
            };
            let strategy_skips = strategy_skips_polish(&context, strategy_decision.as_ref());
            // Stage B boundary: acquire the backend's strict FIFO delivery turn
            // and refresh session context (e.g., newly persisted `prior_turns`)
            // before polishing or returning text for insertion.
            if let Some(before_polish) = before_polish {
                match before_polish(session_id).await {
                    Ok(Some(refreshed)) => {
                        context = refreshed;
                        *session
                            .context
                            .write()
                            .expect("pipeline context lock poisoned") = Arc::clone(&context);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        remove_session(&sessions, session_id, &session);
                        let mut failure = EngineFailure::new(error, EngineFailureStage::Polishing);
                        failure.raw_text = Some(transcript.text);
                        failure.duration_ms = Some(transcript.duration_ms);
                        failure.asr_ms = asr_ms;
                        failure.has_audio_recording = has_audio_recording;
                        failure.asr_call_label = asr_call_label;
                        return Err(failure);
                    }
                }
                if session.cancelled.load(Ordering::Acquire) {
                    remove_session(&sessions, session_id, &session);
                    return Err(cancelled_error(
                        "dictation was cancelled while waiting for ordered delivery",
                    )
                    .into());
                }
            }
            let materials = crate::dictation_references::PreparedMaterials::new(
                &transcript.text, progress.dictation_references(session_id), transcript.duration_ms,
            );
            // Issue #1032: short transcripts skip polish (user-configured threshold),
            // except when copied text materials were captured for model optimization.
            let skips_polish_for_short_text =
                !materials.has_text_materials() && context.skips_polish_for_short_text(&transcript.text);
            // Optional polish may be skipped after fallback; an explicit translation is still required.
            let translation_active = context.polish.translation_active;
            let uses_polisher = !strategy_skips
                && context.uses_llm_polisher()
                && !transcript.text.trim().is_empty()
                && !skips_polish_for_short_text
                && (!local_fallback_used || translation_active || long_recording);
            log::info!(
                "[polish-diagnostics] session_id={} stage=decision uses_polisher={} short_text_skipped={} composition_input={} translation_active={} mode={:?} style_pack_id={}",
                session_id,
                uses_polisher,
                skips_polish_for_short_text,
                context.insertion.composition_input,
                translation_active,
                context.polish.mode,
                context.polish.style_pack_id,
            );
            // Local recognition makes polish optional: when it fails because
            // the network never answered, the raw transcript is the result.
            let local_asr_used = local_fallback_used
                || local_won_race
                || crate::dictation_context::is_local_asr_provider(
                    &backup_asr.as_ref().unwrap_or(&context.asr).provider_type,
                );
            let mut provider_failure = None;
            let (polish_output, mut polish_failed, polish_ms, polish_returned_ok, chunks_unchanged) =
                if uses_polisher
            {
                publish_progress(
                    &session,
                    session_id,
                    &progress,
                    EngineProgress::Stage(EngineStage::Polishing),
                )?;

                session.polishing.store(true, Ordering::Release);
                if session.cancelled.load(Ordering::Acquire) {
                    let _ = cancel_polisher_once(&session, &polisher, session_id).await;
                    remove_session(&sessions, session_id, &session);
                    return Err(cancelled_error(
                        "dictation was cancelled before polishing started",
                    )
                    .into());
                }
                // Incomplete markers must never reach an editor or capsule.
                // Recording previews remain live; publish the validated final
                // polish result once all markers can be restored atomically.
                // A failed first channel must never leave a prefix in the editor.
                // Material-bearing requests stay on the original destination.
                let use_backups = materials.is_empty() && context.can_retry_polish();
                let polish_partials: Arc<dyn TextStreamSink> =
                    if materials.is_empty() && !use_backups {
                        Arc::new(PolishProgressForwarder::new(
                            session_id,
                            Arc::clone(&progress),
                        ))
                    } else {
                        Arc::new(DiscardTextStream)
                    };
                let polish_started = std::time::Instant::now();
                let mut polish_context = strategy_overrides.as_ref().map_or_else(
                    || Arc::clone(&context),
                    |overrides| {
                        let mut updated = (*context).clone();
                        updated.polish.polish_request_overrides = Some(overrides.clone());
                        Arc::new(updated)
                    },
                );
                if !materials.is_empty() {
                    Arc::make_mut(&mut polish_context).polish.has_materials = true;
                }
                if use_backups {
                    Arc::make_mut(&mut polish_context).model_recovery =
                        Some(Default::default());
                }
                let output = if let Some(error) = context.deferred_llm_error.clone() {
                    Err(error)
                } else if long_recording {
                    polish_recording_chunks(
                        Arc::clone(&polisher),
                        session_id,
                        polish_context,
                        materials.model_chunks(),
                        &session.cancelled,
                    )
                    .await
                } else {
                    polish_on_channel(
                        polisher.as_ref(),
                        session_id,
                        &mut polish_context,
                        &materials.model_input,
                        polish_partials,
                        &session.cancelled,
                    )
                    .await
                    .map(|output| (output, false))
                };
                let result = match output {
                    Ok((text, chunks_unchanged)) => (text, false, true, chunks_unchanged),
                    // Offline after local recognition: the raw transcript is the
                    // expected output. A rejected key or quota is still reported.
                    Err(error) if can_fallback_to_raw(policy, &error) => {
                        let failed = !(local_asr_used && error.retryable && !translation_active);
                        if failed {
                            provider_failure = error.provider_failure();
                        }
                        (
                            crate::ports::PolishOutput::text(materials.raw_fallback_text()),
                            failed,
                            false,
                            false,
                        )
                    }
                    Err(error) => {
                        let polish_ms = Some(polish_started.elapsed().as_millis() as u64);
                        let cancelled = session.cancelled.load(Ordering::Acquire);
                        let _ = cancel_polisher_once(&session, &polisher, session_id).await;
                        remove_session(&sessions, session_id, &session);
                        let error = if cancelled {
                            cancelled_error("dictation was cancelled while polishing was running")
                        } else {
                            error
                        };
                        let mut failure = EngineFailure::new(error, EngineFailureStage::Polishing);
                        failure.raw_text = Some(materials.display(&materials.raw_fallback_text()));
                        failure.duration_ms = Some(transcript.duration_ms);
                        failure.asr_ms = asr_ms;
                        failure.polish_ms = polish_ms;
                        failure.has_audio_recording = has_audio_recording;
                        failure.asr_call_label = asr_call_label.clone();
                        return Err(failure);
                    }
                };
                let polish_ms = Some(polish_started.elapsed().as_millis() as u64);
                session.polishing.store(false, Ordering::Release);
                (result.0, result.1, polish_ms, result.2, result.3)
            } else {
                (
                    crate::ports::PolishOutput::text(materials.raw_fallback_text()),
                    false,
                    None,
                    false,
                    false,
                )
            };
            let mut polish_output = polish_output;
            // Compare before reconciliation adds missing attachments or copied URLs.
            // An echo (including chunked long-recording echoes joined with `\n\n`) still
            // carries the corrections already made to the ASR text.
            let unchanged = chunks_unchanged
                || polish_output.text.trim() == materials.marked_text.trim()
                || polish_output.text.trim() == transcript.text.trim();
            if polish_returned_ok {
                let (reconciled, ok) =
                    materials.reconcile_output(polish_output.text, transcript.duration_ms);
                if !ok {
                    polish_failed = true;
                }
                polish_output.text = reconciled;
                polish_output.source_text = polish_output.source_text.map(|text| {
                    let (reconciled_source, _) =
                        materials.reconcile_output(text, transcript.duration_ms);
                    materials.display(&reconciled_source)
                });
            }
            if session.cancelled.load(Ordering::Acquire) {
                remove_session(&sessions, session_id, &session);
                return Err(
                    cancelled_error("dictation was cancelled after polishing finished").into(),
                );
            }
            // Untouched Raw is ASR passthrough: it never entered Polishing,
            // so emitting a polish event violates the real backend validator.
            // Its final text still travels in EngineResult for one-shot input.
            if uses_polisher {
                publish_progress(
                    &session,
                    session_id,
                    &progress,
                    EngineProgress::PolishDelta(PolishDelta {
                        text: materials.display(&polish_output.text),
                        offset: 0,
                        is_final: true,
                    }),
                )?;
            }

            if uses_polisher {
                let findings =
                    crate::output_cleaning::find_adjacent_near_duplicates(&polish_output.text);
                let finding_summary = findings
                    .iter()
                    .map(|finding| {
                        format!(
                            "{}x{}:{:.4}/{:.4}",
                            finding.left_chars,
                            finding.right_chars,
                            finding.similarity,
                            finding.length_adjusted_similarity
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                log::info!(
                    "[polish-diagnostics] session_id={} input_chars={} input_hash={} final_chars={} final_hash={} near_duplicate_count={} near_duplicates={} polish_failed={} provider={} model={}",
                    session_id,
                    transcript.text.chars().count(),
                    crate::output_cleaning::privacy_text_hash(&transcript.text),
                    polish_output.text.chars().count(),
                    crate::output_cleaning::privacy_text_hash(&polish_output.text),
                    findings.len(),
                    finding_summary,
                    polish_failed,
                    polish_output
                        .llm_call_label
                        .as_ref()
                        .map_or("", |label| label.provider.as_str()),
                    polish_output
                        .llm_call_label
                        .as_ref()
                        .map_or("", |label| label.model.as_str()),
                );
                if !findings.is_empty() {
                    log::warn!(
                        "[polish-diagnostics] adjacent near-duplicate output detected for session_id={} count={}",
                        session_id,
                        findings.len()
                    );
                }
            }

            remove_session(&sessions, session_id, &session);
            Ok(EngineResult {
                corrections_applied: !polish_returned_ok || polish_failed || unchanged,
                raw_text: transcript.text,
                asr_transcript,
                polished_text: polish_output.text,
                polish_source: polish_output.source_text,
                duration_ms: transcript.duration_ms,
                provider_failure,
                polish_failed,
                asr_ms,
                polish_ms,
                has_audio_recording,
                asr_call_label,
                llm_call_label: polish_output.llm_call_label,
            })
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArchiveAudioState {
    /// Archive is unavailable (already discarded or never created).
    Unavailable,
    /// Archive reported a write error; keep state non-recoverable without
    /// deleting partial forensic data.
    WriteError,
    /// Archive is available with zero complete PCM samples (< 2 bytes).
    Empty,
    /// Archive has at least one complete PCM sample (>= 2 bytes) and no write error.
    HasAudio,
    /// Backend could not report PCM length without error (e.g. `Unsupported`
    /// or transient metadata error) while archive is available and error-free;
    /// stay conservative and never delete unknown-length recordings.
    Unknown,
}

async fn inspect_archive_audio(archive: &Arc<dyn RecordingArchive>) -> ArchiveAudioState {
    if !archive.is_available() {
        return ArchiveAudioState::Unavailable;
    }
    if archive.write_error().is_some() {
        return ArchiveAudioState::WriteError;
    }
    match archive.pcm_byte_len().await {
        Ok(bytes) if bytes < 2 => ArchiveAudioState::Empty,
        Ok(_) => ArchiveAudioState::HasAudio,
        Err(error) => {
            log::debug!(
                "[recording] could not inspect archive PCM length ({:?}: {}); keeping archive state conservative",
                error.code,
                error.message
            );
            ArchiveAudioState::Unknown
        }
    }
}

async fn discard_empty_archive(
    archive: &Arc<dyn RecordingArchive>,
    has_audio_recording: &mut Option<bool>,
) {
    if archive.is_available() {
        if let Err(error) = archive.discard().await {
            log::warn!("[recording] failed to discard empty archive: {error}");
        }
    }
    *has_audio_recording = Some(false);
}

async fn discard_ephemeral_archive(
    archive: Option<&Arc<dyn RecordingArchive>>,
    has_audio_recording: &mut Option<bool>,
) {
    let Some(archive) = archive else {
        return;
    };
    if archive.is_available() {
        if let Err(error) = archive.discard().await {
            log::warn!("[recording] failed to discard ephemeral archive: {error}");
        }
    }
    *has_audio_recording = Some(archive.is_available());
}

async fn demote_failed_archive(
    archive: Option<&Arc<dyn RecordingArchive>>,
    output_target: DictationOutputTarget,
    has_audio_recording: &mut Option<bool>,
) {
    if output_target == DictationOutputTarget::CloudNote {
        discard_ephemeral_archive(archive, has_audio_recording).await;
        return;
    }
    let Some(archive) = archive else {
        return;
    };
    match inspect_archive_audio(archive).await {
        ArchiveAudioState::Empty => {
            discard_empty_archive(archive, has_audio_recording).await;
        }
        ArchiveAudioState::Unavailable | ArchiveAudioState::WriteError => {
            *has_audio_recording = Some(false);
        }
        ArchiveAudioState::HasAudio | ArchiveAudioState::Unknown => {
            if output_target != DictationOutputTarget::QuickNote {
                if let Err(error) = archive.demote_to_ordinary_recording().await {
                    log::warn!("[recording] failed to demote failed archive: {error}");
                }
            }
            *has_audio_recording = Some(archive.is_available() && archive.write_error().is_none());
        }
    }
}

fn find_session(
    sessions: &Arc<Mutex<HashMap<SessionId, Arc<PipelineSession>>>>,
    session_id: SessionId,
) -> Result<Arc<PipelineSession>, BackendError> {
    sessions
        .lock()
        .expect("pipeline session lock poisoned")
        .get(&session_id)
        .cloned()
        .ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "dictation pipeline session is not active",
            )
        })
}

async fn discard_pending_capture(
    pending_captures: &Arc<Mutex<HashMap<u64, Box<dyn PendingAudioCapture>>>>,
    generation: u64,
) -> Result<(), BackendError> {
    let capture = pending_captures
        .lock()
        .expect("pending capture lock poisoned")
        .remove(&generation);
    match capture {
        Some(capture) => capture.discard().await,
        None => Ok(()),
    }
}

fn remove_session(
    sessions: &Arc<Mutex<HashMap<SessionId, Arc<PipelineSession>>>>,
    session_id: SessionId,
    expected: &Arc<PipelineSession>,
) {
    let mut sessions = sessions.lock().expect("pipeline session lock poisoned");
    if sessions
        .get(&session_id)
        .is_some_and(|current| Arc::ptr_eq(current, expected))
    {
        sessions.remove(&session_id);
    }
}

/// A same-channel recovery retains its bounded retries and backoff. A
/// chunked initial replay skips the backoff on attempt 1. An explicitly
/// selected backup is tried once and never publishes draft text.
#[derive(Clone, Copy)]
enum ReplayPlan {
    ChunkedInitial,
    Retry,
    Backup,
}

const CLOUD_RETRY: ReplayPlan = ReplayPlan::Retry;

type AsrAttempt = (
    crate::ports::TranscriptOutput,
    Option<crate::auxiliary::AsrCallLabel>,
    crate::ports::TranscriptMetadata,
);

#[derive(Debug)]
struct AsrReplayFailure {
    error: Box<BackendError>,
    label: Option<crate::auxiliary::AsrCallLabel>,
}

impl AsrReplayFailure {
    fn new(error: BackendError, label: Option<crate::auxiliary::AsrCallLabel>) -> Self {
        Self {
            error: Box::new(error),
            label,
        }
    }

    fn without_label(error: BackendError) -> Self {
        Self::new(error, None)
    }

    fn error(&self) -> &BackendError {
        &self.error
    }

    fn into_parts(self) -> (BackendError, Option<crate::auxiliary::AsrCallLabel>) {
        (*self.error, self.label)
    }
}

/// The outcome of racing the cloud ASR against the local standby.
enum AsrRace {
    /// The cloud answered first (or the local model had nothing usable).
    /// `standby` is the local transcription still pending, if any, for the
    /// caller to use after a cloud error or to abandon.
    Cloud {
        result: Result<AsrAttempt, AsrReplayFailure>,
        standby: Option<LocalStandby>,
    },
    /// The local model finished first with a usable transcript.
    Local(AsrAttempt),
}

/// Let a fast cloud result avoid starting the native engine. An error or an
/// empty answer returns the still-lazy fallback for immediate use. Once the
/// grace period elapses, the first usable transcript wins.
async fn race_cloud_with_local_standby(
    mut cloud: BoxFuture<'static, Result<AsrAttempt, AsrReplayFailure>>,
    mut standby: LocalStandby,
) -> AsrRace {
    tokio::select! {
        biased;
        result = &mut cloud => return AsrRace::Cloud { result, standby: Some(standby) },
        _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
    }
    tokio::select! {
        biased;
        result = &mut cloud => AsrRace::Cloud {
            result,
            standby: Some(standby),
        },
        local = &mut standby.run => match local {
            Some(local) => AsrRace::Local(local),
            None => AsrRace::Cloud {
                result: cloud.await,
                standby: None,
            },
        },
    }
}

/// The session's local fallback model transcribing the frozen recording,
/// outside the pipeline's registered resources so that it can run alongside
/// the cloud call. Yields None when there is no usable result — the caller then
/// carries on with the cloud's outcome, so a missing or broken local model never
/// replaces the error the user's provider actually gave.
struct LocalStandby {
    run: BoxFuture<'static, Option<AsrAttempt>>,
    /// The started local session until it finishes, so that an abandoned
    /// standby can still release its model.
    started: Arc<Mutex<Option<Arc<dyn TranscriptionSession>>>>,
}

impl LocalStandby {
    fn new(
        engine: Arc<dyn TranscriptionEngine>,
        context: Arc<DictationContext>,
        session: Arc<PipelineSession>,
        session_id: SessionId,
        archive: Arc<dyn RecordingArchive>,
    ) -> Self {
        let started: Arc<Mutex<Option<Arc<dyn TranscriptionSession>>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&started);
        let run = Box::pin(async move {
            let transcribe = async {
                let fallback = context.asr_fallback.clone()?;
                if !archive.is_available() || archive.write_error().is_some() {
                    return None;
                }
                let total_bytes = archive
                    .pcm_byte_len()
                    .await
                    .ok()
                    .filter(|&bytes| bytes > 0)?;
                let fallback_provider = fallback.provider_type.clone();
                let mut local = (*context).clone();
                local.asr = fallback;
                local.asr_fallback = None;
                let prepared = match engine.prepare(session_id, Arc::new(local)).await {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        log::warn!(
                            "[dictation] local ASR standby unavailable: {}",
                            error.message
                        );
                        return None;
                    }
                };
                // Long recordings run through the local fallback in bounded,
                // tail-balanced ranged slices so RAM stays bounded and long audio
                // never stalls or emits tiny trailing segments.
                let mut combined_text = String::new();
                let mut last_label = None;
                let mut last_metadata = crate::ports::TranscriptMetadata::default();
                let segments =
                    crate::long_recording::replay_segments(&fallback_provider, total_bytes);
                for (offset, seg_len) in segments {
                    if session.cancelled.load(Ordering::Acquire) {
                        return None;
                    }
                    let seg_len = usize::try_from(seg_len).ok()?;
                    let pcm = match archive.read_pcm_range(offset, seg_len).await {
                        Ok(pcm) if pcm.len() == seg_len => pcm,
                        Ok(_) => {
                            log::warn!(
                                "[dictation] local ASR standby hit short archive read at offset={offset}"
                            );
                            return None;
                        }
                        Err(error) => {
                            log::warn!(
                                "[dictation] local ASR standby failed reading archive: {}",
                                error.message
                            );
                            return None;
                        }
                    };
                    // Partials stay private: the cloud may still win.
                    let transcription = match prepared.start(Arc::new(DiscardedTextStream)).await {
                        Ok(transcription) => transcription,
                        Err(error) => {
                            log::warn!(
                                "[dictation] local ASR standby failed to start: {}",
                                error.message
                            );
                            return None;
                        }
                    };
                    *slot.lock().expect("local standby lock poisoned") =
                        Some(Arc::clone(&transcription));
                    let label = transcription.asr_call_label();
                    transcription.consume_pcm_chunk(&pcm);
                    let result = transcription.finish().await;
                    let metadata = transcription.transcript_metadata();
                    slot.lock().expect("local standby lock poisoned").take();
                    match result {
                        Ok(output) => {
                            last_label = label.or(last_label);
                            last_metadata = metadata;
                            if !combined_text.is_empty() && !output.text.is_empty() {
                                combined_text.push('\n');
                            }
                            combined_text.push_str(&output.text);
                        }
                        Err(error) => {
                            log::warn!("[dictation] local ASR standby failed: {}", error.message);
                            return None;
                        }
                    }
                }
                if combined_text.trim().is_empty() {
                    log::warn!("[dictation] local ASR standby returned an empty transcript");
                    None
                } else {
                    Some((
                        crate::ports::TranscriptOutput {
                            text: combined_text,
                            duration_ms: crate::long_recording::duration_ms(total_bytes),
                        },
                        last_label,
                        last_metadata,
                    ))
                }
            };
            tokio::select! {
                result = transcribe => result,
                _ = wait_until_cancelled(&session) => {
                    let started = slot.lock().expect("local standby lock poisoned").take();
                    if let Some(transcription) = started {
                        let _ = transcription.cancel().await;
                    }
                    None
                }
            }
        });
        Self { run, started }
    }

    async fn result(self) -> Option<AsrAttempt> {
        self.run.await
    }

    /// Stops a standby whose result is no longer needed and releases its model.
    async fn abandon(self) {
        let started = self
            .started
            .lock()
            .expect("local standby lock poisoned")
            .take();
        if let Some(transcription) = started {
            // Give online sessions a chance to close only their own stream
            // before dropping an in-flight operation retires its transport.
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(500),
                transcription.cancel(),
            )
            .await;
        }
    }
}

async fn wait_until_cancelled(session: &PipelineSession) {
    while !session.cancelled.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

struct DiscardedTextStream;

impl TextStreamSink for DiscardedTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

async fn validate_retry_archive_bytes(
    archive: Option<&Arc<dyn RecordingArchive>>,
    require_exact_length: bool,
    captured_pcm_bytes: u64,
) -> Option<(Arc<dyn RecordingArchive>, u64)> {
    let archive =
        archive.filter(|archive| archive.is_available() && archive.write_error().is_none())?;
    let total_bytes = archive.pcm_byte_len().await.ok()?;
    (total_bytes > 0 && (!require_exact_length || total_bytes == captured_pcm_bytes))
        .then(|| (Arc::clone(archive), total_bytes))
}

#[allow(clippy::too_many_arguments)]
async fn transcribe_with_backups(
    engine: &Arc<dyn TranscriptionEngine>,
    session: &Arc<PipelineSession>,
    session_id: SessionId,
    progress: &Arc<dyn EngineProgressSink>,
    archive: Arc<dyn RecordingArchive>,
    bytes: u64,
    first_error: BackendError,
    replay_pacing: bool,
) -> Result<(AsrAttempt, crate::dictation_context::ProviderInvocation), AsrReplayFailure> {
    let context = session.context();
    let mut failure = AsrReplayFailure::without_label(first_error);
    for provider in &context.failover.asr {
        if session.cancelled.load(Ordering::Acquire) || !context.can_retry_asr() {
            break;
        }
        let mut alternate = (*context).clone();
        alternate.asr = provider.clone();
        alternate.asr_fallback = None;
        // A backup that fails the way its kind of channel fails (a cloud
        // provider error, a local model that is missing or broken) moves on to
        // the next one; anything else ends the chain.
        let skippable = |error: &BackendError| {
            crate::channel_failover::asr_failure_allows_backup(&provider.provider_type, error)
        };
        let prepared = match Arc::clone(engine).prepare(session_id, Arc::new(alternate)).await {
            Ok(prepared) => prepared,
            Err(error) if skippable(&error) => {
                failure = AsrReplayFailure::without_label(error);
                continue;
            }
            Err(error) => return Err(AsrReplayFailure::without_label(error)),
        };
        let result = retry_transcription_from_archive(
            prepared,
            Arc::clone(session),
            session_id,
            Arc::clone(progress),
            Arc::clone(&archive),
            bytes,
            &provider.provider_type,
            ReplayPlan::Backup,
            replay_pacing,
        )
        .await;
        match result {
            Ok((text, label, metadata)) => {
                let label = label.unwrap_or_else(|| {
                    crate::auxiliary::AsrCallLabel::new(&provider.provider_type, provider.model.clone())
                });
                return Ok(((text, Some(label), metadata), provider.clone()));
            }
            Err(err) if skippable(err.error()) => {
                failure = err;
            }
            Err(err) => return Err(err),
        }
    }
    Err(failure)
}

#[allow(clippy::too_many_arguments)]
async fn retry_transcription_from_archive(
    prepared: Arc<dyn PreparedTranscription>,
    session: Arc<PipelineSession>,
    session_id: SessionId,
    progress: Arc<dyn EngineProgressSink>,
    archive: Arc<dyn RecordingArchive>,
    total_bytes: u64,
    provider_type: &str,
    plan: ReplayPlan,
    replay_pacing: bool,
) -> Result<AsrAttempt, AsrReplayFailure> {
    let mut segments = crate::long_recording::replay_segments(provider_type, total_bytes);
    let Some(first) = segments.next() else {
        return Err(AsrReplayFailure::without_label(BackendError::new(
            BackendErrorCode::Persistence,
            "longRecordingArchiveIncomplete",
        )));
    };
    let Some(second) = segments.next() else {
        let (offset, total) = first;
        let len = usize::try_from(total).map_err(|_| {
            AsrReplayFailure::without_label(BackendError::new(
                BackendErrorCode::Persistence,
                "longRecordingArchiveIncomplete",
            ))
        })?;
        let pcm = archive
            .read_pcm_range(offset, len)
            .await
            .map_err(AsrReplayFailure::without_label)?;
        if pcm.len() != len {
            return Err(AsrReplayFailure::without_label(BackendError::new(
                BackendErrorCode::Persistence,
                "longRecordingArchiveIncomplete",
            )));
        }
        return retry_transcription_segment(
            prepared,
            session,
            session_id,
            progress,
            pcm,
            provider_type,
            plan,
            matches!(plan, ReplayPlan::Retry),
            replay_pacing,
        )
        .await;
    };
    let mut text = String::new();
    let mut label = None;
    let mut metadata = crate::ports::TranscriptMetadata::default();
    for (offset, seg_len) in [first, second].into_iter().chain(segments) {
        if session.cancelled.load(Ordering::Acquire) {
            return Err(AsrReplayFailure::new(
                cancelled_error("dictation was cancelled before retry segment read"),
                label,
            ));
        }
        let seg_len = usize::try_from(seg_len).map_err(|_| {
            AsrReplayFailure::new(
                BackendError::new(
                    BackendErrorCode::Persistence,
                    "longRecordingArchiveIncomplete",
                ),
                label.clone(),
            )
        })?;
        let chunk = archive
            .read_pcm_range(offset, seg_len)
            .await
            .map_err(|error| AsrReplayFailure::new(error, label.clone()))?;
        if chunk.len() != seg_len {
            return Err(AsrReplayFailure::new(
                BackendError::new(
                    BackendErrorCode::Persistence,
                    "longRecordingArchiveIncomplete",
                ),
                label,
            ));
        }
        let (part, part_label, part_metadata) = retry_transcription_segment(
            Arc::clone(&prepared),
            Arc::clone(&session),
            session_id,
            Arc::clone(&progress),
            chunk,
            provider_type,
            plan,
            false,
            replay_pacing,
        )
        .await?;
        if !text.is_empty() && !part.text.is_empty() {
            text.push('\n');
        }
        text.push_str(&part.text);
        label = part_label.or(label);
        metadata = part_metadata;
    }
    Ok((
        crate::ports::TranscriptOutput {
            text,
            duration_ms: crate::long_recording::duration_ms(total_bytes),
        },
        label,
        metadata,
    ))
}

pub(crate) async fn polish_long_recording(
    polisher: Arc<dyn TextPolisher>,
    session_id: SessionId,
    context: Arc<DictationContext>,
    raw_text: String,
    cancelled: &AtomicBool,
) -> Result<crate::ports::PolishOutput, BackendError> {
    polish_recording_chunks(
        polisher,
        session_id,
        context,
        crate::long_recording::text_chunks(&raw_text)
            .into_iter()
            .map(str::to_owned)
            .collect(),
        cancelled,
    )
    .await
    .map(|(output, _)| output)
}

async fn polish_on_channel(
    polisher: &dyn TextPolisher,
    session_id: SessionId,
    context: &mut Arc<DictationContext>,
    input: &str,
    partials: Arc<dyn TextStreamSink>,
    cancelled: &AtomicBool,
) -> Result<crate::ports::PolishOutput, BackendError> {
    let primary = polisher
        .polish(session_id, Arc::clone(context), input.to_owned(), partials)
        .await;
    let Err(error) = &primary else {
        return primary;
    };
    let (Some(recovery), Some(backup)) = (&context.model_recovery, context.failover.llm.first())
    else {
        return primary;
    };
    if context.polish.has_materials
        || cancelled.load(Ordering::Acquire)
        || !context.can_retry_polish()
        || !recovery.claim_backup(error)
    {
        return primary;
    }
    let mut alternate = (**context).clone();
    alternate.llm = backup.clone();
    alternate.discard_invalid_document_context();
    // Keep the approved destination for any remaining recording chunks.
    *context = Arc::new(alternate);
    polisher
        .polish(
            session_id,
            Arc::clone(context),
            input.to_owned(),
            Arc::new(DiscardTextStream),
        )
        .await
}

async fn polish_recording_chunks(
    polisher: Arc<dyn TextPolisher>,
    session_id: SessionId,
    context: Arc<DictationContext>,
    chunks: Vec<String>,
    cancelled: &AtomicBool,
) -> Result<(crate::ports::PolishOutput, bool), BackendError> {
    let mut context = (*context).clone();
    context.polish.llm_thinking_enabled = false;
    // Keep the selected style and every input character; reduce reasoning work,
    // not the amount of user content sent to the model.
    if let Some(overrides) = &mut context.polish.polish_request_overrides {
        overrides.reasoning_effort = None;
    }
    let recovery = context
        .model_recovery
        .get_or_insert_with(Default::default)
        .clone();
    let mut context = Arc::new(context);
    let mut result = crate::ports::PolishOutput::text(String::new());
    let mut sources = Vec::new();
    let mut all_have_source = true;
    let mut all_chunks_unchanged = true;
    for chunk in chunks {
        if chunk.trim().is_empty() {
            result.text.push_str(&chunk);
            sources.push(chunk.to_string());
            continue;
        }
        // Route only this chunk. Replaying the recording would resubmit
        // earlier chunks that have already completed.
        let output = loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error("long recording polishing was cancelled"));
            }
            let output = polish_on_channel(
                polisher.as_ref(),
                session_id,
                &mut context,
                &chunk,
                Arc::new(DiscardTextStream),
                cancelled,
            )
            .await;
            let error = match output {
                Ok(output)
                    if crate::dictation_references::preserves_speech(&chunk, &output.text) =>
                {
                    break output
                }
                Ok(_) => BackendError::new(BackendErrorCode::Provider, "llmResponseIncomplete"),
                Err(error)
                    if error.code == BackendErrorCode::Provider
                        && error.provider_failure()
                            == Some(crate::ProviderFailure::ResponseIncomplete) =>
                {
                    error
                }
                Err(error) => return Err(error),
            };
            if !recovery.claim(crate::polish::RecoveryReason::RetryChunk) {
                return Err(error);
            }
        };
        all_chunks_unchanged &= output.text.trim() == chunk.trim();
        if !result.text.is_empty() {
            result.text.push_str("\n\n");
        }
        result.text.push_str(&output.text);
        match output.source_text {
            Some(source) => sources.push(source),
            None => all_have_source = false,
        }
        result.llm_call_label = output.llm_call_label.or(result.llm_call_label);
    }
    result.source_text = (all_have_source && !sources.is_empty()).then(|| sources.join("\n\n"));
    Ok((result, all_chunks_unchanged))
}

#[allow(clippy::too_many_arguments)]
async fn retry_transcription_segment(
    prepared: Arc<dyn PreparedTranscription>,
    session: Arc<PipelineSession>,
    session_id: SessionId,
    progress: Arc<dyn EngineProgressSink>,
    pcm: Vec<u8>,
    provider_type: &str,
    plan: ReplayPlan,
    publish_partials: bool,
    replay_pacing: bool,
) -> Result<AsrAttempt, AsrReplayFailure> {
    let mut last_label = None;
    let attempts = match plan {
        ReplayPlan::ChunkedInitial | ReplayPlan::Retry => 2,
        ReplayPlan::Backup => 1,
    };
    for attempt in 1..=attempts {
        if session.cancelled.load(Ordering::Acquire) {
            return Err(AsrReplayFailure::new(
                cancelled_error("dictation was cancelled before retry attempt"),
                last_label,
            ));
        }
        if matches!(plan, ReplayPlan::Backup) && !session.context().can_retry_asr() {
            return Err(AsrReplayFailure::new(
                cancelled_error("backup transcription revoked"),
                last_label,
            ));
        }
        let needs_backoff = matches!(plan, ReplayPlan::Retry)
            || (matches!(plan, ReplayPlan::ChunkedInitial) && attempt > 1);
        if needs_backoff {
            let delay_step = if matches!(plan, ReplayPlan::ChunkedInitial) {
                attempt - 1
            } else {
                attempt
            };
            if let Err(error) = cancellable_sleep_until(
                tokio::time::Instant::now() + std::time::Duration::from_millis(500 * delay_step),
                || {
                    session.cancelled.load(Ordering::Acquire).then(|| {
                        cancelled_error("dictation was cancelled during ASR retry backoff")
                    })
                },
            )
            .await
            {
                return Err(AsrReplayFailure::new(error, last_label));
            }
        }
        let partials: Arc<dyn TextStreamSink> = if publish_partials {
            Arc::new(TranscriptProgressForwarder {
                session_id,
                progress: Arc::clone(&progress),
            })
        } else {
            Arc::new(DiscardTextStream)
        };
        let transcription = match prepared.start(partials).await {
            Ok(transcription) => transcription,
            Err(_) if session.cancelled.load(Ordering::Acquire) => {
                return Err(AsrReplayFailure::new(
                    cancelled_error("dictation was cancelled while retry ASR was starting"),
                    last_label,
                ));
            }
            Err(error) if error.retryable && attempt < attempts => continue,
            Err(error) => return Err(AsrReplayFailure::new(error, last_label)),
        };
        last_label = transcription.asr_call_label();
        let registered = {
            let mut resources = session
                .resources
                .lock()
                .expect("pipeline resource lock poisoned");
            // Cancellation may have removed the pipeline while the provider
            // was creating this retry. Publish the new resource and reset its
            // once-only flags under the same lock used by cancel(), so that
            // cancel either owns this retry or the late-start path cleans it.
            if session.cancelled.load(Ordering::Acquire) {
                false
            } else {
                session
                    .transcription_cancelled
                    .store(false, Ordering::Release);
                session
                    .transcription_finished
                    .store(false, Ordering::Release);
                resources.transcription = Some(Arc::clone(&transcription));
                resources.buffered = None;
                true
            }
        };
        if !registered {
            // The global once flag belongs to the previous attempt. This
            // unregistered resource must be cancelled directly, never fed.
            let _ = transcription.cancel().await;
            return Err(AsrReplayFailure::new(
                cancelled_error("dictation was cancelled while retry ASR was starting"),
                last_label,
            ));
        }
        if session.cancelled.load(Ordering::Acquire)
            || (matches!(plan, ReplayPlan::Backup) && !session.context().can_retry_asr())
        {
            let _ = cancel_transcription_once(&session, transcription).await;
            return Err(AsrReplayFailure::new(
                cancelled_error("dictation was cancelled before retry audio replay"),
                last_label,
            ));
        }
        let pacing_provider = last_label
            .as_ref()
            .map(|label| label.provider.as_str())
            .unwrap_or(provider_type);
        if replay_pacing && crate::asr::stream_replay_rate_multiplier(pacing_provider).is_some() {
            // Match the realtime endpoint's pacing so replayed audio never floods
            // the provider send queue or trips upstream packet timeouts.
            let mut prev_len: Option<usize> = None;
            for chunk in pcm.chunks(crate::asr::volcengine::TARGET_AUDIO_CHUNK_BYTES) {
                if let Some(sent_len) = prev_len {
                    if let Some(interval) =
                        crate::asr::stream_replay_interval(pacing_provider, sent_len)
                    {
                        if let Err(error) =
                            cancellable_sleep_until(tokio::time::Instant::now() + interval, || {
                                if session.cancelled.load(Ordering::Acquire) {
                                    Some(cancelled_error(
                                        "dictation was cancelled during ASR retry pacing",
                                    ))
                                } else if matches!(plan, ReplayPlan::Backup)
                                    && !session.context().can_retry_asr()
                                {
                                    Some(cancelled_error("backup transcription revoked"))
                                } else {
                                    None
                                }
                            })
                            .await
                        {
                            let _ = cancel_transcription_once(&session, Arc::clone(&transcription))
                                .await;
                            return Err(AsrReplayFailure::new(error, last_label));
                        }
                    }
                }
                if matches!(plan, ReplayPlan::Backup) && !session.context().can_retry_asr() {
                    let _ = cancel_transcription_once(&session, transcription).await;
                    return Err(AsrReplayFailure::new(
                        cancelled_error("backup transcription revoked"),
                        last_label,
                    ));
                }
                transcription.consume_pcm_chunk(chunk);
                prev_len = Some(chunk.len());
            }
        } else {
            transcription.consume_pcm_chunk(&pcm);
        }
        let transcription_result = transcription.finish().await;
        last_label = transcription.asr_call_label().or(last_label);
        let metadata = transcription.transcript_metadata();
        for notification in transcription.take_progress_notifications() {
            if let Err(error) = publish_progress(
                &session,
                session_id,
                &progress,
                EngineProgress::Notification(notification),
            ) {
                return Err(AsrReplayFailure::new(error, last_label));
            }
        }
        match transcription_result {
            Ok(output) => {
                session
                    .transcription_finished
                    .store(true, Ordering::Release);
                return Ok((output, last_label, metadata));
            }
            Err(error) => {
                let _ = cancel_transcription_once(&session, transcription).await;
                if !error.retryable || attempt == attempts {
                    return Err(AsrReplayFailure::new(error, last_label));
                }
            }
        }
    }
    unreachable!("retry loop always returns")
}

async fn cancellable_sleep_until(
    deadline: tokio::time::Instant,
    mut aborted: impl FnMut() -> Option<BackendError>,
) -> Result<(), BackendError> {
    loop {
        if let Some(error) = aborted() {
            return Err(error);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        tokio::time::sleep(remaining.min(std::time::Duration::from_millis(25))).await;
    }
}

async fn cancel_transcription_once<T>(
    session: &Arc<PipelineSession>,
    transcription: Arc<T>,
) -> Result<(), BackendError>
where
    T: TranscriptionSession + ?Sized,
{
    if session.transcription_finished.load(Ordering::Acquire)
        || session.transcription_cancelled.swap(true, Ordering::AcqRel)
    {
        return Ok(());
    }
    transcription.cancel().await
}

async fn cancel_polisher_once(
    session: &Arc<PipelineSession>,
    polisher: &Arc<dyn TextPolisher>,
    session_id: SessionId,
) -> Result<(), BackendError> {
    if session.polisher_cancelled.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    polisher.cancel(session_id).await
}

fn publish_progress(
    session: &Arc<PipelineSession>,
    session_id: SessionId,
    progress: &Arc<dyn EngineProgressSink>,
    event: EngineProgress,
) -> Result<(), BackendError> {
    if session.cancelled.load(Ordering::Acquire) {
        return Err(cancelled_error(
            "dictation progress arrived after cancellation",
        ));
    }
    progress.publish(session_id, event)
}

fn strategy_skips_polish(
    context: &DictationContext,
    decision: Option<&crate::polish_strategy::PolishStrategyDecision>,
) -> bool {
    matches!(
        decision,
        Some(crate::polish_strategy::PolishStrategyDecision::Skip)
    ) && !context.polish.translation_active
        && context.is_plain_dictation_output()
}

fn can_fallback_to_raw(policy: PolishFailurePolicy, error: &BackendError) -> bool {
    policy == PolishFailurePolicy::UseRawText
        && matches!(
            error.code,
            BackendErrorCode::Provider | BackendErrorCode::Unsupported
        )
}

fn cancelled_error(message: &'static str) -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, message)
}

fn retain_first_error(first_error: &mut Option<BackendError>, result: Result<(), BackendError>) {
    if first_error.is_none() {
        if let Err(error) = result {
            *first_error = Some(error);
        }
    }
}

pub(crate) fn buffered_transcription_session(
    prepared: Arc<dyn PreparedTranscription>,
    context: Arc<DictationContext>,
    partials: Arc<dyn TextStreamSink>,
    progress: Arc<dyn RecordingProgressSink>,
    task_spawner: Arc<dyn crate::TaskSpawner>,
) -> Arc<dyn TranscriptionSession> {
    let partials = if context.recording.transcribe_after_stop {
        Arc::new(DiscardTextStream) as Arc<dyn TextStreamSink>
    } else {
        partials
    };
    let buffered = Arc::new(BufferedTranscriptionSession::new(
        prepared, partials, progress,
    ));
    if !context.recording.transcribe_after_stop {
        buffered.attach_in_background(task_spawner);
    }
    buffered
}

struct BufferedTranscriptionSession {
    inner: Arc<BufferedTranscriptionInner>,
}

struct BufferedTranscriptionInner {
    prepared: Arc<dyn PreparedTranscription>,
    partials: Arc<dyn TextStreamSink>,
    progress: Arc<dyn RecordingProgressSink>,
    limit_notified: AtomicBool,
    has_nonzero_pcm: AtomicBool,
    received_pcm_bytes: AtomicU64,
    limit_threshold_bytes: usize,
    spill_threshold_bytes: usize,
    spill_archive: Mutex<Option<Arc<dyn RecordingArchive>>>,
    state: Mutex<BufferedTranscriptionState>,
    cancel_start: tokio::sync::Notify,
}

enum BufferedTranscriptionState {
    Buffering(Vec<u8>),
    SpilledToArchive {
        archive: Arc<dyn RecordingArchive>,
    },
    Attaching {
        pcm: Vec<u8>,
        waiter: Arc<tokio::sync::Notify>,
    },
    Direct(Arc<dyn TranscriptionSession>),
    Failed(BackendError),
    Cancelled,
}

enum AttachSource {
    Memory(Vec<u8>),
    Archive {
        archive: Arc<dyn RecordingArchive>,
        expected_bytes: u64,
    },
}

impl BufferedTranscriptionSession {
    fn new(
        prepared: Arc<dyn PreparedTranscription>,
        partials: Arc<dyn TextStreamSink>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> Self {
        Self::new_with_thresholds(
            prepared,
            partials,
            progress,
            BUFFERED_TRANSCRIPTION_STOP_THRESHOLD_BYTES,
            STABLE_SPILL_THRESHOLD_BYTES,
        )
    }

    #[cfg(test)]
    fn new_with_limit(
        prepared: Arc<dyn PreparedTranscription>,
        partials: Arc<dyn TextStreamSink>,
        progress: Arc<dyn RecordingProgressSink>,
        limit_threshold_bytes: usize,
    ) -> Self {
        Self::new_with_thresholds(
            prepared,
            partials,
            progress,
            limit_threshold_bytes,
            STABLE_SPILL_THRESHOLD_BYTES,
        )
    }

    fn new_with_thresholds(
        prepared: Arc<dyn PreparedTranscription>,
        partials: Arc<dyn TextStreamSink>,
        progress: Arc<dyn RecordingProgressSink>,
        limit_threshold_bytes: usize,
        spill_threshold_bytes: usize,
    ) -> Self {
        Self {
            inner: Arc::new(BufferedTranscriptionInner {
                prepared,
                partials,
                progress,
                limit_notified: AtomicBool::new(false),
                has_nonzero_pcm: AtomicBool::new(false),
                received_pcm_bytes: AtomicU64::new(0),
                limit_threshold_bytes,
                spill_threshold_bytes,
                spill_archive: Mutex::new(None),
                state: Mutex::new(BufferedTranscriptionState::Buffering(Vec::new())),
                cancel_start: tokio::sync::Notify::new(),
            }),
        }
    }

    fn enable_archive_spill(&self, archive: Arc<dyn RecordingArchive>) {
        if !archive.is_available() || archive.write_error().is_some() {
            return;
        }
        *self
            .inner
            .spill_archive
            .lock()
            .expect("spill archive lock poisoned") = Some(Arc::clone(&archive));
        let mut state = self
            .inner
            .state
            .lock()
            .expect("buffered transcription lock poisoned");
        if let BufferedTranscriptionState::Buffering(buffer) = &*state {
            if buffer.len() >= self.inner.spill_threshold_bytes {
                *state = BufferedTranscriptionState::SpilledToArchive { archive };
            }
        }
    }

    fn attach(&self) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let waiter = Arc::new(tokio::sync::Notify::new());
        let start = {
            let mut state = self
                .inner
                .state
                .lock()
                .expect("buffered transcription lock poisoned");
            match &mut *state {
                BufferedTranscriptionState::Buffering(pcm) => {
                    let pcm = std::mem::take(pcm);
                    *state = BufferedTranscriptionState::Attaching {
                        pcm: Vec::new(),
                        waiter: Arc::clone(&waiter),
                    };
                    AttachSource::Memory(pcm)
                }
                BufferedTranscriptionState::SpilledToArchive { archive } => {
                    let archive = Arc::clone(archive);
                    let expected_bytes = self.inner.received_pcm_bytes.load(Ordering::Acquire);
                    *state = BufferedTranscriptionState::Attaching {
                        pcm: Vec::new(),
                        waiter: Arc::clone(&waiter),
                    };
                    AttachSource::Archive {
                        archive,
                        expected_bytes,
                    }
                }
                BufferedTranscriptionState::Direct(session) => {
                    let session = Arc::clone(session);
                    return Box::pin(async move { Ok(session) });
                }
                BufferedTranscriptionState::Failed(error) => {
                    let error = error.clone();
                    return Box::pin(async move { Err(error) });
                }
                BufferedTranscriptionState::Cancelled => {
                    return Box::pin(async {
                        Err(cancelled_error("transcription buffer was cancelled"))
                    });
                }
                BufferedTranscriptionState::Attaching { .. } => {
                    let waiter = match &*state {
                        BufferedTranscriptionState::Attaching { waiter, .. } => Arc::clone(waiter),
                        _ => unreachable!("buffer state changed while it was locked"),
                    };
                    let inner = Arc::clone(&self.inner);
                    return Box::pin(async move {
                        loop {
                            let notified = waiter.notified();
                            tokio::pin!(notified);
                            notified.as_mut().enable();
                            match &*inner
                                .state
                                .lock()
                                .expect("buffered transcription lock poisoned")
                            {
                                BufferedTranscriptionState::Direct(session) => {
                                    return Ok(Arc::clone(session));
                                }
                                BufferedTranscriptionState::Failed(error) => {
                                    return Err(error.clone());
                                }
                                BufferedTranscriptionState::Cancelled => {
                                    return Err(cancelled_error(
                                        "transcription buffer was cancelled",
                                    ));
                                }
                                BufferedTranscriptionState::Attaching { .. } => {}
                                BufferedTranscriptionState::Buffering(_)
                                | BufferedTranscriptionState::SpilledToArchive { .. } => {
                                    return Err(BackendError::new(
                                        BackendErrorCode::Internal,
                                        "transcription attachment did not settle",
                                    ));
                                }
                            }
                            notified.await;
                        }
                    });
                }
            }
        };
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { attach_buffered_transcription(inner, start, waiter).await })
    }

    fn attach_in_background(&self, task_spawner: Arc<dyn crate::TaskSpawner>) {
        let attaching = self.attach();
        task_spawner.spawn(Box::pin(async move {
            if let Err(error) = attaching.await {
                log::warn!("provider-only transcription startup failed: {error}");
            }
        }));
    }

    fn prepared(&self) -> Arc<dyn PreparedTranscription> {
        Arc::clone(&self.inner.prepared)
    }

    fn downstream(&self) -> Option<Arc<dyn TranscriptionSession>> {
        match &*self
            .inner
            .state
            .lock()
            .expect("buffered transcription lock poisoned")
        {
            BufferedTranscriptionState::Direct(session) => Some(Arc::clone(session)),
            _ => None,
        }
    }
}

fn attach_buffered_transcription(
    inner: Arc<BufferedTranscriptionInner>,
    source: AttachSource,
    waiter: Arc<tokio::sync::Notify>,
) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
    Box::pin(async move {
        let _notify = NotifyOnDrop { waiter };
        if matches!(
            *inner
                .state
                .lock()
                .expect("buffered transcription lock poisoned"),
            BufferedTranscriptionState::Cancelled
        ) {
            return Err(cancelled_error(
                "transcription cancelled before provider startup",
            ));
        }

        let archive_stream = match &source {
            AttachSource::Memory(_) => None,
            AttachSource::Archive {
                archive,
                expected_bytes,
            } => {
                if let Some(write_err) = archive.write_error() {
                    let error = BackendError::new(BackendErrorCode::Persistence, write_err);
                    set_buffer_failed_unless_cancelled(&inner, error.clone());
                    return Err(error);
                }
                match archive.pcm_byte_len().await {
                    Ok(total_bytes) if total_bytes > 0 && total_bytes == *expected_bytes => {
                        Some((Arc::clone(archive), total_bytes))
                    }
                    Ok(_) => {
                        let error = BackendError::new(
                            BackendErrorCode::Persistence,
                            "stableModeArchiveIncomplete",
                        );
                        set_buffer_failed_unless_cancelled(&inner, error.clone());
                        return Err(error);
                    }
                    Err(error) => {
                        set_buffer_failed_unless_cancelled(&inner, error.clone());
                        return Err(error);
                    }
                }
            }
        };

        let start = tokio::select! {
            // If a native handle is already available, let the normal cleanup
            // below cancel it. Otherwise drop the loading future immediately.
            biased;
            result = inner.prepared.start(Arc::clone(&inner.partials)) => result,
            _ = inner.cancel_start.notified() => {
                return Err(cancelled_error("transcription cancelled during startup"));
            }
        };
        let downstream = match start {
            Ok(session) => session,
            Err(error) => {
                let mut state = inner
                    .state
                    .lock()
                    .expect("buffered transcription lock poisoned");
                if matches!(*state, BufferedTranscriptionState::Cancelled) {
                    return Err(cancelled_error(
                        "transcription buffer was cancelled while ASR was starting",
                    ));
                }
                *state = BufferedTranscriptionState::Failed(error.clone());
                return Err(error);
            }
        };

        let mut first_chunk = match source {
            AttachSource::Memory(pcm) => (!pcm.is_empty()).then_some(pcm),
            AttachSource::Archive { .. } => None,
        };

        if let Some((archive, total_bytes)) = archive_stream {
            let mut offset = 0u64;
            while offset < total_bytes {
                if matches!(
                    &*inner
                        .state
                        .lock()
                        .expect("buffered transcription lock poisoned"),
                    BufferedTranscriptionState::Cancelled
                ) {
                    let _ = downstream.cancel().await;
                    return Err(cancelled_error(
                        "transcription buffer was cancelled while streaming archive",
                    ));
                }
                let seg_len = (BUFFERED_TRANSCRIPTION_FORWARD_CHUNK_BYTES as u64)
                    .min(total_bytes - offset) as usize;
                match archive.read_pcm_range(offset, seg_len).await {
                    Ok(chunk) if !chunk.is_empty() => {
                        downstream.consume_pcm_chunk(&chunk);
                        offset += chunk.len() as u64;
                        // Bound the provider queue as well as the archive read buffer.
                        // Send workers retain authority over individual websocket frame timing.
                        if let Some(interval) = downstream.asr_call_label().and_then(|label| {
                            crate::asr::stream_replay_interval(&label.provider, chunk.len())
                        }) {
                            if let Err(error) = cancellable_sleep_until(
                                tokio::time::Instant::now() + interval,
                                || {
                                    matches!(
                                        &*inner
                                            .state
                                            .lock()
                                            .expect("buffered transcription lock poisoned"),
                                        BufferedTranscriptionState::Cancelled
                                    )
                                    .then(|| {
                                        cancelled_error(
                                            "transcription cancelled while replaying archive",
                                        )
                                    })
                                },
                            )
                            .await
                            {
                                let _ = downstream.cancel().await;
                                return Err(error);
                            }
                        }
                    }
                    Ok(_) => {
                        let error = BackendError::new(
                            BackendErrorCode::Persistence,
                            "stableModeArchiveIncomplete",
                        );
                        let _ = downstream.cancel().await;
                        set_buffer_failed_unless_cancelled(&inner, error.clone());
                        return Err(error);
                    }
                    Err(error) => {
                        let _ = downstream.cancel().await;
                        set_buffer_failed_unless_cancelled(&inner, error.clone());
                        return Err(error);
                    }
                }
            }
        }

        loop {
            let chunk = if let Some(chunk) = first_chunk.take().filter(|chunk| !chunk.is_empty()) {
                if matches!(
                    &*inner
                        .state
                        .lock()
                        .expect("buffered transcription lock poisoned"),
                    BufferedTranscriptionState::Cancelled
                ) {
                    Err(cancelled_error(
                        "transcription buffer was cancelled while ASR was starting",
                    ))
                } else {
                    Ok(chunk)
                }
            } else {
                let mut state = inner
                    .state
                    .lock()
                    .expect("buffered transcription lock poisoned");
                match &mut *state {
                    BufferedTranscriptionState::Attaching { pcm, .. } if pcm.is_empty() => {
                        *state = BufferedTranscriptionState::Direct(Arc::clone(&downstream));
                        return Ok(downstream);
                    }
                    BufferedTranscriptionState::Attaching { pcm, .. } => Ok(std::mem::take(pcm)),
                    BufferedTranscriptionState::Cancelled => Err(cancelled_error(
                        "transcription buffer was cancelled while ASR was starting",
                    )),
                    BufferedTranscriptionState::Failed(error) => Err(error.clone()),
                    BufferedTranscriptionState::Direct(session) => return Ok(Arc::clone(session)),
                    BufferedTranscriptionState::Buffering(_)
                    | BufferedTranscriptionState::SpilledToArchive { .. } => unreachable!(
                        "buffered transcription cannot return to buffering while attaching"
                    ),
                }
            };
            match chunk {
                Ok(chunk) => {
                    for chunk in chunk.chunks(BUFFERED_TRANSCRIPTION_FORWARD_CHUNK_BYTES) {
                        downstream.consume_pcm_chunk(chunk);
                    }
                }
                Err(error) => {
                    let _ = downstream.cancel().await;
                    return Err(error);
                }
            }
        }
    })
}

fn set_buffer_failed_unless_cancelled(inner: &BufferedTranscriptionInner, error: BackendError) {
    let mut state = inner
        .state
        .lock()
        .expect("buffered transcription lock poisoned");
    if !matches!(*state, BufferedTranscriptionState::Cancelled) {
        *state = BufferedTranscriptionState::Failed(error);
    }
}

struct NotifyOnDrop {
    waiter: Arc<tokio::sync::Notify>,
}

impl Drop for NotifyOnDrop {
    fn drop(&mut self) {
        self.waiter.notify_waiters();
        self.waiter.notify_one();
    }
}

impl AudioConsumer for BufferedTranscriptionSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.inner
            .received_pcm_bytes
            .fetch_add(pcm.len() as u64, Ordering::Relaxed);
        if !self.inner.has_nonzero_pcm.load(Ordering::Relaxed) && pcm.iter().any(|byte| *byte != 0)
        {
            self.inner.has_nonzero_pcm.store(true, Ordering::Release);
        }
        let (downstream, buffer_limit_reached) = {
            let mut state = self
                .inner
                .state
                .lock()
                .expect("buffered transcription lock poisoned");
            match &mut *state {
                BufferedTranscriptionState::Buffering(buffer) => {
                    buffer.extend_from_slice(pcm);
                    let spilled = if buffer.len() >= self.inner.spill_threshold_bytes {
                        self.inner
                            .spill_archive
                            .lock()
                            .expect("spill archive lock poisoned")
                            .clone()
                            .filter(|archive| {
                                archive.is_available() && archive.write_error().is_none()
                            })
                    } else {
                        None
                    };
                    if let Some(archive) = spilled {
                        *state = BufferedTranscriptionState::SpilledToArchive { archive };
                        (None, false)
                    } else {
                        (None, buffer.len() >= self.inner.limit_threshold_bytes)
                    }
                }
                BufferedTranscriptionState::Attaching { pcm: buffer, .. } => {
                    buffer.extend_from_slice(pcm);
                    (None, buffer.len() >= self.inner.limit_threshold_bytes)
                }
                BufferedTranscriptionState::SpilledToArchive { .. } => (None, false),
                BufferedTranscriptionState::Direct(session) => (Some(Arc::clone(session)), false),
                BufferedTranscriptionState::Failed(_) | BufferedTranscriptionState::Cancelled => {
                    (None, false)
                }
            }
        };
        if let Some(downstream) = downstream {
            downstream.consume_pcm_chunk(pcm);
        }
        if buffer_limit_reached
            && self
                .inner
                .limit_notified
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            // ponytail: one stop request only; if the host cannot honor it, PCM
            // may exceed 128 MiB until the caller stops. Never truncate the tail;
            // add a hard cap only with a product-level overflow policy.
            if let Err(error) = self
                .inner
                .progress
                .publish(crate::ports::RecordingEvent::LimitReached)
            {
                log::warn!("failed to request recording stop at PCM limit: {error}");
            }
        }
    }
}

impl TranscriptionSession for BufferedTranscriptionSession {
    fn asr_call_label(&self) -> Option<crate::auxiliary::AsrCallLabel> {
        self.downstream()
            .and_then(|session| session.asr_call_label())
    }

    fn transcript_metadata(&self) -> crate::ports::TranscriptMetadata {
        self.downstream()
            .map_or_else(crate::ports::TranscriptMetadata::default, |session| {
                session.transcript_metadata()
            })
    }

    fn take_progress_notifications(&self) -> Vec<crate::types::NotificationPayload> {
        self.downstream()
            .map_or_else(Vec::new, |session| session.take_progress_notifications())
    }

    fn finish(&self) -> BoxFuture<'static, Result<crate::ports::TranscriptOutput, BackendError>> {
        // Inspect after the caller stops capture. Cancellation remains independent
        // of audio validity, quiet non-zero samples do not trip a speech threshold,
        // and < 100 ms captures are rejected before reaching ASR.
        let terminal = matches!(
            &*self
                .inner
                .state
                .lock()
                .expect("buffered transcription lock poisoned"),
            BufferedTranscriptionState::Failed(_) | BufferedTranscriptionState::Cancelled
        );
        if !terminal
            && (!self.inner.has_nonzero_pcm.load(Ordering::Acquire)
                || self.inner.received_pcm_bytes.load(Ordering::Acquire) < MIN_VALID_PCM_BYTES)
        {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "未收到有效音频，请检查麦克风输入设备后重试",
                ))
            });
        }
        let attaching = self.attach();
        Box::pin(async move {
            let downstream = attaching.await?;
            downstream.finish().await
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let (downstream, waiter) = self.take_cancel_state();
        Box::pin(async move {
            if let Some(waiter) = waiter {
                waiter.notified().await;
            }
            match downstream {
                Some(session) => session.cancel().await,
                None => Ok(()),
            }
        })
    }
}

impl BufferedTranscriptionSession {
    fn received_pcm_bytes(&self) -> u64 {
        self.inner.received_pcm_bytes.load(Ordering::Acquire)
    }

    fn take_cancel_state(
        &self,
    ) -> (
        Option<Arc<dyn TranscriptionSession>>,
        Option<Arc<tokio::sync::Notify>>,
    ) {
        let mut state = self
            .inner
            .state
            .lock()
            .expect("buffered transcription lock poisoned");
        let waiter = match &*state {
            BufferedTranscriptionState::Attaching { waiter, .. } => Some(Arc::clone(waiter)),
            _ => None,
        };
        let downstream = match std::mem::replace(&mut *state, BufferedTranscriptionState::Cancelled)
        {
            BufferedTranscriptionState::Direct(session) => Some(session),
            _ => None,
        };
        if waiter.is_some() {
            self.inner.cancel_start.notify_one();
        }
        (downstream, waiter)
    }

    fn cancel_without_waiting_for_start(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let (downstream, _) = self.take_cancel_state();
        Box::pin(async move {
            match downstream {
                Some(session) => session.cancel().await,
                None => Ok(()),
            }
        })
    }
}

struct DiscardTextStream;

impl TextStreamSink for DiscardTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

struct CancellableRecordingProgress {
    progress: Arc<dyn RecordingProgressSink>,
    cancel: crate::CancellationToken,
}

impl CancellableRecordingProgress {
    fn wrap(
        progress: Arc<dyn RecordingProgressSink>,
        cancel: &crate::CancellationToken,
    ) -> Arc<dyn RecordingProgressSink> {
        Arc::new(Self {
            progress,
            cancel: cancel.clone(),
        })
    }
}

impl RecordingProgressSink for CancellableRecordingProgress {
    fn startup_cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.progress.startup_cancelled()
    }

    fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        self.progress.publish_level(elapsed_ms, level)
    }

    fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
        self.progress.publish(event)
    }
}

struct RecordingProgressForwarder {
    session_id: SessionId,
    session: std::sync::Weak<PipelineSession>,
    progress: Arc<dyn EngineProgressSink>,
}

impl RecordingProgressSink for RecordingProgressForwarder {
    fn startup_cancelled(&self) -> bool {
        self.session.upgrade().is_none_or(|session| {
            session.cancelled.load(Ordering::Acquire) || session.finishing.load(Ordering::Acquire)
        })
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
            crate::ports::RecordingEvent::LimitReached => self
                .progress
                .publish(self.session_id, EngineProgress::RecordingLimitReached),
            crate::ports::RecordingEvent::Fatal(error) => {
                if let Some(session) = self.session.upgrade() {
                    *session
                        .recording_fault
                        .lock()
                        .expect("recording fault lock poisoned") = Some(error.clone());
                }
                self.progress
                    .publish(self.session_id, EngineProgress::RecordingFault(error))
            }
        }
    }
}

struct TranscriptProgressForwarder {
    session_id: SessionId,
    progress: Arc<dyn EngineProgressSink>,
}

impl TextStreamSink for TranscriptProgressForwarder {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
        log::debug!(
            "[transcript] partial emitted session={} offset={} chars={}",
            self.session_id,
            chunk.offset,
            chunk.text.chars().count(),
        );
        self.progress.publish(
            self.session_id,
            EngineProgress::TranscriptDelta(TranscriptDelta {
                text: chunk.text,
                offset: chunk.offset,
                is_final: false,
            }),
        )
    }
}

#[derive(Default)]
struct PolishStreamGuard {
    pending: String,
    emitted_chars: u64,
    blocked: bool,
}

struct PolishProgressForwarder {
    session_id: SessionId,
    progress: Arc<dyn EngineProgressSink>,
    guard: Mutex<PolishStreamGuard>,
}

impl PolishProgressForwarder {
    fn new(session_id: SessionId, progress: Arc<dyn EngineProgressSink>) -> Self {
        Self {
            session_id,
            progress,
            guard: Mutex::new(PolishStreamGuard::default()),
        }
    }

    fn trailing_material_prefix_len(text: &str) -> usize {
        const PREFIX: &[u8] = b"[OPENLESS_MATERIAL_";
        let bytes = text.as_bytes();
        let max_len = bytes.len().min(PREFIX.len() - 1);
        for len in (1..=max_len).rev() {
            if bytes[bytes.len() - len..] == PREFIX[..len] {
                return len;
            }
        }
        0
    }
}

impl TextStreamSink for PolishProgressForwarder {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
        let to_emit = {
            let mut guard = self.guard.lock().unwrap_or_else(|e| e.into_inner());
            if guard.blocked {
                return Ok(());
            }
            guard.pending.push_str(&chunk.text);
            if guard.pending.contains("[OPENLESS_MATERIAL_") {
                guard.blocked = true;
                guard.pending.clear();
                return Ok(());
            }
            let hold = Self::trailing_material_prefix_len(&guard.pending);
            let emit_end = guard.pending.len() - hold;
            if emit_end == 0 {
                None
            } else {
                let text = guard.pending[..emit_end].to_string();
                guard.pending.drain(..emit_end);
                let offset = guard.emitted_chars;
                guard.emitted_chars += text.chars().count() as u64;
                Some((text, offset))
            }
        };
        if let Some((text, offset)) = to_emit {
            self.progress.publish(
                self.session_id,
                EngineProgress::PolishDelta(PolishDelta {
                    text,
                    offset,
                    is_final: false,
                }),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    mod model_recovery;
    mod startup;

    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;
    use crate::ports::{RecordingArchive, TranscriptOutput};

    #[test]
    fn polish_progress_forwarder_blocks_split_material_markers_before_forwarding() {
        let sink = Arc::new(RecordingProgress::default());
        let forwarder = PolishProgressForwarder::new(SessionId::new(), sink.clone());
        for piece in ["hello ", "[", "OPENLESS_", "MATERIAL_", "unknown]。", "tail"] {
            forwarder
                .publish(TextStreamChunk {
                    text: piece.to_string(),
                    offset: 0,
                })
                .unwrap();
        }
        let deltas: Vec<String> = sink
            .events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                EngineProgress::PolishDelta(delta) => Some(delta.text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, vec!["hello ".to_string()]);
        assert!(deltas.iter().all(|text| !text.contains("OPENLESS_MATERIAL")));
    }

    #[tokio::test]
    async fn chunked_polish_marks_unchanged_when_all_chunks_echo_verbatim() {
        struct EchoPolisher;
        impl TextPolisher for EchoPolisher {
            fn polish(
                &self,
                _session_id: SessionId,
                _context: Arc<DictationContext>,
                raw_text: String,
                _partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>> {
                Box::pin(async move { Ok(crate::ports::PolishOutput::text(raw_text)) })
            }
            fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        let context = Arc::new(DictationContext::default());
        let (output, all_unchanged) = polish_recording_chunks(
            Arc::new(EchoPolisher),
            SessionId::new(),
            context,
            vec!["hello world".to_string(), "second chunk".to_string()],
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(output.text, "hello world\n\nsecond chunk");
        assert!(all_unchanged);
    }

    #[derive(Default)]
    struct RecordingProgress {
        events: Mutex<Vec<EngineProgress>>,
    }

    impl EngineProgressSink for RecordingProgress {
        fn publish(
            &self,
            _session_id: SessionId,
            progress: EngineProgress,
        ) -> Result<(), BackendError> {
            self.events.lock().unwrap().push(progress);
            Ok(())
        }
    }

    struct NoopRecordingProgress;

    impl RecordingProgressSink for NoopRecordingProgress {
        fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn early_recording_stop_shares_cleanup_failure_and_preserves_the_archive() {
        struct BlockingStop {
            stops: Arc<AtomicUsize>,
            release: Arc<tokio::sync::Notify>,
            archive: Arc<FixtureArchive>,
        }
        impl ActiveRecording for BlockingStop {
            fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
                Some(self.archive.clone())
            }
            fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
                self.stops.fetch_add(1, Ordering::AcqRel);
                Box::pin(async move {
                    self.release.notified().await;
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "fixture stop failure",
                    ))
                })
            }
        }
        let stops = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(tokio::sync::Notify::new());
        let archive = Arc::new(FixtureArchive {
            available: AtomicBool::new(true),
            discards: Arc::new(AtomicUsize::new(0)),
            pcm: vec![1, 0],
        });
        let mut recording = PipelineRecording::new(Box::new(BlockingStop {
            stops: stops.clone(),
            release: release.clone(),
            archive: archive.clone(),
        }));
        let retained = recording.archive().unwrap();
        let mut early_stop = Box::pin(recording.stop_recording());
        let mut terminal_stop = Box::pin(recording.stop());
        assert!(futures_util::poll!(early_stop.as_mut()).is_pending());
        assert!(futures_util::poll!(terminal_stop.as_mut()).is_pending());
        assert_eq!(stops.load(Ordering::Acquire), 1);
        release.notify_one();
        let (early, terminal) = tokio::join!(early_stop, terminal_stop);
        assert_eq!(early.unwrap_err().message, "fixture stop failure");
        assert_eq!(terminal.unwrap_err().message, "fixture stop failure");
        assert!(retained.is_available());
        assert_eq!(retained.read_pcm().await.unwrap(), vec![1, 0]);
        assert_eq!(archive.discards.load(Ordering::Acquire), 0);
    }

    #[derive(Default)]
    struct LimitRecordingProgress {
        limits: AtomicUsize,
    }

    impl RecordingProgressSink for LimitRecordingProgress {
        fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
            Ok(())
        }

        fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
            if matches!(event, crate::ports::RecordingEvent::LimitReached) {
                self.limits.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }
    }

    #[test]
    fn recording_progress_forwarder_does_not_keep_pipeline_session_alive() {
        let session = Arc::new(PipelineSession::new(raw_dictation_context()));
        let weak = Arc::downgrade(&session);
        let _forwarder = RecordingProgressForwarder {
            session: Arc::downgrade(&session),
            session_id: SessionId::new(),
            progress: Arc::new(RecordingProgress::default()),
        };

        drop(session);
        assert!(weak.upgrade().is_none());
    }

    struct FixtureRecording {
        stops: Arc<AtomicUsize>,
        archive: Arc<FixtureArchive>,
    }

    struct FixtureArchive {
        available: AtomicBool,
        discards: Arc<AtomicUsize>,
        pcm: Vec<u8>,
    }

    impl RecordingArchive for FixtureArchive {
        fn is_available(&self) -> bool {
            self.available.load(Ordering::Acquire)
        }

        fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.discards.fetch_add(1, Ordering::AcqRel);
            self.available.store(false, Ordering::Release);
            Box::pin(async { Ok(()) })
        }

        fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
            let pcm = self.pcm.clone();
            Box::pin(async move { Ok(pcm) })
        }
    }

    impl ActiveRecording for FixtureRecording {
        fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
            Some(self.archive.clone())
        }

        fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
            self.stops.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    struct FixtureRecorder {
        stops: Arc<AtomicUsize>,
        archive: Arc<FixtureArchive>,
        fail: bool,
    }

    impl AudioRecorder for FixtureRecorder {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            consumer: Arc<dyn AudioConsumer>,
            progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            let stops = Arc::clone(&self.stops);
            let archive = Arc::clone(&self.archive);
            let fail = self.fail;
            Box::pin(async move {
                if fail {
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "fixture recorder failed",
                    ));
                }
                consumer.consume_pcm_chunk(&[1, 0, 2, 0].repeat(800));
                progress.publish_level(25, 1.5)?;
                Ok(Box::new(FixtureRecording { stops, archive }) as Box<dyn ActiveRecording>)
            })
        }
    }

    struct ExposedRecorder {
        consumer: Arc<Mutex<Option<Arc<dyn AudioConsumer>>>>,
        stops: Arc<AtomicUsize>,
    }

    impl AudioRecorder for ExposedRecorder {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            consumer: Arc<dyn AudioConsumer>,
            _progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            consumer.consume_pcm_chunk(&[1, 0].repeat(1_600));
            *self.consumer.lock().unwrap() = Some(consumer);
            let stops = Arc::clone(&self.stops);
            Box::pin(async move {
                Ok(Box::new(FixtureRecording {
                    stops,
                    archive: Arc::new(FixtureArchive {
                        available: AtomicBool::new(false),
                        discards: Arc::new(AtomicUsize::new(0)),
                        pcm: Vec::new(),
                    }),
                }) as Box<dyn ActiveRecording>)
            })
        }
    }

    struct FixtureTranscriptionSession {
        pcm: Arc<Mutex<Vec<u8>>>,
        cancels: Arc<AtomicUsize>,
        finish_entered: Option<Arc<tokio::sync::Notify>>,
        finish_release: Option<Arc<tokio::sync::Notify>>,
    }

    impl AudioConsumer for FixtureTranscriptionSession {
        fn consume_pcm_chunk(&self, pcm: &[u8]) {
            self.pcm.lock().unwrap().extend_from_slice(pcm);
        }
    }

    impl TranscriptionSession for FixtureTranscriptionSession {
        fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
            let entered = self.finish_entered.clone();
            let release = self.finish_release.clone();
            Box::pin(async move {
                if let Some(entered) = entered {
                    entered.notify_one();
                }
                if let Some(release) = release {
                    release.notified().await;
                }
                Ok(TranscriptOutput {
                    text: "raw text".to_string(),
                    duration_ms: 25,
                })
            })
        }

        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.cancels.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    struct FixtureTranscriber {
        session: Arc<FixtureTranscriptionSession>,
        starts: Arc<AtomicUsize>,
    }

    impl TranscriptionEngine for FixtureTranscriber {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            self.starts.fetch_add(1, Ordering::AcqRel);
            let session = Arc::clone(&self.session);
            Box::pin(async move {
                partials.publish(TextStreamChunk {
                    text: "raw".to_string(),
                    offset: 0,
                })?;
                Ok(session as Arc<dyn TranscriptionSession>)
            })
        }
    }

    struct DelayedTranscriber {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        session: Arc<FixtureTranscriptionSession>,
    }

    impl TranscriptionEngine for DelayedTranscriber {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            let session = Arc::clone(&self.session);
            Box::pin(async move {
                entered.notify_one();
                release.notified().await;
                Ok(session as Arc<dyn TranscriptionSession>)
            })
        }
    }

    struct FailingTranscriber;

    impl TranscriptionEngine for FailingTranscriber {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "fixture ASR start failed",
                ))
            })
        }
    }

    struct FailingPreparationTranscriber;

    impl TranscriptionEngine for FailingPreparationTranscriber {
        fn prepare(
            self: Arc<Self>,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::PreparedTranscription>, BackendError>>
        {
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "fixture ASR preparation failed",
                ))
            })
        }

        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            Box::pin(async { unreachable!("preparation failure must precede provider start") })
        }
    }

    struct RetryTranscriber {
        outputs: Arc<Mutex<VecDeque<Result<TranscriptOutput, BackendError>>>>,
        starts: Arc<AtomicUsize>,
        pcm: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    struct RetryTranscriptionSession {
        output: Result<TranscriptOutput, BackendError>,
        pcm: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl AudioConsumer for RetryTranscriptionSession {
        fn consume_pcm_chunk(&self, pcm: &[u8]) {
            self.pcm.lock().unwrap().push(pcm.to_vec());
        }
    }

    impl TranscriptionSession for RetryTranscriptionSession {
        fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
            let output = self.output.clone();
            Box::pin(async move { output })
        }

        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }

    impl TranscriptionEngine for RetryTranscriber {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            self.starts.fetch_add(1, Ordering::AcqRel);
            let output = self
                .outputs
                .lock()
                .unwrap()
                .pop_front()
                .expect("retry fixture output");
            let pcm = Arc::clone(&self.pcm);
            Box::pin(async move {
                Ok(Arc::new(RetryTranscriptionSession { output, pcm })
                    as Arc<dyn TranscriptionSession>)
            })
        }
    }

    struct FixturePolisher {
        result: Result<crate::ports::PolishOutput, BackendError>,
        calls: Arc<AtomicUsize>,
        cancels: Arc<AtomicUsize>,
        contexts: Arc<Mutex<Vec<Arc<DictationContext>>>>,
    }

    impl TextPolisher for FixturePolisher {
        fn polish(
            &self,
            _session_id: SessionId,
            context: Arc<DictationContext>,
            _raw_text: String,
            partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.contexts.lock().unwrap().push(context);
            let result = self.result.clone();
            Box::pin(async move {
                partials.publish(TextStreamChunk {
                    text: "polished".to_string(),
                    offset: 0,
                })?;
                result
            })
        }

        fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            self.cancels.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    fn noop_polisher() -> Arc<dyn TextPolisher> {
        Arc::new(FixturePolisher {
            result: Ok(crate::ports::PolishOutput::text("unused")),
            calls: Arc::new(AtomicUsize::new(0)),
            cancels: Arc::new(AtomicUsize::new(0)),
            contexts: Arc::new(Mutex::new(Vec::new())),
        })
    }

    struct FixtureParts {
        engine: PipelineDictationEngine,
        progress: Arc<RecordingProgress>,
        pcm: Arc<Mutex<Vec<u8>>>,
        recorder_stops: Arc<AtomicUsize>,
        archive_discards: Arc<AtomicUsize>,
        transcription_cancels: Arc<AtomicUsize>,
        transcription_starts: Arc<AtomicUsize>,
        polish_calls: Arc<AtomicUsize>,
        polish_contexts: Arc<Mutex<Vec<Arc<DictationContext>>>>,
    }

    fn fixture_engine(
        recorder_fails: bool,
        polish_result: Result<crate::ports::PolishOutput, BackendError>,
        finish_entered: Option<Arc<tokio::sync::Notify>>,
        finish_release: Option<Arc<tokio::sync::Notify>>,
    ) -> FixtureParts {
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let recorder_stops = Arc::new(AtomicUsize::new(0));
        let archive_discards = Arc::new(AtomicUsize::new(0));
        let archive = Arc::new(FixtureArchive {
            available: AtomicBool::new(true),
            discards: Arc::clone(&archive_discards),
            pcm: [1, 0, 2, 0].repeat(800),
        });
        let transcription_cancels = Arc::new(AtomicUsize::new(0));
        let transcription_starts = Arc::new(AtomicUsize::new(0));
        let polish_calls = Arc::new(AtomicUsize::new(0));
        let polish_contexts = Arc::new(Mutex::new(Vec::new()));
        let transcriber = Arc::new(FixtureTranscriber {
            session: Arc::new(FixtureTranscriptionSession {
                pcm: Arc::clone(&pcm),
                cancels: Arc::clone(&transcription_cancels),
                finish_entered,
                finish_release,
            }),
            starts: Arc::clone(&transcription_starts),
        });
        let engine = PipelineDictationEngine::new(
            Arc::new(FixtureRecorder {
                stops: Arc::clone(&recorder_stops),
                archive,
                fail: recorder_fails,
            }),
            transcriber,
            Arc::new(FixturePolisher {
                result: polish_result,
                calls: Arc::clone(&polish_calls),
                cancels: Arc::new(AtomicUsize::new(0)),
                contexts: Arc::clone(&polish_contexts),
            }),
        );
        FixtureParts {
            engine,
            progress: Arc::new(RecordingProgress::default()),
            pcm,
            recorder_stops,
            archive_discards,
            transcription_cancels,
            transcription_starts,
            polish_calls,
            polish_contexts,
        }
    }

    struct GatedPolisher {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        calls: Arc<AtomicUsize>,
    }

    #[tokio::test]
    async fn references_pipeline_sends_text_to_polisher_and_preserves_copy_position_in_all_outcomes() {
        use crate::dictation_references::{Reference, ReferenceKind, MATERIAL_POLISH_INSTRUCTIONS};
        struct MaterialProgress { references: Vec<Reference>, progress: Arc<RecordingProgress> }
        impl EngineProgressSink for MaterialProgress {
            fn dictation_references(&self, _: SessionId) -> Vec<Reference> { self.references.clone() }
            fn publish(&self, id: SessionId, event: EngineProgress) -> Result<(), BackendError> { self.progress.publish(id, event) }
        }
        struct MaterialPolisher { outcome: u8, calls: Arc<AtomicUsize> }
        impl TextPolisher for MaterialPolisher {
            fn polish(&self, _: SessionId, context: Arc<DictationContext>, raw: String, partials: Arc<dyn TextStreamSink>) -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                assert!(context.polish.has_materials);
                assert!(context.effective_polish_prompts(&raw).0.contains(MATERIAL_POLISH_INSTRUCTIONS.trim()));
                assert!(raw.contains("error E0425\\r\\n  main.rs:9"));
                let outcome = self.outcome;
                Box::pin(async move {
                    partials.publish(TextStreamChunk { text: "[OPENLESS_MATERIAL_".into(), offset: 0 })?;
                    match outcome {
                        1 => Err(BackendError::new(BackendErrorCode::Provider, "offline").retryable(true)),
                        2 => Ok(crate::ports::PolishOutput::text(format!("leaked {raw}"))),
                        _ => Ok(crate::ports::PolishOutput::text("Optimized: fix E0425 at main.rs:9")),
                    }
                })
            }
            fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> { Box::pin(async { Ok(()) }) }
        }
        for outcome in 0..4 {
            let mut fixture = fixture_engine(false, Ok(crate::ports::PolishOutput::text("unused")), None, None);
            let calls = Arc::new(AtomicUsize::new(0));
            fixture.engine.polisher = Arc::new(MaterialPolisher { outcome, calls: calls.clone() });
            let reference = Reference { kind: ReferenceKind::ClipboardText, elapsed_ms: 1, sequence: 1,
                path: "/owned/error.txt".into(), source: "clipboard".into(), size: 20, name: "error".into(),
                original_url: None, inline: Some("error E0425\r\n  main.rs:9".into()), transcript_chars: Some(3), original_only: false };
            let progress = Arc::new(MaterialProgress { references: vec![reference.clone()], progress: fixture.progress.clone() });
            let mut context = (*raw_dictation_context()).clone();
            if outcome != 3 { context.polish.mode = crate::types::PolishMode::Formal; context.polish.style_system_prompt = "Polish speech".into(); }
            let id = SessionId::new();
            fixture.engine.start(id, Arc::new(context), progress.clone()).await.unwrap();
            let result = fixture.engine.finish(id, progress).await.unwrap();
            assert_eq!(result.raw_text, "raw text");
            let text = crate::dictation_references::enrich(&result.polished_text, &[reference], result.duration_ms);
            if outcome == 0 {
                assert_eq!(text, "Optimized: fix E0425 at main.rs:9");
            } else {
                assert!(text.starts_with("raw error E0425\r\n  main.rs:9"), "{text}");
                assert!(text.ends_with(" text"), "{text}");
            }
            assert_eq!(text.matches("E0425").count(), 1);
            assert_eq!(calls.load(Ordering::SeqCst), usize::from(outcome != 3));
            assert!(!fixture.progress.events.lock().unwrap().iter().any(|event| matches!(event, EngineProgress::PolishDelta(delta) if delta.text.contains("OPENLESS_MATERIAL"))));
        }
    }

    #[tokio::test]
    async fn polish_chunks_never_hide_a_marker_only_response_behind_good_speech() {
        struct LosingChunk;
        impl TextPolisher for LosingChunk {
            fn polish(&self, _: SessionId, _: Arc<DictationContext>, raw: String, _: Arc<dyn TextStreamSink>)
                -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>>
            {
                Box::pin(async move {
                    let text = raw.split_whitespace().find(|s| s.starts_with("[OPENLESS_")).unwrap_or("good speech");
                    Ok(crate::ports::PolishOutput::text(text))
                })
            }
            fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        for marker in [
            "[OPENLESS_MATERIAL_0011223344556677_1]", "[OPENLESS_MATERIAL_unknown]",
            "[OPENLESS_MATERIAL_0011223344556677_1]）。", "[OPENLESS_MATERIAL_unknown]。",
        ] {
            let chunks = vec!["first speech".into(), format!("second speech {marker}"), "last speech".into()];
            let err = polish_recording_chunks(
                Arc::new(LosingChunk), SessionId::new(), raw_dictation_context(), chunks, &AtomicBool::new(false),
            ).await.unwrap_err();
            assert_eq!(err.message, "llmResponseIncomplete");
        }
    }

    impl TextPolisher for GatedPolisher {
        fn polish(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _raw_text: String,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            Box::pin(async move {
                entered.notify_one();
                release.notified().await;
                Ok(crate::ports::PolishOutput::text("polished final"))
            })
        }

        fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn pipeline_finish_waits_for_polish_and_returns_distinct_final_text() {
        let polish_entered = Arc::new(tokio::sync::Notify::new());
        let polish_release = Arc::new(tokio::sync::Notify::new());
        let polish_calls = Arc::new(AtomicUsize::new(0));
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let recorder_stops = Arc::new(AtomicUsize::new(0));
        let archive_discards = Arc::new(AtomicUsize::new(0));
        let transcriber = Arc::new(FixtureTranscriber {
            session: Arc::new(FixtureTranscriptionSession {
                pcm,
                cancels: Arc::new(AtomicUsize::new(0)),
                finish_entered: None,
                finish_release: None,
            }),
            starts: Arc::new(AtomicUsize::new(0)),
        });
        let engine = Arc::new(PipelineDictationEngine::new(
            Arc::new(FixtureRecorder {
                stops: recorder_stops,
                archive: Arc::new(FixtureArchive {
                    available: AtomicBool::new(true),
                    discards: archive_discards,
                    pcm: [1, 0, 2, 0].repeat(800),
                }),
                fail: false,
            }),
            transcriber,
            Arc::new(GatedPolisher {
                entered: Arc::clone(&polish_entered),
                release: Arc::clone(&polish_release),
                calls: Arc::clone(&polish_calls),
            }),
        ));
        let progress = Arc::new(RecordingProgress::default());
        let session_id = SessionId::new();
        let mut context = (*raw_dictation_context()).clone();
        context.polish.mode = crate::types::PolishMode::Formal;
        context.polish.style_system_prompt =
            crate::style_packs::default_style_system_prompt_for_mode(
                crate::types::PolishMode::Formal,
            );
        engine
            .start(session_id, Arc::new(context), progress.clone())
            .await
            .unwrap();

        let (result_tx, mut result_rx) = tokio::sync::oneshot::channel();
        let finishing = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = result_tx.send(finishing.finish(session_id, progress).await);
        });
        polish_entered.notified().await;
        assert_eq!(polish_calls.load(Ordering::Acquire), 1);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(20), &mut result_rx)
                .await
                .is_err()
        );

        polish_release.notify_one();
        let result = result_rx.await.expect("finish task must return").unwrap();
        assert_eq!(result.raw_text, "raw text");
        assert_eq!(result.polished_text, "polished final");
    }

    #[tokio::test]
    async fn asr_diagnostics_distinguish_correction_introduced_repetition() {
        crate::testing::logging::start();
        let corrected =
            "Please submit the final report today. Please submit the final report today.";
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text(corrected)),
            None,
            None,
        );
        let mut context = DictationContext::default();
        context.correction_rules.push(crate::types::CorrectionRule {
            id: "diagnostic-fixture".into(),
            pattern: "raw text".into(),
            replacement: corrected.into(),
            enabled: true,
            created_at: String::new(),
            source: Default::default(),
            is_regex: false,
        });
        let session_id = SessionId::new();
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();
        assert_eq!(result.asr_transcript.as_deref(), Some("raw text"));
        assert_eq!(result.raw_text, corrected);
        let logs = crate::testing::logging::matching(&format!(
            "[asr-diagnostics] session_id={session_id} "
        ));
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains(&format!(
            "asr_chars=8 asr_hash={} asr_near_duplicates=0",
            crate::output_cleaning::privacy_text_hash("raw text")
        )));
        assert!(logs[0].contains(&format!(
            "corrected_chars={} corrected_hash={} corrected_near_duplicates=1",
            corrected.chars().count(),
            crate::output_cleaning::privacy_text_hash(corrected)
        )));
        assert!(!logs[0].contains("raw text"));
        assert!(!logs[0].contains("Please submit"));
    }

    #[tokio::test]
    async fn provider_only_capture_uses_host_spawner_and_stable_mode_defers_start() {
        #[derive(Default)]
        struct QueuedSpawner(Mutex<Vec<BoxFuture<'static, ()>>>);
        impl crate::TaskSpawner for QueuedSpawner {
            fn spawn(&self, task: BoxFuture<'static, ()>) {
                self.0.lock().unwrap().push(task);
            }
        }
        for stable in [false, true] {
            let fixture = fixture_engine(
                false,
                Ok(crate::ports::PolishOutput::text("unused")),
                None,
                None,
            );
            let spawner = Arc::new(QueuedSpawner::default());
            let mut context = DictationContext::default();
            context.recording.transcribe_after_stop = stable;
            let session = Arc::new(fixture.engine)
                .start_transcription_with_progress(
                    spawner.clone(),
                    SessionId::new(),
                    Arc::new(context),
                    Arc::new(DiscardTextStream),
                    Arc::new(NoopRecordingProgress),
                )
                .await
                .unwrap();
            session.consume_pcm_chunk(&[1, 0, 2, 0].repeat(800));
            assert_eq!(fixture.transcription_starts.load(Ordering::SeqCst), 0);
            assert!(fixture.pcm.lock().unwrap().is_empty());
            let tasks = std::mem::take(&mut *spawner.0.lock().unwrap());
            assert_eq!(tasks.len(), usize::from(!stable));
            for task in tasks {
                task.await;
            }
            if !stable {
                assert_eq!(fixture.transcription_starts.load(Ordering::SeqCst), 1);
                assert_eq!(*fixture.pcm.lock().unwrap(), [1, 0, 2, 0].repeat(800));
            }
            assert_eq!(session.finish().await.unwrap().text, "raw text");
            assert_eq!(fixture.transcription_starts.load(Ordering::SeqCst), 1);
            assert_eq!(*fixture.pcm.lock().unwrap(), [1, 0, 2, 0].repeat(800));
        }
    }

    #[tokio::test]
    async fn pipeline_streams_pcm_progress_and_terminal_deltas() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let session_id = SessionId::new();
        fixture
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                fixture.progress.clone(),
            )
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(*fixture.pcm.lock().unwrap(), [1, 0, 2, 0].repeat(800));
        assert_eq!(fixture.recorder_stops.load(Ordering::SeqCst), 1);
        assert_eq!(result.raw_text, "raw text");
        assert_eq!(result.polished_text, "polished text");
        let events = fixture.progress.events.lock().unwrap();
        assert!(events.contains(&EngineProgress::RecordingLevel {
            elapsed_ms: 25,
            level: 1.0,
        }));
        assert!(
            events.contains(&EngineProgress::TranscriptDelta(TranscriptDelta {
                text: "raw text".to_string(),
                offset: 0,
                is_final: true,
            }))
        );
        assert!(events.contains(&EngineProgress::PolishDelta(PolishDelta {
            text: "polished text".to_string(),
            offset: 0,
            is_final: true,
        })));
    }

    #[tokio::test]
    async fn stable_pipeline_starts_asr_only_after_stop_and_emits_only_final_transcript() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("unused")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let mut context = (*raw_dictation_context()).clone();
        context.recording.transcribe_after_stop = true;

        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(fixture.transcription_starts.load(Ordering::Acquire), 0);
        assert!(fixture.pcm.lock().unwrap().is_empty());

        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(result.raw_text, "raw text");
        assert_eq!(fixture.transcription_starts.load(Ordering::Acquire), 1);
        assert_eq!(*fixture.pcm.lock().unwrap(), [1, 0, 2, 0].repeat(800));
        let transcript_events: Vec<_> = fixture
            .progress
            .events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                EngineProgress::TranscriptDelta(delta) => Some(delta.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            transcript_events,
            vec![TranscriptDelta {
                text: "raw text".into(),
                offset: 0,
                is_final: true,
            }]
        );
    }

    #[tokio::test]
    async fn stable_pipeline_cancel_discards_pcm_without_starting_asr() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("unused")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let mut context = DictationContext::default();
        context.recording.transcribe_after_stop = true;
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();

        fixture.engine.cancel(session_id).await.unwrap();

        assert_eq!(fixture.transcription_starts.load(Ordering::Acquire), 0);
        assert_eq!(fixture.transcription_cancels.load(Ordering::Acquire), 0);
        assert_eq!(fixture.recorder_stops.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn stable_voice_capture_defers_asr_until_the_shared_finish_handle() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("unused")),
            None,
            None,
        );
        let mut context = DictationContext::default();
        context.recording.transcribe_after_stop = true;
        let capture = fixture
            .engine
            .start_voice_capture(
                SessionId::new(),
                Arc::new(context),
                Arc::new(DiscardTextStream),
                Arc::new(NoopRecordingProgress),
                crate::CancellationToken::new(),
            )
            .await
            .unwrap();

        assert_eq!(fixture.transcription_starts.load(Ordering::Acquire), 0);
        capture.recording.stop().await.unwrap();
        let output = capture.transcription.finish().await.unwrap();

        assert_eq!(output.text, "raw text");
        assert_eq!(fixture.transcription_starts.load(Ordering::Acquire), 1);
        assert_eq!(*fixture.pcm.lock().unwrap(), [1, 0, 2, 0].repeat(800));
    }

    #[tokio::test]
    async fn empty_or_zero_pcm_never_finalizes_asr_and_can_still_be_cancelled() {
        for (chunk, attached) in [
            (Vec::new(), false),
            (vec![0; 640], false),
            (Vec::new(), true),
            (vec![0; 640], true),
        ] {
            let pcm = Arc::new(Mutex::new(Vec::new()));
            let starts = Arc::new(AtomicUsize::new(0));
            let cancels = Arc::new(AtomicUsize::new(0));
            let transcriber = Arc::new(FixtureTranscriber {
                session: Arc::new(FixtureTranscriptionSession {
                    pcm: pcm.clone(),
                    cancels: cancels.clone(),
                    finish_entered: None,
                    finish_release: None,
                }),
                starts: starts.clone(),
            });
            let prepared = transcriber
                .prepare(SessionId::new(), raw_dictation_context())
                .await
                .unwrap();
            let buffered = BufferedTranscriptionSession::new(
                prepared,
                Arc::new(DiscardTextStream),
                Arc::new(LimitRecordingProgress::default()),
            );
            if attached {
                buffered.attach().await.unwrap();
            }
            buffered.consume_pcm_chunk(&chunk);
            let error = buffered.finish().await.unwrap_err();
            assert_eq!(error.code, BackendErrorCode::InvalidArgument);
            assert_eq!(starts.load(Ordering::Acquire), usize::from(attached));
            buffered.cancel().await.unwrap();
            assert_eq!(cancels.load(Ordering::Acquire), usize::from(attached));
            assert_eq!(
                buffered.finish().await.unwrap_err().code,
                BackendErrorCode::Cancelled
            );
        }
    }

    #[tokio::test]
    async fn quiet_nonzero_pcm_is_not_rejected_as_silence() {
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let starts = Arc::new(AtomicUsize::new(0));
        let transcriber = Arc::new(FixtureTranscriber {
            session: Arc::new(FixtureTranscriptionSession {
                pcm: pcm.clone(),
                cancels: Arc::new(AtomicUsize::new(0)),
                finish_entered: None,
                finish_release: None,
            }),
            starts: starts.clone(),
        });
        let prepared = transcriber
            .prepare(SessionId::new(), raw_dictation_context())
            .await
            .unwrap();
        let buffered = BufferedTranscriptionSession::new(
            prepared,
            Arc::new(DiscardTextStream),
            Arc::new(LimitRecordingProgress::default()),
        );
        buffered.consume_pcm_chunk(&[1, 0].repeat(1_600));
        assert_eq!(buffered.finish().await.unwrap().text, "raw text");
        assert_eq!(starts.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn buffered_pcm_limit_requests_one_stop_and_preserves_the_tail() {
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let starts = Arc::new(AtomicUsize::new(0));
        let progress = Arc::new(LimitRecordingProgress::default());
        let transcriber = Arc::new(FixtureTranscriber {
            session: Arc::new(FixtureTranscriptionSession {
                pcm: Arc::clone(&pcm),
                cancels: Arc::new(AtomicUsize::new(0)),
                finish_entered: None,
                finish_release: None,
            }),
            starts: Arc::clone(&starts),
        });
        let prepared = transcriber
            .prepare(SessionId::new(), raw_dictation_context())
            .await
            .unwrap();
        let buffered = BufferedTranscriptionSession::new_with_limit(
            prepared,
            Arc::new(DiscardTextStream),
            progress.clone(),
            4,
        );

        buffered.consume_pcm_chunk(&[1, 0]);
        buffered.consume_pcm_chunk(&[2, 0, 3, 0]);
        buffered.consume_pcm_chunk(&[4, 0]);

        assert_eq!(progress.limits.load(Ordering::SeqCst), 1);
        buffered.attach().await.unwrap().finish().await.unwrap();
        assert_eq!(&*pcm.lock().unwrap(), &[1, 0, 2, 0, 3, 0, 4, 0]);
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn pipeline_uses_the_updated_context_when_finalizing() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("translated text")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let initial = Arc::new(DictationContext::default());
        fixture
            .engine
            .start(session_id, initial.clone(), fixture.progress.clone())
            .await
            .unwrap();
        let mut updated = (*initial).clone();
        updated.polish.translation_active = true;
        let updated = Arc::new(updated);

        fixture
            .engine
            .update_context(session_id, updated.clone())
            .await
            .unwrap();
        fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        let contexts = fixture.polish_contexts.lock().unwrap();
        assert_eq!(contexts.as_slice(), &[updated]);
    }

    #[tokio::test]
    async fn pipeline_rejects_context_updates_after_finalization_starts() {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            Some(Arc::clone(&entered)),
            Some(Arc::clone(&release)),
        );
        let session_id = SessionId::new();
        fixture
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                fixture.progress.clone(),
            )
            .await
            .unwrap();
        let finish = fixture.engine.finish(session_id, fixture.progress.clone());
        let finish_task = tokio::spawn(finish);
        entered.notified().await;

        let error = fixture
            .engine
            .update_context(session_id, Arc::new(DictationContext::default()))
            .await
            .expect_err("context must be frozen after finish starts");
        assert_eq!(error.code, BackendErrorCode::InvalidState);

        release.notify_one();
        finish_task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn successful_transcription_discards_archive_when_debug_recording_is_disabled() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let mut context = DictationContext::default();
        context.recording.archive_successful_recording = false;
        fixture
            .engine
            .start(
                session_id,
                Arc::new(context),
                fixture.progress.clone(),
            )
            .await
            .unwrap();

        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(fixture.archive_discards.load(Ordering::Acquire), 1);
        assert_eq!(result.has_audio_recording, Some(false));
    }

    #[tokio::test]
    async fn successful_transcription_preserves_archive_when_debug_recording_is_enabled() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let mut context = DictationContext::default();
        context.recording.archive_successful_recording = true;
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();

        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(fixture.archive_discards.load(Ordering::Acquire), 0);
        assert_eq!(result.has_audio_recording, Some(true));
    }

    #[tokio::test]
    async fn recorder_start_failure_never_starts_transcription() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("unused")),
            None,
            None,
        );
        let failing = fixture_engine(
            true,
            Ok(crate::ports::PolishOutput::text("unused")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let error = failing
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                failing.progress.clone(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Platform);
        assert_eq!(failing.transcription_starts.load(Ordering::SeqCst), 0);
        assert_eq!(failing.transcription_cancels.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.transcription_cancels.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn realtime_pipeline_preserves_pcm_before_during_and_after_asr_start() {
        let consumer = Arc::new(Mutex::new(None));
        let stops = Arc::new(AtomicUsize::new(0));
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let engine = Arc::new(PipelineDictationEngine::new(
            Arc::new(ExposedRecorder {
                consumer: Arc::clone(&consumer),
                stops: Arc::clone(&stops),
            }),
            Arc::new(DelayedTranscriber {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
                session: Arc::new(FixtureTranscriptionSession {
                    pcm: Arc::clone(&pcm),
                    cancels: Arc::new(AtomicUsize::new(0)),
                    finish_entered: None,
                    finish_release: None,
                }),
            }),
            noop_polisher(),
        ));
        let progress = Arc::new(RecordingProgress::default());
        let session_id = SessionId::new();
        let starting = tokio::spawn({
            let engine = Arc::clone(&engine);
            let progress = Arc::clone(&progress);
            async move {
                engine
                    .start(session_id, raw_dictation_context(), progress)
                    .await
            }
        });
        entered.notified().await;

        assert!(pcm.lock().unwrap().is_empty());
        consumer
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .consume_pcm_chunk(&[2, 0]);
        release.notify_one();
        starting.await.unwrap().unwrap();
        consumer
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .consume_pcm_chunk(&[3, 0]);

        engine.finish(session_id, progress).await.unwrap();

        let mut expected = [1u8, 0].repeat(1_600);
        expected.extend_from_slice(&[2, 0, 3, 0]);
        assert_eq!(*pcm.lock().unwrap(), expected);
        assert_eq!(stops.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn realtime_asr_start_failure_stops_recorder_and_removes_session() {
        let stops = Arc::new(AtomicUsize::new(0));
        let engine = PipelineDictationEngine::new(
            Arc::new(ExposedRecorder {
                consumer: Arc::new(Mutex::new(None)),
                stops: Arc::clone(&stops),
            }),
            Arc::new(FailingTranscriber),
            noop_polisher(),
        );
        let error = engine
            .start(
                SessionId::new(),
                raw_dictation_context(),
                Arc::new(RecordingProgress::default()),
            )
            .await
            .unwrap_err();

        assert_eq!(error.code, BackendErrorCode::Provider);
        assert_eq!(stops.load(Ordering::Acquire), 1);
        assert!(engine.sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn provider_preparation_failure_stops_capture_and_removes_the_session() {
        let stops = Arc::new(AtomicUsize::new(0));
        let engine = PipelineDictationEngine::new(
            Arc::new(ExposedRecorder {
                consumer: Arc::new(Mutex::new(None)),
                stops: Arc::clone(&stops),
            }),
            Arc::new(FailingPreparationTranscriber),
            noop_polisher(),
        );
        let error = engine
            .start(
                SessionId::new(),
                raw_dictation_context(),
                Arc::new(RecordingProgress::default()),
            )
            .await
            .unwrap_err();

        assert_eq!(error.code, BackendErrorCode::Provider);
        assert_eq!(stops.load(Ordering::Acquire), 1);
        assert!(engine.sessions.lock().unwrap().is_empty());
    }

    struct ReadyFixturePreparation(Arc<FixtureTranscriptionSession>);

    impl PreparedTranscription for ReadyFixturePreparation {
        fn start(
            &self,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            let session = self.0.clone();
            Box::pin(async move { Ok(session as Arc<dyn TranscriptionSession>) })
        }
    }

    struct BlockedPreparationTranscriber {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        calls: Arc<AtomicUsize>,
        session: Arc<FixtureTranscriptionSession>,
    }

    impl TranscriptionEngine for BlockedPreparationTranscriber {
        fn prepare(
            self: Arc<Self>,
            _id: SessionId,
            _context: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::AcqRel);
                self.entered.notify_one();
                self.release.notified().await;
                Ok(Arc::new(ReadyFixturePreparation(self.session.clone()))
                    as Arc<dyn PreparedTranscription>)
            })
        }

        fn start(
            &self,
            _id: SessionId,
            _context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            Box::pin(async { unreachable!("must use the prepared provider") })
        }
    }

    #[tokio::test]
    async fn capture_starts_before_slow_preparation_and_cancellation_releases_it_promptly() {
        for cancel in [false, true] {
            let consumer = Arc::new(Mutex::new(None));
            let stops = Arc::new(AtomicUsize::new(0));
            let pcm = Arc::new(Mutex::new(Vec::new()));
            let entered = Arc::new(tokio::sync::Notify::new());
            let release = Arc::new(tokio::sync::Notify::new());
            let calls = Arc::new(AtomicUsize::new(0));
            let engine = Arc::new(PipelineDictationEngine::new(
                Arc::new(ExposedRecorder {
                    consumer: consumer.clone(),
                    stops: stops.clone(),
                }),
                Arc::new(BlockedPreparationTranscriber {
                    entered: entered.clone(),
                    release: release.clone(),
                    calls: calls.clone(),
                    session: Arc::new(FixtureTranscriptionSession {
                        pcm: pcm.clone(),
                        cancels: Arc::new(AtomicUsize::new(0)),
                        finish_entered: None,
                        finish_release: None,
                    }),
                }),
                noop_polisher(),
            ));
            let id = SessionId::new();
            let progress = Arc::new(RecordingProgress::default());
            let starting = tokio::spawn({
                let engine = engine.clone();
                let progress = progress.clone();
                async move { engine.start(id, raw_dictation_context(), progress).await }
            });
            tokio::time::timeout(std::time::Duration::from_secs(2), entered.notified())
                .await
                .unwrap();
            assert!(
                consumer.lock().unwrap().is_some(),
                "microphone must precede prepare"
            );
            assert!(pcm.lock().unwrap().is_empty());
            consumer
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .consume_pcm_chunk(&[2, 0]);
            if cancel {
                tokio::time::timeout(std::time::Duration::from_secs(2), engine.cancel(id))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    stops.load(Ordering::Acquire),
                    1,
                    "cancel waited for provider preparation"
                );
            }
            release.notify_one();
            let result = starting.await.unwrap();
            if cancel {
                assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
                assert!(pcm.lock().unwrap().is_empty());
            } else {
                result.unwrap();
                engine.finish(id, progress).await.unwrap();
                let mut expected = [1u8, 0].repeat(1_600);
                expected.extend_from_slice(&[2, 0]);
                assert_eq!(*pcm.lock().unwrap(), expected);
            }
            assert_eq!(calls.load(Ordering::Acquire), 1);
            assert_eq!(stops.load(Ordering::Acquire), 1);
            assert!(engine.sessions.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn cancel_while_realtime_asr_starts_stops_recorder_and_cancels_late_session() {
        let consumer = Arc::new(Mutex::new(None));
        let stops = Arc::new(AtomicUsize::new(0));
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let cancels = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let engine = Arc::new(PipelineDictationEngine::new(
            Arc::new(ExposedRecorder {
                consumer: Arc::clone(&consumer),
                stops: Arc::clone(&stops),
            }),
            Arc::new(DelayedTranscriber {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
                session: Arc::new(FixtureTranscriptionSession {
                    pcm: Arc::clone(&pcm),
                    cancels: Arc::clone(&cancels),
                    finish_entered: None,
                    finish_release: None,
                }),
            }),
            noop_polisher(),
        ));
        let session_id = SessionId::new();
        let starting = tokio::spawn({
            let engine = Arc::clone(&engine);
            async move {
                engine
                    .start(
                        session_id,
                        raw_dictation_context(),
                        Arc::new(RecordingProgress::default()),
                    )
                    .await
            }
        });
        entered.notified().await;

        engine.cancel(session_id).await.unwrap();
        assert_eq!(stops.load(Ordering::Acquire), 1);
        release.notify_one();

        let error = starting.await.unwrap().unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert_eq!(cancels.load(Ordering::Acquire), 1);
        assert!(pcm.lock().unwrap().is_empty());
        assert!(engine.sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn local_model_loading_never_blocks_stop_or_cancel_of_the_microphone() {
        use crate::experimental_asr::ExperimentalAsrModel;
        let providers = ExperimentalAsrModel::ALL
            .map(|model| model.provider_type())
            .into_iter()
            .chain(["sherpa-onnx-local", "foundry-local-whisper", "apple-speech"]);
        for provider in providers {
            for cancel in [false, true] {
                let stops = Arc::new(AtomicUsize::new(0));
                let pcm = Arc::new(Mutex::new(Vec::new()));
                let cancels = Arc::new(AtomicUsize::new(0));
                let entered = Arc::new(tokio::sync::Notify::new());
                let release = Arc::new(tokio::sync::Notify::new());
                let engine = Arc::new(
                    PipelineDictationEngine::new(
                        Arc::new(ExposedRecorder {
                            consumer: Arc::new(Mutex::new(None)),
                            stops: Arc::clone(&stops),
                        }),
                        Arc::new(DelayedTranscriber {
                            entered: Arc::clone(&entered),
                            release: Arc::clone(&release),
                            session: Arc::new(FixtureTranscriptionSession {
                                pcm: Arc::clone(&pcm),
                                cancels: Arc::clone(&cancels),
                                finish_entered: None,
                                finish_release: None,
                            }),
                        }),
                        noop_polisher(),
                    )
                    .with_local_startup_spawner(Arc::new(crate::TokioTaskSpawner)),
                );
                let mut context = (*raw_dictation_context()).clone();
                context.asr.provider_type = provider.into();
                let id = SessionId::new();
                let progress = Arc::new(RecordingProgress::default());
                tokio::time::timeout(
                    std::time::Duration::from_secs(1),
                    engine.start(id, Arc::new(context), progress.clone()),
                )
                .await
                .expect("capture must be ready before model loading")
                .unwrap();
                entered.notified().await;
                if cancel {
                    engine.cancel(id).await.unwrap();
                    assert_eq!(stops.load(Ordering::Acquire), 1);
                    release.notify_one();
                    tokio::time::timeout(std::time::Duration::from_secs(1), async {
                        while cancels.load(Ordering::Acquire) == 0 {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .unwrap();
                    assert!(
                        pcm.lock().unwrap().is_empty(),
                        "cancelled capture must never be replayed"
                    );
                } else {
                    let finishing = tokio::spawn({
                        let engine = engine.clone();
                        async move { engine.finish(id, progress).await }
                    });
                    tokio::time::timeout(std::time::Duration::from_secs(1), async {
                        while stops.load(Ordering::Acquire) == 0 {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .expect("stop must release capture while model is still loading");
                    assert!(
                        !finishing.is_finished(),
                        "result still waits for real recognition"
                    );
                    release.notify_one();
                    assert_eq!(finishing.await.unwrap().unwrap().raw_text, "raw text");
                    assert_eq!(*pcm.lock().unwrap(), [1u8, 0].repeat(1_600));
                }
            }
        }
    }

    #[tokio::test]
    async fn cancelled_queued_local_start_never_loads_the_model() {
        #[derive(Default)]
        struct Queue(Mutex<Vec<BoxFuture<'static, ()>>>);
        impl crate::TaskSpawner for Queue {
            fn spawn(&self, task: BoxFuture<'static, ()>) {
                self.0.lock().unwrap().push(task);
            }
        }
        let spawner = Arc::new(Queue::default());
        let starts = Arc::new(AtomicUsize::new(0));
        let stops = Arc::new(AtomicUsize::new(0));
        let engine = PipelineDictationEngine::new(
            Arc::new(ExposedRecorder {
                consumer: Arc::new(Mutex::new(None)),
                stops: stops.clone(),
            }),
            Arc::new(FixtureTranscriber {
                starts: starts.clone(),
                session: Arc::new(FixtureTranscriptionSession {
                    pcm: Arc::new(Mutex::new(Vec::new())),
                    cancels: Arc::new(AtomicUsize::new(0)),
                    finish_entered: None,
                    finish_release: None,
                }),
            }),
            noop_polisher(),
        )
        .with_local_startup_spawner(spawner.clone());
        let mut context = (*raw_dictation_context()).clone();
        context.asr.provider_type = crate::experimental_asr::ExperimentalAsrModel::TextStream
            .provider_type()
            .into();
        let id = SessionId::new();
        engine
            .start(
                id,
                Arc::new(context),
                Arc::new(RecordingProgress::default()),
            )
            .await
            .unwrap();
        engine.cancel(id).await.unwrap();
        let tasks = std::mem::take(&mut *spawner.0.lock().unwrap());
        assert_eq!(tasks.len(), 1);
        for task in tasks {
            task.await;
        }
        assert_eq!(starts.load(Ordering::Acquire), 0);
        assert_eq!(stops.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn background_local_start_failure_is_reported_not_silently_recorded_forever() {
        let engine = PipelineDictationEngine::new(
            Arc::new(ExposedRecorder {
                consumer: Arc::new(Mutex::new(None)),
                stops: Arc::new(AtomicUsize::new(0)),
            }),
            Arc::new(FailingTranscriber),
            noop_polisher(),
        )
        .with_local_startup_spawner(Arc::new(crate::TokioTaskSpawner));
        let mut context = (*raw_dictation_context()).clone();
        context.asr.provider_type = crate::experimental_asr::ExperimentalAsrModel::SenseVoice
            .provider_type()
            .into();
        let id = SessionId::new();
        let progress = Arc::new(RecordingProgress::default());
        engine
            .start(id, Arc::new(context), progress.clone())
            .await
            .unwrap();
        // finish must expose the original provider failure, not a fabricated empty result.
        let error = engine.finish(id, progress).await.unwrap_err();
        assert_eq!(error.error.code, BackendErrorCode::Provider);
    }

    #[tokio::test]
    async fn provider_polish_failure_uses_raw_text_fallback() {
        let fixture = fixture_engine(
            false,
            Err(BackendError::new(
                BackendErrorCode::Provider,
                "fixture polish failure",
            )),
            None,
            None,
        );
        let session_id = SessionId::new();
        fixture
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                fixture.progress.clone(),
            )
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();
        assert_eq!(result.raw_text, "raw text");
        assert_eq!(result.polished_text, "raw text");
    }

    #[tokio::test]
    async fn custom_strategy_skip_bypasses_the_polisher() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("must not be used")),
            None,
            None,
        );
        let mut context = DictationContext::default();
        context.polish.polish_strategy = crate::polish_strategy::PolishStrategyConfig {
            enabled: true,
            script: r#"fn strategy(input) { #{ action: "skip" } }"#.into(),
        };
        let session_id = SessionId::new();
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();
        assert_eq!(fixture.polish_calls.load(Ordering::SeqCst), 0);
        assert_eq!(result.polished_text, "raw text");
    }

    #[tokio::test]
    async fn custom_strategy_request_overrides_are_scoped_to_the_polish_call() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let mut context = DictationContext::default();
        context.polish.polish_strategy = crate::polish_strategy::PolishStrategyConfig {
            enabled: true,
            script: r#"fn strategy(input) { #{ action: "request", maxTokens: 321 } }"#.into(),
        };
        let context = Arc::new(context);
        let session_id = SessionId::new();
        fixture
            .engine
            .start(session_id, Arc::clone(&context), fixture.progress.clone())
            .await
            .unwrap();
        fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(context.polish.polish_request_overrides, None);
        let polish_contexts = fixture.polish_contexts.lock().unwrap();
        assert_eq!(polish_contexts.len(), 1);
        assert_eq!(
            polish_contexts[0]
                .polish
                .polish_request_overrides
                .as_ref()
                .and_then(|overrides| overrides.max_tokens),
            Some(321)
        );
    }

    #[tokio::test]
    async fn voice_activation_commands_are_cleaned_before_correction_and_polishing() {
        use crate::testing::{
            FixtureAudioRecorder, FixtureTextPolisher, FixtureTranscriptionEngine,
        };
        for (input, voice, finish, expected, original) in [
            (
                "开始，文字录入。 错字 完成，文字录入。",
                true,
                true,
                "正文",
                Some("错字"),
            ),
            (
                "开始文字录入 正文完成文字录入之前 完成文字录入",
                true,
                true,
                "正文完成文字录入之前",
                None,
            ),
            (
                "开始文字录入 正文完成文字录入",
                true,
                false,
                "正文完成文字录入",
                None,
            ),
            ("开始文字录入 完成文字录入", true, true, "", None),
            (
                "开始文字录入 正文 完成文字录入",
                false,
                true,
                "开始文字录入 正文 完成文字录入",
                None,
            ),
        ] {
            let polisher = Arc::new(FixtureTextPolisher::successful("润色结果"));
            let engine = PipelineDictationEngine::new(
                Arc::new(FixtureAudioRecorder::new(
                    vec![[1, 0, 2, 0].repeat(800)],
                    vec![],
                )),
                Arc::new(FixtureTranscriptionEngine::successful(input, 1_000)),
                polisher.clone(),
            );
            let mut context = DictationContext::default();
            context.polish.polish_skip_max_chars = 0;
            context.voice_activation =
                voice.then(|| crate::voice_activation::VoiceActivationTextPolicy {
                    wake_phrase: "开始文字录入".into(),
                    finish_phrase: finish.then(|| "完成文字录入".into()),
                });
            context.correction_rules.push(crate::types::CorrectionRule {
                id: "voice-cleanup".into(),
                pattern: "错字".into(),
                replacement: "正文".into(),
                enabled: true,
                created_at: String::new(),
                source: Default::default(),
                is_regex: false,
            });
            let session_id = SessionId::new();
            let progress = Arc::new(RecordingProgress::default());
            engine
                .start(session_id, Arc::new(context), progress.clone())
                .await
                .unwrap();
            let result = engine.finish(session_id, progress.clone()).await.unwrap();
            assert_eq!(result.raw_text, expected);
            assert_eq!(result.asr_transcript.as_deref(), original);
            if expected.is_empty() {
                assert!(polisher.inputs().is_empty());
                assert!(result.polished_text.is_empty());
            } else {
                assert_eq!(polisher.inputs(), vec![expected]);
                assert_eq!(result.polished_text, "润色结果");
            }
            assert!(progress.events.lock().unwrap().iter().any(|event| matches!(event,
                EngineProgress::TranscriptDelta(delta) if delta.is_final && delta.text == expected)));
        }
    }

    #[tokio::test]
    async fn voice_activation_polish_failure_retains_only_spoken_body() {
        use crate::testing::{
            FixtureAudioRecorder, FixtureTextPolisher, FixtureTranscriptionEngine,
        };
        for policy in [PolishFailurePolicy::Fail, PolishFailurePolicy::UseRawText] {
            let polisher = Arc::new(FixtureTextPolisher::failing(BackendError::new(
                BackendErrorCode::Provider,
                "fixture",
            )));
            let engine = PipelineDictationEngine::new(
                Arc::new(FixtureAudioRecorder::new(
                    vec![[1, 0, 2, 0].repeat(800)],
                    vec![],
                )),
                Arc::new(FixtureTranscriptionEngine::successful(
                    "开始语音录入 正文 完成语音录入",
                    1000,
                )),
                polisher.clone(),
            )
            .with_polish_failure_policy(policy);
            let context = DictationContext {
                voice_activation: Some(crate::voice_activation::VoiceActivationTextPolicy {
                    wake_phrase: "开始语音录入".into(),
                    finish_phrase: Some("完成语音录入".into()),
                }),
                ..Default::default()
            };
            let id = SessionId::new();
            let progress = Arc::new(RecordingProgress::default());
            engine
                .start(id, Arc::new(context), progress.clone())
                .await
                .unwrap();
            let result = engine.finish(id, progress).await;
            assert_eq!(polisher.inputs(), vec!["正文"]);
            match result {
                Ok(output) => {
                    assert_eq!(output.raw_text, "正文");
                    assert_eq!(output.polished_text, "正文");
                }
                Err(failure) => assert_eq!(failure.raw_text.as_deref(), Some("正文")),
            }
        }
    }

    #[tokio::test]
    async fn short_transcript_under_threshold_skips_polish() {
        // Issue #1032: "raw text" has 7 non-whitespace characters, within a limit of 8.
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let mut context = DictationContext::default();
        context.polish.polish_skip_max_chars = 8;
        let session_id = SessionId::new();
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();
        assert_eq!(fixture.polish_calls.load(Ordering::SeqCst), 0);
        assert_eq!(result.polished_text, "raw text");
        assert!(!result.polish_failed);
    }

    #[tokio::test]
    async fn transcript_over_threshold_still_polishes() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let mut context = DictationContext::default();
        // "raw text" has 7 non-whitespace characters, above a limit of 6.
        context.polish.polish_skip_max_chars = 6;
        let session_id = SessionId::new();
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();
        assert_eq!(fixture.polish_calls.load(Ordering::SeqCst), 1);
        assert_eq!(result.polished_text, "polished text");
    }

    #[tokio::test]
    async fn duplicate_start_keeps_the_original_pipeline_session() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            None,
            None,
        );
        let session_id = SessionId::new();
        fixture
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                fixture.progress.clone(),
            )
            .await
            .unwrap();

        let error = fixture
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                fixture.progress.clone(),
            )
            .await
            .expect_err("duplicate session must be rejected");
        assert_eq!(error.code, BackendErrorCode::Busy);

        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .expect("the original pipeline session must remain active");
        assert_eq!(result.polished_text, "polished text");
    }

    #[tokio::test]
    async fn qa_handoff_preserves_question_without_calling_the_dictation_polisher() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("must not be used")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let context = Arc::new(DictationContext::default());
        fixture
            .engine
            .start(session_id, Arc::clone(&context), fixture.progress.clone())
            .await
            .unwrap();
        fixture
            .engine
            .update_context(
                session_id,
                Arc::new(context.with_output_target(DictationOutputTarget::Qa)),
            )
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();
        assert_eq!(result.polished_text, "raw text");
        assert_eq!(fixture.polish_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn builtin_raw_mode_bypasses_the_polisher() {
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("must not be used")),
            None,
            None,
        );
        let session_id = SessionId::new();
        let mut context = DictationContext::default();
        context.polish.mode = crate::types::PolishMode::Raw;
        context.polish.style_system_prompt =
            crate::style_packs::default_style_system_prompt_for_mode(crate::types::PolishMode::Raw);
        fixture
            .engine
            .start(session_id, Arc::new(context), fixture.progress.clone())
            .await
            .unwrap();
        let result = fixture
            .engine
            .finish(session_id, fixture.progress.clone())
            .await
            .unwrap();

        assert_eq!(result.polished_text, "raw text");
        assert_eq!(fixture.polish_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn cancel_while_asr_finishes_rejects_late_terminal_progress() {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let fixture = fixture_engine(
            false,
            Ok(crate::ports::PolishOutput::text("polished text")),
            Some(Arc::clone(&entered)),
            Some(Arc::clone(&release)),
        );
        let session_id = SessionId::new();
        fixture
            .engine
            .start(
                session_id,
                Arc::new(DictationContext::default()),
                fixture.progress.clone(),
            )
            .await
            .unwrap();
        let finish = fixture.engine.finish(session_id, fixture.progress.clone());
        let finish_task = tokio::spawn(finish);
        entered.notified().await;
        fixture.engine.cancel(session_id).await.unwrap();
        release.notify_one();

        let error = finish_task.await.unwrap().unwrap_err();
        assert_eq!(error.error.code, BackendErrorCode::Cancelled);
        assert_eq!(fixture.transcription_cancels.load(Ordering::SeqCst), 1);
        let events = fixture.progress.events.lock().unwrap();
        assert!(!events.iter().any(|event| matches!(
            event,
            EngineProgress::TranscriptDelta(TranscriptDelta { is_final: true, .. })
        )));
    }

    #[tokio::test]
    async fn retryable_asr_failure_reuses_the_frozen_archive_once() {
        let archive = Arc::new(FixtureArchive {
            available: AtomicBool::new(true),
            discards: Arc::new(AtomicUsize::new(0)),
            pcm: [1, 0, 2, 0].repeat(800),
        });
        let starts = Arc::new(AtomicUsize::new(0));
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let transcriber = Arc::new(RetryTranscriber {
            outputs: Arc::new(Mutex::new(VecDeque::from([
                Err(BackendError::new(BackendErrorCode::Provider, "temporary").retryable(true)),
                Ok(TranscriptOutput {
                    text: "retry success".into(),
                    duration_ms: 25,
                }),
            ]))),
            starts: Arc::clone(&starts),
            pcm: Arc::clone(&pcm),
        });
        let engine = PipelineDictationEngine::new(
            Arc::new(FixtureRecorder {
                stops: Arc::new(AtomicUsize::new(0)),
                archive,
                fail: false,
            }),
            transcriber,
            Arc::new(FixturePolisher {
                result: Ok(crate::ports::PolishOutput::text("unused")),
                calls: Arc::new(AtomicUsize::new(0)),
                cancels: Arc::new(AtomicUsize::new(0)),
                contexts: Arc::new(Mutex::new(Vec::new())),
            }),
        );
        let progress = Arc::new(RecordingProgress::default());
        let session_id = SessionId::new();
        let mut context = DictationContext::default();
        context.polish.mode = crate::types::PolishMode::Raw;
        context.polish.style_system_prompt =
            crate::style_packs::default_style_system_prompt_for_mode(crate::types::PolishMode::Raw);
        context.recording.transcribe_after_stop = true;
        engine
            .start(session_id, Arc::new(context), progress.clone())
            .await
            .unwrap();
        assert_eq!(starts.load(Ordering::Acquire), 0);

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "retry success");
        assert_eq!(starts.load(Ordering::Acquire), 2);
        let expected = [1u8, 0, 2, 0].repeat(800);
        assert_eq!(
            pcm.lock().unwrap().as_slice(),
            &[expected.clone(), expected]
        );
    }

    fn retry_test_engine(
        outputs: Vec<Result<TranscriptOutput, BackendError>>,
        archive_available: bool,
    ) -> (
        PipelineDictationEngine,
        Arc<RecordingProgress>,
        Arc<AtomicUsize>,
    ) {
        let archive = Arc::new(FixtureArchive {
            available: AtomicBool::new(archive_available),
            discards: Arc::new(AtomicUsize::new(0)),
            pcm: [1, 0, 2, 0].repeat(800),
        });
        let starts = Arc::new(AtomicUsize::new(0));
        let engine = PipelineDictationEngine::new(
            Arc::new(FixtureRecorder {
                stops: Arc::new(AtomicUsize::new(0)),
                archive,
                fail: false,
            }),
            Arc::new(RetryTranscriber {
                outputs: Arc::new(Mutex::new(outputs.into())),
                starts: Arc::clone(&starts),
                pcm: Arc::new(Mutex::new(Vec::new())),
            }),
            Arc::new(FixturePolisher {
                result: Ok(crate::ports::PolishOutput::text("unused")),
                calls: Arc::new(AtomicUsize::new(0)),
                cancels: Arc::new(AtomicUsize::new(0)),
                contexts: Arc::new(Mutex::new(Vec::new())),
            }),
        );
        (engine, Arc::new(RecordingProgress::default()), starts)
    }

    #[test]
    fn strategy_skip_preserves_translation_and_voice_edit_semantics() {
        let context = raw_dictation_context();
        let decision = crate::polish_strategy::PolishStrategyDecision::Skip;
        assert!(strategy_skips_polish(&context, Some(&decision)));

        let mut translation = (*context).clone();
        translation.polish.translation_active = true;
        assert!(!strategy_skips_polish(&translation, Some(&decision)));

        let voice_edit = context.with_output_target(DictationOutputTarget::VoiceEdit);
        assert!(!strategy_skips_polish(&voice_edit, Some(&decision)));
    }

    fn raw_dictation_context() -> Arc<DictationContext> {
        let mut context = DictationContext::default();
        context.polish.mode = crate::types::PolishMode::Raw;
        context.polish.style_system_prompt =
            crate::style_packs::default_style_system_prompt_for_mode(crate::types::PolishMode::Raw);
        Arc::new(context)
    }

    /// Answers each start from the queue of the provider the session was
    /// started with, and records that provider — so a test can tell the cloud
    /// call, its retries and the local fallback apart.
    struct RoutedTranscriber {
        outputs: Mutex<
            std::collections::HashMap<String, VecDeque<Result<TranscriptOutput, BackendError>>>,
        >,
        started: Arc<Mutex<Vec<String>>>,
        /// How long each provider's finish takes; providers not listed answer at once.
        delays: std::collections::HashMap<String, std::time::Duration>,
    }

    struct DelayedTranscriptionSession {
        output: Result<TranscriptOutput, BackendError>,
        delay: std::time::Duration,
        cancels: Arc<AtomicUsize>,
    }

    impl AudioConsumer for DelayedTranscriptionSession {
        fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
    }

    impl TranscriptionSession for DelayedTranscriptionSession {
        fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
            let output = self.output.clone();
            let delay = self.delay;
            Box::pin(async move {
                tokio::time::sleep(delay).await;
                output
            })
        }

        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.cancels.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    impl TranscriptionEngine for RoutedTranscriber {
        fn start(
            &self,
            _session_id: SessionId,
            context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            let provider = context.asr.provider_type.clone();
            self.started.lock().unwrap().push(provider.clone());
            let output = self
                .outputs
                .lock()
                .unwrap()
                .get_mut(&provider)
                .and_then(VecDeque::pop_front)
                .unwrap_or_else(|| panic!("no fixture output left for {provider}"));
            if let Some(delay) = self.delays.get(&provider).copied() {
                return Box::pin(async move {
                    Ok(Arc::new(DelayedTranscriptionSession {
                        output,
                        delay,
                        cancels: Arc::new(AtomicUsize::new(0)),
                    }) as Arc<dyn TranscriptionSession>)
                });
            }
            Box::pin(async move {
                Ok(Arc::new(RetryTranscriptionSession {
                    output,
                    pcm: Arc::new(Mutex::new(Vec::new())),
                }) as Arc<dyn TranscriptionSession>)
            })
        }
    }

    mod channel_failover_tests {
        use super::*;
        use crate::{channel_failover::Plan, ports::PolishOutput, ProviderInvocation as Route};

        fn error() -> BackendError {
            BackendError::new(BackendErrorCode::Provider, "service unavailable")
        }

        pub(super) fn context() -> Arc<DictationContext> {
            let mut ctx = (*polishing_fallback_context()).clone();
            ctx.asr_fallback = None;
            ctx.llm = Route::new("primary", "openai");
            ctx.failover = Plan::for_test(
                vec![Route::new("b", "whisper"), Route::new("c", "groq")],
                vec![Route::new("spare", "openai")],
            );
            Arc::new(ctx)
        }

        #[derive(Default)]
        struct Polisher(Mutex<Vec<(String, String)>>);
        impl TextPolisher for Polisher {
            fn polish(
                &self,
                _id: SessionId,
                ctx: Arc<DictationContext>,
                raw: String,
                partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
                let name = ctx.llm.provider_id.clone();
                self.0.lock().unwrap().push((name.clone(), raw));
                Box::pin(async move {
                    partials.publish(TextStreamChunk {
                        text: "abandoned prefix".into(),
                        offset: 0,
                    })?;
                    if name == "primary" {
                        return Err(BackendError::provider_http(503, None));
                    }
                    let mut output = PolishOutput::text("finished");
                    output.llm_call_label = Some(crate::polish::LlmCallLabel {
                        provider: name,
                        model: "m".into(),
                    });
                    Ok(output)
                })
            }
            fn cancel(&self, _id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        #[tokio::test]
        async fn replays_complete_audio_in_order_and_publishes_only_winning_polish() {
            let starts = Arc::new(Mutex::new(Vec::new()));
            let polisher = Arc::new(Polisher::default());
            let mut engine = fallback_test_engine(vec![], vec![]).0;
            engine.transcription = Arc::new(RoutedTranscriber {
                outputs: Mutex::new(HashMap::from([
                    (CLOUD.into(), vec![Err(error())].into()),
                    ("whisper".into(), vec![Err(error())].into()),
                    ("groq".into(), vec![transcript("original")].into()),
                ])),
                started: starts.clone(),
                delays: HashMap::new(),
            });
            engine.polisher = polisher.clone();
            let id = SessionId::new();
            let progress = Arc::new(RecordingProgress::default());
            engine.start(id, context(), progress.clone()).await.unwrap();
            let result = engine.finish(id, progress.clone()).await.unwrap();
            assert_eq!(*starts.lock().unwrap(), [CLOUD, "whisper", "groq"]);
            assert_eq!(
                *polisher.0.lock().unwrap(),
                [
                    ("primary".into(), "original".into()),
                    ("spare".into(), "original".into())
                ]
            );
            assert_eq!(result.raw_text, "original");
            assert_eq!(result.polished_text, "finished");
            assert_eq!(result.asr_call_label.unwrap().provider, "groq");
            assert_eq!(result.llm_call_label.unwrap().provider, "spare");
            assert!(!result.polish_failed);
            let events = progress.events.lock().unwrap();
            let deltas = events
                .iter()
                .filter_map(|e| match e {
                    EngineProgress::PolishDelta(d) => Some((&d.text, d.is_final)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(deltas, vec![(&"finished".to_string(), true)]);
        }

        #[tokio::test]
        async fn bad_archive_permission_and_cancellation_never_forward_audio() {
            for (code, bytes) in [
                (BackendErrorCode::PermissionDenied, 3200),
                (BackendErrorCode::Cancelled, 3200),
                (BackendErrorCode::Provider, 3198),
            ] {
                let (mut engine, progress, starts) =
                    fallback_test_engine(vec![Err(BackendError::new(code, "fixture"))], vec![]);
                engine.recorder = Arc::new(FixtureRecorder {
                    stops: Default::default(),
                    fail: false,
                    archive: Arc::new(FixtureArchive {
                        available: AtomicBool::new(true),
                        discards: Default::default(),
                        pcm: vec![1; bytes],
                    }),
                });
                let id = SessionId::new();
                engine.start(id, context(), progress.clone()).await.unwrap();
                let failure = engine.finish(id, progress).await.unwrap_err();
                assert_eq!(failure.error.code, code);
                assert_eq!(starts.lock().unwrap().as_slice(), &[CLOUD]);
            }
        }

        #[tokio::test]
        async fn cancelled_while_backup_connects_never_delivers_pcm_or_starts_next() {
            let session = Arc::new(PipelineSession::new(context()));
            let late = Arc::new(FixtureTranscriptionSession {
                pcm: Default::default(),
                cancels: Default::default(),
                finish_entered: None,
                finish_release: None,
            });
            let entered = Arc::new(tokio::sync::Notify::new());
            let release = Arc::new(tokio::sync::Notify::new());
            let engine: Arc<dyn TranscriptionEngine> = Arc::new(DelayedTranscriber {
                entered: entered.clone(),
                release: release.clone(),
                session: late.clone(),
            });
            let progress: Arc<dyn EngineProgressSink> = Arc::new(RecordingProgress::default());
            let archive = Arc::new(FixtureArchive {
                available: AtomicBool::new(true),
                discards: Default::default(),
                pcm: vec![1; 3200],
            });
            let attempt = transcribe_with_backups(
                &engine,
                &session,
                SessionId::new(),
                &progress,
                archive,
                3200,
                error(),
                true,
            );
            let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                tokio::join!(attempt, async {
                    entered.notified().await;
                    session.cancelled.store(true, Ordering::Release);
                    release.notify_one();
                })
            })
            .await
            .unwrap();
            assert_eq!(result.unwrap_err().error().code, BackendErrorCode::Cancelled);
            assert!(late.pcm.lock().unwrap().is_empty());
            assert_eq!(late.cancels.load(Ordering::Acquire), 1);
        }

        #[test]
        fn asr_replay_failure_stays_compact_and_preserves_error_and_label() {
            assert!(std::mem::size_of::<AsrReplayFailure>() < 128);
            let mut err = BackendError::new(BackendErrorCode::Provider, "asr failed")
                .retryable(true);
            err.details = Some(serde_json::json!({"provider": "groq"}));
            let label = crate::auxiliary::AsrCallLabel::new("groq", Some("whisper-large".into()));
            let failure = AsrReplayFailure::new(err.clone(), Some(label.clone()));
            assert_eq!(failure.error(), &err);
            assert_eq!(failure.into_parts(), (err, Some(label)));
        }

        #[tokio::test]
        async fn exhausted_backups_keep_audio_or_raw_text_without_extra_attempts() {
            for fails_asr in [true, false] {
                let (mut engine, progress, _, polish_calls) = fallback_polish_test_engine(
                    vec![],
                    vec![],
                    Err(BackendError::provider_http(503, None)),
                );
                let starts = Arc::new(AtomicUsize::new(0));
                let pcm = Arc::new(Mutex::new(vec![]));
                let outputs = if fails_asr {
                    vec![Err(error()), Err(error()), Err(error())]
                } else {
                    vec![transcript("saved words")]
                };
                engine.transcription = Arc::new(RetryTranscriber {
                    starts: starts.clone(),
                    pcm: pcm.clone(),
                    outputs: Arc::new(Mutex::new(outputs.into())),
                });
                let id = SessionId::new();
                engine.start(id, context(), progress.clone()).await.unwrap();
                let result = engine.finish(id, progress).await;
                if fails_asr {
                    assert_eq!(result.unwrap_err().has_audio_recording, Some(true));
                    assert_eq!(starts.load(Ordering::Acquire), 3);
                    assert_eq!(polish_calls.load(Ordering::Acquire), 0);
                    assert_eq!(*pcm.lock().unwrap(), vec![[1, 0, 2, 0].repeat(800); 3]);
                } else {
                    let result = result.unwrap();
                    assert_eq!(starts.load(Ordering::Acquire), 1);
                    assert_eq!(polish_calls.load(Ordering::Acquire), 2);
                    assert!(result.polish_failed);
                    assert_eq!(result.polished_text, "saved words");
                }
                assert!(engine.sessions.lock().unwrap().is_empty());
            }
        }

        /// A polisher that always fails the way an unreachable network does.
        struct OfflinePolisher;
        impl TextPolisher for OfflinePolisher {
            fn polish(
                &self,
                _id: SessionId,
                _ctx: Arc<DictationContext>,
                _raw: String,
                _partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
                Box::pin(async {
                    let mut offline = BackendError::new(BackendErrorCode::Provider, "offline");
                    offline.retryable = true;
                    Err(offline)
                })
            }
            fn cancel(&self, _id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        /// Runs `primary` failing and `backup` answering, with polish offline.
        async fn offline_polish_after_backup(primary: &str, backup: &str) -> EngineResult {
            let mut engine = fallback_test_engine(vec![], vec![]).0;
            engine.transcription = Arc::new(RoutedTranscriber {
                outputs: Mutex::new(HashMap::from([
                    (primary.into(), vec![Err(error())].into()),
                    (backup.into(), vec![transcript("words")].into()),
                ])),
                started: Default::default(),
                delays: HashMap::new(),
            });
            engine.polisher = Arc::new(OfflinePolisher);
            let mut ctx = (*context()).clone();
            ctx.asr = Route::new(primary, primary);
            ctx.failover = Plan::for_test(vec![Route::new(backup, backup)], vec![]);
            let id = SessionId::new();
            let progress = Arc::new(RecordingProgress::default());
            engine.start(id, Arc::new(ctx), progress.clone()).await.unwrap();
            engine.finish(id, progress).await.unwrap()
        }

        #[tokio::test]
        async fn post_asr_policy_follows_the_backup_that_answered() {
            // Cloud failed, the local backup answered: offline polish leaves
            // the raw local transcript as a successful result.
            let local = offline_polish_after_backup(CLOUD, LOCAL).await;
            assert_eq!(local.raw_text, "words");
            assert!(!local.polish_failed);
            // Local failed, the cloud backup answered: offline polish is a
            // real polish failure, as for any cloud transcript.
            let cloud = offline_polish_after_backup(LOCAL, CLOUD).await;
            assert_eq!(cloud.raw_text, "words");
            assert!(cloud.polish_failed);
        }

        #[tokio::test]
        async fn local_standby_has_priority_over_an_approved_cloud_backup() {
            let (engine, progress, started) =
                fallback_test_engine(vec![Err(error())], vec![transcript("offline")]);
            let mut ctx = (*context()).clone();
            ctx.asr_fallback = Some(Route::for_provider(LOCAL));
            let id = SessionId::new();
            engine
                .start(id, Arc::new(ctx), progress.clone())
                .await
                .unwrap();
            let result = engine.finish(id, progress).await.unwrap();
            assert_eq!(result.raw_text, "offline");
            assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
        }
    }

    const CLOUD: &str = "volcengine";
    const LOCAL: &str = "sherpa-onnx-local";

    /// A raw-mode session on CLOUD whose fallback (when set) is LOCAL.
    fn fallback_test_engine(
        cloud: Vec<Result<TranscriptOutput, BackendError>>,
        local: Vec<Result<TranscriptOutput, BackendError>>,
    ) -> (
        PipelineDictationEngine,
        Arc<RecordingProgress>,
        Arc<Mutex<Vec<String>>>,
    ) {
        let (engine, progress, started, _) = fallback_polish_test_engine(
            cloud,
            local,
            Ok(crate::ports::PolishOutput::text("unused")),
        );
        (engine, progress, started)
    }

    /// The engine, its progress sink, the providers started in order and the
    /// polisher's call count.
    type FallbackTestEngine = (
        PipelineDictationEngine,
        Arc<RecordingProgress>,
        Arc<Mutex<Vec<String>>>,
        Arc<AtomicUsize>,
    );

    /// fallback_test_engine() with the polisher's result chosen, also
    /// returning how many times it was called.
    fn fallback_polish_test_engine(
        cloud: Vec<Result<TranscriptOutput, BackendError>>,
        local: Vec<Result<TranscriptOutput, BackendError>>,
        polish: Result<crate::ports::PolishOutput, BackendError>,
    ) -> FallbackTestEngine {
        racing_test_engine(&[], cloud, local, polish)
    }

    /// fallback_polish_test_engine() with each listed provider taking the
    /// given time to finish.
    fn racing_test_engine(
        delays: &[(&str, u64)],
        cloud: Vec<Result<TranscriptOutput, BackendError>>,
        local: Vec<Result<TranscriptOutput, BackendError>>,
        polish: Result<crate::ports::PolishOutput, BackendError>,
    ) -> FallbackTestEngine {
        let started = Arc::new(Mutex::new(Vec::new()));
        let polish_calls = Arc::new(AtomicUsize::new(0));
        let engine = PipelineDictationEngine::new(
            Arc::new(FixtureRecorder {
                stops: Arc::new(AtomicUsize::new(0)),
                archive: Arc::new(FixtureArchive {
                    available: AtomicBool::new(true),
                    discards: Arc::new(AtomicUsize::new(0)),
                    pcm: [1, 0, 2, 0].repeat(800),
                }),
                fail: false,
            }),
            Arc::new(RoutedTranscriber {
                outputs: Mutex::new(std::collections::HashMap::from([
                    (CLOUD.to_string(), cloud.into()),
                    (LOCAL.to_string(), local.into()),
                ])),
                started: Arc::clone(&started),
                delays: delays
                    .iter()
                    .map(|(provider, ms)| {
                        (provider.to_string(), std::time::Duration::from_millis(*ms))
                    })
                    .collect(),
            }),
            Arc::new(FixturePolisher {
                result: polish,
                calls: Arc::clone(&polish_calls),
                cancels: Arc::new(AtomicUsize::new(0)),
                contexts: Arc::new(Mutex::new(Vec::new())),
            }),
        );
        (
            engine,
            Arc::new(RecordingProgress::default()),
            started,
            polish_calls,
        )
    }

    /// A polishing session (not raw mode) on CLOUD with the LOCAL fallback.
    fn polishing_fallback_context() -> Arc<DictationContext> {
        let mut context = DictationContext {
            asr: crate::dictation_context::ProviderInvocation::new(CLOUD, CLOUD),
            asr_fallback: Some(crate::dictation_context::ProviderInvocation::new(
                LOCAL, LOCAL,
            )),
            ..DictationContext::default()
        };
        assert!(
            context.uses_llm_polisher(),
            "fixture must exercise the polisher"
        );
        context.polish.polish_skip_max_chars = 0;
        Arc::new(context)
    }

    #[tokio::test]
    async fn realtime_cloud_start_failure_preserves_local_fallback_and_original_error() {
        struct FailingCloudStart(Arc<dyn TranscriptionEngine>);
        impl TranscriptionEngine for FailingCloudStart {
            fn start(
                &self,
                id: SessionId,
                context: Arc<DictationContext>,
                partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>>
            {
                if context.asr.provider_type == CLOUD {
                    Box::pin(async {
                        Err(BackendError::new(
                            BackendErrorCode::Provider,
                            "cloud connection failed",
                        ))
                    })
                } else {
                    self.0.start(id, context, partials)
                }
            }
        }
        for local_succeeds in [true, false] {
            let local = if local_succeeds {
                transcript("local transcript")
            } else {
                Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "model missing",
                ))
            };
            let (mut engine, progress, _) = fallback_test_engine(vec![], vec![local]);
            engine.transcription = Arc::new(FailingCloudStart(Arc::clone(&engine.transcription)));
            let id = SessionId::new();
            engine
                .start(id, fallback_context(), progress.clone())
                .await
                .unwrap();
            let result = engine.finish(id, progress).await;
            if local_succeeds {
                assert_eq!(result.unwrap().raw_text, "local transcript");
            } else {
                assert_eq!(result.unwrap_err().error.message, "cloud connection failed");
            }
            assert!(engine.sessions.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn local_recognition_preserves_translation_and_reports_translation_failure() {
        for fallback in [false, true] {
            for polish_succeeds in [false, true] {
                let polish = if polish_succeeds {
                    Ok(crate::ports::PolishOutput::text("Hello"))
                } else {
                    Err(BackendError::new(BackendErrorCode::Provider, "LLM offline")
                        .retryable(true))
                };
                let (engine, progress, _, calls) = fallback_polish_test_engine(
                    if fallback {
                        vec![Err(BackendError::new(
                            BackendErrorCode::Provider,
                            "ASR quota exhausted",
                        ))]
                    } else {
                        vec![]
                    },
                    vec![transcript("你好")],
                    polish,
                );
                let mut context = if fallback {
                    (*polishing_fallback_context()).clone()
                } else {
                    (*local_polishing_context()).clone()
                };
                context.polish.translation_active = true;
                context.polish.translation_target_language = "English".into();
                let id = SessionId::new();
                engine
                    .start(id, Arc::new(context), progress.clone())
                    .await
                    .unwrap();
                let result = engine.finish(id, progress).await.unwrap();
                assert_eq!(calls.load(Ordering::SeqCst), 1);
                assert_eq!(
                    result.polished_text,
                    if polish_succeeds { "Hello" } else { "你好" }
                );
                assert_eq!(result.polish_failed, !polish_succeeds);
            }
        }
    }

    #[tokio::test]
    async fn a_local_fallback_skips_polish_and_reports_no_failure() {
        let (engine, progress, started, polish_calls) = fallback_polish_test_engine(
            vec![Err(BackendError::new(
                BackendErrorCode::Provider,
                "offline",
            )
            .retryable(true))],
            vec![transcript("本地识别")],
            Err(BackendError::new(BackendErrorCode::Provider, "offline")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, polishing_fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "本地识别");
        assert_eq!(result.polished_text, "本地识别");
        assert!(!result.polish_failed);
        // The cloud was unreachable a moment ago: no polish request at all.
        assert_eq!(polish_calls.load(Ordering::SeqCst), 0);
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
    }

    fn local_polishing_context() -> Arc<DictationContext> {
        let mut context = (*polishing_fallback_context()).clone();
        context.asr = crate::dictation_context::ProviderInvocation::new(LOCAL, LOCAL);
        context.asr_fallback = None;
        Arc::new(context)
    }

    #[tokio::test]
    async fn a_rejected_polish_after_local_recognition_is_still_reported() {
        let (engine, progress, _, polish_calls) = fallback_polish_test_engine(
            vec![],
            vec![transcript("本地识别")],
            Err(BackendError::new(
                BackendErrorCode::Provider,
                "invalid api key",
            )),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, local_polishing_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.polished_text, "本地识别");
        assert!(
            result.polish_failed,
            "a rejected key must not be hidden as offline"
        );
        assert_eq!(polish_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_offline_polish_after_local_recognition_is_raw_output_not_a_failure() {
        let (engine, progress, started, polish_calls) = fallback_polish_test_engine(
            vec![],
            vec![transcript("本地识别")],
            Err(BackendError::new(BackendErrorCode::Provider, "offline").retryable(true)),
        );
        let mut context = (*polishing_fallback_context()).clone();
        context.asr = crate::dictation_context::ProviderInvocation::new(LOCAL, LOCAL);
        context.asr_fallback = None;
        let session_id = SessionId::new();
        engine
            .start(session_id, Arc::new(context), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.polished_text, "本地识别");
        assert!(!result.polish_failed);
        assert_eq!(polish_calls.load(Ordering::SeqCst), 1);
        assert_eq!(started.lock().unwrap().as_slice(), &[LOCAL]);
    }

    #[tokio::test]
    async fn a_failed_polish_after_cloud_recognition_is_still_reported() {
        let (engine, progress, _, polish_calls) = fallback_polish_test_engine(
            vec![transcript("云端识别")],
            vec![],
            Err(BackendError::new(BackendErrorCode::Provider, "offline")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, polishing_fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.polished_text, "云端识别");
        assert!(result.polish_failed);
        assert_eq!(polish_calls.load(Ordering::SeqCst), 1);
    }

    fn fallback_context() -> Arc<DictationContext> {
        let mut context = (*raw_dictation_context()).clone();
        context.asr = crate::dictation_context::ProviderInvocation::new(CLOUD, CLOUD);
        context.asr_fallback = Some(crate::dictation_context::ProviderInvocation::new(
            LOCAL, LOCAL,
        ));
        Arc::new(context)
    }

    fn transcript(text: &str) -> Result<TranscriptOutput, BackendError> {
        Ok(TranscriptOutput {
            text: text.into(),
            duration_ms: 25,
        })
    }

    #[tokio::test]
    async fn failed_cloud_asr_goes_straight_to_the_local_fallback() {
        let (engine, progress, started) = fallback_test_engine(
            vec![Err(BackendError::new(
                BackendErrorCode::Provider,
                "offline",
            )
            .retryable(true))],
            vec![transcript("本地识别")],
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "本地识别");
        // No cloud retry (and no backoff) before the local model runs.
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
    }

    #[tokio::test]
    async fn a_non_retryable_cloud_error_also_falls_back() {
        let (engine, progress, started) = fallback_test_engine(
            vec![Err(BackendError::new(
                BackendErrorCode::Provider,
                "quota exhausted",
            ))],
            vec![transcript("本地识别")],
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "本地识别");
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
    }

    #[tokio::test]
    async fn a_failed_local_fallback_keeps_the_cloud_retry_and_the_cloud_error() {
        let temporary =
            || Err(BackendError::new(BackendErrorCode::Provider, "offline").retryable(true));
        let (engine, progress, started) = fallback_test_engine(
            vec![temporary(), temporary(), temporary()],
            vec![Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "model not downloaded",
            ))],
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, fallback_context(), progress.clone())
            .await
            .unwrap();

        let failure = engine.finish(session_id, progress).await.unwrap_err();

        // The cloud's own error, not the local model's.
        assert_eq!(failure.error.code, BackendErrorCode::Provider);
        assert_eq!(failure.error.message, "offline");
        assert_eq!(
            started.lock().unwrap().as_slice(),
            &[CLOUD, LOCAL, CLOUD, CLOUD]
        );
    }

    #[tokio::test]
    async fn without_a_fallback_the_cloud_retry_is_unchanged() {
        let temporary =
            || Err(BackendError::new(BackendErrorCode::Provider, "offline").retryable(true));
        let (engine, progress, started) =
            fallback_test_engine(vec![temporary(), transcript("cloud retry")], vec![]);
        let mut context = (*fallback_context()).clone();
        context.asr_fallback = None;
        let session_id = SessionId::new();
        engine
            .start(session_id, Arc::new(context), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "cloud retry");
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, CLOUD]);
    }

    #[tokio::test]
    async fn the_local_standby_wins_when_it_answers_before_a_slow_cloud() {
        let (engine, progress, started, polish_calls) = racing_test_engine(
            &[(CLOUD, 2_000), (LOCAL, 20)],
            vec![transcript("云端识别")],
            vec![transcript("本地识别")],
            Ok(crate::ports::PolishOutput::text("润色后")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, polishing_fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "本地识别");
        // Only slower, not unreachable: the transcript is still polished.
        assert_eq!(result.polished_text, "润色后");
        assert_eq!(polish_calls.load(Ordering::SeqCst), 1);
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
    }

    #[tokio::test]
    async fn custom_strategy_uses_the_winning_asr_invocation_metadata() {
        for (local_wins, language, model, expected_language, expected_model) in [
            (
                true,
                Some("zh"),
                Some("local-model"),
                "\"zh\"",
                "\"local-model\"",
            ),
            (true, None, None, "()", "()"),
            (
                false,
                Some("zh"),
                Some("local-model"),
                "\"en\"",
                "\"cloud-model\"",
            ),
        ] {
            let (engine, progress, _, polish_calls) = racing_test_engine(
                &[
                    (CLOUD, if local_wins { 2_000 } else { 20 }),
                    (LOCAL, if local_wins { 20 } else { 2_000 }),
                ],
                vec![transcript("cloud transcript")],
                vec![transcript("local transcript")],
                Ok(crate::ports::PolishOutput::text("polished")),
            );
            let mut context = (*polishing_fallback_context()).clone();
            context.asr.language = Some("en".into());
            context.asr.model = Some("cloud-model".into());
            let fallback = context.asr_fallback.as_mut().unwrap();
            fallback.language = language.map(str::to_owned);
            fallback.model = model.map(str::to_owned);
            let expected_provider = if local_wins { LOCAL } else { CLOUD };
            context.polish.polish_strategy = crate::polish_strategy::PolishStrategyConfig {
                enabled: true,
                script: format!(
                    r#"fn strategy(input) {{
                        if input.language == {expected_language}
                            && input.asrProvider == "{expected_provider}"
                            && input.asrModel == {expected_model} {{
                            #{{ action: "polish" }}
                        }} else {{
                            #{{ action: "skip" }}
                        }}
                    }}"#,
                ),
            };
            let session_id = SessionId::new();
            engine
                .start(session_id, Arc::new(context), progress.clone())
                .await
                .unwrap();
            let result = engine.finish(session_id, progress).await.unwrap();
            assert_eq!(
                result.raw_text,
                if local_wins {
                    "local transcript"
                } else {
                    "cloud transcript"
                },
            );
            assert_eq!(result.polished_text, "polished");
            assert_eq!(polish_calls.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn the_cloud_wins_when_it_answers_before_the_local_standby() {
        let (engine, progress, started, _) = racing_test_engine(
            &[(CLOUD, 20), (LOCAL, 2_000)],
            vec![transcript("云端识别")],
            vec![transcript("本地识别")],
            Ok(crate::ports::PolishOutput::text("unused")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "云端识别");
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD]);
    }

    #[tokio::test]
    async fn a_failed_local_standby_leaves_a_slow_cloud_to_finish() {
        let (engine, progress, _, _) = racing_test_engine(
            &[(CLOUD, 750)],
            vec![transcript("云端识别")],
            vec![Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "model not downloaded",
            ))],
            Ok(crate::ports::PolishOutput::text("unused")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "云端识别");
    }

    #[tokio::test]
    async fn an_empty_cloud_result_uses_a_valid_local_standby() {
        let (engine, progress, started, polish_calls) = racing_test_engine(
            &[(CLOUD, 20), (LOCAL, 200)],
            vec![transcript(" \n\t")],
            vec![transcript("本地识别")],
            Ok(crate::ports::PolishOutput::text("unused")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, polishing_fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "本地识别");
        assert_eq!(polish_calls.load(Ordering::SeqCst), 0);
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
    }

    #[tokio::test]
    async fn an_empty_local_standby_leaves_a_slow_cloud_to_finish() {
        let (engine, progress, started, _) = racing_test_engine(
            &[(CLOUD, 750), (LOCAL, 20)],
            vec![transcript("云端识别")],
            vec![transcript(" \n\t")],
            Ok(crate::ports::PolishOutput::text("unused")),
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, fallback_context(), progress.clone())
            .await
            .unwrap();

        let result = engine.finish(session_id, progress).await.unwrap();

        assert_eq!(result.raw_text, "云端识别");
        assert_eq!(started.lock().unwrap().as_slice(), &[CLOUD, LOCAL]);
    }

    #[tokio::test]
    async fn retryable_asr_failure_stops_after_two_retries() {
        let temporary =
            || Err(BackendError::new(BackendErrorCode::Provider, "temporary").retryable(true));
        let (engine, progress, starts) =
            retry_test_engine(vec![temporary(), temporary(), temporary()], true);
        let session_id = SessionId::new();
        engine
            .start(session_id, raw_dictation_context(), progress.clone())
            .await
            .unwrap();

        let failure = engine.finish(session_id, progress).await.unwrap_err();

        assert_eq!(failure.error.code, BackendErrorCode::Provider);
        assert_eq!(starts.load(Ordering::Acquire), 3);
    }

    #[tokio::test]
    async fn terminal_empty_and_missing_archive_never_retry() {
        let terminal = Err(BackendError::new(BackendErrorCode::Provider, "terminal"));
        let (engine, progress, starts) = retry_test_engine(vec![terminal], true);
        let session_id = SessionId::new();
        engine
            .start(session_id, raw_dictation_context(), progress.clone())
            .await
            .unwrap();
        assert_eq!(
            engine
                .finish(session_id, progress)
                .await
                .unwrap_err()
                .error
                .code,
            BackendErrorCode::Provider
        );
        assert_eq!(starts.load(Ordering::Acquire), 1);

        let (engine, progress, starts) = retry_test_engine(
            vec![Ok(TranscriptOutput {
                text: String::new(),
                duration_ms: 25,
            })],
            true,
        );
        let session_id = SessionId::new();
        engine
            .start(session_id, raw_dictation_context(), progress.clone())
            .await
            .unwrap();
        assert!(engine
            .finish(session_id, progress)
            .await
            .unwrap()
            .raw_text
            .is_empty());
        assert_eq!(starts.load(Ordering::Acquire), 1);

        let retryable =
            Err(BackendError::new(BackendErrorCode::Provider, "temporary").retryable(true));
        let (engine, progress, starts) = retry_test_engine(vec![retryable], false);
        let session_id = SessionId::new();
        engine
            .start(session_id, raw_dictation_context(), progress.clone())
            .await
            .unwrap();
        assert_eq!(
            engine
                .finish(session_id, progress)
                .await
                .unwrap_err()
                .error
                .code,
            BackendErrorCode::Provider
        );
        assert_eq!(starts.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cancellation_during_asr_retry_backoff_starts_no_retry_session() {
        let retryable =
            Err(BackendError::new(BackendErrorCode::Provider, "temporary").retryable(true));
        let (engine, progress, starts) = retry_test_engine(vec![retryable], true);
        let engine = Arc::new(engine);
        let session_id = SessionId::new();
        engine
            .start(session_id, raw_dictation_context(), progress.clone())
            .await
            .unwrap();
        let finishing = {
            let engine = Arc::clone(&engine);
            tokio::spawn(async move { engine.finish(session_id, progress).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        engine.cancel(session_id).await.unwrap();

        let failure = finishing.await.unwrap().unwrap_err();
        assert_eq!(failure.error.code, BackendErrorCode::Cancelled);
        assert_eq!(starts.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn cancellation_while_retry_asr_starts_cancels_the_late_resource_without_feeding_it() {
        struct RetryThenDelayedStart {
            starts: Arc<AtomicUsize>,
            entered: Arc<tokio::sync::Notify>,
            release: Arc<tokio::sync::Notify>,
            session: Arc<FixtureTranscriptionSession>,
            pcm: Arc<Mutex<Vec<Vec<u8>>>>,
        }
        impl TranscriptionEngine for RetryThenDelayedStart {
            fn start(
                &self,
                _: SessionId,
                _: Arc<DictationContext>,
                _: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>>
            {
                if self.starts.fetch_add(1, Ordering::AcqRel) == 0 {
                    let pcm = Arc::clone(&self.pcm);
                    return Box::pin(async move {
                        Ok(Arc::new(RetryTranscriptionSession {
                            output: Err(BackendError::new(BackendErrorCode::Provider, "temporary")
                                .retryable(true)),
                            pcm,
                        }) as Arc<dyn TranscriptionSession>)
                    });
                }
                let entered = self.entered.clone();
                let release = self.release.clone();
                let session = self.session.clone();
                Box::pin(async move {
                    entered.notify_one();
                    release.notified().await;
                    Ok(session as Arc<dyn TranscriptionSession>)
                })
            }
        }
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let late = Arc::new(FixtureTranscriptionSession {
            pcm: Arc::new(Mutex::new(Vec::new())),
            cancels: Arc::new(AtomicUsize::new(0)),
            finish_entered: None,
            finish_release: None,
        });
        let (mut engine, progress, _) = retry_test_engine(Vec::new(), true);
        let pcm = Arc::new(Mutex::new(Vec::new()));
        engine.transcription = Arc::new(RetryThenDelayedStart {
            starts: Arc::new(AtomicUsize::new(0)),
            entered: entered.clone(),
            release: release.clone(),
            session: late.clone(),
            pcm,
        });
        let session_id = SessionId::new();
        engine
            .start(session_id, raw_dictation_context(), progress.clone())
            .await
            .unwrap();
        let engine = Arc::new(engine);
        let finishing = tokio::spawn({
            let engine = engine.clone();
            async move { engine.finish(session_id, progress).await }
        });
        entered.notified().await;
        engine.cancel(session_id).await.unwrap();
        release.notify_one();
        let failure = finishing.await.unwrap().unwrap_err();
        assert_eq!(failure.error.code, BackendErrorCode::Cancelled);
        assert_eq!(
            late.cancels.load(Ordering::Acquire),
            1,
            "late ASR resource needs its own cleanup"
        );
        assert!(
            late.pcm.lock().unwrap().is_empty(),
            "cancelled speech must not be replayed to a new ASR"
        );
        assert!(engine.sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn sub_100ms_nonzero_pcm_is_rejected_before_asr_finalization() {
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let starts = Arc::new(AtomicUsize::new(0));
        let transcriber = Arc::new(FixtureTranscriber {
            session: Arc::new(FixtureTranscriptionSession {
                pcm,
                cancels: Arc::new(AtomicUsize::new(0)),
                finish_entered: None,
                finish_release: None,
            }),
            starts: Arc::clone(&starts),
        });
        let prepared = transcriber
            .prepare(SessionId::new(), raw_dictation_context())
            .await
            .unwrap();
        let buffered = BufferedTranscriptionSession::new(
            prepared,
            Arc::new(DiscardTextStream),
            Arc::new(LimitRecordingProgress::default()),
        );
        buffered.consume_pcm_chunk(&[1, 0].repeat(1_599));
        let error = buffered.finish().await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::InvalidArgument);
        assert_eq!(starts.load(Ordering::Acquire), 0);
    }

    // The fixture has no network or hardware. Run the production pacing loop
    // against Tokio's virtual clock while still replaying every PCM byte.
    #[tokio::test(start_paused = true)]
    async fn stable_capture_spills_only_when_archive_matches_processed_pcm() {
        let wall_start = std::time::Instant::now();
        let replay_start = tokio::time::Instant::now();
        struct WaveformArchive {
            processed: bool,
            len: usize,
            reads: AtomicUsize,
        }
        impl RecordingArchive for WaveformArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.len as u64;
                Box::pin(async move { Ok(len) })
            }
            fn read_pcm_range(
                &self,
                _: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.reads.fetch_add(1, Ordering::AcqRel);
                let value = if self.processed { 2 } else { 1 };
                Box::pin(async move { Ok(vec![value; len]) })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        struct WaveformRecorder(Arc<WaveformArchive>);
        struct WaveformRecording(Arc<WaveformArchive>);
        impl ActiveRecording for WaveformRecording {
            fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
                Some(self.0.clone())
            }
            fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        impl AudioRecorder for WaveformRecorder {
            fn start(
                &self,
                _: SessionId,
                _: Arc<DictationContext>,
                consumer: Arc<dyn AudioConsumer>,
                _: Arc<dyn RecordingProgressSink>,
            ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
                let archive = self.0.clone();
                Box::pin(async move {
                    // Live ASR always receives enhanced PCM, even with raw-only debug retention.
                    consumer.consume_pcm_chunk(&vec![2; archive.len]);
                    Ok(Box::new(WaveformRecording(archive)) as Box<dyn ActiveRecording>)
                })
            }
        }
        for voice_capture in [false, true] {
            for processed in [false, true] {
                let archive = Arc::new(WaveformArchive {
                    processed,
                    len: STABLE_SPILL_THRESHOLD_BYTES + 3_200,
                    reads: AtomicUsize::new(0),
                });
                let delivered = Arc::new(Mutex::new(Vec::new()));
                let engine = PipelineDictationEngine::new(
                    Arc::new(WaveformRecorder(archive.clone())),
                    Arc::new(FixtureTranscriber {
                        session: Arc::new(FixtureTranscriptionSession {
                            pcm: delivered.clone(),
                            cancels: Arc::new(AtomicUsize::new(0)),
                            finish_entered: None,
                            finish_release: None,
                        }),
                        starts: Arc::new(AtomicUsize::new(0)),
                    }),
                    noop_polisher(),
                );
                let mut context = (*raw_dictation_context()).clone();
                context.recording.transcribe_after_stop = true;
                context.recording.archive_processed = processed;
                context.recording.archive_raw = !processed;
                let context = Arc::new(context);
                let id = SessionId::new();
                if voice_capture {
                    let capture = engine
                        .start_voice_capture(
                            id,
                            context,
                            Arc::new(DiscardTextStream),
                            Arc::new(NoopRecordingProgress),
                            crate::CancellationToken::new(),
                        )
                        .await
                        .unwrap();
                    capture.recording.stop().await.unwrap();
                    capture.transcription.finish().await.unwrap();
                } else {
                    let progress = Arc::new(RecordingProgress::default());
                    engine.start(id, context, progress.clone()).await.unwrap();
                    engine.finish(id, progress).await.unwrap();
                }
                let pcm = delivered.lock().unwrap();
                assert_eq!(pcm.len(), archive.len);
                assert!(pcm.iter().all(|&sample| sample == 2), "ASR input changed to raw archive: voice={voice_capture}, processed={processed}");
                assert_eq!(archive.reads.load(Ordering::Acquire) > 0, processed);
            }
        }
        let elapsed = replay_start.elapsed();
        // 8 MiB of 16 kHz, signed 16-bit mono at twice real time takes
        // about 131 s, excluding the last packet of each recovery segment.
        assert!(elapsed >= std::time::Duration::from_secs(130), "missing replay pacing: {elapsed:?}");
        println!("stable archive replay: virtual={elapsed:?}, wall={:?}", wall_start.elapsed());
    }

    #[tokio::test]
    async fn stable_mode_spills_to_archive_when_threshold_exceeded_and_replays_ranged_chunks() {
        struct RangedArchive {
            pcm: Vec<u8>,
            read_pcm_calls: AtomicUsize,
            range_calls: Mutex<Vec<(u64, usize)>>,
        }
        impl RecordingArchive for RangedArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.pcm.len() as u64;
                Box::pin(async move { Ok(len) })
            }
            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.read_pcm_calls.fetch_add(1, Ordering::AcqRel);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "stable spill replay must use read_pcm_range",
                    ))
                })
            }
            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                let start = offset as usize;
                let end = start.saturating_add(len).min(self.pcm.len());
                let slice = self.pcm[start..end].to_vec();
                Box::pin(async move { Ok(slice) })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        let delivered = Arc::new(Mutex::new(Vec::new()));
        let starts = Arc::new(AtomicUsize::new(0));
        let transcriber = Arc::new(FixtureTranscriber {
            session: Arc::new(FixtureTranscriptionSession {
                pcm: Arc::clone(&delivered),
                cancels: Arc::new(AtomicUsize::new(0)),
                finish_entered: None,
                finish_release: None,
            }),
            starts: Arc::clone(&starts),
        });
        let prepared = transcriber
            .prepare(SessionId::new(), raw_dictation_context())
            .await
            .unwrap();
        let full_pcm = (0..3_216u32)
            .map(|i| ((i % 251) as u8) | 1)
            .collect::<Vec<_>>();
        let archive = Arc::new(RangedArchive {
            pcm: full_pcm.clone(),
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: Mutex::new(Vec::new()),
        });
        let buffered = BufferedTranscriptionSession::new_with_thresholds(
            prepared,
            Arc::new(DiscardTextStream),
            Arc::new(LimitRecordingProgress::default()),
            128 * 1024 * 1024,
            16,
        );
        buffered.enable_archive_spill(archive.clone());
        buffered.consume_pcm_chunk(&full_pcm[..3_200]);
        assert!(matches!(
            &*buffered.inner.state.lock().unwrap(),
            BufferedTranscriptionState::SpilledToArchive { .. }
        ));
        buffered.consume_pcm_chunk(&full_pcm[3_200..]);
        assert_eq!(buffered.finish().await.unwrap().text, "raw text");
        assert_eq!(starts.load(Ordering::Acquire), 1);
        assert_eq!(archive.read_pcm_calls.load(Ordering::Acquire), 0);
        assert!(!archive.range_calls.lock().unwrap().is_empty());
        assert_eq!(*delivered.lock().unwrap(), full_pcm);
    }

    #[tokio::test]
    async fn long_recording_recovery_reads_ranged_archive_chunks_without_loading_whole_pcm() {
        struct LongRangedArchive {
            total_bytes: u64,
            read_pcm_calls: AtomicUsize,
            range_calls: Mutex<Vec<(u64, usize)>>,
        }
        impl RecordingArchive for LongRangedArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.total_bytes;
                Box::pin(async move { Ok(len) })
            }
            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.read_pcm_calls.fetch_add(1, Ordering::AcqRel);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "long recovery must use read_pcm_range",
                    ))
                })
            }
            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                let fill =
                    ((offset / crate::long_recording::RECOVERY_CHUNK_BYTES as u64) as u8) + 1;
                let actual = (self.total_bytes - offset).min(len as u64) as usize;
                Box::pin(async move { Ok(vec![fill; actual]) })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        struct LongRecorder(Arc<LongRangedArchive>);
        struct LongRecording(Arc<LongRangedArchive>);
        impl ActiveRecording for LongRecording {
            fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
                Some(self.0.clone())
            }
            fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        impl AudioRecorder for LongRecorder {
            fn start(
                &self,
                _: SessionId,
                _: Arc<DictationContext>,
                consumer: Arc<dyn AudioConsumer>,
                _: Arc<dyn RecordingProgressSink>,
            ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
                let total = self.0.total_bytes as usize;
                consumer.consume_pcm_chunk(&vec![1; total]);
                let archive = self.0.clone();
                Box::pin(
                    async move { Ok(Box::new(LongRecording(archive)) as Box<dyn ActiveRecording>) },
                )
            }
        }

        let total_bytes = (crate::long_recording::THRESHOLD_MS / 1_000) * 32_000 + 3_200;
        let archive = Arc::new(LongRangedArchive {
            total_bytes,
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: Mutex::new(Vec::new()),
        });
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let starts = Arc::new(AtomicUsize::new(0));
        let outputs = VecDeque::from([
            Err(BackendError::new(BackendErrorCode::Provider, "temporary").retryable(true)),
            Ok(TranscriptOutput {
                text: "seg1".into(),
                duration_ms: 60_000,
            }),
            Ok(TranscriptOutput {
                text: "seg2".into(),
                duration_ms: 60_000,
            }),
            Ok(TranscriptOutput {
                text: "seg3".into(),
                duration_ms: 60_000,
            }),
            Ok(TranscriptOutput {
                text: "seg4".into(),
                duration_ms: 60_000,
            }),
            Ok(TranscriptOutput {
                text: "seg5".into(),
                duration_ms: 60_000,
            }),
            Ok(TranscriptOutput {
                text: "seg6".into(),
                duration_ms: 100,
            }),
        ]);
        let engine = PipelineDictationEngine::new(
            Arc::new(LongRecorder(Arc::clone(&archive))),
            Arc::new(RetryTranscriber {
                outputs: Arc::new(Mutex::new(outputs)),
                starts: Arc::clone(&starts),
                pcm,
            }),
            noop_polisher(),
        );
        let progress = Arc::new(RecordingProgress::default());
        let session_id = SessionId::new();
        let mut context = (*raw_dictation_context()).clone();
        context.asr.provider_type = "whisper".into();
        context.recording.transcribe_after_stop = true;
        engine
            .start(session_id, Arc::new(context), progress.clone())
            .await
            .unwrap();
        let result = engine.finish(session_id, progress).await.unwrap();
        assert_eq!(result.raw_text, "seg1\nseg2\nseg3\nseg4\nseg5\nseg6");
        assert_eq!(
            result.duration_ms,
            crate::long_recording::duration_ms(total_bytes)
        );
        assert_eq!(archive.read_pcm_calls.load(Ordering::Acquire), 0);
        let ranges = archive.range_calls.lock().unwrap().clone();
        let spill_count = ranges
            .len()
            .checked_sub(6)
            .expect("expected 6 recovery reads");
        assert!(spill_count > 0);
        assert!(ranges[..spill_count].iter().all(|(_, len)| *len <= 65_536));
        assert_eq!(
            ranges[..spill_count]
                .iter()
                .map(|(_, len)| *len as u64)
                .sum::<u64>(),
            total_bytes
        );
        let recovery = &ranges[spill_count..];
        assert_eq!(
            recovery[0],
            (0, crate::long_recording::RECOVERY_CHUNK_BYTES)
        );
        // 300s + 3,200 bytes (100ms) rebalances the last two segments to 30.05s each.
        assert_eq!(
            recovery[4],
            (
                4 * crate::long_recording::RECOVERY_CHUNK_BYTES as u64,
                961_600
            )
        );
        assert_eq!(
            recovery[5],
            (
                4 * crate::long_recording::RECOVERY_CHUNK_BYTES as u64 + 961_600,
                961_600
            )
        );
    }

    #[tokio::test]
    async fn local_standby_transcribes_long_archive_in_60_second_ranged_segments() {
        struct StandbyRangedArchive {
            total_bytes: u64,
            read_pcm_calls: AtomicUsize,
            range_calls: Mutex<Vec<(u64, usize)>>,
        }
        impl RecordingArchive for StandbyRangedArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.total_bytes;
                Box::pin(async move { Ok(len) })
            }
            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.read_pcm_calls.fetch_add(1, Ordering::AcqRel);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "local standby must use read_pcm_range",
                    ))
                })
            }
            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                let actual = (self.total_bytes - offset).min(len as u64) as usize;
                Box::pin(async move { Ok(vec![1u8; actual]) })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        let total_bytes = (crate::long_recording::THRESHOLD_MS / 1_000) * 32_000 + 3_200;
        let archive = Arc::new(StandbyRangedArchive {
            total_bytes,
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: Mutex::new(Vec::new()),
        });
        let outputs = Mutex::new(std::collections::HashMap::from([(
            "whisper-local".to_string(),
            VecDeque::from([
                Ok(TranscriptOutput {
                    text: "part1".into(),
                    duration_ms: 60_000,
                }),
                Ok(TranscriptOutput {
                    text: "part2".into(),
                    duration_ms: 60_000,
                }),
                Ok(TranscriptOutput {
                    text: String::new(),
                    duration_ms: 60_000,
                }),
                Ok(TranscriptOutput {
                    text: "part4".into(),
                    duration_ms: 60_000,
                }),
                Ok(TranscriptOutput {
                    text: "part5".into(),
                    duration_ms: 60_000,
                }),
                Ok(TranscriptOutput {
                    text: "part6".into(),
                    duration_ms: 100,
                }),
            ]),
        )]));
        let engine = Arc::new(RoutedTranscriber {
            outputs,
            started: Arc::new(Mutex::new(Vec::new())),
            delays: std::collections::HashMap::new(),
        });
        let mut context = (*raw_dictation_context()).clone();
        let mut fallback = context.asr.clone();
        fallback.provider_type = "whisper-local".into();
        context.asr_fallback = Some(fallback);
        let context = Arc::new(context);
        let session = Arc::new(PipelineSession::new(Arc::clone(&context)));
        let standby =
            LocalStandby::new(engine, context, session, SessionId::new(), archive.clone());
        let (output, _, _) = standby.result().await.expect("standby must succeed");
        assert_eq!(output.text, "part1\npart2\npart4\npart5\npart6");
        assert_eq!(
            output.duration_ms,
            crate::long_recording::duration_ms(total_bytes)
        );
        assert_eq!(archive.read_pcm_calls.load(Ordering::Acquire), 0);
        let ranges = archive.range_calls.lock().unwrap().clone();
        assert_eq!(ranges.len(), 6);
        assert_eq!(ranges[0], (0, crate::long_recording::RECOVERY_CHUNK_BYTES));
        // 300s + 3,200 bytes (100ms) rebalances the last two segments to 30.05s each.
        assert_eq!(
            ranges[4],
            (
                4 * crate::long_recording::RECOVERY_CHUNK_BYTES as u64,
                961_600
            )
        );
        assert_eq!(
            ranges[5],
            (
                4 * crate::long_recording::RECOVERY_CHUNK_BYTES as u64 + 961_600,
                961_600
            )
        );
    }

    #[tokio::test]
    async fn retry_transcription_from_archive_handles_extreme_u64_errors_and_cancellation_lazily() {
        struct ScriptedHugeArchive {
            total_bytes: u64,
            fail_at_call: usize,
            range_calls: Mutex<Vec<(u64, usize)>>,
        }
        impl RecordingArchive for ScriptedHugeArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.total_bytes;
                Box::pin(async move { Ok(len) })
            }
            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "retry must use read_pcm_range",
                    ))
                })
            }
            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                let mut calls = self.range_calls.lock().unwrap();
                let call_index = calls.len();
                calls.push((offset, len));
                let fail_at = self.fail_at_call;
                Box::pin(async move {
                    if call_index == fail_at {
                        Err(BackendError::new(BackendErrorCode::Persistence, "boom-range"))
                    } else {
                        Ok(vec![1u8; len])
                    }
                })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        struct LabeledSession {
            label: crate::auxiliary::AsrCallLabel,
            cancel_session: Option<Arc<PipelineSession>>,
        }
        impl AudioConsumer for LabeledSession {
            fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
        }
        impl TranscriptionSession for LabeledSession {
            fn asr_call_label(&self) -> Option<crate::auxiliary::AsrCallLabel> {
                Some(self.label.clone())
            }
            fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
                if let Some(session) = &self.cancel_session {
                    session.cancelled.store(true, Ordering::Release);
                }
                Box::pin(async {
                    Ok(TranscriptOutput {
                        text: "seg1".into(),
                        duration_ms: 60_000,
                    })
                })
            }
            fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }
        struct LabeledPrepared {
            label: crate::auxiliary::AsrCallLabel,
            cancel_after_first: Option<Arc<PipelineSession>>,
        }
        impl PreparedTranscription for LabeledPrepared {
            fn start(
                &self,
                _partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
                let label = self.label.clone();
                let cancel_session = self.cancel_after_first.clone();
                Box::pin(async move {
                    Ok(Arc::new(LabeledSession {
                        label,
                        cancel_session,
                    }) as Arc<dyn TranscriptionSession>)
                })
            }
        }

        let chunk = crate::long_recording::RECOVERY_CHUNK_BYTES;
        let progress: Arc<dyn EngineProgressSink> = Arc::new(RecordingProgress::default());

        for provider in ["volcengine", "whisper"] {
            let expected_label =
                crate::auxiliary::AsrCallLabel::new(provider, Some("v1".into()));

            // Empty archive returns incomplete error without issuing range reads.
            let empty_archive = Arc::new(ScriptedHugeArchive {
                total_bytes: 0,
                fail_at_call: usize::MAX,
                range_calls: Mutex::new(Vec::new()),
            });
            let session = Arc::new(PipelineSession::new(raw_dictation_context()));
            let (err, label) = retry_transcription_from_archive(
                Arc::new(LabeledPrepared {
                    label: expected_label.clone(),
                    cancel_after_first: None,
                }),
                session,
                SessionId::new(),
                Arc::clone(&progress),
                empty_archive.clone(),
                0,
                provider,
                ReplayPlan::Retry,
                false,
            )
            .await
            .unwrap_err()
            .into_parts();
            assert_eq!(err.code, BackendErrorCode::Persistence);
            assert_eq!(err.message, "longRecordingArchiveIncomplete");
            assert!(label.is_none());
            assert!(empty_archive.range_calls.lock().unwrap().is_empty());

            // Pre-cancelled huge archive returns Cancelled without issuing range reads.
            let cancelled_archive = Arc::new(ScriptedHugeArchive {
                total_bytes: u64::MAX,
                fail_at_call: 0,
                range_calls: Mutex::new(Vec::new()),
            });
            let session = Arc::new(PipelineSession::new(raw_dictation_context()));
            session.cancelled.store(true, Ordering::Release);
            let (err, label) = retry_transcription_from_archive(
                Arc::new(LabeledPrepared {
                    label: expected_label.clone(),
                    cancel_after_first: None,
                }),
                session,
                SessionId::new(),
                Arc::clone(&progress),
                cancelled_archive.clone(),
                u64::MAX,
                provider,
                ReplayPlan::Retry,
                false,
            )
            .await
            .unwrap_err()
            .into_parts();
            assert_eq!(err.code, BackendErrorCode::Cancelled);
            assert!(label.is_none());
            assert!(cancelled_archive.range_calls.lock().unwrap().is_empty());

            // Read error on first segment stops immediately after one ranged read.
            let first_fail = Arc::new(ScriptedHugeArchive {
                total_bytes: u64::MAX,
                fail_at_call: 0,
                range_calls: Mutex::new(Vec::new()),
            });
            let session = Arc::new(PipelineSession::new(raw_dictation_context()));
            let (err, label) = retry_transcription_from_archive(
                Arc::new(LabeledPrepared {
                    label: expected_label.clone(),
                    cancel_after_first: None,
                }),
                session,
                SessionId::new(),
                Arc::clone(&progress),
                first_fail.clone(),
                u64::MAX,
                provider,
                ReplayPlan::Retry,
                false,
            )
            .await
            .unwrap_err()
            .into_parts();
            assert_eq!(err.code, BackendErrorCode::Persistence);
            assert_eq!(err.message, "boom-range");
            assert!(label.is_none());
            assert_eq!(*first_fail.range_calls.lock().unwrap(), vec![(0, chunk)]);

            // Read error on second segment preserves the label from the first segment.
            let second_fail = Arc::new(ScriptedHugeArchive {
                total_bytes: u64::MAX,
                fail_at_call: 1,
                range_calls: Mutex::new(Vec::new()),
            });
            let session = Arc::new(PipelineSession::new(raw_dictation_context()));
            let (err, label) = retry_transcription_from_archive(
                Arc::new(LabeledPrepared {
                    label: expected_label.clone(),
                    cancel_after_first: None,
                }),
                session,
                SessionId::new(),
                Arc::clone(&progress),
                second_fail.clone(),
                u64::MAX,
                provider,
                ReplayPlan::Retry,
                false,
            )
            .await
            .unwrap_err()
            .into_parts();
            assert_eq!(err.code, BackendErrorCode::Persistence);
            assert_eq!(err.message, "boom-range");
            assert_eq!(label, Some(expected_label.clone()));
            assert_eq!(
                *second_fail.range_calls.lock().unwrap(),
                vec![(0, chunk), (chunk as u64, chunk)]
            );

            // Cancellation triggered during segment 1 stops before segment 2 and preserves segment 1's label.
            let cancel_second = Arc::new(ScriptedHugeArchive {
                total_bytes: u64::MAX,
                fail_at_call: usize::MAX,
                range_calls: Mutex::new(Vec::new()),
            });
            let session = Arc::new(PipelineSession::new(raw_dictation_context()));
            let (err, label) = retry_transcription_from_archive(
                Arc::new(LabeledPrepared {
                    label: expected_label.clone(),
                    cancel_after_first: Some(Arc::clone(&session)),
                }),
                session,
                SessionId::new(),
                Arc::clone(&progress),
                cancel_second.clone(),
                u64::MAX,
                provider,
                ReplayPlan::Retry,
                false,
            )
            .await
            .unwrap_err()
            .into_parts();
            assert_eq!(err.code, BackendErrorCode::Cancelled);
            assert_eq!(label, Some(expected_label));
            assert_eq!(*cancel_second.range_calls.lock().unwrap(), vec![(0, chunk)]);
        }
    }

    #[tokio::test]
    async fn local_standby_handles_extreme_u64_archive_without_eager_allocation() {
        struct FailingHugeStandbyArchive {
            range_calls: Mutex<Vec<(u64, usize)>>,
        }
        impl RecordingArchive for FailingHugeStandbyArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                Box::pin(async { Ok(u64::MAX) })
            }
            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "local standby must use read_pcm_range",
                    ))
                })
            }
            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                Box::pin(async {
                    Err(BackendError::new(BackendErrorCode::Persistence, "boom-range"))
                })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        let chunk = crate::long_recording::RECOVERY_CHUNK_BYTES;
        for provider in ["volcengine", "whisper-local"] {
            let archive = Arc::new(FailingHugeStandbyArchive {
                range_calls: Mutex::new(Vec::new()),
            });
            let engine = Arc::new(RoutedTranscriber {
                outputs: Mutex::new(std::collections::HashMap::new()),
                started: Arc::new(Mutex::new(Vec::new())),
                delays: std::collections::HashMap::new(),
            });
            let mut context = (*raw_dictation_context()).clone();
            let mut fallback = context.asr.clone();
            fallback.provider_type = provider.into();
            context.asr_fallback = Some(fallback);
            let context = Arc::new(context);
            let session = Arc::new(PipelineSession::new(Arc::clone(&context)));
            let standby =
                LocalStandby::new(engine, context, session, SessionId::new(), archive.clone());
            assert!(standby.result().await.is_none());
            assert_eq!(*archive.range_calls.lock().unwrap(), vec![(0, chunk)]);

            let cancelled_archive = Arc::new(FailingHugeStandbyArchive {
                range_calls: Mutex::new(Vec::new()),
            });
            let engine = Arc::new(RoutedTranscriber {
                outputs: Mutex::new(std::collections::HashMap::new()),
                started: Arc::new(Mutex::new(Vec::new())),
                delays: std::collections::HashMap::new(),
            });
            let mut context = (*raw_dictation_context()).clone();
            let mut fallback = context.asr.clone();
            fallback.provider_type = provider.into();
            context.asr_fallback = Some(fallback);
            let context = Arc::new(context);
            let session = Arc::new(PipelineSession::new(Arc::clone(&context)));
            session.cancelled.store(true, Ordering::Release);
            let standby = LocalStandby::new(
                engine,
                context,
                session,
                SessionId::new(),
                cancelled_archive.clone(),
            );
            assert!(standby.result().await.is_none());
            assert!(cancelled_archive.range_calls.lock().unwrap().is_empty());
        }
    }

    mod auxiliary_capture;
}
