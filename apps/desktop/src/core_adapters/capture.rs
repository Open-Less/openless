use super::*;

fn publish_archive_recording_fault(
    backend: &BackendSlot,
    session_id: SessionId,
    progress: &Arc<dyn RecordingProgressSink>,
    message: String,
) {
    let error = BackendError::new(BackendErrorCode::Persistence, message);
    let _ = progress.publish(openless_core::RecordingEvent::Fatal(error.clone()));
    let backend = backend.lock().clone();
    runtime::spawn(async move {
        if let Some(backend) = backend.and_then(|weak| weak.upgrade()) {
            if let Err(error) = backend.report_recording_fault(session_id, error).await {
                if error.code != BackendErrorCode::InvalidState {
                    log::warn!("[recordings] archive fault cleanup failed: {error}");
                }
            }
        }
    });
}

pub(super) struct NativeAudioRecorder {
    pub(super) app: AppHandleSlot,
    pub(super) backend: BackendSlot,
    pub(super) warm_hub: Arc<WarmCaptureHub>,
}

struct AudioConsumerBridge {
    inner: Arc<dyn CoreAudioConsumer>,
}

impl NativeAudioConsumer for AudioConsumerBridge {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.inner.consume_pcm_chunk(pcm);
    }
}

enum NativeStagedCapture {
    Deferred,
    Cold(StagedRecorder),
    Smart(SmartMicStagedRecorder),
    Fallback(StagedRecorder, openless_core::SmartMicStatus),
    #[allow(dead_code)]
    Warm(WarmStagedRecorder),
}

fn release_cold_capture_and_resume(warm_hub: &WarmCaptureHub) {
    warm_hub.end_cold_capture();
    warm_hub.resume_after_cold_capture();
}

struct ColdCaptureReservation {
    warm_hub: Arc<WarmCaptureHub>,
    resume_warm_hub: bool,
}

impl ColdCaptureReservation {
    fn new(warm_hub: Arc<WarmCaptureHub>, resume_warm_hub: bool) -> Self {
        Self {
            warm_hub,
            resume_warm_hub,
        }
    }
}

impl Drop for ColdCaptureReservation {
    fn drop(&mut self) {
        self.warm_hub.end_cold_capture();
        if self.resume_warm_hub {
            self.warm_hub.resume_after_cold_capture();
        }
    }
}

enum NativeCommittedCapture {
    Cold {
        recorder: RunningCapture,
        runtime_errors: std::sync::mpsc::Receiver<RecorderError>,
        archive_active: bool,
        reconfigure_voice_activation: bool,
    },
    Warm {
        capture: WarmActiveCapture,
        runtime_errors: std::sync::mpsc::Receiver<RecorderError>,
        archive_active: bool,
    },
}

impl NativeStagedCapture {
    fn start_smart(
        preferred: Option<String>,
        config: openless_core::SmartMicConfig,
        max_bytes: usize,
        processing: openless_core::AudioProcessingConfig,
        prefix: Vec<u8>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, RecorderError> {
        match SmartMicStagedRecorder::start(
            preferred.clone(),
            config,
            max_bytes,
            processing,
            &cancelled,
        )? {
            SmartMicStagedStartOutcome::Started(smart) => {
                Ok(Self::Smart(smart.with_warm_prefix(prefix)))
            }
            SmartMicStagedStartOutcome::FallbackToStandard { total_count } => {
                let cold = Recorder::start_staged_with_processing(
                    preferred.clone(),
                    max_bytes,
                    processing,
                    cancelled,
                )?;
                if !prefix.is_empty() {
                    cold.prepend_warm_audio(prefix);
                }
                let status =
                    openless_core::SmartMicStatus::standard_fallback(preferred, total_count);
                Ok(Self::Fallback(cold, status))
            }
        }
    }

    fn commit(
        self,
        consumer: Arc<dyn NativeAudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        status_handler: SmartMicStatusHandler,
        archives: crate::recorder::ArchiveTargets,
        plan: &openless_core::RecordingPlan,
        cancelled: impl Fn() -> bool,
    ) -> Result<NativeCommittedCapture, RecorderError> {
        let processing = plan.audio_processing;
        match self {
            Self::Deferred => {
                let (recorder, runtime_errors, archive_active) =
                    Recorder::start_with_archive_targets(
                        plan.microphone_device_name.clone(),
                        consumer,
                        level_handler,
                        archives,
                        processing,
                        None,
                        cancelled,
                    )?;
                Ok(NativeCommittedCapture::Cold {
                    recorder: RunningCapture::Cold(recorder),
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation: true,
                })
            }
            Self::Smart(staged) => {
                let (recorder, runtime_errors, archive_active) =
                    staged.commit(consumer, level_handler, status_handler, archives)?;
                Ok(NativeCommittedCapture::Cold {
                    recorder: RunningCapture::Smart(recorder),
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation: false,
                })
            }
            Self::Fallback(staged, status) => {
                let (recorder, runtime_errors, archive_active) =
                    staged.commit(consumer, level_handler, archives)?;
                status_handler(status);
                Ok(NativeCommittedCapture::Cold {
                    recorder: RunningCapture::Cold(recorder),
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation: false,
                })
            }
            Self::Cold(staged) => {
                let (recorder, runtime_errors, archive_active) =
                    staged.commit(consumer, level_handler, archives)?;
                Ok(NativeCommittedCapture::Cold {
                    recorder: RunningCapture::Cold(recorder),
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation: false,
                })
            }
            Self::Warm(staged) => {
                let fallback_device = staged.fallback_device_name();
                let fallback_hub = staged.capture_hub();
                let fallback_consumer = Arc::clone(&consumer);
                let fallback_level_handler = Arc::clone(&level_handler);
                let fallback_archives = archives.clone();
                match staged.commit(consumer, level_handler, archives) {
                    Ok((capture, runtime_errors, archive_active)) => {
                        Ok(NativeCommittedCapture::Warm {
                            capture,
                            runtime_errors,
                            archive_active,
                        })
                    }
                    Err(error)
                        if matches!(
                            &error,
                            RecorderError::EngineFailed(message)
                                if message == "warm provisional capture was not armed"
                        ) =>
                    {
                        let finish_consumer = fallback_hub.activation_consumer_for_capture();
                        fallback_hub.begin_cold_capture_and_suspend()?;
                        let cold = match Recorder::start_staged_with_processing(
                            fallback_device,
                            STAGED_CAPTURE_MAX_BYTES,
                            processing,
                            cancelled,
                        ) {
                            Ok(cold) => cold,
                            Err(error) => {
                                release_cold_capture_and_resume(&fallback_hub);
                                return Err(error);
                            }
                        };
                        let (recorder, runtime_errors, archive_active) = match cold.commit(
                            finish_consumer
                                .map(|finish| {
                                    AudioConsumerFanout::new(vec![
                                        Arc::clone(&fallback_consumer),
                                        finish,
                                    ])
                                        as Arc<dyn NativeAudioConsumer>
                                })
                                .unwrap_or(fallback_consumer),
                            fallback_level_handler,
                            fallback_archives,
                        ) {
                            Ok(committed) => committed,
                            Err(error) => {
                                release_cold_capture_and_resume(&fallback_hub);
                                return Err(error);
                            }
                        };
                        Ok(NativeCommittedCapture::Cold {
                            recorder: RunningCapture::Cold(recorder),
                            runtime_errors,
                            archive_active,
                            reconfigure_voice_activation: true,
                        })
                    }
                    Err(error) => Err(error),
                }
            }
        }
    }

    fn discard(self) -> Result<(), RecorderError> {
        match self {
            Self::Deferred => Ok(()),
            Self::Cold(staged) | Self::Fallback(staged, _) => staged.discard(),
            Self::Smart(staged) => staged.discard(),
            Self::Warm(staged) => staged.discard(),
        }
    }
}

struct NativePendingAudioCapture {
    app: AppHandleSlot,
    backend: BackendSlot,
    warm_hub: Arc<WarmCaptureHub>,
    staged: NativeStagedCapture,
    armed: Option<openless_desktop_audio::CaptureLease>,
    cold_capture_reservation: Option<ColdCaptureReservation>,
}

#[cfg(windows)]
pub(super) fn handoff(
    app: AppHandleSlot,
    backend: BackendSlot,
    warm_hub: Arc<WarmCaptureHub>,
    staged: WarmStagedRecorder,
) -> Box<dyn PendingAudioCapture> {
    Box::new(NativePendingAudioCapture {
        app,
        backend,
        warm_hub,
        staged: NativeStagedCapture::Warm(staged),
        armed: None,
        cold_capture_reservation: None,
    })
}

enum RunningCapture {
    Cold(Recorder),
    Smart(SmartMicRecorder),
    Warm(WarmActiveCapture),
}

impl RunningCapture {
    fn archive_status(&self) -> Option<crate::recorder::WavArchiveStatus> {
        match self {
            Self::Cold(recorder) => recorder.archive_status(),
            Self::Smart(recorder) => recorder.archive_status(),
            Self::Warm(capture) => capture.archive_status(),
        }
    }
}

// The order is intentional on normal stop, failed startup, and task cancellation.
// Release the input first, restore the speakers, and only then resume standby.
struct NativeCaptureLease {
    input: RunningCapture,
    _feedback: openless_desktop_audio::CaptureLease,
    _reservation: Option<ColdCaptureReservation>,
}

struct NativeActiveRecording {
    reference_lease: Option<crate::dictation_references::RecordingLease>,
    capture: Option<NativeCaptureLease>,
    backend: BackendSlot,
    reconfigure_voice_activation: bool,
    archive: Option<Arc<NativeRecordingArchive>>,
}

impl Drop for NativeActiveRecording {
    fn drop(&mut self) {
        // An abandoned blocking startup can deliver its handle after the
        // consumer has gone away. Never join a driver on the async executor.
        if let Some(capture) = self.capture.take() {
            let _ = std::thread::Builder::new()
                .name("openless-capture-cleanup".into())
                .spawn(move || drop(capture));
        }
    }
}

impl PendingAudioCapture for NativePendingAudioCapture {
    fn commit(
        self: Box<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn CoreAudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let NativePendingAudioCapture {
            app,
            backend,
            warm_hub,
            staged,
            armed,
            cold_capture_reservation,
        } = *self;
        Box::pin(async move {
            let permanent_archive = matches!(
                context.output_target,
                openless_core::DictationOutputTarget::QuickNote
                    | openless_core::DictationOutputTarget::Undecided
            );
            let archive_path = context
                .recording
                .archive_enabled
                .then(|| {
                    if permanent_archive {
                        crate::persistence::quick_note_recording_path_for_session(
                            &session_id.to_string(),
                        )
                    } else {
                        crate::persistence::recording_path_for_session(&session_id.to_string())
                    }
                })
                .transpose();
            let recording_plan = context.recording.clone();
            let fault_progress = Arc::clone(&progress);

            let monitor_app = app.lock().clone();
            let backend_for_recording = Arc::clone(&backend);
            let joined = runtime::spawn_blocking(move || {
                let mut cold_capture_reservation = cold_capture_reservation;
                let mut staged = staged;
                let mut armed = armed;
                if armed.is_some()
                    && (!recording_plan
                        .feedback
                        .allows_early_capture(recording_plan.low_latency)
                        || matches!(
                            staged,
                            NativeStagedCapture::Smart(_) | NativeStagedCapture::Fallback(..)
                        ) != recording_plan.smart_microphone.enabled)
                {
                    // Preferences can change during modifier arbitration. Never
                    // promote a cold preview through a newly requested cue.
                    staged.discard().map_err(map_recorder_error)?;
                    drop(armed.take());
                    drop(cold_capture_reservation.take());
                    staged = NativeStagedCapture::Deferred;
                }
                let feedback = match armed {
                    Some(lease) => lease,
                    None => openless_desktop_audio::CaptureLease::begin_after_preview(
                        recording_plan.feedback,
                        || progress.startup_cancelled(),
                        || {
                            if let Some(app) = monitor_app {
                                let state = desktop_host::microphone(&app);
                                let _operation = state.operation.lock();
                                if let Some(preview) = state.recorder.lock().take() {
                                    preview.stop();
                                }
                                warm_hub.end_preview();
                            }
                        },
                    )
                    .map_err(BackendError::capture_start)?,
                };
                if let NativeStagedCapture::Warm(ref claim) = staged {
                    if recording_plan.feedback.cue != openless_core::StartCue::Off {
                        claim.discard_feedback_prefix();
                    }
                }
                if matches!(staged, NativeStagedCapture::Deferred) {
                    #[cfg(windows)]
                    if recording_plan.low_latency && !recording_plan.smart_microphone.enabled {
                        if let Ok(claim) = warm_hub.arm_after_feedback(
                            recording_plan.microphone_device_name.clone(),
                            recording_plan.audio_processing,
                        ) {
                            staged = NativeStagedCapture::Warm(claim);
                        }
                    }
                    if matches!(staged, NativeStagedCapture::Deferred) {
                        warm_hub
                            .begin_cold_capture_and_suspend()
                            .map_err(map_recorder_error)?;
                        cold_capture_reservation =
                            Some(ColdCaptureReservation::new(warm_hub.clone(), true));
                    }
                }

                let reference_lease = backend_for_recording
                    .lock()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                    .filter(|_| {
                        matches!(
                            context.output_target,
                            openless_core::DictationOutputTarget::ForegroundApp
                                | openless_core::DictationOutputTarget::Undecided
                        )
                    })
                    .and_then(|backend| crate::dictation_references::start(session_id, &backend));
                let archive_path = archive_path
                    .map_err(|error| {
                        log::warn!("[recordings] archive unavailable; capture continues: {error}")
                    })
                    .ok()
                    .flatten();

                let archive_lease = archive_path
                    .as_deref()
                    .map(crate::persistence::acquire_recording_archive_lease);
                let archives = crate::recorder::ArchiveTargets {
                    processed: archive_path.clone(),
                    raw: (recording_plan.archive_raw && archive_path.is_some())
                        .then(|| {
                            archive_path
                                .as_ref()
                                .map(|path| path.with_extension("raw.wav"))
                        })
                        .flatten(),
                    write_processed: recording_plan.archive_processed,
                };
                let archive_status_slot: Arc<Mutex<Option<crate::recorder::WavArchiveStatus>>> =
                    Arc::new(Mutex::new(None));
                let status_for_levels = Arc::clone(&archive_status_slot);
                let fault_reported = AtomicBool::new(false);
                let archive_fault_backend = Arc::clone(&backend_for_recording);
                let started_at = Instant::now();
                let level_progress = Arc::clone(&progress);
                let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
                    let archive_error = status_for_levels
                        .lock()
                        .as_ref()
                        .and_then(|status| status.error());
                    if let Some(error) = archive_error {
                        if !fault_reported.swap(true, Ordering::AcqRel) {
                            publish_archive_recording_fault(
                                &archive_fault_backend,
                                session_id,
                                &level_progress,
                                error,
                            );
                        }
                    }
                    let _ = level_progress
                        .publish_level(started_at.elapsed().as_millis() as u64, level);
                });
                let consumer: Arc<dyn NativeAudioConsumer> =
                    Arc::new(AudioConsumerBridge { inner: consumer });
                if progress.startup_cancelled() {
                    staged.discard().map_err(map_recorder_error)?;
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "Recording cancelled before opening the input",
                    ));
                }
                let status_progress = Arc::clone(&progress);
                let status_handler: SmartMicStatusHandler = Arc::new(move |status| {
                    let _ =
                        status_progress.publish(openless_core::RecordingEvent::SmartMic(status));
                });
                let smart_started_at_commit = recording_plan.smart_microphone.enabled
                    && matches!(
                        staged,
                        NativeStagedCapture::Deferred | NativeStagedCapture::Warm(_)
                    );
                let (staged, consumer) = match staged {
                    NativeStagedCapture::Warm(warm) if recording_plan.smart_microphone.enabled => {
                        let preferred = warm.fallback_device_name();
                        let handoff = warm.into_smart_handoff().map_err(map_recorder_error)?;
                        cold_capture_reservation =
                            Some(ColdCaptureReservation::new(Arc::clone(&warm_hub), true));
                        let consumer = match handoff.finish {
                            Some(finish) => AudioConsumerFanout::new(vec![consumer, finish])
                                as Arc<dyn NativeAudioConsumer>,
                            None => consumer,
                        };
                        let staged = NativeStagedCapture::start_smart(
                            preferred,
                            recording_plan.smart_microphone.clone(),
                            STAGED_CAPTURE_MAX_BYTES,
                            recording_plan.audio_processing,
                            handoff.prefix,
                            || progress.startup_cancelled(),
                        )
                        .map_err(map_recorder_error)?;
                        (staged, consumer)
                    }
                    NativeStagedCapture::Deferred if recording_plan.smart_microphone.enabled => {
                        let staged = NativeStagedCapture::start_smart(
                            recording_plan.microphone_device_name.clone(),
                            recording_plan.smart_microphone.clone(),
                            STAGED_CAPTURE_MAX_BYTES,
                            recording_plan.audio_processing,
                            Vec::new(),
                            || progress.startup_cancelled(),
                        )
                        .map_err(map_recorder_error)?;
                        (staged, consumer)
                    }
                    other => (other, consumer),
                };
                if progress.startup_cancelled() {
                    staged.discard().map_err(map_recorder_error)?;
                    return Err(map_recorder_error(RecorderError::Cancelled));
                }
                let committed = staged
                    .commit(
                        consumer,
                        level_handler,
                        status_handler,
                        archives,
                        &recording_plan,
                        || progress.startup_cancelled(),
                    )
                    .map_err(map_recorder_error)?;
                let (input, runtime_errors, archive_active, reconfigure_voice_activation) =
                    match committed {
                        NativeCommittedCapture::Cold {
                            recorder,
                            runtime_errors,
                            archive_active,
                            reconfigure_voice_activation,
                        } => {
                            // Fallback from a warm claim can reserve a cold capture during commit.
                            cold_capture_reservation
                                .get_or_insert_with(|| {
                                    ColdCaptureReservation::new(warm_hub.clone(), true)
                                })
                                .resume_warm_hub = true;
                            (
                                recorder,
                                runtime_errors,
                                archive_active,
                                reconfigure_voice_activation,
                            )
                        }
                        NativeCommittedCapture::Warm {
                            capture,
                            runtime_errors,
                            archive_active,
                        } => (
                            RunningCapture::Warm(capture),
                            runtime_errors,
                            archive_active,
                            false,
                        ),
                    };
                let capture = NativeCaptureLease {
                    input,
                    _feedback: feedback,
                    _reservation: cold_capture_reservation,
                };
                let archive_status = capture.input.archive_status();
                *archive_status_slot.lock() = archive_status.clone();
                if recording_plan.archive_required && !archive_active {
                    drop(capture);
                    if let Some(path) = &archive_path {
                        let _ = std::fs::remove_file(path);
                    }
                    return Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "速记录音文件无法创建，已阻止开始录音以避免丢失内容",
                    ));
                }
                if recording_plan.archive_enabled {
                    let retention_days = recording_plan.retention_days;
                    let max_entries = recording_plan.max_entries;
                    runtime::spawn_blocking(move || {
                        if let Err(error) =
                            crate::persistence::prune_recordings(retention_days, max_entries)
                        {
                            log::warn!(
                                "[recordings] prune after promoted capture failed: {error:#}"
                            );
                        }
                    });
                }
                let recording = Box::new(NativeActiveRecording {
                    reference_lease,
                    capture: Some(capture),
                    backend: Arc::clone(&backend_for_recording),
                    reconfigure_voice_activation: reconfigure_voice_activation
                        || smart_started_at_commit,
                    archive: archive_path.zip(archive_lease).map(|(path, lease)| {
                        Arc::new(NativeRecordingArchive::new(
                            path,
                            archive_active,
                            archive_status,
                            lease,
                        ))
                    }),
                }) as Box<dyn ActiveRecording>;
                Ok((recording, runtime_errors))
            });
            let (recording, runtime_errors) = match joined.await {
                Ok(Ok(result)) => result,
                Ok(Err(error)) => {
                    // Consent can change between the preflight and the system
                    // opening a device. Windows desktop permissions can also
                    // remain unknown until this exact operation.
                    if error.code == BackendErrorCode::PermissionDenied
                        && !fault_progress.startup_cancelled()
                    {
                        if let Some(host) = app.lock().as_ref() {
                            let _ = host.commands.send(openless_ui::HostMessage::Action(
                                openless_core::HostAction::OpenSystemSettings("microphone".into()),
                            ));
                        }
                    }
                    return Err(error);
                }
                Err(error) => {
                    return Err(BackendError::new(
                        BackendErrorCode::Internal,
                        format!("join promoted desktop recorder task: {error}"),
                    ));
                }
            };
            monitor_recording_fault(runtime_errors, fault_progress, backend, session_id);
            Ok(recording)
        })
    }

    fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        let NativePendingAudioCapture {
            staged,
            armed,
            cold_capture_reservation,
            ..
        } = *self;
        Box::pin(async move {
            let result = match runtime::spawn_blocking(move || {
                let result = staged.discard().map_err(map_recorder_error);
                drop(armed);
                drop(cold_capture_reservation);
                result
            })
            .await
            {
                Ok(result) => result,
                Err(error) => Err(BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join provisional desktop recorder discard task: {error}"),
                )),
            };
            result
        })
    }
}

struct NativeRecordingArchive {
    path: Arc<Mutex<PathBuf>>,
    available: Arc<AtomicBool>,
    status: Option<crate::recorder::WavArchiveStatus>,
    lease: Arc<Mutex<Option<crate::persistence::RecordingArchiveLease>>>,
}

impl NativeRecordingArchive {
    fn new(
        path: PathBuf,
        available: bool,
        status: Option<crate::recorder::WavArchiveStatus>,
        lease: crate::persistence::RecordingArchiveLease,
    ) -> Self {
        Self {
            path: Arc::new(Mutex::new(path)),
            available: Arc::new(AtomicBool::new(available)),
            status,
            lease: Arc::new(Mutex::new(Some(lease))),
        }
    }

    fn invalidate_if_empty(&self) {
        if !self.available.load(Ordering::Acquire) {
            return;
        }
        let empty = self
            .status
            .as_ref()
            .is_some_and(|status| status.written_bytes() == 0);
        if empty {
            let path = self.path.lock().clone();
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("raw.wav"));
            self.available.store(false, Ordering::Release);
            *self.lease.lock() = None;
        }
    }

    fn checked_archive_path(&self) -> Result<PathBuf, BackendError> {
        if let Some(error) = self.write_error() {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                format!("recording archive write failed: {error}"),
            ));
        }
        if !self.available.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "longRecordingArchiveIncomplete",
            ));
        }
        Ok(self.path.lock().clone())
    }
}

impl RecordingArchive for NativeRecordingArchive {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let checked = self.checked_archive_path();
        Box::pin(async move {
            let path = checked?;
            let lease = crate::persistence::acquire_recording_archive_lease(&path);
            runtime::spawn_blocking(move || {
                let _lease = lease;
                let mut file = std::fs::File::open(&path).map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("read dictation archive header: {error}"),
                    )
                })?;
                openless_core::audio::canonical_archive_pcm_len(&mut file)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("join dictation archive header task: {error}"),
                )
            })?
        })
    }

    fn write_error(&self) -> Option<String> {
        self.status.as_ref().and_then(|status| status.error())
    }

    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let checked = self.checked_archive_path();
        Box::pin(async move {
            let path = checked?;
            let lease = crate::persistence::acquire_recording_archive_lease(&path);
            runtime::spawn_blocking(move || {
                let _lease = lease;
                let mut file = std::fs::File::open(&path).map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("read recording PCM range: {error}"),
                    )
                })?;
                openless_core::audio::read_canonical_archive_pcm_range(&mut file, offset, len)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("join recording PCM range task: {error}"),
                )
            })?
        })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let checked = self.checked_archive_path();
        Box::pin(async move {
            let path = checked?;
            let lease = crate::persistence::acquire_recording_archive_lease(&path);
            let wav = tokio::fs::read(&path).await.map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("read dictation recording archive: {error}"),
                )
            })?;
            drop(lease);
            openless_core::audio::decode_dictation_wav(&wav).map(ToOwned::to_owned)
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = self.path.lock().clone();
        let available = Arc::clone(&self.available);
        let lease = Arc::clone(&self.lease);
        Box::pin(async move {
            if !available.load(Ordering::Acquire) {
                *lease.lock() = None;
                return Ok(());
            }
            match tokio::fs::remove_file(&path).await {
                Ok(()) => {
                    available.store(false, Ordering::Release);
                    *lease.lock() = None;
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    available.store(false, Ordering::Release);
                    *lease.lock() = None;
                    Ok(())
                }
                Err(error) => {
                    log::warn!(
                        "[core-adapter] 清理成功口述的归档录音失败 {}: {error}",
                        path.display()
                    );
                    Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("discard dictation recording archive: {error}"),
                    ))
                }
            }
        })
    }

    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = Arc::clone(&self.path);
        let lease = Arc::clone(&self.lease);
        Box::pin(async move {
            let current = path.lock().clone();
            let Some(file_name) = current.file_name().map(|name| name.to_owned()) else {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "quick-note archive has no file name",
                ));
            };
            let target = crate::persistence::quick_note_recordings_root()
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Persistence, error.to_string())
                })?
                .join(file_name);
            if current == target {
                return Ok(());
            }
            let target_lease = crate::persistence::acquire_recording_archive_lease(&target);
            tokio::fs::rename(&current, &target)
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("promote quick-note recording archive: {error}"),
                    )
                })?;
            *path.lock() = target;
            *lease.lock() = Some(target_lease);
            Ok(())
        })
    }

    fn demote_to_ordinary_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = Arc::clone(&self.path);
        let lease = Arc::clone(&self.lease);
        Box::pin(async move {
            let current = path.lock().clone();
            let Some(file_name) = current.file_name().map(|name| name.to_owned()) else {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "recording archive has no file name",
                ));
            };
            let target = crate::persistence::recordings_root()
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Persistence, error.to_string())
                })?
                .join(file_name);
            if current == target {
                return Ok(());
            }
            let target_lease = crate::persistence::acquire_recording_archive_lease(&target);
            tokio::fs::rename(&current, &target)
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("move recording archive to ordinary storage: {error}"),
                    )
                })?;
            *path.lock() = target;
            *lease.lock() = Some(target_lease);
            Ok(())
        })
    }
}

impl ActiveRecording for NativeActiveRecording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive
            .as_ref()
            .map(|archive| archive.clone() as Arc<dyn RecordingArchive>)
    }

    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let references = self.reference_lease.take().and_then(|lease| lease.stop());
            use crate::hang_diagnostics::{Event, Facts, Kind, Operation, Outcome, Probe};
            let operation = Operation::new(Probe::P5);
            let _scope = operation.scope();
            operation.record(
                Event::Requested,
                Outcome::Observed,
                Facts {
                    kind: Kind::ActiveRecording,
                    ..Facts::default()
                },
            );
            let capture = self
                .capture
                .take()
                .expect("active recording owns the capture");
            let archive = self.archive.clone();
            let backend = Arc::clone(&self.backend);
            let reconfigure_voice_activation = self.reconfigure_voice_activation;
            let stop_result = runtime::spawn_blocking(move || {
                operation.mark(Event::Entered);
                let NativeCaptureLease {
                    input,
                    _feedback,
                    _reservation,
                } = capture;
                match input {
                    RunningCapture::Smart(recorder) => recorder.stop(),
                    other => drop(other),
                }
                drop(_feedback);
                drop(_reservation);
                if let Some(archive) = archive {
                    archive.invalidate_if_empty();
                }
                if let Some(references) = references {
                    references.finish();
                }
                operation.record(Event::Returned, Outcome::Returned, Facts::default());
                Ok(())
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join desktop recorder stop task: {error}"),
                )
            })?;
            operation.mark(Event::AckReceived);
            if reconfigure_voice_activation {
                let backend = {
                    let slot = backend.lock();
                    slot.as_ref().and_then(std::sync::Weak::upgrade)
                };
                if let Some(backend) = backend {
                    runtime::spawn(async move {
                        if let Err(error) = backend.configure_voice_activation().await {
                            log::warn!(
                                "[voice-activation] reconfigure after warm fallback release failed: {error}"
                            );
                        }
                    });
                }
            }
            stop_result
        })
    }
}

impl NativeAudioRecorder {
    fn arm_capture_after_preview(
        &self,
        request: CaptureStartRequest,
        permit: openless_desktop_audio::CaptureLease,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        self.warm_hub.end_preview();
        let max_buffer_bytes = (request.pre_roll_ms as usize)
            .saturating_mul(32)
            .clamp(64_000, 128_000);
        #[cfg(windows)]
        if !request.smart_microphone.enabled {
            if let Ok(staged) = self.warm_hub.arm(
                request.press_id,
                request.microphone_device_name.clone(),
                request.audio_processing,
            ) {
                log::info!(
                    "[audio-startup] press={} mode=warm_hub arm_done_us={}",
                    request.press_id,
                    request.pressed_at.elapsed().as_micros()
                );
                return Ok(Box::new(NativePendingAudioCapture {
                    app: Arc::clone(&self.app),
                    backend: Arc::clone(&self.backend),
                    warm_hub: Arc::clone(&self.warm_hub),
                    staged: NativeStagedCapture::Warm(staged),
                    armed: Some(permit),
                    cold_capture_reservation: None,
                }));
            }
            log::warn!("[recorder] warm capture unavailable; falling back to press-time staging");
        }
        // A warm stream that cannot serve this request must first surrender
        // the device. Never open a cold fallback over an active warm claim.
        self.warm_hub
            .begin_cold_capture_and_suspend()
            .map_err(map_recorder_error)?;
        let reservation = ColdCaptureReservation::new(self.warm_hub.clone(), true);
        let staged = if request.smart_microphone.enabled {
            NativeStagedCapture::start_smart(
                request.microphone_device_name,
                request.smart_microphone,
                max_buffer_bytes,
                request.audio_processing,
                Vec::new(),
                || false,
            )
        } else {
            Recorder::start_staged_with_processing(
                request.microphone_device_name,
                max_buffer_bytes,
                request.audio_processing,
                || false,
            )
            .map(NativeStagedCapture::Cold)
        }
        .map_err(map_recorder_error)?;
        let (mode, capture_id) = match &staged {
            NativeStagedCapture::Smart(smart) => ("smart_mic", smart.capture_id()),
            NativeStagedCapture::Cold(cold) | NativeStagedCapture::Fallback(cold, _) => {
                ("cold", cold.capture_id())
            }
            _ => unreachable!("only cold inputs can be staged here"),
        };
        log::info!(
            "[audio-startup] press={} capture={} mode={} arm_done_us={}",
            request.press_id,
            capture_id,
            mode,
            request.pressed_at.elapsed().as_micros()
        );
        Ok(Box::new(NativePendingAudioCapture {
            app: Arc::clone(&self.app),
            backend: Arc::clone(&self.backend),
            warm_hub: Arc::clone(&self.warm_hub),
            staged,
            armed: Some(permit),
            cold_capture_reservation: Some(reservation),
        }))
    }
}

impl AudioRecorder for NativeAudioRecorder {
    fn arm_capture(
        &self,
        request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        if !request.low_latency {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "early capture is disabled",
            ));
        }
        let permit =
            openless_desktop_audio::CaptureLease::try_arm().map_err(BackendError::capture_start)?;
        if let Some(app) = self.app.lock().clone() {
            let state = desktop_host::microphone(&app);
            let _operation = state.operation.lock();
            let preview = state.recorder.lock().take();
            if let Some(preview) = preview {
                preview.stop();
            }
            return self.arm_capture_after_preview(request, permit);
        }
        self.arm_capture_after_preview(request, permit)
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn CoreAudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        Box::new(NativePendingAudioCapture {
            app: self.app.clone(),
            backend: self.backend.clone(),
            warm_hub: self.warm_hub.clone(),
            staged: NativeStagedCapture::Deferred,
            armed: None,
            cold_capture_reservation: None,
        })
        .commit(session_id, context, consumer, progress)
    }
}

fn monitor_recording_fault(
    runtime_errors: std::sync::mpsc::Receiver<RecorderError>,
    fault_progress: Arc<dyn RecordingProgressSink>,
    backend: BackendSlot,
    session_id: SessionId,
) {
    runtime::spawn(async move {
        let runtime_error = runtime::spawn_blocking(move || runtime_errors.recv()).await;
        let Ok(Ok(runtime_error)) = runtime_error else {
            return;
        };
        let error = map_recorder_error(runtime_error);
        let _ = fault_progress.publish(openless_core::RecordingEvent::Fatal(error.clone()));
        let backend = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
        if let Some(backend) = backend {
            if let Err(report_error) = backend.report_recording_fault(session_id, error).await {
                if report_error.code != BackendErrorCode::InvalidState {
                    log::warn!("[recorder] report runtime fault failed: {report_error}");
                }
            }
        }
    });
}

pub(super) fn map_recorder_error(error: RecorderError) -> BackendError {
    if matches!(error, RecorderError::Cancelled) {
        return BackendError::capture_start(openless_desktop_audio::StartError::Cancelled);
    }
    log::error!("[recorder] capture failed: {error}");
    match error {
        RecorderError::PermissionDenied => BackendError::new(
            BackendErrorCode::PermissionDenied,
            "需要麦克风权限，请在系统设置中允许 OpenLess 使用麦克风",
        ),
        RecorderError::NoInputDevice => BackendError::new(
            BackendErrorCode::Platform,
            "未检测到麦克风，请连接麦克风后重试",
        ),
        other => BackendError::new(BackendErrorCode::Platform, format!("录音启动失败: {other}")),
    }
}
