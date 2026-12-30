use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::JoinHandle;

use futures_util::future::BoxFuture;
#[cfg(target_os = "linux")]
use openless_desktop_audio::backlog::{Backlog, Reservation, MAX_CALLBACKS};
#[cfg(target_os = "linux")]
use openless_desktop_audio::input::{
    capture_time, classify_input_error, select_input_device, start_native_input, InputError,
};

use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendError, BackendErrorCode,
    DictationContext, RecordingProgressSink, SessionId,
};

#[derive(Debug, Clone, Default)]
pub struct LinuxCpalRecorder {
    preferred_device_name: Option<String>,
    recordings_dir: Option<std::path::PathBuf>,
    backend: crate::backend::LinuxBackendSlot,
}

impl LinuxCpalRecorder {
    pub fn new(preferred_device_name: Option<String>) -> Self {
        Self {
            preferred_device_name,
            recordings_dir: None,
            ..Self::default()
        }
    }

    pub(crate) fn with_backend(mut self, backend: crate::backend::LinuxBackendSlot) -> Self {
        self.backend = backend;
        self
    }

    pub fn with_recordings_dir(
        preferred_device_name: Option<String>,
        recordings_dir: std::path::PathBuf,
    ) -> Self {
        Self {
            preferred_device_name,
            recordings_dir: Some(recordings_dir),
            ..Self::default()
        }
    }
}

#[cfg(target_os = "linux")]
struct RawAudioFrame {
    captured_at: std::time::Instant,
    samples: Vec<f32>,
    channels: usize,
    input_sample_rate: u32,
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct CaptureInput {
    frames: SyncSender<(RawAudioFrame, Reservation)>,
    backlog: Arc<Backlog>,
}

#[cfg(target_os = "linux")]
fn capture_queue() -> (
    CaptureInput,
    std::sync::mpsc::Receiver<(RawAudioFrame, Reservation)>,
) {
    let (frames, receiver) = sync_channel(MAX_CALLBACKS);
    let input = CaptureInput {
        frames,
        backlog: Arc::new(Backlog::default()),
    };
    (input, receiver)
}

#[cfg(target_os = "linux")]
impl CaptureInput {
    fn try_send(&self, frame: RawAudioFrame) -> Result<(), TrySendError<()>> {
        let permit = self
            .backlog
            .reserve(&frame.samples, frame.channels, frame.input_sample_rate)
            .ok_or(TrySendError::Full(()))?;
        self.frames
            .try_send((frame, permit))
            .map_err(|error| match error {
                TrySendError::Full(_) => TrySendError::Full(()),
                TrySendError::Disconnected(_) => TrySendError::Disconnected(()),
            })
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn capture_backlog_accepts_the_same_audio_in_small_or_large_callbacks() {
    for samples in [48, 480, 4800] {
        let (input, pending) = capture_queue();
        let frame = || RawAudioFrame {
            captured_at: std::time::Instant::now(),
            samples: vec![0.25; samples],
            channels: 1,
            input_sample_rate: 48_000,
        };
        for i in 0..(3 * 48_000 / samples) {
            assert!(
                input.try_send(frame()).is_ok(),
                "rejected callback {i} of {samples} samples"
            );
        }
        assert!(matches!(
            input.try_send(frame()),
            Err(TrySendError::Full(_))
        ));
        drop(pending.recv().unwrap());
        assert!(input.try_send(frame()).is_ok());
        drop(pending);
        assert!(matches!(
            input.try_send(frame()),
            Err(TrySendError::Disconnected(_))
        ));
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct LinuxRecordingOptions {
    preferred_device_name: Option<String>,
    recordings_dir: Option<std::path::PathBuf>,
    require_archive: bool,
    backend: crate::backend::LinuxBackendSlot,
    audio_processing: openless_core::AudioProcessingConfig,
    archive_processed: bool,
    archive_raw: bool,
    aec_reference_device_name: String,
}

#[cfg(target_os = "linux")]
mod smart_mic;

#[cfg(target_os = "linux")]
struct AudioProcessingWorker {
    join_handle: Option<JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl AudioProcessingWorker {
    #[allow(clippy::too_many_arguments)]
    fn start(
        processing: openless_core::AudioProcessingConfig,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
        writer: Option<Arc<std::sync::Mutex<LinuxWavWriter>>>,
        write_processed: bool,
        raw_writer: Option<Arc<std::sync::Mutex<LinuxWavWriter>>>,
        far_end: Option<openless_core::FarEndQueue>,
        reference_slot: Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
        receiver: std::sync::mpsc::Receiver<(RawAudioFrame, Reservation)>,
        finished: impl FnOnce() + Send + 'static,
    ) -> Result<Self, BackendError> {
        let started = std::time::Instant::now();
        let join_handle = std::thread::Builder::new()
            .name("openless-linux-audio-processor".to_string())
            .spawn(move || {
                let mut processor = openless_core::AudioProcessor::new(processing);
                if let Some(queue) = far_end {
                    processor.attach_far_end(queue);
                }
                let write_raw =
                    |frame: &RawAudioFrame,
                     sink: &Option<Arc<std::sync::Mutex<LinuxWavWriter>>>| {
                        let Some(writer) = sink.as_ref() else {
                            return;
                        };
                        let pcm = openless_core::pcm_f32_to_i16_le(&frame.samples);
                        if let Err(error) = writer
                            .lock()
                            .expect("Linux WAV writer lock poisoned")
                            .append(&pcm)
                        {
                            log::warn!("Linux raw recording write failed: {error}");
                        }
                    };
                while let Ok((frame, _permit)) = receiver.recv() {
                    if crate::session_lifecycle::capture_blocked() {
                        break;
                    }
                    if raw_writer.is_some() {
                        write_raw(&frame, &raw_writer);
                    }
                    if !write_processed {
                        write_raw(&frame, &writer);
                    }
                    let reference = reference_slot
                        .lock()
                        .expect("Linux echo reference lock poisoned")
                        .clone();
                    let reference_samples = reference.as_ref().and_then(|buffer| {
                        buffer.take_for_input_at(
                            frame.samples.len() / frame.channels.max(1),
                            frame.input_sample_rate,
                            frame.captured_at,
                        )
                    });
                    if let Some(chunk) = processor.process_with_reference(
                        &frame.samples,
                        frame.channels,
                        frame.input_sample_rate,
                        reference_samples.as_deref(),
                    ) {
                        consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
                        if write_processed {
                            if let Some(writer) = &writer {
                                if let Err(error) = writer
                                    .lock()
                                    .expect("Linux WAV writer lock poisoned")
                                    .append(&chunk.pcm_i16_le)
                                {
                                    log::warn!("Linux recording archive write failed: {error}");
                                }
                            }
                        }
                        let _ = progress
                            .publish_level(started.elapsed().as_millis() as u64, chunk.level);
                    }
                }
                if let Some(chunk) = processor.finish() {
                    consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
                    if let Some(writer) = writer.as_ref().filter(|_| write_processed) {
                        if let Err(error) = writer
                            .lock()
                            .expect("Linux WAV writer lock poisoned")
                            .append(&chunk.pcm_i16_le)
                        {
                            log::warn!("Linux recording archive write failed: {error}");
                        }
                    }
                    let _ =
                        progress.publish_level(started.elapsed().as_millis() as u64, chunk.level);
                }
                // Only report terminal driver errors after the last accepted
                // frame has been delivered. Never run Core cleanup on CPAL.
                finished();
            })
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("failed to spawn Linux audio processor: {error}"),
                )
            })?;
        Ok(Self {
            join_handle: Some(join_handle),
        })
    }

    fn finish(mut self) -> Result<(), BackendError> {
        if let Some(handle) = self.join_handle.take() {
            handle.join().map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    "Linux audio processor thread panicked while stopping",
                )
            })?;
        }
        Ok(())
    }
}

impl AudioRecorder for LinuxCpalRecorder {
    #[cfg(target_os = "linux")]
    fn arm_capture(
        &self,
        request: openless_core::CaptureStartRequest,
    ) -> Result<Box<dyn openless_core::PendingAudioCapture>, BackendError> {
        if request.smart_microphone.enabled {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "early Linux single-mic capture is bypassed when Smart Microphone is enabled",
            ));
        }
        if !request.low_latency {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "early Linux capture is disabled",
            ));
        }
        let permit =
            openless_desktop_audio::CaptureLease::try_arm().map_err(BackendError::capture_start)?;
        let mut capture = LinuxPendingCapture::open(
            self.clone(),
            request.microphone_device_name,
            request.audio_processing.echo_cancellation_enabled,
            false,
        )?;
        capture.armed = Some(permit);
        Ok(Box::new(capture))
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        #[cfg(target_os = "linux")]
        return self.begin(session_id, context, consumer, progress, None);

        #[cfg(not(target_os = "linux"))]
        {
            let _ = (session_id, context, consumer, progress);
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Linux cpal recorder is unavailable on this target",
                ))
            })
        }
    }
}

#[cfg(target_os = "linux")]
struct LinuxPendingCapture {
    recorder: LinuxCpalRecorder,
    device: Option<String>,
    system_echo: bool,
    stop: Arc<std::sync::atomic::AtomicBool>,
    runtime_error: Arc<std::sync::Mutex<Option<BackendError>>>,
    reference_slot: EchoSlot,
    thread: Option<JoinHandle<()>>,
    frames: Option<std::sync::mpsc::Receiver<(RawAudioFrame, Reservation)>>,
    startup: Option<std::sync::mpsc::Receiver<Result<(), BackendError>>>,
    armed: Option<openless_desktop_audio::CaptureLease>,
}

#[cfg(target_os = "linux")]
impl LinuxPendingCapture {
    fn open(
        recorder: LinuxCpalRecorder,
        device: Option<String>,
        system_echo: bool,
        passive: bool,
    ) -> Result<Self, BackendError> {
        let device = device.or_else(|| recorder.preferred_device_name.clone());
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let capture_guard = crate::session_lifecycle::admit_capture(&stop)?;
        let runtime_error = Arc::new(std::sync::Mutex::new(None));
        let reference_slot = EchoSlot::default();
        let (frame_tx, frames) = capture_queue();
        let (startup_tx, startup) = sync_channel(1);
        let (thread_stop, thread_error, thread_reference, thread_device) = (
            stop.clone(),
            runtime_error.clone(),
            reference_slot.clone(),
            device.clone(),
        );
        let thread = std::thread::Builder::new()
            .name("openless-linux-mic".into())
            .spawn(move || {
                let _capture = capture_guard;
                if thread_stop.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                match open_audio_stream(
                    thread_device.as_deref(),
                    &frame_tx,
                    &thread_stop,
                    &thread_error,
                    &thread_reference,
                    system_echo,
                    passive,
                ) {
                    Ok(streams) => {
                        if startup_tx.send(Ok(())).is_ok() {
                            wait_for_stop(streams, &thread_stop, &thread_reference);
                        }
                    }
                    Err(error) => {
                        let _ = startup_tx.send(Err(error));
                    }
                }
            })
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("arm Linux microphone: {error}"),
                )
            })?;
        Ok(Self {
            recorder,
            device,
            system_echo,
            stop,
            runtime_error,
            reference_slot,
            thread: Some(thread),
            frames: Some(frames),
            startup: Some(startup),
            armed: None,
        })
    }

    fn wait_ready(&mut self, cancelled: impl Fn() -> bool) -> Result<(), BackendError> {
        let ready = self.startup.take().expect("startup is consumed only once");
        openless_desktop_audio::wait_for_input(&ready, || {
            self.stop.load(std::sync::atomic::Ordering::Acquire) || cancelled()
        })
        .map_err(input_start_error)?
    }

    fn signal_stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

#[cfg(test)]
mod meter_lease_tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn cancelled_preview_never_opens_a_linux_input() {
        let start = super::MicrophoneMonitor::start_cancellable(
            None,
            |_| panic!("a closed preview cannot publish"),
            || true,
        );
        assert!(matches!(start, Err(error) if error.code == openless_core::BackendErrorCode::Cancelled));
    }

    #[test]
    fn idle_or_expired_meters_cannot_hold_or_reopen_capture() {
        let now = std::time::Instant::now();
        let deadline = now + super::METER_LEASE;
        assert!(super::meter_live(deadline, now, false));
        assert!(!super::meter_live(deadline, deadline, false));
        assert!(!super::meter_live(deadline, now, true));
    }
}
#[cfg(target_os = "linux")]
pub struct MicrophoneMonitor {
    capture: LinuxPendingCapture,
    meter: Option<JoinHandle<()>>,
    lease: Arc<std::sync::Mutex<std::time::Instant>>,
}
const METER_LEASE: std::time::Duration = std::time::Duration::from_secs(5);
fn meter_live(deadline: std::time::Instant, now: std::time::Instant, stopped: bool) -> bool {
    !stopped && now < deadline
}

#[cfg(target_os = "linux")]
impl MicrophoneMonitor {
    pub fn renew(&self) -> bool {
        let mut deadline = self.lease.lock().unwrap();
        let now = std::time::Instant::now();
        if !meter_live(
            *deadline,
            now,
            self.capture.stop.load(std::sync::atomic::Ordering::Acquire),
        ) {
            return false;
        }
        *deadline = now + METER_LEASE;
        true
    }
    pub fn start(
        device: Option<String>,
        publish: impl Fn(f32) + Send + 'static,
    ) -> Result<Self, BackendError> {
        Self::start_cancellable(device, publish, || false)
    }

    pub(crate) fn start_cancellable(
        device: Option<String>,
        publish: impl Fn(f32) + Send + 'static,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, BackendError> {
        if cancelled() {
            return Err(backend_input_error(InputError::Cancelled));
        }
        let mut capture =
            LinuxPendingCapture::open(LinuxCpalRecorder::default(), device, false, true)?;
        if let Err(error) = capture.wait_ready(cancelled) {
            // Passive cleanup must never take the retiring *recording* slot
            // while the hotkey is trying to reserve it.
            capture.signal_stop();
            // The dropped readiness receiver and the stop flag fence any
            // late success. A wedged native open cannot hold up the caller.
            drop(capture.thread.take());
            return Err(error);
        }
        let frames = capture.frames.take().expect("monitor frame channel");
        let stop = capture.stop.clone();
        let capture_thread = capture
            .thread
            .as_ref()
            .expect("monitor capture thread")
            .thread()
            .clone();
        let lease = Arc::new(std::sync::Mutex::new(
            std::time::Instant::now() + METER_LEASE,
        ));
        let worker_lease = lease.clone();
        let meter = std::thread::Builder::new()
            .name("openless-mic-meter".into())
            .spawn(move || {
                let mut last = None::<std::time::Instant>;
                loop {
                    let now = std::time::Instant::now();
                    let deadline = *worker_lease.lock().unwrap();
                    if !meter_live(
                        deadline,
                        now,
                        stop.load(std::sync::atomic::Ordering::Acquire),
                    ) {
                        break;
                    }
                    let (frame, _permit) = match frames.recv_timeout(
                        deadline
                            .saturating_duration_since(now)
                            .min(std::time::Duration::from_millis(100)),
                    ) {
                        Ok(frame) => frame,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => break,
                    };
                    if frame.samples.is_empty()
                        || last.is_some_and(|at| {
                            now.duration_since(at) < std::time::Duration::from_millis(33)
                        })
                    {
                        continue;
                    }
                    let rms = (frame
                        .samples
                        .iter()
                        .map(|sample| sample * sample)
                        .sum::<f32>()
                        / frame.samples.len() as f32)
                        .sqrt();
                    publish(if rms.is_finite() {
                        rms.clamp(0.0, 1.0)
                    } else {
                        0.0
                    });
                    last = Some(now);
                }
                stop.store(true, std::sync::atomic::Ordering::Release);
                capture_thread.unpark();
            })
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("start microphone meter: {error}"),
                )
            })?;
        Ok(Self {
            capture,
            lease,
            meter: Some(meter),
        })
    }
}

#[cfg(target_os = "linux")]
impl Drop for MicrophoneMonitor {
    fn drop(&mut self) {
        self.capture.signal_stop();
        if let Some(thread) = self.capture.thread.take() {
            let _ = thread.join();
        }
        if let Some(thread) = self.meter.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for LinuxPendingCapture {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            openless_desktop_audio::abort_input_start(&self.stop, thread);
        }
    }
}

#[cfg(target_os = "linux")]
impl openless_core::PendingAudioCapture for LinuxPendingCapture {
    fn commit(
        self: Box<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let recorder = self.recorder.clone();
        recorder.begin(session_id, context, consumer, progress, Some(*self))
    }

    fn discard(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        self.signal_stop();
        let thread = self.thread.take();
        let permit = self.armed.take();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                thread.map(JoinHandle::join)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("discard Linux microphone: {error}"),
                )
            })?
            .transpose()
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    "armed Linux microphone thread panicked",
                )
            })?;
            Ok(())
        })
    }
}

#[cfg(target_os = "linux")]
fn input_start_error(error: openless_desktop_audio::InputStartError) -> BackendError {
    let code = if error == openless_desktop_audio::InputStartError::Cancelled {
        BackendErrorCode::Cancelled
    } else {
        BackendErrorCode::Platform
    };
    BackendError::new(code, error.to_string())
}

#[cfg(any(target_os = "linux", test))]
mod archive;
#[cfg(target_os = "linux")]
use archive::LinuxRecordingArchive;

#[cfg(target_os = "linux")]
struct LinuxActiveRecording {
    capture: LinuxPendingCapture,
    archive: Option<Arc<LinuxRecordingArchive>>,
    processor: Option<AudioProcessingWorker>,
    feedback: Option<openless_desktop_audio::CaptureLease>,
    reference: Option<ReferenceCapture>,
    references: Option<crate::dictation_references::Lease>,
}

#[cfg(target_os = "linux")]
impl Drop for LinuxActiveRecording {
    fn drop(&mut self) {
        // The start task may be abandoned just as the device reports ready.
        // Close the microphone before restoring the speakers, off the caller.
        self.capture.signal_stop();
        if let Some(thread) = self.capture.thread.take() {
            let feedback = self.feedback.take();
            let reference = self.reference.take();
            let _ = std::thread::Builder::new()
                .name("openless-linux-recording-cleanup".into())
                .spawn(move || {
                    let _ = thread.join();
                    drop(reference);
                    drop(feedback);
                });
        }
    }
}

#[cfg(target_os = "linux")]
impl ActiveRecording for LinuxActiveRecording {
    fn archive(&self) -> Option<Arc<dyn openless_core::RecordingArchive>> {
        self.archive
            .as_ref()
            .map(|archive| Arc::clone(archive) as Arc<dyn openless_core::RecordingArchive>)
    }

    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        self.capture.signal_stop();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                if let Some(references) = self.references.take() {
                    references.stop();
                }
                let thread = self.capture.thread.take().expect("active microphone");
                let result = thread.join();
                drop(self.reference.take());
                drop(self.feedback.take());
                if let Some(processor) = self.processor.take() {
                    processor.finish()?;
                }
                result.map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        "Linux recorder thread panicked while stopping",
                    )
                })?;
                let error = self
                    .capture
                    .runtime_error
                    .lock()
                    .expect("Linux recorder error lock poisoned")
                    .take();
                error.map_or(Ok(()), Err)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("Linux recorder stop task failed: {error}"),
                )
            })?
        })
    }
}

#[cfg(target_os = "linux")]
impl LinuxCpalRecorder {
    fn begin(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
        pending: Option<LinuxPendingCapture>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let recorder = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                recorder.start_recording(session_id, &context, consumer, progress, pending)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("Linux recorder startup task failed: {error}"),
                )
            })?
        })
    }

    fn start_recording(
        self,
        session_id: SessionId,
        context: &DictationContext,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
        mut pending: Option<LinuxPendingCapture>,
    ) -> Result<Box<dyn ActiveRecording>, BackendError> {
        let plan = &context.recording;
        let device = plan
            .microphone_device_name
            .clone()
            .or_else(|| self.preferred_device_name.clone());
        let audio_processing = plan.audio_processing;
        let system_echo = audio_processing.echo_cancellation_enabled;
        if pending.as_ref().is_some_and(|capture| {
            plan.smart_microphone.enabled
                || capture.device != device
                || capture.system_echo != system_echo
                || !plan.feedback.allows_early_capture(plan.low_latency)
        }) {
            let mut previous = pending.take().expect("inspected above");
            previous.signal_stop();
            if let Some(thread) = previous.thread.take() {
                thread.join().map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        "Provisional capture failed to close",
                    )
                })?;
            }
        }

        // Suspend or session lock must also cancel a cue before there is a device.
        let suspended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let _startup = crate::session_lifecycle::admit_capture(&suspended)?;
        let cancelled =
            || progress.startup_cancelled() || suspended.load(std::sync::atomic::Ordering::Acquire);
        let feedback = match pending.as_mut().and_then(|capture| capture.armed.take()) {
            Some(permit) => permit,
            None => openless_desktop_audio::CaptureLease::begin(plan.feedback, cancelled)
                .map_err(BackendError::capture_start)?,
        };
        let backend = self.backend.clone();
        let recordings_dir = self.recordings_dir.clone();
        let archive_processed = plan.archive_enabled && plan.archive_processed;
        let archive_raw = plan.archive_enabled && plan.archive_raw;
        let start_references = || {
            crate::dictation_references::Lease::start(
                session_id,
                context.dictation_references_enabled
                    && context.insertion.enabled
                    && context.output_target == openless_core::DictationOutputTarget::ForegroundApp,
            )
        };
        let mut fallback = None;
        if plan.smart_microphone.enabled {
            struct SessionCancelProgress {
                inner: Arc<dyn RecordingProgressSink>,
                suspended: Arc<std::sync::atomic::AtomicBool>,
            }
            impl RecordingProgressSink for SessionCancelProgress {
                fn startup_cancelled(&self) -> bool {
                    self.inner.startup_cancelled()
                        || self.suspended.load(std::sync::atomic::Ordering::Acquire)
                }
                fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
                    self.inner.publish_level(elapsed_ms, level)
                }
                fn publish(
                    &self,
                    event: openless_core::RecordingEvent,
                ) -> Result<(), BackendError> {
                    self.inner.publish(event)
                }
            }
            let smart_mic_progress: Arc<dyn RecordingProgressSink> =
                Arc::new(SessionCancelProgress {
                    inner: progress.clone(),
                    suspended: Arc::clone(&suspended),
                });
            let options = LinuxRecordingOptions {
                preferred_device_name: device.clone(),
                recordings_dir: recordings_dir.clone(),
                require_archive: plan.archive_required,
                backend: backend.clone(),
                audio_processing,
                archive_processed,
                archive_raw,
                aec_reference_device_name: plan.aec_reference_device_name.clone(),
            };
            match smart_mic::start_linux_smart_mic_recording(
                session_id,
                options,
                plan.smart_microphone.clone(),
                consumer.clone(),
                smart_mic_progress,
            )? {
                smart_mic::LinuxSmartMicStartOutcome::Started(mut recording) => {
                    recording.feedback = Some(feedback);
                    recording.references = start_references();
                    return Ok(recording);
                }
                smart_mic::LinuxSmartMicStartOutcome::FallbackToStandard { total_count } => {
                    fallback = Some(openless_core::SmartMicStatus::standard_fallback(
                        device.clone(),
                        total_count,
                    ));
                }
            }
        }
        let mut capture = match pending {
            Some(capture) => capture,
            None => LinuxPendingCapture::open(self, device, system_echo, false)?,
        };
        if let Err(error) = capture.wait_ready(cancelled) {
            if error.code != BackendErrorCode::Cancelled {
                crate::notifications::publish(
                    if error.code == BackendErrorCode::PermissionDenied {
                        crate::notifications::Notice::AuthorizationFailed
                    } else {
                        crate::notifications::Notice::DeviceLost
                    },
                );
            }
            return Err(error);
        }
        let CreatedArchives {
            writer,
            archive,
            raw_writer,
        } = create_archives(
            session_id,
            recordings_dir,
            plan.archive_required,
            archive_processed,
            archive_raw,
        )?;
        if let Some(status) = fallback {
            let _ = progress.publish(openless_core::RecordingEvent::SmartMic(status));
        }

        let aec_device = &plan.aec_reference_device_name;
        let far_end = (!system_echo
            && audio_processing.enhancement_enabled
            && audio_processing.dsp.aec_mode != openless_core::AecMode::Off
            && aec_device != "off")
            .then(openless_core::FarEndQueue::default);
        let references = start_references();
        let fault = capture.runtime_error.clone();
        let progress_on_fault = progress.clone();
        let runtime = tokio::runtime::Handle::current();
        let processor = AudioProcessingWorker::start(
            audio_processing,
            consumer,
            progress,
            writer,
            archive_processed,
            raw_writer,
            far_end.clone(),
            Arc::clone(&capture.reference_slot),
            capture.frames.take().expect("capture frames"),
            move || {
                let error = fault.lock().expect("recorder fault").clone();
                let Some(error) = error else { return };
                let _ =
                    progress_on_fault.publish(openless_core::RecordingEvent::Fatal(error.clone()));
                let owner = backend.lock().expect("Linux backend slot").upgrade();
                if let Some(owner) = owner {
                    runtime.spawn(async move {
                        if let Err(report) = owner.report_recording_fault(session_id, error).await {
                            if report.code != BackendErrorCode::InvalidState {
                                log::warn!("[recorder] Linux fault cleanup failed: {report}");
                            }
                        }
                    });
                }
            },
        )?;
        let reference = far_end.and_then(|queue| {
            let preferred = (!aec_device.is_empty()).then(|| aec_device.clone());
            start_reference_capture(preferred, queue)
                .map_err(|error| {
                    log::warn!("[aec] speaker reference unavailable: {}", error.message);
                })
                .ok()
        });
        Ok(Box::new(LinuxActiveRecording {
            capture,
            archive,
            processor: Some(processor),
            feedback: Some(feedback),
            reference,
            references,
        }))
    }
}

#[cfg(target_os = "linux")]
type EchoSlot = Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>;

#[cfg(target_os = "linux")]
fn open_audio_stream(
    preferred_device_name: Option<&str>,
    frame_tx: &CaptureInput,
    stop: &Arc<std::sync::atomic::AtomicBool>,
    runtime_error: &Arc<std::sync::Mutex<Option<BackendError>>>,
    reference_slot: &EchoSlot,
    system_echo: bool,
    passive: bool,
) -> Result<LinuxAudioStreams, BackendError> {
    let mut result = Err(BackendError::new(
        BackendErrorCode::Platform,
        "no Linux audio backend is available",
    ));
    for backend in audio_backend_order() {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(backend_input_error(InputError::Cancelled));
        }
        let Some(host_id) = cpal::available_hosts()
            .into_iter()
            .find(|id| id.name().eq_ignore_ascii_case(backend))
        else {
            continue;
        };
        let host = match cpal::host_from_id(host_id) {
            Ok(host) => host,
            Err(error) => {
                let reason = classify_input_error(&format!("initialize {backend} backend"), error);
                if reason.stops_retry() {
                    return Err(backend_input_error(reason));
                }
                log::warn!("{backend} audio backend unavailable: {reason}");
                result = Err(backend_input_error(reason));
                continue;
            }
        };
        match try_start_audio_stream(
            &host,
            backend,
            preferred_device_name,
            frame_tx,
            stop,
            runtime_error,
            reference_slot,
            system_echo,
            passive,
        ) {
            Ok(stream) => return Ok(stream),
            Err(error)
                if matches!(
                    error.code,
                    BackendErrorCode::PermissionDenied
                        | BackendErrorCode::Cancelled
                        | BackendErrorCode::InvalidState
                ) =>
            {
                return Err(error)
            }
            Err(error) => {
                log::warn!("{backend} audio backend failed; trying next backend: {error}");
                result = Err(error);
            }
        }
    }

    result
}

#[cfg(target_os = "linux")]
fn wait_for_stop(
    streams: LinuxAudioStreams,
    stop: &std::sync::atomic::AtomicBool,
    reference_slot: &EchoSlot,
) {
    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        std::thread::park_timeout(std::time::Duration::from_millis(25));
    }
    drop(streams.microphone);
    reference_slot
        .lock()
        .expect("Linux echo reference lock poisoned")
        .take();
    drop(streams.reference);
}

#[cfg(target_os = "linux")]
pub(super) fn is_playback_monitor(device: &cpal::Device) -> bool {
    match device.as_inner() {
        cpal::platform::DeviceInner::PulseAudio(d) => d.is_playback_monitor(),
        cpal::platform::DeviceInner::PipeWire(d) => d.is_playback_monitor(),
        _ => is_loopback_device_name(&device.to_string()),
    }
}

fn is_loopback_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains(".monitor")
        || lower.contains("monitor of")
        || lower.starts_with("loopback")
        || lower.contains(", loopback")
}

pub fn list_loopback_devices() -> Vec<String> {
    use cpal::traits::HostTrait;

    let hosts = cpal::available_hosts();
    let mut names: Vec<String> = Vec::new();
    for backend in audio_backend_order() {
        let Some(host_id) = hosts
            .iter()
            .copied()
            .find(|id| id.name().eq_ignore_ascii_case(backend))
        else {
            continue;
        };
        let Ok(host) = cpal::host_from_id(host_id) else {
            continue;
        };
        let Ok(devices) = host.input_devices() else {
            continue;
        };
        for device in devices {
            let name = device.to_string();
            if is_loopback_device_name(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

#[cfg(target_os = "linux")]
pub struct ReferenceCapture {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Drop for ReferenceCapture {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
pub fn start_reference_capture(
    preferred_device_name: Option<String>,
    queue: openless_core::FarEndQueue,
) -> Result<ReferenceCapture, BackendError> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let capture_guard = crate::session_lifecycle::admit_capture(&stop)?;
    let stop_for_thread = Arc::clone(&stop);
    let (startup_tx, startup_rx) = std::sync::mpsc::sync_channel(1);
    let thread = std::thread::Builder::new()
        .name("openless-linux-aec-reference".to_string())
        .spawn(move || {
            let _capture=capture_guard;
            if stop_for_thread.load(std::sync::atomic::Ordering::Acquire){return;}
            let hosts = cpal::available_hosts();
            let mut stream_slot: Option<cpal::Stream> = None;
            let mut last_error = None;
            for backend in audio_backend_order() {
                let Some(host_id) = hosts
                    .iter()
                    .copied()
                    .find(|id| id.name().eq_ignore_ascii_case(backend))
                else {
                    continue;
                };
                let Ok(host) = cpal::host_from_id(host_id) else {
                    continue;
                };
                let Ok(devices) = host.input_devices() else {
                    continue;
                };
                let wanted = preferred_device_name.as_deref().filter(|name| !name.is_empty());
                let device = devices.into_iter().find(|device| {
                    let name = device.to_string();
                    match wanted {
                        Some(wanted) => name == wanted,
                        None => is_loopback_device_name(&name),
                    }
                });
                let Some(mut device) = device else {
                    last_error = Some(BackendError::new(
                        BackendErrorCode::Platform,
                        format!("{backend}: no speaker loopback source"),
                    ));
                    continue;
                };
                set_monitor_passive(&mut device, true);
                let Ok(config) = device.default_input_config() else {
                    last_error = Some(BackendError::new(
                        BackendErrorCode::Platform,
                        format!("{backend}: loopback device has no input config"),
                    ));
                    continue;
                };
                let channels = usize::from(config.channels());
                let rate = config.sample_rate();
                let queue_for_stream = queue.clone();
                let built = match config.sample_format() {
                    cpal::SampleFormat::F32 => device.build_input_stream(
                        config.config(),
                        move |data: &[f32], _| queue_for_stream.push(data, channels, rate),
                        |error| log::warn!("[aec] reference stream error: {error}"),
                        None,
                    ),
                    cpal::SampleFormat::I16 => {
                        let queue_for_stream = queue.clone();
                        device.build_input_stream(
                            config.config(),
                            move |data: &[i16], _| {
                                let converted: Vec<f32> =
                                    data.iter().map(|s| *s as f32 / i16::MAX as f32).collect();
                                queue_for_stream.push(&converted, channels, rate)
                            },
                            |error| log::warn!("[aec] reference stream error: {error}"),
                            None,
                        )
                    }
                    other => {
                        last_error = Some(BackendError::new(
                            BackendErrorCode::Unsupported,
                            format!("{backend}: unsupported loopback sample format {other:?}"),
                        ));
                        continue;
                    }
                };
                match built {
                    Ok(stream) => {
                        if stop_for_thread.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        if let Err(error) = stream.play() {
                            last_error = Some(classify_audio_error(
                                "start loopback stream",
                                error,
                            ));
                            continue;
                        }
                        log::info!(
                            "[aec] speaker reference capturing via {backend}: {} ({rate} Hz, {channels} ch)",
                            device
                        );
                        stream_slot = Some(stream);
                        break;
                    }
                    Err(error) => {
                        last_error = Some(classify_audio_error(
                            "build loopback stream",
                            error,
                        ));
                    }
                }
            }
            match stream_slot {
                Some(stream) => {
                    let _ = startup_tx.send(Ok(()));
                    while !stop_for_thread.load(std::sync::atomic::Ordering::Acquire) {
                        std::thread::park_timeout(std::time::Duration::from_millis(25));
                    }
                    drop(stream);
                }
                None => {
                    let error = last_error.unwrap_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Platform,
                            "no speaker loopback source is available",
                        )
                    });
                    let _ = startup_tx.send(Err(error));
                }
            }
        })
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("spawn AEC reference thread: {error}"),
            )
        })?;

    match openless_desktop_audio::wait_for_input(&startup_rx, || {
        stop.load(std::sync::atomic::Ordering::Acquire)
    }) {
        Ok(Ok(())) => Ok(ReferenceCapture {
            stop,
            thread: Some(thread),
        }),
        Ok(Err(error)) => {
            let _ = thread.join();
            Err(error)
        }
        Err(error) => {
            stop.store(true, std::sync::atomic::Ordering::Release);
            thread.thread().unpark();
            Err(input_start_error(error))
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod loopback_tests {
    use super::is_loopback_device_name;

    #[test]
    fn recognises_pulse_and_pipewire_monitor_sources() {
        assert!(is_loopback_device_name(
            "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor"
        ));
        assert!(is_loopback_device_name(
            "Monitor of Built-in Audio Analog Stereo"
        ));
        assert!(is_loopback_device_name("Loopback, PCM Capture"));
        assert!(!is_loopback_device_name(
            "alsa_input.pci-0000_00_1f.3.analog-stereo"
        ));
        assert!(!is_loopback_device_name("Yeti Stereo Microphone"));
    }
}

#[cfg(target_os = "linux")]
fn audio_backend_order() -> [&'static str; 3] {
    ["pipewire", "pulseaudio", "alsa"]
}

#[cfg(target_os = "linux")]
struct LinuxAudioStreams {
    microphone: cpal::Stream,
    reference: Option<cpal::Stream>,
}

#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn try_start_audio_stream(
    host: &cpal::Host,
    backend: &str,
    preferred_device_name: Option<&str>,
    frame_tx: &CaptureInput,
    stop: &Arc<std::sync::atomic::AtomicBool>,
    runtime_error: &Arc<std::sync::Mutex<Option<BackendError>>>,
    reference_slot: &Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
    echo_cancellation_enabled: bool,
    passive: bool,
) -> Result<LinuxAudioStreams, BackendError> {
    let mut device =
        select_input_device(host, preferred_device_name).map_err(backend_input_error)?;
    if passive
        && preferred_device_name.map(str::trim).is_some_and(|name| {
            !name.is_empty()
                && openless_desktop_audio::input::device_name(&device).as_deref().ok() != Some(name)
        })
    {
        // A saved device can vanish after enumeration. Never label another
        // room's input as the one the user selected for preview.
        return Err(backend_input_error(InputError::NoInputDevice));
    }
    if is_playback_monitor(&device) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "The selected microphone is unavailable. Choose a microphone instead of a playback monitor.",
        ));
    }
    set_monitor_passive(&mut device, passive);
    let stream = try_start_microphone_stream(&device, backend, frame_tx, stop, runtime_error)?;
    let reference_stream = if echo_cancellation_enabled && backend != "alsa" {
        match start_reference_stream(host, backend, reference_slot, stop) {
            Ok(stream) => Some(stream),
            Err(error) => {
                log::warn!(
                    "{backend} playback monitor unavailable; recording without AEC: {error}"
                );
                if backend == "pipewire" {
                    start_pulse_reference_fallback(reference_slot, stop)
                } else {
                    None
                }
            }
        }
    } else {
        None
    };
    Ok(LinuxAudioStreams {
        microphone: stream,
        reference: reference_stream,
    })
}

#[cfg(target_os = "linux")]
fn select_playback_monitor_device(
    host: &cpal::Host,
    backend: &str,
) -> Result<cpal::Device, BackendError> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let default_output_id = host
        .default_output_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.id().to_owned());
    let devices = host
        .devices()
        .map_err(|error| classify_audio_error("enumerate playback monitors", error))?;
    for device in devices {
        if !device.supports_input() {
            continue;
        }
        let Ok(id) = device.id() else {
            continue;
        };
        if is_default_playback_reference(backend, id.id(), default_output_id.as_deref()) {
            return Ok(device);
        }
    }
    Err(BackendError::new(
        BackendErrorCode::Unsupported,
        format!("{backend} monitor of the default playback output was not found"),
    ))
}

#[cfg(any(target_os = "linux", test))]
fn is_default_playback_reference(backend: &str, id: &str, default_output: Option<&str>) -> bool {
    match backend {
        "pulseaudio" => {
            default_output.is_some_and(|sink| id.strip_suffix(".monitor") == Some(sink))
        }
        "pipewire" => id == "sink_default" || default_output == Some(id),
        _ => false,
    }
}

#[cfg(target_os = "linux")]
fn start_pulse_reference_fallback(
    reference_slot: &Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
    stop: &Arc<std::sync::atomic::AtomicBool>,
) -> Option<cpal::Stream> {
    let host_id = cpal::available_hosts()
        .into_iter()
        .find(|id| id.name().eq_ignore_ascii_case("pulseaudio"))?;
    let host = match cpal::host_from_id(host_id) {
        Ok(host) => host,
        Err(error) => {
            log::debug!("PulseAudio reference fallback host unavailable: {error}");
            return None;
        }
    };
    match start_reference_stream(&host, "pulseaudio", reference_slot, stop) {
        Ok(stream) => {
            log::info!("using PulseAudio playback monitor as PipeWire AEC fallback");
            Some(stream)
        }
        Err(error) => {
            log::debug!("PulseAudio playback monitor fallback unavailable: {error}");
            None
        }
    }
}

#[cfg(target_os = "linux")]
fn start_reference_stream(
    host: &cpal::Host,
    backend: &str,
    reference_slot: &Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
    stop: &Arc<std::sync::atomic::AtomicBool>,
) -> Result<cpal::Stream, BackendError> {
    use cpal::traits::{DeviceTrait, StreamTrait};

    let mut device = select_playback_monitor_device(host, backend)?;
    set_monitor_passive(&mut device, true);
    let supported = device
        .default_input_config()
        .map_err(|error| classify_audio_error("default playback monitor config", error))?;
    let config: cpal::StreamConfig = supported.config();
    let sample_rate = config.sample_rate;
    let channels = usize::from(config.channels);
    let reference = Arc::new(openless_core::ReferenceAudioBuffer::new(sample_rate));
    let stream = build_linux_reference_stream(
        &device,
        &config,
        supported.sample_format(),
        Arc::clone(&reference),
        channels,
        Arc::clone(stop),
    )?;
    stream
        .play()
        .map_err(|error| classify_audio_error("start playback monitor", error))?;
    *reference_slot
        .lock()
        .expect("Linux echo reference lock poisoned") = Some(reference);
    Ok(stream)
}

#[cfg(target_os = "linux")]
fn set_monitor_passive(device: &mut cpal::Device, passive: bool) {
    if let cpal::platform::DeviceInner::PipeWire(device) = device.as_inner_mut() {
        device.set_passive(passive);
    }
}

#[cfg(target_os = "linux")]
fn try_start_microphone_stream(
    device: &cpal::Device,
    backend: &str,
    frame_tx: &CaptureInput,
    stop: &Arc<std::sync::atomic::AtomicBool>,
    runtime_error: &Arc<std::sync::Mutex<Option<BackendError>>>,
) -> Result<cpal::Stream, BackendError> {
    use cpal::traits::StreamTrait;

    start_native_input(device, |supported| {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(InputError::Cancelled);
        }
        let accepting = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let config = supported.config();
        let stream = build_input_stream(
            device,
            &config,
            supported.sample_format(),
            supported.sample_rate(),
            usize::from(supported.channels()),
            frame_tx.clone(),
            Arc::clone(stop),
            Arc::clone(runtime_error),
            Arc::clone(&accepting),
        )?;
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(InputError::Cancelled);
        }
        stream
            .play()
            .map_err(|error| classify_input_error("start input stream", error))?;
        accepting.store(true, std::sync::atomic::Ordering::Release);
        log::info!(
            "[audio] capture started backend={backend} device={} format={:?} rate={}Hz channels={}",
            device,
            supported.sample_format(),
            supported.sample_rate(),
            usize::from(supported.channels()),
        );
        Ok(stream)
    })
    .map_err(backend_input_error)
}

#[cfg(target_os = "linux")]
fn build_linux_reference_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    reference: Arc<openless_core::ReferenceAudioBuffer>,
    channels: usize,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> Result<cpal::Stream, BackendError> {
    use cpal::traits::DeviceTrait;
    macro_rules! make_stream {
        ($t:ty, $to_f32:expr) => {{
            let reference = Arc::clone(&reference);
            let error_reference = Arc::clone(&reference);
            let stop_for_callback = Arc::clone(&stop);
            device
                .build_input_stream(
                    *config,
                    move |data: &[$t], info| {
                        if stop_for_callback.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        let captured_at = capture_time(info);
                        let samples = data.iter().copied().map($to_f32).collect::<Vec<f32>>();
                        reference.push_interleaved_at(&samples, channels, captured_at);
                    },
                    move |error| {
                        if openless_desktop_audio::reference_is_discontinuous(&error) {
                            error_reference.invalidate();
                        }
                        log::warn!("[linux-audio] playback monitor stream error: {error}");
                    },
                    None,
                )
                .map_err(|error| classify_audio_error("build playback monitor", error))
        }};
    }
    match sample_format {
        cpal::SampleFormat::F32 => make_stream!(f32, |s: f32| s),
        cpal::SampleFormat::F64 => make_stream!(f64, |s: f64| s as f32),
        cpal::SampleFormat::I64 => make_stream!(i64, |s: i64| (s as f64 / i64::MAX as f64) as f32),
        cpal::SampleFormat::U64 => make_stream!(u64, |s: u64| ((s as f64 / u64::MAX as f64) * 2.0
            - 1.0) as f32),
        cpal::SampleFormat::U32 => make_stream!(u32, |s: u32| (s as f64 / u32::MAX as f64 * 2.0
            - 1.0) as f32),
        cpal::SampleFormat::I16 => make_stream!(i16, |s: i16| s as f32 / i16::MAX as f32),
        cpal::SampleFormat::U16 => make_stream!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0),
        cpal::SampleFormat::I32 => make_stream!(i32, |s: i32| s as f32 / i32::MAX as f32),
        cpal::SampleFormat::I8 => make_stream!(i8, |s: i8| s as f32 / i8::MAX as f32),
        cpal::SampleFormat::U8 => make_stream!(u8, |s: u8| (s as f32 - 128.0) / 128.0),
        other => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!("unsupported playback monitor sample format: {other:?}"),
        )),
    }
}
#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn build_input_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    input_sample_rate: u32,
    channels: usize,
    frame_tx: CaptureInput,
    stop: Arc<std::sync::atomic::AtomicBool>,
    runtime_error: Arc<std::sync::Mutex<Option<BackendError>>>,
    accepting: Arc<std::sync::atomic::AtomicBool>,
) -> Result<cpal::Stream, InputError> {
    use cpal::traits::DeviceTrait;

    macro_rules! make_stream {
        ($sample:ty, $to_f32:expr) => {{
            let frame_tx = frame_tx.clone();
            let stop_for_error = Arc::clone(&stop);
            let stop_for_callback = Arc::clone(&stop);
            let runtime_error_for_callback = Arc::clone(&runtime_error);
            let runtime_error_for_error = Arc::clone(&runtime_error);
            let accepting_audio = Arc::clone(&accepting);
            let accepting_error = Arc::clone(&accepting);
            device
                .build_input_stream::<$sample, _, _>(
                    *config,
                    move |data: &[$sample], info| {
                        if !accepting_audio.load(std::sync::atomic::Ordering::Acquire)
                            || stop_for_callback.load(std::sync::atomic::Ordering::Acquire)
                        {
                            return;
                        }
                        let captured_at = capture_time(info);
                        let samples = data.iter().copied().map($to_f32).collect::<Vec<f32>>();
                        match frame_tx.try_send(RawAudioFrame {
                            captured_at,
                            samples,
                            channels,
                            input_sample_rate,
                        }) {
                            Ok(()) => {}
                            Err(TrySendError::Disconnected(_)) => {
                                stop_for_callback.store(true, std::sync::atomic::Ordering::Release);
                            }
                            Err(TrySendError::Full(_)) => {
                                stop_for_callback.store(true, std::sync::atomic::Ordering::Release);
                                let mut slot = runtime_error_for_callback
                                    .lock()
                                    .expect("Linux recorder error lock poisoned");
                                if slot.is_none() {
                                    *slot = Some(BackendError::new(
                                        BackendErrorCode::Platform,
                                        "Linux audio processing queue overflow",
                                    ));
                                }
                            }
                        }
                    },
                    move |error| {
                        if !openless_desktop_audio::stream_has_failed(&error)
                            || !accepting_error.load(std::sync::atomic::Ordering::Acquire)
                            || stop_for_error.load(std::sync::atomic::Ordering::Acquire)
                        {
                            return;
                        }
                        let error = classify_audio_error("input stream", error);
                        crate::notifications::publish(
                            if error.code == BackendErrorCode::PermissionDenied {
                                crate::notifications::Notice::AuthorizationFailed
                            } else {
                                crate::notifications::Notice::DeviceLost
                            },
                        );
                        let mut slot = runtime_error_for_error
                            .lock()
                            .expect("Linux recorder error lock poisoned");
                        if slot.is_none() {
                            *slot = Some(error);
                        }
                        stop_for_error.store(true, std::sync::atomic::Ordering::Release);
                    },
                    None,
                )
                .map_err(|error| classify_input_error("build input stream", error))
        }};
    }

    match sample_format {
        cpal::SampleFormat::F32 => make_stream!(f32, |sample: f32| sample),
        cpal::SampleFormat::F64 => make_stream!(f64, |sample: f64| sample as f32),
        cpal::SampleFormat::I64 => {
            make_stream!(i64, |sample: i64| (sample as f64 / i64::MAX as f64) as f32)
        }
        cpal::SampleFormat::U64 => make_stream!(
            u64,
            |sample: u64| (sample as f64 / u64::MAX as f64 * 2.0 - 1.0) as f32
        ),
        cpal::SampleFormat::U32 => make_stream!(
            u32,
            |sample: u32| (sample as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
        ),
        cpal::SampleFormat::I16 => {
            make_stream!(i16, |sample: i16| sample as f32 / i16::MAX as f32)
        }
        cpal::SampleFormat::U16 => {
            make_stream!(u16, |sample: u16| { (sample as f32 - 32768.0) / 32768.0 })
        }
        cpal::SampleFormat::I32 => {
            make_stream!(i32, |sample: i32| sample as f32 / i32::MAX as f32)
        }
        cpal::SampleFormat::I8 => {
            make_stream!(i8, |sample: i8| sample as f32 / i8::MAX as f32)
        }
        cpal::SampleFormat::U8 => {
            make_stream!(u8, |sample: u8| (sample as f32 - 128.0) / 128.0)
        }
        other => Err(InputError::EngineFailed(format!(
            "unsupported Linux microphone sample format: {other:?}"
        ))),
    }
}

#[cfg(target_os = "linux")]
struct CreatedArchives {
    writer: Option<Arc<std::sync::Mutex<LinuxWavWriter>>>,
    archive: Option<Arc<LinuxRecordingArchive>>,
    raw_writer: Option<Arc<std::sync::Mutex<LinuxWavWriter>>>,
}

#[cfg(target_os = "linux")]
fn create_archives(
    session_id: SessionId,
    recordings_dir: Option<std::path::PathBuf>,
    require_archive: bool,
    archive_processed: bool,
    archive_raw: bool,
) -> Result<CreatedArchives, BackendError> {
    let wants_archive = archive_processed || archive_raw;
    match recordings_dir.filter(|_| wants_archive) {
        Some(directory) => {
            match LinuxWavWriter::create(directory.join(format!("{session_id}.wav"))) {
                Ok((writer, archive)) => {
                    let raw = if archive_processed && archive_raw {
                        match LinuxWavWriter::create(
                            directory.join(format!("{session_id}.raw.wav")),
                        ) {
                            Ok((raw_writer, _raw_archive)) => {
                                Some(Arc::new(std::sync::Mutex::new(raw_writer)))
                            }
                            Err(error) => {
                                log::warn!("failed to create raw recording archive: {error}");
                                None
                            }
                        }
                    } else {
                        None
                    };
                    Ok(CreatedArchives {
                        writer: Some(Arc::new(std::sync::Mutex::new(writer))),
                        archive: Some(archive),
                        raw_writer: raw,
                    })
                }
                Err(error) => {
                    if require_archive {
                        return Err(BackendError::new(
                            BackendErrorCode::Persistence,
                            format!("quick note recording archive is required: {error}"),
                        ));
                    }
                    log::warn!("failed to create recording archive: {error}");
                    Ok(CreatedArchives {
                        writer: None,
                        archive: None,
                        raw_writer: None,
                    })
                }
            }
        }
        None if require_archive => Err(BackendError::new(
            BackendErrorCode::Persistence,
            "quick note recording archive directory is missing",
        )),
        None => Ok(CreatedArchives {
            writer: None,
            archive: None,
            raw_writer: None,
        }),
    }
}

#[cfg(target_os = "linux")]
struct LinuxWavWriter {
    file: std::fs::File,
    path: std::path::PathBuf,
    bytes_written: u32,
    available: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_os = "linux")]
impl LinuxWavWriter {
    fn create(path: std::path::PathBuf) -> std::io::Result<(Self, Arc<LinuxRecordingArchive>)> {
        use std::io::Write as _;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        if let Err(error) = file.write_all(&wav_header(0)) {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        let available = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let archive = Arc::new(LinuxRecordingArchive {
            path: path.clone(),
            available: Arc::clone(&available),
        });
        Ok((
            Self {
                file,
                path,
                bytes_written: 0,
                available,
            },
            archive,
        ))
    }

    fn append(&mut self, pcm: &[u8]) -> std::io::Result<()> {
        use std::io::Write as _;
        self.file.write_all(pcm)?;
        self.bytes_written = self
            .bytes_written
            .saturating_add(pcm.len().min(u32::MAX as usize) as u32);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl Drop for LinuxWavWriter {
    fn drop(&mut self) {
        use std::io::{Seek as _, SeekFrom, Write as _};
        if self.bytes_written == 0 {
            self.available
                .store(false, std::sync::atomic::Ordering::Release);
            let _ = std::fs::remove_file(&self.path);
            return;
        }
        let result = self
            .file
            .seek(SeekFrom::Start(0))
            .and_then(|_| self.file.write_all(&wav_header(self.bytes_written)))
            .and_then(|_| self.file.sync_all());
        if let Err(error) = result {
            self.available
                .store(false, std::sync::atomic::Ordering::Release);
            let _ = std::fs::remove_file(&self.path);
            log::warn!("failed to finalize Linux recording archive: {error}");
        }
    }
}

pub(crate) fn wav_header(data_size: u32) -> [u8; 44] {
    let mut header = [0u8; 44];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&data_size.saturating_add(36).to_le_bytes());
    header[8..12].copy_from_slice(b"WAVE");
    header[12..16].copy_from_slice(b"fmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&1u16.to_le_bytes());
    header[24..28].copy_from_slice(&16_000u32.to_le_bytes());
    header[28..32].copy_from_slice(&32_000u32.to_le_bytes());
    header[32..34].copy_from_slice(&2u16.to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_size.to_le_bytes());
    header
}

#[cfg(test)]
fn canonical_wav_pcm(wav: &[u8]) -> Result<&[u8], BackendError> {
    if wav.len() <= 44
        || &wav[..4] != b"RIFF"
        || &wav[8..12] != b"WAVE"
        || &wav[36..40] != b"data"
        || !(wav.len() - 44).is_multiple_of(2)
    {
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "Linux recording archive is not canonical 16 kHz mono PCM WAV",
        ));
    }
    Ok(&wav[44..])
}

#[cfg(target_os = "linux")]
pub(super) fn classify_audio_error(context: &str, error: cpal::Error) -> BackendError {
    backend_input_error(classify_input_error(context, error))
}

#[cfg(target_os = "linux")]
fn backend_input_error(error: InputError) -> BackendError {
    let code = match error {
        InputError::PermissionDenied => BackendErrorCode::PermissionDenied,
        InputError::Cancelled => BackendErrorCode::Cancelled,
        _ => BackendErrorCode::Platform,
    };
    BackendError::new(code, format!("Linux audio: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn backend_retains_typed_denial_and_cancellation() {
        let denied =
            cpal::Error::with_message(cpal::ErrorKind::PermissionDenied, "Zugriff verweigert");
        assert_eq!(
            classify_audio_error("play", denied).code,
            BackendErrorCode::PermissionDenied
        );
        assert_eq!(
            backend_input_error(InputError::Cancelled).code,
            BackendErrorCode::Cancelled
        );
    }

    #[test]
    fn wav_archive_header_and_pcm_round_trip() {
        let pcm = [1u8, 0, 2, 0];
        let mut wav = wav_header(pcm.len() as u32).to_vec();
        wav.extend_from_slice(&pcm);
        assert_eq!(canonical_wav_pcm(&wav).unwrap(), pcm);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn audio_backends_are_ordered_from_desktop_server_to_universal_fallback() {
        assert_eq!(audio_backend_order(), ["pipewire", "pulseaudio", "alsa"]);
    }

    #[test]
    fn monitor_selection_uses_route_ids_not_translated_display_names() {
        let sink = "alsa_output.usb-interface.analog-stereo";
        assert!(is_default_playback_reference(
            "pulseaudio",
            &format!("{sink}.monitor"),
            Some(sink)
        ));
        assert!(!is_default_playback_reference(
            "pulseaudio",
            "another_output.monitor",
            Some(sink)
        ));
        assert!(!is_default_playback_reference(
            "pulseaudio",
            sink,
            Some(sink)
        ));
        assert!(!is_default_playback_reference(
            "pulseaudio",
            "any.monitor",
            None
        ));
        assert!(is_default_playback_reference(
            "pipewire",
            "sink_default",
            None
        ));
        assert!(is_default_playback_reference("pipewire", sink, Some(sink)));
        assert!(!is_default_playback_reference("alsa", sink, Some(sink)));
    }
}
