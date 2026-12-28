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
    Cold(StagedRecorder),
    Smart(SmartMicStagedRecorder),
    #[allow(dead_code)]
    Warm(WarmStagedRecorder),
}

impl NativeStagedCapture {
    fn start_smart(
        preferred: Option<String>,
        config: openless_core::SmartMicConfig,
        max_bytes: usize,
        processing: openless_core::AudioProcessingConfig,
        prefix: Vec<u8>,
    ) -> Result<(Self, Option<openless_core::SmartMicStatus>), RecorderError> {
        match SmartMicStagedRecorder::start(preferred.clone(), config, max_bytes, processing)? {
            SmartMicStagedStartOutcome::Started(smart) => {
                Ok((Self::Smart(smart.with_warm_prefix(prefix)), None))
            }
            SmartMicStagedStartOutcome::FallbackToStandard { total_count } => {
                let cold = Recorder::start_staged_with_processing(
                    preferred.clone(),
                    max_bytes,
                    processing,
                )?;
                if !prefix.is_empty() {
                    cold.prepend_warm_audio(prefix);
                }
                let status =
                    openless_core::SmartMicStatus::standard_fallback(preferred, total_count);
                Ok((Self::Cold(cold), Some(status)))
            }
        }
    }

    fn is_cold(&self) -> bool {
        matches!(self, Self::Cold(_) | Self::Smart(_))
    }
}

fn release_cold_capture_and_resume(warm_hub: &WarmCaptureHub) {
    warm_hub.end_cold_capture();
    warm_hub.resume_after_cold_capture();
}

struct ColdCaptureReservation {
    warm_hub: Arc<WarmCaptureHub>,
    resume_warm_hub: bool,
    active: bool,
}

impl ColdCaptureReservation {
    fn new(warm_hub: Arc<WarmCaptureHub>, resume_warm_hub: bool) -> Self {
        Self {
            warm_hub,
            resume_warm_hub,
            active: true,
        }
    }

    fn release(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.warm_hub.end_cold_capture();
        if self.resume_warm_hub {
            self.warm_hub.resume_after_cold_capture();
        }
    }
}

impl Drop for ColdCaptureReservation {
    fn drop(&mut self) {
        self.release();
    }
}

enum LiveCapture {
    Cold(Recorder),
    Smart(SmartMicRecorder),
    Warm(WarmActiveCapture),
}

impl LiveCapture {
    fn archive_status(&self) -> Option<crate::recorder::WavArchiveStatus> {
        match self {
            Self::Cold(capture) => capture.archive_status(),
            Self::Smart(capture) => capture.archive_status(),
            Self::Warm(capture) => capture.archive_status(),
        }
    }

    fn stop(self) {
        match self {
            Self::Cold(capture) => capture.stop(),
            Self::Smart(capture) => capture.stop(),
            Self::Warm(capture) => capture.stop(),
        }
    }

    fn discard(self) {
        match self {
            Self::Smart(capture) => capture.cancel(),
            other => other.stop(),
        }
    }
}

struct NativeCommittedCapture {
    capture: LiveCapture,
    runtime_errors: std::sync::mpsc::Receiver<RecorderError>,
    archive_active: bool,
    reconfigure_voice_activation: bool,
}

impl NativeStagedCapture {
    fn commit(
        self,
        consumer: Arc<dyn NativeAudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        status_handler: SmartMicStatusHandler,
        archives: crate::recorder::ArchiveTargets,
        processing: openless_core::AudioProcessingConfig,
    ) -> Result<NativeCommittedCapture, RecorderError> {
        match self {
            Self::Cold(staged) => {
                let (recorder, runtime_errors, archive_active) =
                    staged.commit(consumer, level_handler, archives)?;
                Ok(NativeCommittedCapture {
                    capture: LiveCapture::Cold(recorder),
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation: false,
                })
            }
            Self::Smart(staged) => {
                let (recorder, runtime_errors, archive_active) =
                    staged.commit(consumer, level_handler, status_handler, archives)?;
                Ok(NativeCommittedCapture {
                    capture: LiveCapture::Smart(recorder),
                    reconfigure_voice_activation: false,
                    runtime_errors,
                    archive_active,
                })
            }
            Self::Warm(staged) => {
                let fallback_device = staged.fallback_device_name();
                let fallback_hub = staged.capture_hub();
                let fallback_consumer = Arc::clone(&consumer);
                let fallback_level_handler = Arc::clone(&level_handler);
                let fallback_archives = archives.clone();
                match staged.commit(consumer, level_handler, archives) {
                    Ok((capture, runtime_errors, archive_active)) => Ok(NativeCommittedCapture {
                        capture: LiveCapture::Warm(capture),
                        reconfigure_voice_activation: false,
                        runtime_errors,
                        archive_active,
                    }),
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
                        Ok(NativeCommittedCapture {
                            capture: LiveCapture::Cold(recorder),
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
            Self::Cold(staged) => staged.discard(),
            Self::Smart(staged) => staged.discard(),
            Self::Warm(staged) => staged.discard(),
        }
    }
}

struct NativePendingAudioCapture {
    app: AppHandleSlot,
    backend: BackendSlot,
    warm_hub: Arc<WarmCaptureHub>,
    staged: Option<NativeStagedCapture>,
    cold_capture_reservation: Option<ColdCaptureReservation>,
    pending_smart_fallback: Option<openless_core::SmartMicStatus>,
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
        staged: Some(NativeStagedCapture::Warm(staged)),
        cold_capture_reservation: None,
        pending_smart_fallback: None,
    })
}

struct NativeActiveRecording {
    reference_lease: Option<crate::dictation_references::RecordingLease>,
    capture: Option<LiveCapture>,
    reservation: Option<ColdCaptureReservation>,
    backend: BackendSlot,
    reconfigure_voice_activation: bool,
    archive: Option<Arc<NativeRecordingArchive>>,
    _mute: Option<crate::audio_mute::AudioMuteGuard>,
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
            cold_capture_reservation,
            pending_smart_fallback,
        } = *self;
        let Some(staged) = staged else {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "provisional desktop recorder was already consumed",
                ))
            });
        };
        let cold_capture = staged.is_cold();
        let has_cold_capture_reservation = cold_capture_reservation.is_some();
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
            let warm_hub_for_join = Arc::clone(&warm_hub);
            let backend_for_recording = Arc::clone(&backend);
            let joined = runtime::spawn_blocking(move || {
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
                let mut cold_capture_reservation = cold_capture_reservation;
                let mut pending_smart_fallback = pending_smart_fallback;
                let promoted_from_warm = matches!(staged, NativeStagedCapture::Warm(_));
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
                let status_progress = Arc::clone(&progress);
                let status_handler: SmartMicStatusHandler = Arc::new(move |status| {
                    let _ =
                        status_progress.publish(openless_core::RecordingEvent::SmartMic(status));
                });
                let mute = recording_plan
                    .mute_during_recording
                    .then(crate::audio_mute::AudioMuteGuard::activate)
                    .and_then(|result| {
                        result
                            .map_err(|error| {
                                log::warn!(
                                    "[audio-mute] failed to mute output; capture continues: {error}"
                                )
                            })
                            .ok()
                    });
                let committed = {
                    let commit = || {
                        // A voice wake supplies a staged single-mic claim even
                        // when Smart Microphone is enabled. Promote only after
                        // Core accepts the wake and freezes the recording plan.
                        let (staged, consumer) = match staged {
                            NativeStagedCapture::Warm(warm)
                                if recording_plan.smart_microphone.enabled =>
                            {
                                let preferred = warm.fallback_device_name();
                                let handoff =
                                    warm.into_smart_handoff().map_err(map_recorder_error)?;
                                cold_capture_reservation =
                                    Some(ColdCaptureReservation::new(Arc::clone(&warm_hub), true));
                                let consumer = match handoff.finish {
                                    Some(finish) => {
                                        AudioConsumerFanout::new(vec![consumer, finish])
                                            as Arc<dyn NativeAudioConsumer>
                                    }
                                    None => consumer,
                                };
                                let (staged, fallback) = NativeStagedCapture::start_smart(
                                    preferred,
                                    recording_plan.smart_microphone.clone(),
                                    STAGED_CAPTURE_MAX_BYTES,
                                    recording_plan.audio_processing,
                                    handoff.prefix,
                                )
                                .map_err(map_recorder_error)?;
                                pending_smart_fallback = fallback;
                                (staged, consumer)
                            }
                            other => (other, consumer),
                        };
                        staged
                            .commit(
                                consumer,
                                level_handler,
                                Arc::clone(&status_handler),
                                archives.clone(),
                                recording_plan.audio_processing,
                            )
                            .map_err(map_recorder_error)
                    };

                    {
                        if let Some(app) = monitor_app {
                            let state = desktop_host::microphone(&app);
                            let _operation = state.operation.lock();
                            if let Some(preview) = state.recorder.lock().take() {
                                preview.stop();
                            }
                            warm_hub.end_preview();
                            commit()
                        } else {
                            commit()
                        }
                    }
                };
                let committed = match committed {
                    Ok(committed) => committed,
                    Err(error) => {
                        drop(mute);
                        if let Some(reservation) = cold_capture_reservation.as_mut() {
                            reservation.release();
                        }
                        return Err(error);
                    }
                };
                let NativeCommittedCapture {
                    capture,
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation,
                } = committed;
                // A warm arm can become a cold capture at commit. Transfer the
                // reservation to the live recording so Drop also releases it.
                if !matches!(capture, LiveCapture::Warm(_)) {
                    let reservation = cold_capture_reservation
                        .get_or_insert_with(|| ColdCaptureReservation::new(warm_hub, true));
                    reservation.resume_warm_hub = true;
                }
                if let Some(fallback_status) = pending_smart_fallback {
                    status_handler(fallback_status);
                }
                let archive_status = capture.archive_status();
                *archive_status_slot.lock() = archive_status.clone();
                if recording_plan.archive_required && !archive_active {
                    capture.discard();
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
                    reservation: cold_capture_reservation,
                    backend: Arc::clone(&backend_for_recording),
                    reconfigure_voice_activation: reconfigure_voice_activation
                        || (promoted_from_warm && recording_plan.smart_microphone.enabled),
                    archive: archive_path.zip(archive_lease).map(|(path, lease)| {
                        Arc::new(NativeRecordingArchive::new(
                            path,
                            archive_active,
                            archive_status,
                            lease,
                        ))
                    }),
                    _mute: mute,
                }) as Box<dyn ActiveRecording>;
                Ok((recording, runtime_errors))
            });
            let (recording, runtime_errors) = match joined.await {
                Ok(Ok(result)) => result,
                Ok(Err(error)) => return Err(error),
                Err(error) => {
                    if cold_capture && !has_cold_capture_reservation {
                        release_cold_capture_and_resume(&warm_hub_for_join);
                    }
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
            cold_capture_reservation,
            ..
        } = *self;
        Box::pin(async move {
            let Some(staged) = staged else {
                if let Some(reservation) = cold_capture_reservation {
                    drop(reservation);
                }
                return Ok(());
            };
            let result = match runtime::spawn_blocking(move || {
                let result = staged.discard().map_err(map_recorder_error);
                if let Some(mut reservation) = cold_capture_reservation {
                    reservation.release();
                }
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

impl Drop for NativeActiveRecording {
    fn drop(&mut self) {
        if let Some(capture) = self.capture.take() {
            capture.discard();
        }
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
            use crate::issue1266_debug::{Event, Facts, Kind, Operation, Outcome, Probe};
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
            let capture = self.capture.take().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "desktop recorder was already stopped",
                )
            })?;
            let reservation = self.reservation.take();
            let archive = self.archive.clone();
            let backend = Arc::clone(&self.backend);
            let reconfigure_voice_activation = self.reconfigure_voice_activation;
            let stop_result = runtime::spawn_blocking(move || {
                operation.mark(Event::Entered);
                capture.stop();
                if let Some(archive) = archive {
                    archive.invalidate_if_empty();
                }
                drop(reservation);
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

fn prepare_recording_options<M>(
    archive_path: Result<Option<PathBuf>, impl std::fmt::Display>,
    mute_enabled: bool,
    activate_mute: impl FnOnce() -> Result<M, String>,
) -> (Option<PathBuf>, Option<M>) {
    let archive_path = archive_path
        .map_err(|error| log::warn!("[recordings] archive unavailable; capture continues: {error}"))
        .ok()
        .flatten();
    let mute = mute_enabled.then(activate_mute).and_then(|result| {
        result
            .map_err(|error| {
                log::warn!("[audio-mute] failed to mute output; capture continues: {error}")
            })
            .ok()
    });
    (archive_path, mute)
}

impl NativeAudioRecorder {
    fn arm_capture_after_preview(
        &self,
        request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        self.warm_hub.end_preview();
        if request.smart_microphone.enabled {
            self.warm_hub
                .begin_cold_capture_and_suspend()
                .map_err(map_recorder_error)?;
            let max_buffer_bytes = (request.pre_roll_ms as usize)
                .saturating_mul(32)
                .clamp(64_000, 128_000);
            let reservation = ColdCaptureReservation::new(self.warm_hub.clone(), true);
            let (staged, pending_smart_fallback) = NativeStagedCapture::start_smart(
                request.microphone_device_name,
                request.smart_microphone,
                max_buffer_bytes,
                request.audio_processing,
                Vec::new(),
            )
            .map_err(map_recorder_error)?;
            if let NativeStagedCapture::Smart(smart) = &staged {
                log::info!(
                    "[audio-startup] press={} capture={} mode=smart_mic arm_done_us={}",
                    request.press_id,
                    smart.capture_id(),
                    request.pressed_at.elapsed().as_micros()
                );
            }
            return Ok(Box::new(NativePendingAudioCapture {
                app: self.app.clone(),
                backend: self.backend.clone(),
                warm_hub: self.warm_hub.clone(),
                staged: Some(staged),
                cold_capture_reservation: Some(reservation),
                pending_smart_fallback,
            }));
        }
        #[cfg(windows)]
        if request.low_latency {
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
                    staged: Some(NativeStagedCapture::Warm(staged)),
                    cold_capture_reservation: None,
                    pending_smart_fallback: None,
                }));
            }
            log::warn!("[recorder] warm capture unavailable; falling back to press-time staging");
        }
        if !request.low_latency {
            self.warm_hub
                .begin_cold_capture_and_suspend()
                .map_err(map_recorder_error)?;
        } else {
            self.warm_hub
                .begin_cold_capture()
                .map_err(map_recorder_error)?;
        }
        let max_buffer_bytes = (request.pre_roll_ms as usize)
            .saturating_mul(32)
            .clamp(64_000, 128_000);
        let staged = match Recorder::start_staged_with_processing(
            request.microphone_device_name,
            max_buffer_bytes,
            request.audio_processing,
        ) {
            Ok(staged) => staged,
            Err(error) => {
                release_cold_capture_and_resume(&self.warm_hub);
                return Err(map_recorder_error(error));
            }
        };
        log::info!(
            "[audio-startup] press={} capture={} mode=cold arm_done_us={}",
            request.press_id,
            staged.capture_id(),
            request.pressed_at.elapsed().as_micros()
        );
        Ok(Box::new(NativePendingAudioCapture {
            app: Arc::clone(&self.app),
            backend: Arc::clone(&self.backend),
            warm_hub: Arc::clone(&self.warm_hub),
            staged: Some(NativeStagedCapture::Cold(staged)),
            cold_capture_reservation: Some(ColdCaptureReservation::new(
                Arc::clone(&self.warm_hub),
                !request.low_latency,
            )),
            pending_smart_fallback: None,
        }))
    }
}

impl AudioRecorder for NativeAudioRecorder {
    fn arm_capture(
        &self,
        request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        if let Some(app) = self.app.lock().clone() {
            let state = desktop_host::microphone(&app);
            let _operation = state.operation.lock();
            let preview = state.recorder.lock().take();
            if let Some(preview) = preview {
                preview.stop();
            }
            return self.arm_capture_after_preview(request);
        }
        self.arm_capture_after_preview(request)
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn CoreAudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let app = Arc::clone(&self.app);
        let backend = Arc::clone(&self.backend);
        let warm_hub = Arc::clone(&self.warm_hub);
        Box::pin(async move {
            warm_hub.begin_cold_capture().map_err(map_recorder_error)?;

            {
                if let Some(app) = app.lock().clone() {
                    let state = desktop_host::microphone(&app);
                    let _operation = state.operation.lock();
                    let preview = state.recorder.lock().take();
                    if let Some(preview) = preview {
                        preview.stop();
                    }
                }
                warm_hub.end_preview();
            }
            warm_hub.suspend_for_cold_capture();
            let resume_warm_hub = Arc::clone(&warm_hub);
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
            let microphone = context.recording.microphone_device_name.clone();
            let recording_plan = context.recording.clone();
            let prune_recordings_before_capture = recording_plan.archive_enabled
                && (!recording_plan.archive_required
                    || context.output_target == openless_core::DictationOutputTarget::Undecided);
            let fault_progress = Arc::clone(&progress);
            let worker_resume_warm_hub = Arc::clone(&resume_warm_hub);
            let backend_for_recording = Arc::clone(&backend);
            let joined = runtime::spawn_blocking(move || {
                let (archive_path, mute) = prepare_recording_options(
                    archive_path,
                    recording_plan.mute_during_recording,
                    crate::audio_mute::AudioMuteGuard::activate,
                );
                let archive_lease = archive_path
                    .as_deref()
                    .map(crate::persistence::acquire_recording_archive_lease);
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
                let reference_lease = backend_for_recording
                    .lock()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                    .filter(|_| {
                        context.output_target == openless_core::DictationOutputTarget::ForegroundApp
                    })
                    .and_then(|backend| crate::dictation_references::start(session_id, &backend));
                let start = || -> Result<_, RecorderError> {
                    let mut fallback = None;
                    if recording_plan.smart_microphone.enabled {
                        let status_progress = Arc::clone(&progress);
                        let status_handler: SmartMicStatusHandler = Arc::new(move |status| {
                            let _ = status_progress
                                .publish(openless_core::RecordingEvent::SmartMic(status));
                        });
                        match SmartMicStagedRecorder::start(
                            microphone.clone(),
                            recording_plan.smart_microphone.clone(),
                            STAGED_CAPTURE_MAX_BYTES,
                            recording_plan.audio_processing,
                        )? {
                            SmartMicStagedStartOutcome::Started(staged) => {
                                let (recorder, errors, active) = staged.commit(
                                    consumer,
                                    level_handler,
                                    status_handler,
                                    archives,
                                )?;
                                return Ok((LiveCapture::Smart(recorder), errors, active));
                            }
                            SmartMicStagedStartOutcome::FallbackToStandard { total_count } => {
                                fallback = Some(openless_core::SmartMicStatus::standard_fallback(
                                    microphone.clone(),
                                    total_count,
                                ));
                            }
                        }
                    }
                    let (recorder, errors, active) = Recorder::start_with_archive_targets(
                        microphone,
                        consumer,
                        level_handler,
                        archives,
                        recording_plan.audio_processing,
                        None,
                    )?;
                    if let Some(status) = fallback {
                        let _ = progress.publish(openless_core::RecordingEvent::SmartMic(status));
                    }
                    Ok((LiveCapture::Cold(recorder), errors, active))
                };
                let (capture, runtime_errors, archive_active) = start().map_err(|error| {
                    if let Some(path) = &archive_path {
                        let _ = std::fs::remove_file(path);
                    }
                    release_cold_capture_and_resume(&worker_resume_warm_hub);
                    map_recorder_error(error)
                })?;
                if recording_plan.archive_required && !archive_active {
                    capture.discard();
                    if let Some(path) = &archive_path {
                        let _ = std::fs::remove_file(path);
                    }
                    worker_resume_warm_hub.end_cold_capture();
                    worker_resume_warm_hub.resume_after_cold_capture();
                    return Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "速记录音文件无法创建，已阻止开始录音以避免丢失内容",
                    ));
                }
                let archive_status = capture.archive_status();
                *archive_status_slot.lock() = archive_status.clone();
                if prune_recordings_before_capture {
                    if let Err(error) = crate::persistence::prune_recordings(
                        recording_plan.retention_days,
                        recording_plan.max_entries,
                    ) {
                        log::warn!("[recordings] prune after capture failed: {error:#}");
                    }
                }
                let recording = Box::new(NativeActiveRecording {
                    reference_lease,
                    capture: Some(capture),
                    reservation: Some(ColdCaptureReservation::new(worker_resume_warm_hub, true)),
                    backend: Arc::clone(&backend_for_recording),
                    reconfigure_voice_activation: true,
                    archive: archive_path.zip(archive_lease).map(|(path, lease)| {
                        Arc::new(NativeRecordingArchive::new(
                            path,
                            archive_active,
                            archive_status,
                            lease,
                        ))
                    }),
                    _mute: mute,
                }) as Box<dyn ActiveRecording>;
                Ok((recording, runtime_errors))
            })
            .await;
            let inner = match joined {
                Ok(inner) => inner,
                Err(error) => {
                    resume_warm_hub.end_cold_capture();
                    resume_warm_hub.resume_after_cold_capture();
                    return Err(BackendError::new(
                        BackendErrorCode::Internal,
                        format!("join desktop recorder start task: {error}"),
                    ));
                }
            }?;
            let (recording, runtime_errors) = inner;
            monitor_recording_fault(runtime_errors, fault_progress, backend, session_id);
            Ok(recording)
        })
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
    log::error!("[recorder] capture failed: {error}");
    let code = match error {
        RecorderError::PermissionDenied => BackendErrorCode::PermissionDenied,
        RecorderError::NoInputDevice | RecorderError::EngineFailed(_) => BackendErrorCode::Platform,
    };
    BackendError::new(code, error.user_message())
}
