use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use openless_core::{
    select_participating_devices, AudioProcessingConfig, MicrophoneDevice as CoreMicrophoneDevice,
    SmartMicChannelSpec, SmartMicConfig, SmartMicMixer, SmartMicStatus,
};
use parking_lot::Mutex;

use super::{
    classify_build_stream_err, classify_default_config_err, native_input_alternatives,
    playback_reference, start_reference_stream, ArchiveTargets, AudioConsumer, RawTap,
    RecorderError, WavArchiveStatus, WavArchiveWriter, NEXT_CAPTURE_ID,
};

#[cfg_attr(
    target_os = "macos",
    path = "../../../macos/host/src/smart_mic_session.rs"
)]
#[cfg_attr(windows, path = "../../../windows/host/src/smart_mic_session.rs")]
mod session;

const SMART_MIC_QUEUE_CAPACITY: usize = 2048;

pub(crate) type SmartMicStatusHandler = Arc<dyn Fn(SmartMicStatus) + Send + Sync>;

/// One opened microphone stream owned by the capture owner thread.
/// Intentionally does not require `Send` because `cpal::Stream` is `!Send` on
/// macOS/Windows and must be paused and dropped on the thread that created it.
pub(crate) trait SmartMicStreamHandle {
    fn stop_and_release(self: Box<Self>);
}

struct CpalStreamHandle {
    stream: cpal::Stream,
    device_name: String,
}

impl SmartMicStreamHandle for CpalStreamHandle {
    fn stop_and_release(self: Box<Self>) {
        if let Err(err) = self.stream.pause() {
            log::warn!(
                "[smart-mic] pause stream failed for {}: {err}",
                self.device_name
            );
        }
        drop(self.stream);
        log::info!("[smart-mic] released stream for {}", self.device_name);
    }
}

pub(crate) type FrameCallback = Arc<dyn Fn(Vec<f32>, usize, u32, Instant) + Send + Sync>;
pub(crate) type ErrorCallback = Arc<dyn Fn(RecorderError) + Send + Sync>;

pub(crate) trait SmartMicDeviceBackend: Send + Sync + 'static {
    fn list_devices(&self) -> Result<Vec<CoreMicrophoneDevice>, RecorderError>;
    fn session_interrupted(&self) -> bool {
        false
    }
    fn open_stream(
        &self,
        device_name: &str,
        on_frame: FrameCallback,
        on_error: ErrorCallback,
    ) -> Result<Box<dyn SmartMicStreamHandle>, RecorderError>;
}

pub(crate) struct CpalSmartMicBackend;

impl SmartMicDeviceBackend for CpalSmartMicBackend {
    fn list_devices(&self) -> Result<Vec<CoreMicrophoneDevice>, RecorderError> {
        let host = cpal::default_host();
        let default_name = host
            .default_input_device()
            .and_then(|device| device.name().ok());
        let devices = host
            .input_devices()
            .map_err(|e| classify_default_config_err(format!("input_devices: {e}")))?;

        let mut result = Vec::new();
        for device in devices {
            let name = match device.name() {
                Ok(name) => name,
                Err(err) => {
                    log::warn!("[smart-mic] failed to read input device name: {err}");
                    continue;
                }
            };
            result.push(CoreMicrophoneDevice {
                id: name.clone(),
                is_default: default_name.as_deref() == Some(name.as_str()),
                name,
            });
        }
        Ok(result)
    }

    fn open_stream(
        &self,
        device_name: &str,
        on_frame: FrameCallback,
        on_error: ErrorCallback,
    ) -> Result<Box<dyn SmartMicStreamHandle>, RecorderError> {
        let host = cpal::default_host();
        let devices = host
            .input_devices()
            .map_err(|e| classify_default_config_err(format!("input_devices: {e}")))?;
        let mut target = None;
        for device in devices {
            if device.name().ok().as_deref() == Some(device_name) {
                target = Some(device);
                break;
            }
        }
        let Some(device) = target else {
            return Err(RecorderError::EngineFailed(format!(
                "input device not found: {device_name}"
            )));
        };

        let mut default_cfg = None;
        let initial_err = match device.default_input_config() {
            Ok(config) => {
                default_cfg = Some(config.clone());
                match open_cpal_config(&device, device_name, config, &on_frame, &on_error) {
                    Ok(handle) => return Ok(handle),
                    Err(RecorderError::PermissionDenied) => {
                        return Err(RecorderError::PermissionDenied)
                    }
                    Err(err) => err,
                }
            }
            Err(err) => classify_default_config_err(err.to_string()),
        };
        if matches!(initial_err, RecorderError::PermissionDenied) {
            return Err(initial_err);
        }
        let ranges = device.supported_input_configs().map_err(|err| {
            match classify_default_config_err(err.to_string()) {
                RecorderError::PermissionDenied => RecorderError::PermissionDenied,
                _ => initial_err.clone(),
            }
        })?;
        let mut last_err = initial_err;
        for config in native_input_alternatives(default_cfg.as_ref(), ranges) {
            match open_cpal_config(&device, device_name, config, &on_frame, &on_error) {
                Ok(handle) => return Ok(handle),
                Err(RecorderError::PermissionDenied) => {
                    return Err(RecorderError::PermissionDenied)
                }
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }
}

fn open_cpal_config(
    device: &cpal::Device,
    device_name: &str,
    supported: cpal::SupportedStreamConfig,
    on_frame: &FrameCallback,
    on_error: &ErrorCallback,
) -> Result<Box<dyn SmartMicStreamHandle>, RecorderError> {
    let config: StreamConfig = supported.config();
    let sample_rate = config.sample_rate.0;
    let channels = config.channels as usize;
    // Some backends invoke callbacks during a failed play attempt. Its
    // channel slot may later belong to a different physical microphone.
    let playing = Arc::new(AtomicBool::new(false));

    macro_rules! build_fmt {
        ($t:ty, $to_f32:expr) => {{
            let stream_ready = playing.clone();
            let on_frame = Arc::clone(on_frame);
            let on_error = Arc::clone(on_error);
            device
                .build_input_stream::<$t, _, _>(
                    &config,
                    move |data: &[$t], info| {
                        if !stream_ready.load(Ordering::Acquire) {
                            return;
                        }
                        let samples: Vec<f32> = data.iter().map(|s| $to_f32(*s)).collect();
                        on_frame(samples, channels, sample_rate, super::capture_time(info));
                    },
                    move |err| {
                        on_error(classify_default_config_err(format!("stream: {err}")));
                    },
                    None,
                )
                .map_err(classify_build_stream_err)
        }};
    }

    let stream = match supported.sample_format() {
        SampleFormat::F32 => build_fmt!(f32, |s: f32| s),
        SampleFormat::F64 => build_fmt!(f64, |s: f64| s as f32),
        SampleFormat::I64 => build_fmt!(i64, |s: i64| (s as f64 / i64::MAX as f64) as f32),
        SampleFormat::U64 => {
            build_fmt!(u64, |s: u64| ((s as f64 / u64::MAX as f64) * 2.0 - 1.0)
                as f32)
        }
        SampleFormat::U32 => {
            build_fmt!(u32, |s: u32| (s as f64 / u32::MAX as f64 * 2.0 - 1.0)
                as f32)
        }
        SampleFormat::I16 => build_fmt!(i16, |s: i16| s as f32 / i16::MAX as f32),
        SampleFormat::U16 => build_fmt!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0),
        SampleFormat::I32 => build_fmt!(i32, |s: i32| s as f32 / i32::MAX as f32),
        SampleFormat::I8 => build_fmt!(i8, |s: i8| s as f32 / i8::MAX as f32),
        SampleFormat::U8 => build_fmt!(u8, |s: u8| (s as f32 - 128.0) / 128.0),
        other => Err(RecorderError::EngineFailed(format!(
            "unsupported sample format: {other:?}"
        ))),
    }?;
    stream
        .play()
        .map_err(|error| classify_default_config_err(format!("play: {error}")))?;
    playing.store(true, Ordering::Release);
    log::info!(
        "[smart-mic] opened device={} sampleRate={} channels={} fmt={:?}",
        device_name,
        sample_rate,
        channels,
        supported.sample_format()
    );
    Ok(Box::new(CpalStreamHandle {
        stream,
        device_name: device_name.to_owned(),
    }))
}

// A single FIFO orders promotion relative to audio callbacks. Until promotion,
// the worker keeps only selected mono samples and never touches a file or ASR.
enum WorkerMsg {
    Frame {
        channel_id: usize,
        samples: Vec<f32>,
        channels: usize,
        sample_rate: u32,
        captured_at: Instant,
    },
    ChannelError {
        channel_id: usize,
        error: RecorderError,
    },
    Commit(Delivery, Vec<u8>, Sender<()>),
    Stop,
}

struct Delivery {
    consumer: Arc<dyn AudioConsumer>,
    level: Arc<dyn Fn(f32) + Send + Sync>,
    status: SmartMicStatusHandler,
    archives: RawTap,
}

impl Delivery {
    fn send(&self, pcm: &[u8], level: f32) {
        self.consumer.consume_pcm_chunk(pcm);
        if self.archives.write_processed {
            if let Some(writer) = &self.archives.canonical {
                writer.append(pcm);
            }
        }
        (self.level)(level);
    }

    fn emit(
        &self,
        samples: &[f32],
        at: Instant,
        processor: &mut openless_core::AudioProcessor,
        plain: bool,
        reference: &Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>,
    ) {
        if samples.is_empty() {
            return;
        }
        if plain || self.archives.raw_writer.is_some() || !self.archives.write_processed {
            let pcm = openless_core::pcm_f32_to_i16_le(samples);
            self.archives.append_pcm(&pcm);
            if plain {
                self.send(&pcm, super::pcm_rms_level(&pcm));
                return;
            }
        }
        let buffer = reference.lock().clone();
        let rate = openless_core::DICTATION_SAMPLE_RATE;
        let render = buffer.and_then(|b| b.take_for_input_at(samples.len(), rate, at));
        if let Some(chunk) = processor.process_with_reference(samples, 1, rate, render.as_deref()) {
            self.send(&chunk.pcm_i16_le, chunk.level);
        }
    }
}

#[derive(Default)]
struct Control {
    stop: Arc<AtomicBool>,
    cancel: AtomicBool,
}

pub(crate) struct SmartMicRecorder {
    capture_id: u64,
    control: Arc<Control>,
    owner: Option<JoinHandle<()>>,
    archive_status: Option<WavArchiveStatus>,
}

impl SmartMicRecorder {
    pub(crate) fn archive_status(&self) -> Option<WavArchiveStatus> {
        self.archive_status.clone()
    }

    pub(crate) fn stop(mut self) {
        self.shutdown(false);
    }

    pub(crate) fn cancel(self) {
        drop(self);
    }

    fn shutdown(&mut self, cancel: bool) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        if cancel {
            self.control.cancel.store(true, Ordering::Release);
        }
        self.control.stop.store(true, Ordering::Release);
        owner.thread().unpark();
        if let Err(err) = owner.join() {
            log::warn!("[smart-mic] owner thread join failed: {err:?}");
        }
    }
}

impl Drop for SmartMicRecorder {
    fn drop(&mut self) {
        self.shutdown(true);
    }
}

pub(crate) enum SmartMicStagedStartOutcome {
    Started(SmartMicStagedRecorder),
    FallbackToStandard { total_count: usize },
}

pub(crate) struct SmartMicStagedRecorder {
    recorder: SmartMicRecorder,
    runtime_errors: Receiver<RecorderError>,
    tx: SyncSender<WorkerMsg>,
    warm_prefix: Vec<u8>,
}

impl SmartMicStagedRecorder {
    pub(crate) fn capture_id(&self) -> u64 {
        self.recorder.capture_id
    }

    pub(crate) fn start(
        preferred: Option<String>,
        config: SmartMicConfig,
        max_buffer_bytes: usize,
        processing: AudioProcessingConfig,
    ) -> Result<SmartMicStagedStartOutcome, RecorderError> {
        Self::start_with_backend(
            Arc::new(CpalSmartMicBackend),
            preferred,
            config,
            max_buffer_bytes,
            processing,
            true,
        )
    }

    fn start_with_backend(
        backend: Arc<dyn SmartMicDeviceBackend>,
        preferred: Option<String>,
        config: SmartMicConfig,
        max_buffer_bytes: usize,
        processing: AudioProcessingConfig,
        system_hooks: bool,
    ) -> Result<SmartMicStagedStartOutcome, RecorderError> {
        let devices = match backend.list_devices() {
            Ok(devices) => devices,
            Err(RecorderError::PermissionDenied) => return Err(RecorderError::PermissionDenied),
            Err(err) => {
                log::warn!("[smart-mic] list devices failed: {err}");
                return Ok(SmartMicStagedStartOutcome::FallbackToStandard { total_count: 0 });
            }
        };
        let inputs =
            select_participating_devices(&devices, preferred.as_deref(), &config.excluded_devices);
        let total_count = inputs.len();
        if inputs.is_empty() {
            return Ok(SmartMicStagedStartOutcome::FallbackToStandard {
                total_count: devices.len(),
            });
        }
        let capture_id = NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed);
        let (startup, ready) = channel();
        let (errors, runtime_errors) = channel();
        let control = Arc::new(Control::default());
        let session = Session {
            capture_id,
            control: control.clone(),
            errors,
            processing,
            system_hooks,
            max_samples: max_buffer_bytes / 2,
        };
        let owner = thread::Builder::new()
            .name("openless-smart-mic-owner".into())
            .spawn(move || session.run(backend, inputs, startup))
            .map_err(|e| RecorderError::EngineFailed(format!("spawn smart-mic owner: {e}")))?;
        let recorder = SmartMicRecorder {
            capture_id,
            control,
            owner: Some(owner),
            archive_status: None,
        };
        match ready.recv().map_err(|_| {
            RecorderError::EngineFailed("smart-mic owner exited during startup".into())
        })?? {
            Some(tx) => Ok(SmartMicStagedStartOutcome::Started(Self {
                recorder,
                runtime_errors,
                tx,
                warm_prefix: Vec::new(),
            })),
            None => Ok(SmartMicStagedStartOutcome::FallbackToStandard { total_count }),
        }
    }

    pub(crate) fn with_warm_prefix(mut self, prefix: Vec<u8>) -> Self {
        self.warm_prefix = prefix;
        self
    }

    pub(crate) fn commit(
        mut self,
        consumer: Arc<dyn AudioConsumer>,
        level: Arc<dyn Fn(f32) + Send + Sync>,
        status: SmartMicStatusHandler,
        archives: ArchiveTargets,
    ) -> Result<(SmartMicRecorder, Receiver<RecorderError>, bool), RecorderError> {
        let open = |path: &std::path::PathBuf| match WavArchiveWriter::create(path) {
            Ok(writer) => Some(Arc::new(writer)),
            Err(err) => {
                log::warn!("[smart-mic] wav archive create failed at {path:?}: {err}");
                None
            }
        };
        let stopped = || {
            self.runtime_errors.try_recv().unwrap_or_else(|_| {
                RecorderError::EngineFailed("smart-mic stopped before promotion".into())
            })
        };
        if self.recorder.control.stop.load(Ordering::Acquire) {
            return Err(stopped());
        }
        let archive = archives.canonical().as_ref().and_then(open);
        let raw = archives
            .raw
            .as_ref()
            .filter(|_| archives.processed.is_some())
            .and_then(open);
        self.recorder.archive_status = archive.as_ref().map(|w| w.status());
        let active = archive.is_some();
        let delivery = Delivery {
            consumer,
            level,
            status,
            archives: RawTap::new(archive, raw, archives.write_processed),
        };
        let (ack, ready) = channel();
        self.tx
            .send(WorkerMsg::Commit(delivery, self.warm_prefix, ack))
            .map_err(|_| stopped())?;
        ready.recv().map_err(|_| stopped())?;
        Ok((self.recorder, self.runtime_errors, active))
    }

    pub(crate) fn discard(self) -> Result<(), RecorderError> {
        self.recorder.cancel();
        Ok(())
    }
}

struct Session {
    capture_id: u64,
    control: Arc<Control>,
    errors: Sender<RecorderError>,
    processing: AudioProcessingConfig,
    system_hooks: bool,
    max_samples: usize,
}

struct Streams(Vec<Box<dyn SmartMicStreamHandle>>);

impl Drop for Streams {
    fn drop(&mut self) {
        for stream in self.0.drain(..) {
            stream.stop_and_release();
        }
    }
}

type Startup = Result<Option<SyncSender<WorkerMsg>>, RecorderError>;

impl Session {
    fn run(
        self,
        backend: Arc<dyn SmartMicDeviceBackend>,
        inputs: Vec<CoreMicrophoneDevice>,
        startup: Sender<Startup>,
    ) {
        let total = inputs.len();
        let (msg_tx, msg_rx) = sync_channel(SMART_MIC_QUEUE_CAPACITY);
        let mut streams = Streams(Vec::new());
        let mut specs = Vec::new();
        let control = self.control.clone();
        let capture_id = self.capture_id;
        let enable_system_aec_streams = self.system_hooks;
        let processing = self.processing;
        let watch = match self.system_hooks.then(session::Watch::new).transpose() {
            Ok(watch) => watch,
            Err(err) => {
                let _ = startup.send(Err(err));
                return;
            }
        };
        let interrupted = || {
            backend.session_interrupted() || watch.as_ref().is_some_and(session::Watch::interrupted)
        };
        let session_error =
            || RecorderError::EngineFailed("login session locked or suspended".into());
        for device in inputs {
            if interrupted() {
                let _ = startup.send(Err(session_error()));
                return;
            }
            let channel_id = specs.len();
            let opened = Arc::new(AtomicBool::new(false));
            let valid = opened.clone();
            let tx = msg_tx.clone();
            let gate = control.clone();
            let frame: FrameCallback =
                Arc::new(move |samples, channels, sample_rate, captured_at| {
                    if !gate.stop.load(Ordering::Acquire) {
                        let _ = tx.try_send(WorkerMsg::Frame {
                            channel_id,
                            samples,
                            channels,
                            sample_rate,
                            captured_at,
                        });
                    }
                });
            let tx = msg_tx.clone();
            let gate = control.clone();
            let permission_errors = self.errors.clone();
            let owner = thread::current();
            let fault: ErrorCallback = Arc::new(move |error| {
                if matches!(error, RecorderError::PermissionDenied) {
                    gate.cancel.store(true, Ordering::Release);
                    gate.stop.store(true, Ordering::Release);
                    owner.unpark();
                    let _ = permission_errors.send(error);
                    return;
                }
                if valid.load(Ordering::Acquire) {
                    let _ = tx.try_send(WorkerMsg::ChannelError { channel_id, error });
                }
            });
            match backend.open_stream(&device.name, frame, fault) {
                Ok(stream) => {
                    opened.store(true, Ordering::Release);
                    streams.0.push(stream);
                    // The input list is already sorted by preference and default.
                    specs.push(SmartMicChannelSpec {
                        name: device.name,
                        is_preferred: channel_id == 0,
                    });
                }
                Err(RecorderError::PermissionDenied) => {
                    let _ = startup.send(Err(RecorderError::PermissionDenied));
                    return;
                }
                Err(error) => log::warn!("[smart-mic] failed to open {}: {error}", device.name),
            }
            if control.cancel.load(Ordering::Acquire) {
                let _ = startup.send(Err(RecorderError::PermissionDenied));
                return;
            }
        }
        if interrupted() {
            let _ = startup.send(Err(session_error()));
            return;
        }
        if specs.is_empty() {
            let _ = startup.send(Ok(None));
            return;
        }
        let far_end = (self.system_hooks
            && !processing.echo_cancellation_enabled
            && processing.enhancement_enabled
            && processing.dsp.aec_mode != openless_core::AecMode::Off)
            .then(openless_core::FarEndQueue::default);
        let reference_slot = Arc::new(Mutex::new(None));
        let reference = reference_slot.clone();
        let queue = far_end.clone();
        let errors = self.errors.clone();
        let owner = thread::current();
        let worker_handle = match thread::Builder::new()
            .name("openless-smart-mic-worker".into())
            .spawn(move || {
                self.process(
                    SmartMicMixer::new(specs, total),
                    msg_rx,
                    queue,
                    reference,
                    owner,
                );
            }) {
            Ok(handle) => handle,
            Err(err) => {
                let _ = startup.send(Err(RecorderError::EngineFailed(format!(
                    "spawn smart-mic worker: {err}"
                ))));
                return;
            }
        };
        let _ = startup.send(Ok(Some(msg_tx.clone())));
        let stop_flag = control.stop.clone();
        let playback_reference = if enable_system_aec_streams
            && processing.echo_cancellation_enabled
        {
            let stop = Arc::clone(&stop_flag);
            let ref_slot = Arc::clone(&reference_slot);
            thread::Builder::new()
                .name("openless-smart-mic-playback-ref".into())
                .spawn(move || match playback_reference::start(&stop) {
                    Ok((stream, buffer)) => {
                        *ref_slot.lock() = Some(buffer);
                        while !stop.load(Ordering::Acquire) {
                            thread::park_timeout(Duration::from_secs(1));
                        }
                        drop(stream);
                    }
                    Err(error) => log::warn!("[smart-mic] playback reference unavailable: {error}"),
                })
                .ok()
        } else {
            None
        };

        let speaker_reference =
            far_end
                .as_ref()
                .and_then(|queue| match start_reference_stream(&stop_flag, queue) {
                    Ok(stream) => Some(stream),
                    Err(error) => {
                        log::warn!("[smart-mic] speaker reference unavailable: {error}");
                        None
                    }
                });

        while !stop_flag.load(Ordering::Acquire) && !worker_handle.is_finished() {
            if interrupted() {
                control.cancel.store(true, Ordering::Release);
                let _ = errors.send(session_error());
                break;
            }
            thread::park_timeout(Duration::from_millis(20));
        }
        stop_flag.store(true, Ordering::Release);
        if worker_handle.is_finished() && !control.cancel.load(Ordering::Acquire) {
            log::debug!("[smart-mic] worker exited before stream shutdown");
        }

        if let Some(handle) = &playback_reference {
            handle.thread().unpark();
        }
        drop(streams);
        drop(speaker_reference);
        log::info!("[smart-mic] capture={capture_id} all streams released");

        let _ = msg_tx.send(WorkerMsg::Stop);
        if let Err(err) = worker_handle.join() {
            log::warn!("[smart-mic] worker join failed: {err:?}");
        }
        if let Some(handle) = playback_reference {
            let _ = handle.join();
        }
    }

    fn process(
        self,
        mut mixer: SmartMicMixer,
        rx: Receiver<WorkerMsg>,
        far_end: Option<openless_core::FarEndQueue>,
        reference: Arc<Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
        owner: thread::Thread,
    ) {
        let mut processor = openless_core::AudioProcessor::new(self.processing);
        if let Some(queue) = far_end {
            processor.attach_far_end(queue);
        }
        let plain =
            !self.processing.enhancement_enabled && !self.processing.echo_cancellation_enabled;
        let mut live: Option<Delivery> = None;
        let mut prefix = Vec::new();
        let mut origin = None;
        let fail = |err| {
            self.control.stop.store(true, Ordering::Release);
            owner.unpark();
            let _ = self.errors.send(err);
        };
        loop {
            let msg = match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(msg) => msg,
                Err(_) => {
                    if !self.control.stop.load(Ordering::Acquire) {
                        fail(RecorderError::EngineFailed(
                            "all microphones stopped delivering audio".into(),
                        ));
                    }
                    break;
                }
            };
            if self.control.cancel.load(Ordering::Acquire) {
                break;
            }
            let output_time = mixer.output_time();
            let stopping = matches!(msg, WorkerMsg::Stop);
            let out = match msg {
                WorkerMsg::Frame {
                    channel_id,
                    samples,
                    channels,
                    sample_rate,
                    captured_at,
                } => {
                    origin.get_or_insert(captured_at);
                    mixer.push_frame_at(channel_id, &samples, channels, sample_rate, captured_at)
                }
                WorkerMsg::ChannelError { channel_id, error } => {
                    log::warn!(
                        "[smart-mic] capture={} channel={channel_id}: {error}",
                        self.capture_id
                    );
                    mixer.mark_channel_failed(channel_id)
                }
                WorkerMsg::Commit(target, warm_prefix, ack) => {
                    (target.status)(mixer.current_status());
                    // The warm recorder already normalized this prefix to
                    // 16 kHz PCM. Preserve it exactly once, before live audio.
                    if !warm_prefix.is_empty() {
                        target.archives.append_pcm(&warm_prefix);
                        target.send(&warm_prefix, super::pcm_rms_level(&warm_prefix));
                    }
                    if let Some(start) = origin {
                        target.emit(&prefix, start, &mut processor, plain, &reference);
                    }
                    prefix = Vec::new();
                    live = Some(target);
                    let _ = ack.send(());
                    continue;
                }
                WorkerMsg::Stop => mixer.finish(),
            };
            if let Some(target) = &live {
                if let Some(status) = out.status_update {
                    (target.status)(status);
                }
                if let Some(start) = origin {
                    target.emit(
                        &out.samples,
                        output_time.unwrap_or(start),
                        &mut processor,
                        plain,
                        &reference,
                    );
                }
                if stopping {
                    if let Some(chunk) = processor.finish() {
                        target.send(&chunk.pcm_i16_le, chunk.level);
                    }
                }
            } else {
                prefix.extend(
                    out.samples
                        .into_iter()
                        .take(self.max_samples.saturating_sub(prefix.len())),
                );
            }
            if stopping {
                break;
            }
            if mixer.healthy_count() == 0 {
                fail(RecorderError::EngineFailed(
                    "all participating microphones disconnected".into(),
                ));
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "smart_mic_tests.rs"]
mod tests;
