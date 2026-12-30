use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::JoinHandle;

use futures_util::future::BoxFuture;
use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendError, BackendErrorCode,
    DictationContext, RecordingProgressSink, SessionId,
};

#[derive(Debug, Clone, Default)]
pub struct LinuxCpalRecorder {
    preferred_device_name: Option<String>,
    recordings_dir: Option<std::path::PathBuf>,
}

impl LinuxCpalRecorder {
    pub fn new(preferred_device_name: Option<String>) -> Self {
        Self {
            preferred_device_name,
            recordings_dir: None,
        }
    }

    pub fn with_recordings_dir(
        preferred_device_name: Option<String>,
        recordings_dir: std::path::PathBuf,
    ) -> Self {
        Self {
            preferred_device_name,
            recordings_dir: Some(recordings_dir),
        }
    }
}

#[cfg(target_os = "linux")]
const AUDIO_PROCESSING_QUEUE_CAPACITY: usize = 64;

#[cfg(target_os = "linux")]
pub(crate) struct RawAudioFrame {
    pub(crate) captured_at: std::time::Instant,
    pub(crate) samples: Vec<f32>,
    pub(crate) channels: usize,
    pub(crate) input_sample_rate: u32,
}

#[cfg(target_os = "linux")]
impl RawAudioFrame {
    pub(crate) fn to_i16_le_mono_16k(&self) -> Vec<u8> {
        let mono: Vec<f32> = if self.channels > 1 {
            self.samples
                .chunks_exact(self.channels)
                .map(|chunk| chunk.iter().sum::<f32>() / chunk.len() as f32)
                .collect()
        } else {
            self.samples.clone()
        };
        let resampled: Vec<f32> = if self.input_sample_rate == 16_000 || self.input_sample_rate == 0 {
            mono
        } else {
            let ratio = self.input_sample_rate as f64 / 16_000.0;
            let out_len = (mono.len() as f64 / ratio).round() as usize;
            (0..out_len)
                .map(|i| {
                    let pos = i as f64 * ratio;
                    let idx = pos as usize;
                    let frac = (pos - idx as f64) as f32;
                    let a = mono.get(idx).copied().unwrap_or(0.0);
                    let b = mono.get(idx + 1).copied().unwrap_or(a);
                    a + (b - a) * frac
                })
                .collect()
        };
        openless_core::pcm_f32_to_i16_le(&resampled)
    }
}

/// Bounded standby tap: duplicates armed-capture frames so the voice-
/// activation worker can recognize wake/finish phrases without disturbing
/// the dictation path. Latest ~2s of PCM16 mono 16k is retained as pre-roll.
#[cfg(target_os = "linux")]
#[derive(Clone, Default)]
pub struct StandbyTap {
    inner: Arc<std::sync::Mutex<StandbyTapState>>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct StandbyTapState {
    live: VecDeque<Vec<u8>>,
    finish_live: VecDeque<Vec<u8>>,
    preroll: VecDeque<Vec<u8>>,
    preroll_bytes: usize,
    paused: bool,
    finish_mode: bool,
    promoted: bool,
}

#[cfg(target_os = "linux")]
const STANDBY_PREROLL_MAX_BYTES: usize = 64_000; // ~2s of 16kHz mono s16

#[cfg(target_os = "linux")]
impl StandbyTap {
    pub(crate) fn push_frame(&self, frame: &RawAudioFrame) {
        let pcm = frame.to_i16_le_mono_16k();
        let mut state = self.inner.lock().expect("standby tap lock poisoned");
        if state.paused || pcm.is_empty() {
            return;
        }
        if !state.promoted {
            state.preroll_bytes += pcm.len();
            state.preroll.push_back(pcm.clone());
            while state.preroll_bytes > STANDBY_PREROLL_MAX_BYTES {
                if let Some(old) = state.preroll.pop_front() {
                    state.preroll_bytes -= old.len();
                } else {
                    break;
                }
            }
        }
        if state.finish_mode {
            if state.finish_live.len() >= AUDIO_PROCESSING_QUEUE_CAPACITY {
                state.finish_live.pop_front();
            }
            state.finish_live.push_back(pcm.clone());
        }
        // Hotkey-only standby has no wake consumer; never accumulate the
        // entire microphone history while waiting for a handoff.
        if state.live.len() >= AUDIO_PROCESSING_QUEUE_CAPACITY {
            state.live.pop_front();
        }
        state.live.push_back(pcm);
    }
}

#[cfg(all(target_os = "linux", any(feature = "local-asr", test)))]
impl StandbyTap {
    pub(crate) fn set_finish_mode(&self, finish: bool) {
        self.inner.lock().expect("standby tap lock poisoned").finish_mode = finish;
    }
    pub(crate) fn is_finish_mode(&self) -> bool {
        self.inner.lock().expect("standby tap lock poisoned").finish_mode
    }
    pub(crate) fn take_finish_live(&self) -> Vec<Vec<u8>> {
        let mut state = self.inner.lock().expect("standby tap lock poisoned");
        state.finish_live.drain(..).collect()
    }
    pub(crate) fn set_paused(&self, paused: bool) {
        let mut state = self.inner.lock().expect("standby tap lock poisoned");
        state.paused = paused;
        if paused {
            state.live.clear();
            state.finish_live.clear();
            state.preroll.clear();
            state.preroll_bytes = 0;
        }
    }
    pub(crate) fn take_wake(&self) -> Vec<Vec<u8>> {
        let mut state = self.inner.lock().expect("standby tap lock poisoned");
        if state.promoted || state.finish_mode {
            return Vec::new();
        }
        state.live.drain(..).collect()
    }
}

#[cfg(target_os = "linux")]
impl StandbyTap {
    pub(crate) fn take_live(&self) -> Vec<Vec<u8>> {
        let mut state = self.inner.lock().expect("standby tap lock poisoned");
        state.live.drain(..).collect()
    }
    fn promote(&self) -> Vec<Vec<u8>> {
        let mut state = self.inner.lock().expect("standby tap lock poisoned");
        // Atomically switch live ownership to dictation. Outstanding wake
        // frames are already represented in the pre-roll, not new audio.
        state.promoted = true;
        state.live.clear();
        state.preroll_bytes = 0;
        state.preroll.drain(..).collect()
    }
}

/// Handle to an armed standby capture (voice activation). Dropping-free:
/// call `stop` to tear the microphone stream down.
#[cfg(target_os = "linux")]
pub struct StandbyCaptureHandle {
    inner: Option<LinuxPendingCapture>,
    pub tap: StandbyTap,
}

#[cfg(target_os = "linux")]
impl StandbyCaptureHandle {
    pub async fn stop(mut self) {
        if let Some(pending) = self.inner.take() {
            let boxed: Box<dyn openless_core::PendingAudioCapture> = Box::new(pending);
            let _ = boxed.discard().await;
        }
    }
    #[cfg(feature = "local-asr")]
    pub(crate) fn into_pending(mut self) -> Box<dyn openless_core::PendingAudioCapture> {
        Box::new(self.inner.take().expect("standby capture already consumed"))
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct LinuxRecordingOptions {
    preferred_device_name: Option<String>,
    recordings_dir: Option<std::path::PathBuf>,
    require_archive: bool,
    mute_during_recording: bool,
    audio_processing: openless_core::AudioProcessingConfig,
    archive_processed: bool,
    archive_raw: bool,
    aec_reference_device_name: String,
}

#[cfg(target_os = "linux")]
struct LinuxAudioThreadArgs {
    preferred_device_name: Option<String>,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    writer: Option<Arc<std::sync::Mutex<LinuxWavWriter>>>,
    write_processed: bool,
    raw_writer: Option<Arc<std::sync::Mutex<LinuxWavWriter>>>,
    far_end: Option<openless_core::FarEndQueue>,
    audio_processing: openless_core::AudioProcessingConfig,
    stop: Arc<std::sync::atomic::AtomicBool>,
    runtime_error: Arc<std::sync::Mutex<Option<BackendError>>>,
    startup: std::sync::mpsc::SyncSender<Result<(), BackendError>>,
}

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
        receiver: std::sync::mpsc::Receiver<RawAudioFrame>,
    ) -> Result<Self, BackendError> {
        let started = std::time::Instant::now();
        let join_handle = std::thread::Builder::new()
            .name("openless-linux-audio-processor".to_string())
            .spawn(move || {
                let mut processor = openless_core::AudioProcessor::new(processing);
                if let Some(queue) = far_end {
                    processor.attach_far_end(queue);
                }
                // Hot path: log each archive-write failure kind once per
                // recording instead of once per audio frame.
                let mut logged_raw_write_failure = false;
                let mut logged_archive_write_failure = false;
                let mut write_raw =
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
                            if !logged_raw_write_failure {
                                logged_raw_write_failure = true;
                                log::warn!("Linux raw recording write failed: {error}");
                            }
                        }
                    };
                while let Ok(frame) = receiver.recv() {
                    if crate::session_lifecycle::capture_blocked() { break; }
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
                                    if !logged_archive_write_failure {
                                        logged_archive_write_failure = true;
                                        log::warn!("Linux recording archive write failed: {error}");
                                    }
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
                            if !logged_archive_write_failure {
                                log::warn!("Linux recording archive write failed: {error}");
                            }
                        }
                    }
                    let _ =
                        progress.publish_level(started.elapsed().as_millis() as u64, chunk.level);
                }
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

#[cfg(target_os = "linux")]
impl LinuxCpalRecorder {
    /// Arm a standby (voice-activation) capture whose frames are also
    /// duplicated into `tap` for wake/finish phrase recognition.
    pub fn arm_standby(
        &self,
        request: openless_core::CaptureStartRequest,
        tap: StandbyTap,
    ) -> Result<StandbyCaptureHandle, BackendError> {
        let mut pending = LinuxPendingCapture::arm(self.clone(), request, false)?;
        pending.tap_frames = Some(tap.clone());
        pending.start_tap_forwarder();
        Ok(StandbyCaptureHandle {
            inner: Some(pending),
            tap,
        })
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
        Ok(Box::new(LinuxPendingCapture::arm(self.clone(), request, false)?))
    }


    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let preferred_device_name = context
            .recording
            .microphone_device_name
            .clone()
            .or_else(|| self.preferred_device_name.clone());
        let smart_microphone = context.recording.smart_microphone.clone();
        let mute_during_recording = context.recording.mute_during_recording;
        let audio_processing = context.recording.audio_processing;
        let recordings_dir = self.recordings_dir.clone();
        let require_archive =
            context.output_target == openless_core::DictationOutputTarget::QuickNote;
        let archive_processed = context.recording.archive_processed;
        let archive_raw = context.recording.archive_raw;
        let aec_reference_device_name = context.recording.aec_reference_device_name.clone();
        Box::pin(async move {
            #[cfg(target_os = "linux")]
            {
                tokio::task::spawn_blocking(move || {
                    let references = crate::dictation_references::Lease::start(session_id,
                        context.dictation_references_enabled && context.insertion.enabled
                            && context.output_target == openless_core::DictationOutputTarget::ForegroundApp);
                    let options = LinuxRecordingOptions {
                        preferred_device_name: preferred_device_name.clone(),
                        recordings_dir,
                        require_archive,
                        mute_during_recording,
                        audio_processing,
                        archive_processed,
                        archive_raw,
                        aec_reference_device_name,
                    };
                    let recording = if smart_microphone.enabled {
                        match smart_mic::start_linux_smart_mic_recording(
                            session_id,
                            options.clone(),
                            smart_microphone,
                            Arc::clone(&consumer),
                            Arc::clone(&progress),
                        )? {
                            smart_mic::LinuxSmartMicStartOutcome::Started(recording) => recording,
                            smart_mic::LinuxSmartMicStartOutcome::FallbackToStandard {
                                total_count,
                            } => {
                                let recording = start_linux_recording(session_id, options, consumer, progress.clone(), None)?;
                                let _ = progress.publish(openless_core::RecordingEvent::SmartMic(
                                    openless_core::SmartMicStatus::standard_fallback(
                                        preferred_device_name,
                                        total_count,
                                    ),
                                ));
                                recording
                            }
                        }
                    } else {
                        start_linux_recording(session_id, options, consumer, progress, None)?
                    };
                    Ok(Box::new(ReferenceRecording { recording: Some(recording), references }) as Box<dyn ActiveRecording>)
                })
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Internal,
                        format!("Linux recorder startup task failed: {error}"),
                    )
                })?
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (session_id, preferred_device_name, smart_microphone, consumer, progress);
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Linux cpal recorder is unavailable on this target",
                ))
            }
        })
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct LinuxPendingCapture {
    recorder: LinuxCpalRecorder,
    device: Option<String>,
    system_echo: bool,
    stop: Arc<std::sync::atomic::AtomicBool>,
    runtime_error: Arc<std::sync::Mutex<Option<BackendError>>>,
    reference_slot: EchoSlot,
    thread: Option<JoinHandle<()>>,
    frames: Option<std::sync::mpsc::Receiver<RawAudioFrame>>,
    startup: Option<std::sync::mpsc::Receiver<Result<(), BackendError>>>,
    /// Set for standby (voice-activation) captures: a forwarder thread
    /// drains raw frames into the tap until promotion takes `frames`.
    tap_frames: Option<StandbyTap>,
    tap_thread: Option<JoinHandle<()>>,
    relisten_thread: Option<JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl LinuxPendingCapture {
    fn arm(
        recorder: LinuxCpalRecorder,
        request: openless_core::CaptureStartRequest,
        passive: bool,
    ) -> Result<Self, BackendError> {
        let device = request
            .microphone_device_name
            .or_else(|| recorder.preferred_device_name.clone());
        let system_echo = request.audio_processing.echo_cancellation_enabled;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let capture_guard=crate::session_lifecycle::admit_capture(&stop)?;
        let runtime_error = Arc::new(std::sync::Mutex::new(None));
        let reference_slot = EchoSlot::default();
        let (frame_tx, frames) = sync_channel(AUDIO_PROCESSING_QUEUE_CAPACITY);
        let (startup_tx, startup) = sync_channel(1);
        let (thread_stop, thread_error, thread_reference, thread_device) = (
            stop.clone(),
            runtime_error.clone(),
            reference_slot.clone(),
            device.clone(),
        );
        let thread = std::thread::Builder::new()
            .name("openless-linux-armed-mic".into())
            .spawn(move || {
                let _capture=capture_guard;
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
            tap_frames: None,
            tap_thread: None,
            relisten_thread: None,
        })
    }

    fn signal_stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }

    /// Start draining raw frames into the standby tap (voice activation).
    /// Takes ownership of the frame receiver; promotion later replays the
    /// tap pre-roll instead of the live channel.
    fn start_tap_forwarder(&mut self) {
        let Some(tap) = self.tap_frames.clone() else {
            return;
        };
        let Some(frames) = self.frames.take() else {
            return;
        };
        let stop = self.stop.clone();
        self.tap_thread = std::thread::Builder::new()
            .name("openless-linux-standby-tap".into())
            .spawn(move || {
                while let Ok(frame) = frames.recv() {
                    if stop.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    tap.push_frame(&frame);
                }
            })
            .ok();
    }
}

#[cfg(test)]
mod meter_lease_tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn standby_is_bounded_and_wake_cannot_steal_dictation_frames() {
        let tap = super::StandbyTap::default();
        let frame = super::RawAudioFrame {
            captured_at: std::time::Instant::now(),
            samples: vec![0.25; 320],
            channels: 1,
            input_sample_rate: 16_000,
        };
        for _ in 0..200 {
            tap.push_frame(&frame);
        }
        assert_eq!(tap.take_wake().len(), super::AUDIO_PROCESSING_QUEUE_CAPACITY);
        tap.set_paused(true);
        tap.set_paused(false);
        tap.push_frame(&frame);
        tap.set_finish_mode(true);
        assert_eq!(tap.promote().len(), 1);
        assert!(tap.take_live().is_empty());
        tap.push_frame(&frame);
        assert_eq!(tap.take_finish_live().len(), 1);
        tap.set_finish_mode(false);
        assert!(tap.take_wake().is_empty());
        assert_eq!(tap.take_live().len(), 1);
    }

    #[test]
    fn mute_during_recording_off_never_attempts_a_mute_write() {
        // Both switches off: no mute write on start (and no guard exists
        // to restore on stop). An already-stopped startup also skips it.
        assert!(!super::mute_configured(false, false));
        assert!(!super::mute_configured(false, true));
        assert!(!super::mute_configured(true, true));
        assert!(super::mute_configured(true, false));
    }

    #[test]
    fn idle_or_expired_meters_cannot_hold_or_reopen_capture() {
        let now=std::time::Instant::now();let deadline=now+super::METER_LEASE;
        assert!(super::meter_live(deadline,now,false));
        assert!(!super::meter_live(deadline,deadline,false));
        assert!(!super::meter_live(deadline,now,true));
    }
}
#[cfg(target_os = "linux")]
pub struct MicrophoneMonitor {
    capture: LinuxPendingCapture,
    meter: Option<JoinHandle<()>>,
    lease: Arc<std::sync::Mutex<std::time::Instant>>,
}
const METER_LEASE: std::time::Duration = std::time::Duration::from_secs(5);
fn meter_live(deadline: std::time::Instant, now: std::time::Instant, stopped: bool) -> bool { !stopped && now < deadline }

/// Pure decision for `start_linux_recording`'s mute gate: mute is
/// configured only when the caller opted in via `mute_during_recording`
/// and the recording was not already stopped during worker startup.
/// This is configuration only; it does not claim a write was executed.
fn mute_configured(mute_during_recording: bool, already_stopped: bool) -> bool {
    mute_during_recording && !already_stopped
}

#[cfg(target_os = "linux")]
impl MicrophoneMonitor {
    pub fn renew(&self) -> bool {
        let mut deadline=self.lease.lock().unwrap();let now=std::time::Instant::now();
        if !meter_live(*deadline,now,self.capture.stop.load(std::sync::atomic::Ordering::Acquire)) { return false; }
        *deadline=now+METER_LEASE;true
    }
    pub fn start(
        device: Option<String>,
        publish: impl Fn(f32) + Send + 'static,
    ) -> Result<Self, BackendError> {
        let mut capture = LinuxPendingCapture::arm(
            LinuxCpalRecorder::default(),
            openless_core::CaptureStartRequest {
                press_id: 0,
                pressed_at: std::time::Instant::now(),
                microphone_device_name: device,
                smart_microphone: Default::default(),
                low_latency: false,
                pre_roll_ms: 0,
                audio_processing: Default::default(),
            },
            true,
        )?;
        capture
            .startup
            .take()
            .expect("monitor startup channel")
            .recv_timeout(std::time::Duration::from_secs(4))
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("open microphone monitor: {error}"),
                )
            })??;
        let frames = capture.frames.take().expect("monitor frame channel");
        let stop = capture.stop.clone();
        let capture_thread = capture
            .thread
            .as_ref()
            .expect("monitor capture thread")
            .thread()
            .clone();
        let lease=Arc::new(std::sync::Mutex::new(std::time::Instant::now()+METER_LEASE));
        let worker_lease=lease.clone();
        let meter = std::thread::Builder::new()
            .name("openless-mic-meter".into())
            .spawn(move || {
                let mut last = None::<std::time::Instant>;
                loop {
                    let now=std::time::Instant::now();let deadline=*worker_lease.lock().unwrap();
                    if !meter_live(deadline,now,stop.load(std::sync::atomic::Ordering::Acquire)) { break; }
                    let frame=match frames.recv_timeout(deadline.saturating_duration_since(now).min(std::time::Duration::from_millis(100))) {
                        Ok(frame)=>frame,Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>continue,Err(_)=>break,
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
        if self.thread.is_some() {
            self.signal_stop();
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
        Box::pin(async move {
            let preferred_device_name = context
                .recording
                .microphone_device_name
                .clone()
                .or_else(|| self.recorder.preferred_device_name.clone());
            if context.recording.smart_microphone.enabled
                || self.device != preferred_device_name
                || self.system_echo != context.recording.audio_processing.echo_cancellation_enabled
            {
                let recorder = self.recorder.clone();
                self.discard().await?;
                return recorder
                    .start(session_id, context, consumer, progress)
                    .await;
            }
            let options = LinuxRecordingOptions {
                preferred_device_name,
                recordings_dir: self.recorder.recordings_dir.clone(),
                require_archive: context.output_target
                    == openless_core::DictationOutputTarget::QuickNote,
                mute_during_recording: context.recording.mute_during_recording,
                audio_processing: context.recording.audio_processing,
                archive_processed: context.recording.archive_processed,
                archive_raw: context.recording.archive_raw,
                aec_reference_device_name: context.recording.aec_reference_device_name.clone(),
            };
            tokio::task::spawn_blocking(move || {
                let references = crate::dictation_references::Lease::start(session_id,
                    context.dictation_references_enabled && context.insertion.enabled
                        && context.output_target == openless_core::DictationOutputTarget::ForegroundApp);
                let pending = *self;
                // Standby (voice-activation) captures replay their tap
                // pre-roll into the dictation consumer before live frames.
                if let Some(tap) = pending.tap_frames.clone() {
                    let preroll: Vec<u8> = tap.promote().concat();
                    if !preroll.is_empty() {
                        consumer.consume_pcm_chunk(&preroll);
                    }
                }
                let recording = start_linux_recording(session_id, options, consumer, progress, Some(pending))?;
                Ok(Box::new(ReferenceRecording { recording: Some(recording), references }) as Box<dyn ActiveRecording>)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("commit Linux microphone: {error}"),
                )
            })?
        })
    }

    fn discard(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        self.signal_stop();
        let thread = self.thread.take();
        let tap_thread = self.tap_thread.take();
        Box::pin(async move {
            if let Some(tap_thread) = tap_thread {
                let _ = tap_thread.join();
            }
            tokio::task::spawn_blocking(move || thread.map(JoinHandle::join))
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
struct ReferenceRecording {
    recording: Option<Box<dyn ActiveRecording>>,
    references: Option<crate::dictation_references::Lease>,
}
#[cfg(target_os = "linux")]
impl Drop for ReferenceRecording {
    fn drop(&mut self) { self.references.take(); }
}
#[cfg(target_os = "linux")]
impl ActiveRecording for ReferenceRecording {
    fn archive(&self) -> Option<Arc<dyn openless_core::RecordingArchive>> { self.recording.as_ref()?.archive() }
    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        let recording = self.recording.take().expect("recording owned until stop");
        let references = self.references.take();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || { if let Some(references) = references { references.stop(); } })
                .await.map_err(|e| BackendError::new(BackendErrorCode::Internal, e.to_string()))?;
            recording.stop().await
        })
    }
}

#[cfg(target_os = "linux")]
struct LinuxActiveRecording {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    runtime_error: Arc<std::sync::Mutex<Option<BackendError>>>,
    archive: Option<Arc<LinuxRecordingArchive>>,
    mute: Option<crate::audio_mute::AudioMuteGuard>,
    media: Option<crate::mpris::MediaLease>,
    reference: Option<ReferenceCapture>,
    processor: Option<AudioProcessingWorker>,
}

impl Drop for LinuxActiveRecording {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
        self.media.take();
        drop(self.mute.take());
        drop(self.reference.take());
    }
}

#[cfg(any(target_os = "linux", test))]
mod archive;
#[cfg(target_os = "linux")]
mod smart_mic;
#[cfg(target_os = "linux")]
use archive::LinuxRecordingArchive;

#[cfg(target_os = "linux")]
impl ActiveRecording for LinuxActiveRecording {
    fn archive(&self) -> Option<Arc<dyn openless_core::RecordingArchive>> {
        self.archive
            .as_ref()
            .map(|archive| Arc::clone(archive) as Arc<dyn openless_core::RecordingArchive>)
    }

    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        // End the output lease when capture stops, not when the audio processor,
        // reference stream or a retained stop future is finally dropped.
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
        self.media.take();
        let mute = self.mute.take();
        Box::pin(async move {
            let thread = self.thread.take();
            let processor = self.processor.take();
            let runtime_error = Arc::clone(&self.runtime_error);
            tokio::task::spawn_blocking(move || {
                drop(mute);
                if let Some(thread) = thread {
                    thread.join().map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::Platform,
                            "Linux recorder thread panicked while stopping",
                        )
                    })?;
                }
                if let Some(processor) = processor {
                    processor.finish()?;
                }
                runtime_error
                    .lock()
                    .expect("Linux recorder error lock poisoned")
                    .take()
                    .map_or(Ok(()), Err)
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
fn start_linux_recording(
    session_id: SessionId,
    options: LinuxRecordingOptions,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    pending: Option<LinuxPendingCapture>,
) -> Result<Box<dyn ActiveRecording>, BackendError> {
    use std::sync::atomic::AtomicBool;

    let LinuxRecordingOptions {
        preferred_device_name,
        recordings_dir,
        require_archive,
        mute_during_recording,
        audio_processing,
        archive_processed,
        archive_raw,
        aec_reference_device_name,
    } = options;

    let far_end = if !audio_processing.echo_cancellation_enabled
        && audio_processing.enhancement_enabled
        && audio_processing.dsp.aec_mode != openless_core::AecMode::Off
        && aec_reference_device_name != "off"
    {
        Some(openless_core::FarEndQueue::default())
    } else {
        None
    };
    let reference_queue = far_end.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let capture_guard=if pending.is_none(){Some(crate::session_lifecycle::admit_capture(&stop)?)}else{
        if crate::session_lifecycle::capture_blocked(){return Err(BackendError::new(BackendErrorCode::Cancelled,"Capture promotion was suspended"));}None
    };
    let runtime_error = Arc::new(std::sync::Mutex::new(None));
    let (startup_tx, startup_rx) = std::sync::mpsc::sync_channel(1);
    let stop_for_thread = Arc::clone(&stop);
    let runtime_error_for_thread = Arc::clone(&runtime_error);
    let CreatedArchives {writer, archive, raw_writer} = create_archives(
        session_id, recordings_dir, require_archive, archive_processed, archive_raw,
    )?;
    let (thread, stop, runtime_error, processor, startup_rx) = if let Some(mut pending) = pending {
        // Standby captures drain live frames into the tap; recreate the
        // frame channel so the mic thread keeps feeding the processor.
        let frames_rx = match pending.frames.take() {
            Some(rx) => rx,
            None => {
                let tap = pending.tap_frames.clone().unwrap_or_default();
                let (tx, rx) = sync_channel(AUDIO_PROCESSING_QUEUE_CAPACITY);
                let forward_stop = Arc::clone(&pending.stop);
                if let Some(thread) = pending.relisten_thread.take() {
                    let _ = thread.join();
                }
                pending.relisten_thread = std::thread::Builder::new()
                    .name("openless-linux-standby-relisten".into())
                    .spawn(move || {
                        while !forward_stop.load(std::sync::atomic::Ordering::Acquire) {
                            for pcm in tap.take_live() {
                                let samples: Vec<f32> = pcm
                                    .as_chunks::<2>()
                                    .0
                                    .iter()
                                    .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                                    .collect();
                                if tx
                                    .send(RawAudioFrame {
                                        captured_at: std::time::Instant::now(),
                                        samples,
                                        channels: 1,
                                        input_sample_rate: 16_000,
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                    })
                    .ok();
                rx
            }
        };
        let processor = AudioProcessingWorker::start(
            audio_processing,
            consumer,
            progress,
            writer,
            archive_processed,
            raw_writer,
            far_end,
            Arc::clone(&pending.reference_slot),
            frames_rx,
        )?;
        (
            pending.thread.take().expect("pending microphone thread"),
            Arc::clone(&pending.stop),
            Arc::clone(&pending.runtime_error),
            Some(processor),
            pending.startup.take().expect("pending startup"),
        )
    } else {
        let thread = std::thread::Builder::new()
            .name("openless-linux-recorder".to_string())
            .spawn(move || {
                let _capture=capture_guard;
                if stop_for_thread.load(std::sync::atomic::Ordering::Acquire){return;}
                run_audio_thread(LinuxAudioThreadArgs {
                    preferred_device_name,
                    consumer,
                    progress,
                    writer,
                    write_processed: archive_processed,
                    raw_writer,
                    far_end,
                    audio_processing,
                    stop: stop_for_thread,
                    runtime_error: runtime_error_for_thread,
                    startup: startup_tx,
                });
            })
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("failed to spawn Linux recorder thread: {error}"),
                )
            })?;

        (thread, stop, runtime_error, None, startup_rx)
    };
    match startup_rx.recv_timeout(std::time::Duration::from_secs(10)) {
        Ok(Ok(())) => {
            // Neither media discovery nor sink control is part of ordinary capture.
            // Configuration only: whether mute is requested here. A write
            // is recorded (boolean + tool type) only at the actual
            // wpctl/pactl command in audio_mute.
            let mute_configured = mute_configured(
                mute_during_recording,
                stop.load(std::sync::atomic::Ordering::Acquire),
            );
            let (media, mute) = if mute_configured {
                let media = crate::mpris::MediaLease::start(&stop);
                let mute = match crate::audio_mute::AudioMuteGuard::activate() {
                    Ok(guard) => Some(guard),
                    Err(error) => {
                        log::warn!(
                            "[audio-mute] failed to mute output; capture continues: {error}"
                        );
                        None
                    }
                };
                (media, mute)
            } else {
                (None, None)
            };
            let reference = reference_queue.and_then(|queue| {
                let preferred =
                    (!aec_reference_device_name.is_empty()).then_some(aec_reference_device_name);
                match start_reference_capture(preferred, queue) {
                    Ok(capture) => Some(capture),
                    Err(error) => {
                        log::warn!(
                            "[aec] speaker reference unavailable; continuing without it: {}",
                            error.message
                        );
                        None
                    }
                }
            });
            Ok(Box::new(LinuxActiveRecording {
                media,
                stop,
                thread: Some(thread),
                runtime_error,
                archive,
                mute,
                reference,
                processor,
            }))
        }
        Ok(Err(error)) => {
            let _ = thread.join();
            crate::notifications::publish(if error.code == BackendErrorCode::PermissionDenied { crate::notifications::Notice::AuthorizationFailed } else { crate::notifications::Notice::DeviceLost });
            Err(error)
        }
        Err(error) => {
            stop.store(true, std::sync::atomic::Ordering::Release);
            thread.thread().unpark();
            let _ = thread.join();
            Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("Linux recorder startup did not complete: {error}"),
            ))
        }
    }
}

#[cfg(target_os = "linux")]
fn run_audio_thread(args: LinuxAudioThreadArgs) {
    let LinuxAudioThreadArgs {
        preferred_device_name,
        consumer,
        progress,
        writer,
        write_processed,
        raw_writer,
        far_end,
        audio_processing,
        stop,
        runtime_error,
        startup,
    } = args;
    let reference_slot = Arc::new(std::sync::Mutex::new(None));
    let (frame_tx, frame_rx) = sync_channel(AUDIO_PROCESSING_QUEUE_CAPACITY);
    let processor = match AudioProcessingWorker::start(
        audio_processing,
        consumer,
        progress,
        writer,
        write_processed,
        raw_writer,
        far_end,
        Arc::clone(&reference_slot),
        frame_rx,
    ) {
        Ok(worker) => worker,
        Err(error) => {
            let _ = startup.send(Err(error));
            return;
        }
    };
    let result = open_audio_stream(
        preferred_device_name.as_deref(),
        &frame_tx,
        &stop,
        &runtime_error,
        &reference_slot,
        audio_processing.echo_cancellation_enabled,
        false,
    );
    match result {
        Ok(streams) => {
            let _ = startup.send(Ok(()));
            wait_for_stop(streams, &stop, &reference_slot);
        }
        Err(error) => {
            let _ = startup.send(Err(error));
        }
    }
    drop(frame_tx);
    let _ = processor.finish();
}

#[cfg(target_os = "linux")]
type EchoSlot = Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>;

#[cfg(target_os = "linux")]
fn open_audio_stream(
    preferred_device_name: Option<&str>,
    frame_tx: &SyncSender<RawAudioFrame>,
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
    // Enumerate hosts once and share one first-frame deadline across all
    // backends, instead of re-probing hosts and re-waiting up to 2s per
    // backend before the microphone is considered open.
    let hosts = cpal::available_hosts();
    let first_frame_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    for backend in audio_backend_order() {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        if !passive && std::time::Instant::now() >= first_frame_deadline {
            break;
        }
        let Some(host_id) = hosts
            .iter()
            .copied()
            .find(|id| id.name().eq_ignore_ascii_case(backend))
        else {
            continue;
        };
        let host = match cpal::host_from_id(host_id) {
            Ok(host) => host,
            Err(error) => {
                result = Err(classify_audio_error(
                    &format!("initialize {backend} backend"),
                    error.to_string(),
                ));
                log::warn!("{backend} audio backend unavailable: {error}");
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
            first_frame_deadline,
        ) {
            Ok(stream) => return Ok(stream),
            Err(error) if error.code == BackendErrorCode::PermissionDenied => return Err(error),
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
    let capture_guard=crate::session_lifecycle::admit_capture(&stop)?;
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
                        if let Err(error) = stream.play() {
                            last_error = Some(classify_audio_error(
                                "start loopback stream",
                                error.to_string(),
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
                            error.to_string(),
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

    match startup_rx.recv_timeout(std::time::Duration::from_secs(3)) {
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
            let _ = thread.join();
            Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("AEC reference startup did not complete: {error}"),
            ))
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
    frame_tx: &SyncSender<RawAudioFrame>,
    stop: &Arc<std::sync::atomic::AtomicBool>,
    runtime_error: &Arc<std::sync::Mutex<Option<BackendError>>>,
    reference_slot: &Arc<std::sync::Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
    echo_cancellation_enabled: bool,
    passive: bool,
    first_frame_deadline: std::time::Instant,
) -> Result<LinuxAudioStreams, BackendError> {
    let mut device = select_input_device(host, preferred_device_name).map_err(|error| {
        BackendError::new(error.code, format!("{backend} backend: {}", error.message))
    })?;
    set_monitor_passive(&mut device, passive);
    let (stream, gate) = try_start_microphone_stream(&device, backend, frame_tx, stop, runtime_error)?;
    // Passive settings meters may not receive data until another client is active.
    let first_frame_wait = first_frame_deadline.saturating_duration_since(std::time::Instant::now());
    gate.commit(frame_tx, stop, passive, first_frame_wait)?;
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
        .map_err(|error| classify_audio_error("enumerate playback monitors", error.to_string()))?;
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
    let supported = device.default_input_config().map_err(|error| {
        classify_audio_error("default playback monitor config", error.to_string())
    })?;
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
        .map_err(|error| classify_audio_error("start playback monitor", error.to_string()))?;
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

// CPAL may call back inside play(). Keep each candidate's prefix private until
// play succeeds; a rejected candidate must never reach the next one's consumer.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct StartupPrefix {
    frames: Vec<RawAudioFrame>,
    error: Option<BackendError>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct InputStartup {
    prefix: std::sync::Mutex<StartupPrefix>,
    first: std::sync::Condvar,
    live: std::sync::atomic::AtomicBool,
}

#[cfg(target_os = "linux")]
impl InputStartup {
    fn push(&self, tx: &SyncSender<RawAudioFrame>, frame: RawAudioFrame) -> Result<(), TrySendError<RawAudioFrame>> {
        use std::sync::atomic::Ordering::Acquire;
        if frame.samples.is_empty() { return Ok(()); }
        if !self.live.load(Acquire) {
            let mut prefix = self.prefix.lock().expect("input startup lock poisoned");
            if !self.live.load(Acquire) {
                if prefix.frames.len() >= AUDIO_PROCESSING_QUEUE_CAPACITY {
                    prefix.error.get_or_insert_with(|| BackendError::new(
                        BackendErrorCode::Platform, "Linux microphone startup queue overflow",
                    ));
                    return Ok(());
                }
                prefix.frames.push(frame);
                if prefix.frames.len() == 1 { self.first.notify_one(); }
                return Ok(());
            }
        }
        tx.try_send(frame)
    }

    fn commit(&self, tx: &SyncSender<RawAudioFrame>, stop: &std::sync::atomic::AtomicBool,
              passive: bool, timeout: std::time::Duration) -> Result<(), BackendError> {
        use std::sync::atomic::Ordering::{Acquire, Release};
        let deadline = std::time::Instant::now() + timeout;
        let mut prefix = self.prefix.lock().expect("input startup lock poisoned");
        while !passive && prefix.frames.is_empty() && prefix.error.is_none() && !stop.load(Acquire) {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Err(BackendError::new(BackendErrorCode::Platform, "Timed out waiting for microphone audio"));
            }
            prefix = self.first.wait_timeout(prefix, remaining.min(std::time::Duration::from_millis(25)))
                .expect("input startup lock poisoned").0;
        }
        if stop.load(Acquire) {
            return Err(BackendError::new(BackendErrorCode::InvalidState, "Microphone startup cancelled"));
        }
        if let Some(error) = prefix.error.take() {
            return Err(error);
        }
        for frame in prefix.frames.drain(..) {
            tx.try_send(frame).map_err(|_| {
                stop.store(true, Release);
                BackendError::new(BackendErrorCode::Platform, "Cannot queue microphone startup audio")
            })?;
        }
        self.live.store(true, Release);
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod input_startup_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    fn frame(samples: &[f32]) -> RawAudioFrame {
        RawAudioFrame {
            captured_at: Instant::now(), samples: samples.to_vec(), channels: 1,
            input_sample_rate: 16_000,
        }
    }

    #[test]
    fn first_frame_keeps_play_prefix_in_order_and_isolates_failed_candidate() {
        let (tx, rx) = sync_channel(3);
        let stop = AtomicBool::new(false);
        InputStartup::default().push(&tx, frame(&[-1.0])).unwrap();
        let gate = InputStartup::default();
        gate.push(&tx, frame(&[0.0; 160])).unwrap();
        gate.push(&tx, frame(&[0.75, -0.75])).unwrap();
        assert!(rx.try_recv().is_err());
        gate.commit(&tx, &stop, false, Duration::ZERO).unwrap();
        gate.push(&tx, frame(&[0.25])).unwrap();
        assert_eq!(rx.try_recv().unwrap().samples, vec![0.0; 160]);
        assert_eq!(rx.try_recv().unwrap().samples, vec![0.75, -0.75]);
        assert_eq!(rx.try_recv().unwrap().samples, vec![0.25]);
    }

    #[test]
    fn first_frame_requires_successful_enqueue_and_honours_cancel() {
        let (tx, rx) = sync_channel(1);
        let stop = AtomicBool::new(false);
        let gate = InputStartup::default();
        gate.push(&tx, frame(&[])).unwrap();
        assert!(gate.commit(&tx, &stop, false, Duration::ZERO).is_err());
        gate.push(&tx, frame(&[0.0])).unwrap();
        assert!(gate.commit(&tx, &AtomicBool::new(true), false, Duration::ZERO).is_err());
        assert!(rx.try_recv().is_err());
        drop(rx);
        assert!(gate.commit(&tx, &stop, false, Duration::ZERO).is_err());
        assert!(!gate.live.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn first_frame_rejects_overflow_without_leaking_prefix() {
        let (tx, rx) = sync_channel(AUDIO_PROCESSING_QUEUE_CAPACITY);
        let gate = InputStartup::default();
        for _ in 0..=AUDIO_PROCESSING_QUEUE_CAPACITY {
            gate.push(&tx, frame(&[0.5])).unwrap();
        }
        assert!(gate.commit(&tx, &AtomicBool::new(false), false, Duration::ZERO).is_err());
        assert!(rx.try_recv().is_err());
    }
}

#[cfg(target_os = "linux")]
fn try_start_microphone_stream(
    device: &cpal::Device,
    backend: &str,
    frame_tx: &SyncSender<RawAudioFrame>,
    stop: &Arc<std::sync::atomic::AtomicBool>,
    runtime_error: &Arc<std::sync::Mutex<Option<BackendError>>>,
) -> Result<(cpal::Stream, Arc<InputStartup>), BackendError> {
    use cpal::traits::{DeviceTrait, StreamTrait};

    let mut native = None;
    let mut start = |supported: cpal::SupportedStreamConfig| -> Result<_, BackendError> {
        let gate = Arc::new(InputStartup::default());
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
            Arc::clone(&gate),
        )?;
        stream
            .play()
            .map_err(|error| classify_audio_error("start input stream", error.to_string()))?;
        log::info!(
            "[audio] capture started backend={backend} device={} format={:?} rate={}Hz channels={}",
            device,
            supported.sample_format(),
            supported.sample_rate(),
            usize::from(supported.channels()),
        );
        Ok((stream, gate))
    };
    let initial_error = match device.default_input_config() {
        Ok(config) => {
            native = Some(config);
            match start(config) {
                Ok(stream) => return Ok(stream),
                Err(error) if error.code == BackendErrorCode::PermissionDenied => {
                    return Err(error)
                }
                Err(error) => error,
            }
        }
        Err(error) => classify_audio_error("default input config", error.to_string()),
    };
    if initial_error.code == BackendErrorCode::PermissionDenied {
        return Err(initial_error);
    }
    let ranges = match device.supported_input_configs() {
        Ok(ranges) => ranges,
        Err(_) => return Err(initial_error),
    };
    try_input_candidates(
        native_input_alternatives(native.as_ref(), ranges),
        initial_error,
        &mut start,
    )
}

#[cfg(target_os = "linux")]
fn try_input_candidates<T, U>(
    candidates: impl IntoIterator<Item = T>,
    mut last_error: BackendError,
    mut start: impl FnMut(T) -> Result<U, BackendError>,
) -> Result<U, BackendError> {
    for candidate in candidates {
        match start(candidate) {
            Ok(stream) => return Ok(stream),
            Err(error) if error.code == BackendErrorCode::PermissionDenied => return Err(error),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

#[cfg(target_os = "linux")]
fn native_input_alternatives(
    default: Option<&cpal::SupportedStreamConfig>,
    ranges: impl IntoIterator<Item = cpal::SupportedStreamConfigRange>,
) -> Vec<cpal::SupportedStreamConfig> {
    let native_rate = default.map(|config| config.sample_rate());
    let mut candidates = Vec::new();
    for range in ranges {
        let min = range.min_sample_rate();
        let max = range.max_sample_rate();
        for rate in [native_rate.unwrap_or(max).clamp(min, max), min, max] {
            let candidate = range.with_sample_rate(rate);
            let same = |other: &cpal::SupportedStreamConfig| {
                other.config() == candidate.config()
                    && other.sample_format() == candidate.sample_format()
            };
            if !default.is_some_and(same) && !candidates.iter().any(same) {
                candidates.push(candidate);
            }
        }
    }
    candidates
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
                        error_reference.invalidate();
                        log::warn!("[linux-audio] playback monitor stream error: {error}");
                    },
                    None,
                )
                .map_err(|error| classify_audio_error("build playback monitor", error.to_string()))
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
fn select_input_device(
    host: &cpal::Host,
    preferred_device_name: Option<&str>,
) -> Result<cpal::Device, BackendError> {
    use cpal::traits::HostTrait;

    if let Some(preferred) = preferred_device_name.filter(|name| !name.trim().is_empty()) {
        if let Some(default) = host
            .default_input_device()
            .filter(|device| device.to_string() == preferred)
        {
            return Ok(default);
        }
        let devices = host
            .input_devices()
            .map_err(|error| classify_audio_error("enumerate input devices", error.to_string()))?;
        let mut available: Vec<String> = Vec::new();
        for device in devices {
            let name = device.to_string();
            if name == preferred {
                return Ok(device);
            }
            available.push(name);
        }
        log::warn!(
            "preferred Linux microphone was not found; using the default device: {preferred}; available: {available:?}"
        );
    }
    let device = host.default_input_device().ok_or_else(|| {
        BackendError::new(
            BackendErrorCode::Platform,
            "no Linux microphone input device is available",
        )
    })?;
    log::info!("[audio] using input device: {}", device);
    Ok(device)
}

#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn build_input_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    input_sample_rate: u32,
    channels: usize,
    frame_tx: SyncSender<RawAudioFrame>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    runtime_error: Arc<std::sync::Mutex<Option<BackendError>>>,
    gate: Arc<InputStartup>,
) -> Result<cpal::Stream, BackendError> {
    use cpal::traits::DeviceTrait;

    macro_rules! make_stream {
        ($sample:ty, $to_f32:expr) => {{
            let frame_tx = frame_tx.clone();
            let stop_for_error = Arc::clone(&stop);
            let stop_for_callback = Arc::clone(&stop);
            let runtime_error_for_callback = Arc::clone(&runtime_error);
            let runtime_error_for_error = Arc::clone(&runtime_error);
            let audio_gate = Arc::clone(&gate);
            let error_gate = Arc::clone(&gate);
            device
                .build_input_stream::<$sample, _, _>(
                    *config,
                    move |data: &[$sample], info| {
                        if stop_for_callback.load(std::sync::atomic::Ordering::Acquire)
                        {
                            return;
                        }
                        let captured_at = capture_time(info);
                        let samples = data.iter().copied().map($to_f32).collect::<Vec<f32>>();
                        match audio_gate.push(&frame_tx, RawAudioFrame {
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
                        if stop_for_error.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        let error = classify_audio_error("input stream", error.to_string());
                        if !error_gate.live.load(std::sync::atomic::Ordering::Acquire) {
                            let mut prefix = error_gate.prefix.lock().expect("input startup lock poisoned");
                            if !error_gate.live.load(std::sync::atomic::Ordering::Acquire) {
                                prefix.error.get_or_insert(error);
                                error_gate.first.notify_one();
                                return;
                            }
                        }
                        crate::notifications::publish(if error.code == BackendErrorCode::PermissionDenied { crate::notifications::Notice::AuthorizationFailed } else { crate::notifications::Notice::DeviceLost });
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
                .map_err(|error| classify_audio_error("build input stream", error.to_string()))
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
        other => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!("unsupported Linux microphone sample format: {other:?}"),
        )),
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
                        match LinuxWavWriter::create(directory.join(format!("{session_id}.raw.wav")))
                        {
                            Ok((raw_writer, _raw_archive)) => Some(Arc::new(std::sync::Mutex::new(raw_writer))),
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
        file.write_all(&wav_header(0))?;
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

#[cfg(any(target_os = "linux", test))]
fn classify_audio_error(context: &str, message: String) -> BackendError {
    let lower = message.to_ascii_lowercase();
    let code =
        if lower.contains("permission") || lower.contains("denied") || lower.contains("authoriz") {
            BackendErrorCode::PermissionDenied
        } else {
            BackendErrorCode::Platform
        };
    BackendError::new(code, format!("Linux audio {context} failed: {message}"))
}

#[cfg(target_os = "linux")]
fn capture_time(info: &cpal::InputCallbackInfo) -> std::time::Instant {
    let now = std::time::Instant::now();
    let timestamp = info.timestamp();
    let delay = timestamp.callback.duration_since(timestamp.capture);
    now.checked_sub(delay).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_errors_keep_permission_and_platform_failures_distinct() {
        assert_eq!(
            classify_audio_error("start", "Permission denied".to_string()).code,
            BackendErrorCode::PermissionDenied
        );
        assert_eq!(
            classify_audio_error("start", "device disappeared".to_string()).code,
            BackendErrorCode::Platform
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn native_alternatives_preserve_channels_format_and_advertised_rates() {
        let range = cpal::SupportedStreamConfigRange::new(
            2,
            44_100,
            48_000,
            cpal::SupportedBufferSize::Unknown,
            cpal::SampleFormat::F32,
        );
        let native = range.with_sample_rate(48_000);
        let alternatives = native_input_alternatives(Some(&native), [range, range]);
        assert_eq!(alternatives.len(), 1);
        assert_eq!(alternatives[0].channels(), 2);
        assert_eq!(alternatives[0].sample_format(), cpal::SampleFormat::F32);
        assert_eq!(alternatives[0].sample_rate(), 44_100);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn candidates_stop_at_success_or_permission_failure() {
        let mut attempts = Vec::new();
        let result = try_input_candidates(
            [1, 2, 3],
            classify_audio_error("start", "failed".into()),
            |candidate| {
                attempts.push(candidate);
                if candidate == 2 {
                    Ok(candidate)
                } else {
                    Err(classify_audio_error("start", "failed".into()))
                }
            },
        );
        assert_eq!(result.unwrap(), 2);
        assert_eq!(attempts, [1, 2]);
        let mut attempts = 0;
        let result: Result<(), _> = try_input_candidates(
            [1, 2],
            classify_audio_error("start", "failed".into()),
            |_| {
                attempts += 1;
                Err(classify_audio_error("start", "permission denied".into()))
            },
        );
        assert_eq!(result.unwrap_err().code, BackendErrorCode::PermissionDenied);
        assert_eq!(attempts, 1);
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
