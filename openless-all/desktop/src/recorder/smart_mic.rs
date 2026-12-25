use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, TrySendError};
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
    playback_reference, start_reference_stream, ArchiveTargets, AudioConsumer, CaptureSink,
    RawTap, RecorderError, WavArchiveStatus, WavArchiveWriter, NEXT_CAPTURE_ID,
};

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
            .map_err(|e| RecorderError::EngineFailed(format!("input_devices: {e}")))?;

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
            .map_err(|e| RecorderError::EngineFailed(format!("input_devices: {e}")))?;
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
        let Ok(ranges) = device.supported_input_configs() else {
            return Err(initial_err);
        };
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

    macro_rules! build_fmt {
        ($t:ty, $to_f32:expr) => {{
            let on_frame = Arc::clone(on_frame);
            let on_error = Arc::clone(on_error);
            device
                .build_input_stream::<$t, _, _>(
                    &config,
                    move |data: &[$t], info| {
                        let samples: Vec<f32> = data.iter().map(|s| $to_f32(*s)).collect();
                        on_frame(samples, channels, sample_rate, super::capture_time(info));
                    },
                    move |err| {
                        on_error(RecorderError::EngineFailed(format!("stream: {err}")));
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
            build_fmt!(u64, |s: u64| ((s as f64 / u64::MAX as f64) * 2.0 - 1.0) as f32)
        }
        SampleFormat::U32 => {
            build_fmt!(u32, |s: u32| (s as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32)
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
    Stop,
    Cancel,
}

pub(crate) enum SmartMicStartOutcome {
    Started {
        recorder: SmartMicRecorder,
        runtime_errors: Receiver<RecorderError>,
        archive_active: bool,
    },
    /// Multi-mic capture could not open any participating device (or none were
    /// participating after exclusions). Callers should gracefully fall back to
    /// the standard single-microphone recorder and report `StandardFallback`.
    FallbackToStandard {
        total_count: usize,
    },
}

pub(crate) struct SmartMicRecorder {
    capture_id: u64,
    stop_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    accepting_audio: Arc<AtomicBool>,
    owner_handle: Mutex<Option<JoinHandle<()>>>,
    archive_writer: Option<Arc<WavArchiveWriter>>,
    raw_archive_writer: Option<Arc<WavArchiveWriter>>,
    status_handler_slot: Arc<Mutex<Option<SmartMicStatusHandler>>>,
    last_status: Arc<Mutex<Option<SmartMicStatus>>>,
}

impl SmartMicRecorder {
    pub(crate) fn capture_id(&self) -> u64 {
        self.capture_id
    }

    pub(crate) fn archive_status(&self) -> Option<WavArchiveStatus> {
        self.archive_writer.as_ref().map(|writer| writer.status())
    }

    pub(crate) fn attach_status_handler(&self, handler: SmartMicStatusHandler) {
        let current = {
            let mut slot = self.status_handler_slot.lock();
            *slot = Some(Arc::clone(&handler));
            self.last_status.lock().clone()
        };
        if let Some(status) = current {
            handler(status);
        }
    }

    pub(crate) fn start(
        preferred_device_name: Option<String>,
        config: SmartMicConfig,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        status_handler: Option<SmartMicStatusHandler>,
        archives: ArchiveTargets,
        processing: AudioProcessingConfig,
        raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
    ) -> Result<SmartMicStartOutcome, RecorderError> {
        Self::start_with_backend(
            Arc::new(CpalSmartMicBackend),
            preferred_device_name,
            config,
            consumer,
            level_handler,
            status_handler,
            archives,
            processing,
            raw_tap_slot,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_with_backend(
        backend: Arc<dyn SmartMicDeviceBackend>,
        preferred_device_name: Option<String>,
        config: SmartMicConfig,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        status_handler: Option<SmartMicStatusHandler>,
        archives: ArchiveTargets,
        processing: AudioProcessingConfig,
        raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
        enable_system_aec_streams: bool,
    ) -> Result<SmartMicStartOutcome, RecorderError> {
        let devices = match backend.list_devices() {
            Ok(devices) => devices,
            Err(RecorderError::PermissionDenied) => return Err(RecorderError::PermissionDenied),
            Err(err) => {
                log::warn!("[smart-mic] list_devices failed ({err}); falling back to standard single-mic");
                return Ok(SmartMicStartOutcome::FallbackToStandard { total_count: 0 });
            }
        };
        let participating = select_participating_devices(
            &devices,
            preferred_device_name.as_deref(),
            &config.excluded_devices,
        );
        if participating.is_empty() {
            log::warn!(
                "[smart-mic] no participating microphones available (detected={}); falling back to standard single-mic",
                devices.len()
            );
            return Ok(SmartMicStartOutcome::FallbackToStandard {
                total_count: devices.len(),
            });
        }

        let capture_id = NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed);
        let (startup_tx, startup_rx) = channel::<Result<bool, RecorderError>>();
        let (runtime_error_tx, runtime_error_rx) = channel::<RecorderError>();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let accepting_audio = Arc::new(AtomicBool::new(true));
        let status_handler_slot: Arc<Mutex<Option<SmartMicStatusHandler>>> =
            Arc::new(Mutex::new(status_handler));
        let last_status: Arc<Mutex<Option<SmartMicStatus>>> = Arc::new(Mutex::new(None));

        let archive_writer =
            archives
                .canonical()
                .and_then(|path| match WavArchiveWriter::create(&path) {
                    Ok(writer) => Some(Arc::new(writer)),
                    Err(err) => {
                        log::warn!("[smart-mic] wav archive create failed at {path:?}: {err}");
                        None
                    }
                });
        let raw_writer = archives
            .raw
            .as_ref()
            .filter(|_| archives.processed.is_some())
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(err) => {
                    log::warn!("[smart-mic] raw archive create failed at {path:?}: {err}");
                    None
                }
            });
        let write_processed = archives.write_processed;
        let archive_active = archive_writer.is_some();

        let owner_stop = Arc::clone(&stop_flag);
        let owner_cancel = Arc::clone(&cancel_flag);
        let owner_accepting = Arc::clone(&accepting_audio);
        let owner_status_slot = Arc::clone(&status_handler_slot);
        let owner_last_status = Arc::clone(&last_status);
        let owner_archive = archive_writer.clone();
        let owner_raw_archive = raw_writer.clone();
        let total_attempted = participating.len();

        let owner_handle = match thread::Builder::new()
            .name("openless-smart-mic-owner".into())
            .spawn(move || {
                run_smart_mic_owner_thread(
                    capture_id,
                    backend,
                    participating,
                    preferred_device_name,
                    consumer,
                    level_handler,
                    owner_status_slot,
                    owner_last_status,
                    owner_archive,
                    owner_raw_archive,
                    write_processed,
                    raw_tap_slot,
                    processing,
                    enable_system_aec_streams,
                    owner_accepting,
                    owner_stop,
                    owner_cancel,
                    startup_tx,
                    runtime_error_tx,
                );
            }) {
            Ok(handle) => handle,
            Err(err) => {
                if let Some(archive) = archive_writer.as_ref() {
                    archive.finish();
                }
                if let Some(raw) = raw_writer.as_ref() {
                    raw.finish();
                }
                return Err(RecorderError::EngineFailed(format!(
                    "spawn smart-mic owner thread: {err}"
                )));
            }
        };

        let startup = match startup_rx.recv() {
            Ok(result) => result,
            Err(err) => {
                let _ = owner_handle.join();
                if let Some(archive) = archive_writer.as_ref() {
                    archive.finish();
                }
                if let Some(raw) = raw_writer.as_ref() {
                    raw.finish();
                }
                return Err(RecorderError::EngineFailed(format!(
                    "smart-mic owner thread vanished: {err}"
                )));
            }
        };

        match startup {
            Ok(true) => Ok(SmartMicStartOutcome::Started {
                recorder: Self {
                    capture_id,
                    stop_flag,
                    cancel_flag,
                    accepting_audio,
                    owner_handle: Mutex::new(Some(owner_handle)),
                    archive_writer,
                    raw_archive_writer: raw_writer,
                    status_handler_slot,
                    last_status,
                },
                runtime_errors: runtime_error_rx,
                archive_active,
            }),
            Ok(false) => {
                let _ = owner_handle.join();
                if let Some(archive) = archive_writer.as_ref() {
                    archive.finish();
                }
                if let Some(raw) = raw_writer.as_ref() {
                    raw.finish();
                }
                Ok(SmartMicStartOutcome::FallbackToStandard {
                    total_count: total_attempted,
                })
            }
            Err(err) => {
                let _ = owner_handle.join();
                if let Some(archive) = archive_writer.as_ref() {
                    archive.finish();
                }
                if let Some(raw) = raw_writer.as_ref() {
                    raw.finish();
                }
                Err(err)
            }
        }
    }

    pub(crate) fn stop(self) {
        self.shutdown(false);
    }

    pub(crate) fn cancel(self) {
        self.shutdown(true);
    }

    fn shutdown(&self, cancelled: bool) {
        self.accepting_audio.store(false, Ordering::Release);
        if cancelled {
            self.cancel_flag.store(true, Ordering::SeqCst);
        }
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.owner_handle.lock().take() {
            handle.thread().unpark();
            if let Err(err) = handle.join() {
                log::warn!("[smart-mic] owner thread join failed: {err:?}");
            }
        }
        if let Some(archive) = self.archive_writer.as_ref() {
            archive.finish();
        }
        if let Some(raw) = self.raw_archive_writer.as_ref() {
            raw.finish();
        }
    }
}

impl Drop for SmartMicRecorder {
    fn drop(&mut self) {
        if self.owner_handle.lock().is_some() {
            self.shutdown(true);
        }
    }
}

pub(crate) enum SmartMicStagedStartOutcome {
    Started(SmartMicStagedRecorder),
    FallbackToStandard { total_count: usize },
}

pub(crate) struct SmartMicStagedRecorder {
    recorder: Option<SmartMicRecorder>,
    runtime_errors: Option<Receiver<RecorderError>>,
    sink: Arc<CaptureSink>,
}

impl SmartMicStagedRecorder {
    pub(crate) fn capture_id(&self) -> u64 {
        self.recorder
            .as_ref()
            .map(SmartMicRecorder::capture_id)
            .unwrap_or(0)
    }

    pub(crate) fn start(
        preferred_device_name: Option<String>,
        config: SmartMicConfig,
        max_buffer_bytes: usize,
        processing: AudioProcessingConfig,
    ) -> Result<SmartMicStagedStartOutcome, RecorderError> {
        Self::start_with_backend(
            Arc::new(CpalSmartMicBackend),
            preferred_device_name,
            config,
            max_buffer_bytes,
            processing,
            true,
        )
    }

    pub(crate) fn start_with_backend(
        backend: Arc<dyn SmartMicDeviceBackend>,
        preferred_device_name: Option<String>,
        config: SmartMicConfig,
        max_buffer_bytes: usize,
        processing: AudioProcessingConfig,
        enable_system_aec_streams: bool,
    ) -> Result<SmartMicStagedStartOutcome, RecorderError> {
        let sink = CaptureSink::new(max_buffer_bytes);
        let consumer: Arc<dyn AudioConsumer> = Arc::clone(&sink) as Arc<dyn AudioConsumer>;
        let sink_for_level = Arc::clone(&sink);
        let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
            sink_for_level.publish_level(level);
        });
        let raw_tap_slot = sink.raw_tap_slot();
        match SmartMicRecorder::start_with_backend(
            backend,
            preferred_device_name,
            config,
            consumer,
            level_handler,
            None,
            ArchiveTargets::default(),
            processing,
            Some(raw_tap_slot),
            enable_system_aec_streams,
        )? {
            SmartMicStartOutcome::Started {
                recorder,
                runtime_errors,
                ..
            } => Ok(SmartMicStagedStartOutcome::Started(Self {
                recorder: Some(recorder),
                runtime_errors: Some(runtime_errors),
                sink,
            })),
            SmartMicStartOutcome::FallbackToStandard { total_count } => {
                Ok(SmartMicStagedStartOutcome::FallbackToStandard { total_count })
            }
        }
    }

    pub(crate) fn commit(
        mut self,
        consumer: Arc<dyn AudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        status_handler: SmartMicStatusHandler,
        archives: ArchiveTargets,
    ) -> Result<(SmartMicRecorder, Receiver<RecorderError>, bool), RecorderError> {
        let archive_path = archives.canonical();
        let archive_writer = archive_path
            .as_ref()
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(error) => {
                    log::warn!("[smart-mic] wav archive create failed at {path:?}: {error}");
                    None
                }
            });
        let raw_writer = archives
            .raw
            .as_ref()
            .filter(|_| archives.processed.is_some())
            .and_then(|path| match WavArchiveWriter::create(path) {
                Ok(writer) => Some(Arc::new(writer)),
                Err(error) => {
                    log::warn!("[smart-mic] raw archive create failed at {path:?}: {error}");
                    None
                }
            });
        let raw_tap = Some(Arc::new(RawTap::new(
            archive_writer.clone(),
            raw_writer.clone(),
            archives.write_processed,
        )));
        let archive_active = archive_writer.is_some();
        if let Err(error) =
            self.sink
                .promote(consumer, level_handler, archive_writer.clone(), raw_tap)
        {
            if let Some(archive) = archive_writer {
                archive.finish();
            }
            if let Some(raw) = raw_writer {
                raw.finish();
            }
            if let Some(path) = archive_path {
                let _ = std::fs::remove_file(path);
            }
            if archives.processed.is_some() {
                if let Some(raw_path) = archives.raw.as_ref() {
                    let _ = std::fs::remove_file(raw_path);
                }
            }
            if let Some(recorder) = self.recorder.take() {
                recorder.cancel();
            }
            return Err(error);
        }
        let mut recorder = self.recorder.take().ok_or_else(|| {
            RecorderError::EngineFailed("provisional smart-mic recorder was already stopped".into())
        })?;
        recorder.archive_writer = archive_writer;
        recorder.raw_archive_writer = raw_writer;
        recorder.attach_status_handler(status_handler);
        let runtime_errors = self.runtime_errors.take().ok_or_else(|| {
            RecorderError::EngineFailed(
                "provisional smart-mic runtime channel was unavailable".into(),
            )
        })?;
        Ok((recorder, runtime_errors, archive_active))
    }

    pub(crate) fn discard(mut self) -> Result<(), RecorderError> {
        self.sink.discard();
        if let Some(recorder) = self.recorder.take() {
            recorder.cancel();
        }
        Ok(())
    }
}

impl Drop for SmartMicStagedRecorder {
    fn drop(&mut self) {
        self.sink.discard();
        if let Some(recorder) = self.recorder.take() {
            recorder.cancel();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_smart_mic_owner_thread(
    capture_id: u64,
    backend: Arc<dyn SmartMicDeviceBackend>,
    participating: Vec<CoreMicrophoneDevice>,
    preferred_device_name: Option<String>,
    consumer: Arc<dyn AudioConsumer>,
    level_handler: Arc<dyn Fn(f32) + Send + Sync>,
    status_handler_slot: Arc<Mutex<Option<SmartMicStatusHandler>>>,
    last_status: Arc<Mutex<Option<SmartMicStatus>>>,
    archiver: Option<Arc<WavArchiveWriter>>,
    raw_archiver: Option<Arc<WavArchiveWriter>>,
    write_processed: bool,
    raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
    processing: AudioProcessingConfig,
    enable_system_aec_streams: bool,
    accepting_audio: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    startup_tx: Sender<Result<bool, RecorderError>>,
    runtime_error_tx: Sender<RecorderError>,
) {
    let total_attempted = participating.len();
    let (msg_tx, msg_rx) = sync_channel::<WorkerMsg>(SMART_MIC_QUEUE_CAPACITY);
    let preferred = preferred_device_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut opened_streams: Vec<Box<dyn SmartMicStreamHandle>> = Vec::new();
    let mut opened_specs: Vec<SmartMicChannelSpec> = Vec::new();

    for device in &participating {
        let channel_id = opened_specs.len();
        let tx_frame = msg_tx.clone();
        let accepting_frame = Arc::clone(&accepting_audio);
        let on_frame: FrameCallback = Arc::new(move |samples, channels, sample_rate, captured_at| {
            if !accepting_frame.load(Ordering::Acquire) {
                return;
            }
            match tx_frame.try_send(WorkerMsg::Frame {
                channel_id,
                samples,
                channels,
                sample_rate,
                captured_at,
            }) {
                Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
            }
        });

        let tx_err = msg_tx.clone();
        let accepting_err = Arc::clone(&accepting_audio);
        let on_error: ErrorCallback = Arc::new(move |error| {
            if !accepting_err.load(Ordering::Acquire) {
                return;
            }
            let _ = tx_err.try_send(WorkerMsg::ChannelError { channel_id, error });
        });

        match backend.open_stream(&device.name, on_frame, on_error) {
            Ok(handle) => {
                let is_preferred = preferred
                    .map(|pref| pref == device.name.as_str())
                    .unwrap_or(device.is_default);
                opened_streams.push(handle);
                opened_specs.push(SmartMicChannelSpec {
                    name: device.name.clone(),
                    is_preferred,
                });
            }
            Err(RecorderError::PermissionDenied) => {
                accepting_audio.store(false, Ordering::Release);
                for handle in opened_streams {
                    handle.stop_and_release();
                }
                let _ = startup_tx.send(Err(RecorderError::PermissionDenied));
                return;
            }
            Err(error) => {
                log::warn!(
                    "[smart-mic] capture={capture_id} failed to open {}: {error}",
                    device.name
                );
            }
        }
    }

    if opened_streams.is_empty() {
        log::warn!(
            "[smart-mic] capture={capture_id} failed to open any participating device (attempted={total_attempted}); requesting standard fallback"
        );
        let _ = startup_tx.send(Ok(false));
        return;
    }

    let far_end = (enable_system_aec_streams
        && !processing.echo_cancellation_enabled
        && processing.enhancement_enabled
        && processing.dsp.aec_mode != openless_core::AecMode::Off)
        .then(openless_core::FarEndQueue::default);
    let reference_slot: Arc<Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>> =
        Arc::new(Mutex::new(None));

    let mixer = SmartMicMixer::new(opened_specs, total_attempted);
    let initial_status = mixer.initial_status();
    publish_status(&status_handler_slot, &last_status, initial_status);

    let worker_ref = Arc::clone(&reference_slot);
    let worker_far_end = far_end.clone();
    let worker_status_slot = Arc::clone(&status_handler_slot);
    let worker_last_status = Arc::clone(&last_status);
    let worker_runtime_tx = runtime_error_tx.clone();
    let worker_stop = Arc::clone(&stop_flag);
    let worker_cancel = Arc::clone(&cancel_flag);
    let owner_thread = thread::current();

    let worker_handle = match thread::Builder::new()
        .name("openless-smart-mic-worker".into())
        .spawn(move || {
            run_smart_mic_worker(
                capture_id,
                mixer,
                msg_rx,
                processing,
                consumer,
                level_handler,
                worker_status_slot,
                worker_last_status,
                archiver,
                raw_archiver,
                write_processed,
                raw_tap_slot,
                worker_far_end,
                worker_ref,
                worker_runtime_tx,
                worker_stop,
                worker_cancel,
                owner_thread,
            );
        }) {
        Ok(handle) => handle,
        Err(err) => {
            accepting_audio.store(false, Ordering::Release);
            for handle in opened_streams {
                handle.stop_and_release();
            }
            let _ = startup_tx.send(Err(RecorderError::EngineFailed(format!(
                "spawn smart-mic worker: {err}"
            ))));
            return;
        }
    };

    let _ = startup_tx.send(Ok(true));

    let playback_reference = if enable_system_aec_streams && processing.echo_cancellation_enabled {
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
                Err(error) => log::warn!(
                    "[smart-mic] playback reference unavailable, continuing without AEC: {error}"
                ),
            })
            .ok()
    } else {
        None
    };

    let speaker_reference = far_end.as_ref().and_then(|queue| {
        match start_reference_stream(&stop_flag, queue) {
            Ok(stream) => Some(stream),
            Err(error) => {
                log::warn!(
                    "[smart-mic] speaker reference unavailable; continuing without AEC: {error}"
                );
                None
            }
        }
    });

    while !stop_flag.load(Ordering::Acquire) {
        thread::park_timeout(Duration::from_secs(1));
    }

    accepting_audio.store(false, Ordering::Release);
    if let Some(handle) = &playback_reference {
        handle.thread().unpark();
    }
    for handle in opened_streams {
        handle.stop_and_release();
    }
    drop(speaker_reference);
    log::info!("[smart-mic] capture={capture_id} all streams released");

    let shutdown_msg = if cancel_flag.load(Ordering::Acquire) {
        WorkerMsg::Cancel
    } else {
        WorkerMsg::Stop
    };
    let _ = msg_tx.send(shutdown_msg);
    drop(msg_tx);
    if let Err(err) = worker_handle.join() {
        log::warn!("[smart-mic] worker join failed: {err:?}");
    }
    if let Some(handle) = playback_reference {
        let _ = handle.join();
    }
}

fn publish_status(
    slot: &Arc<Mutex<Option<SmartMicStatusHandler>>>,
    last: &Arc<Mutex<Option<SmartMicStatus>>>,
    status: SmartMicStatus,
) {
    let handler = {
        let mut prev = last.lock();
        if prev.as_ref() == Some(&status) {
            return;
        }
        *prev = Some(status.clone());
        slot.lock().clone()
    };
    if let Some(handler) = handler {
        handler(status);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_smart_mic_worker(
    capture_id: u64,
    mut mixer: SmartMicMixer,
    rx: Receiver<WorkerMsg>,
    processing: AudioProcessingConfig,
    consumer: Arc<dyn AudioConsumer>,
    level_handler: Arc<dyn Fn(f32) + Send + Sync>,
    status_handler_slot: Arc<Mutex<Option<SmartMicStatusHandler>>>,
    last_status: Arc<Mutex<Option<SmartMicStatus>>>,
    archiver: Option<Arc<WavArchiveWriter>>,
    raw_archiver: Option<Arc<WavArchiveWriter>>,
    write_processed: bool,
    raw_tap_slot: Option<Arc<Mutex<Option<Arc<RawTap>>>>>,
    far_end: Option<openless_core::FarEndQueue>,
    reference_slot: Arc<Mutex<Option<Arc<openless_core::ReferenceAudioBuffer>>>>,
    runtime_error_tx: Sender<RecorderError>,
    stop_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    owner_thread: thread::Thread,
) {
    let mut processor = openless_core::AudioProcessor::new(processing);
    if let Some(queue) = far_end.clone() {
        processor.attach_far_end(queue);
    }
    let plain_input =
        !processing.enhancement_enabled && !processing.echo_cancellation_enabled && far_end.is_none();

    let emit_winning = |winning: &[f32],
                        captured_at: Instant,
                        processor: &mut openless_core::AudioProcessor| {
        if winning.is_empty() {
            return;
        }
        let tap_slot = raw_tap_slot.as_ref().map(|slot| slot.lock());
        let tap = tap_slot.as_ref().and_then(|slot| slot.as_ref());
        let need_raw = plain_input
            || raw_archiver.is_some()
            || (!write_processed && archiver.is_some())
            || tap.is_some_and(|tap| tap.raw_writer.is_some() || !tap.write_processed);
        let raw_pcm = need_raw.then(|| openless_core::pcm_f32_to_i16_le(winning));
        if let Some(raw_bytes) = &raw_pcm {
            if let Some(raw) = &raw_archiver {
                raw.append(raw_bytes);
            }
            if !write_processed {
                if let Some(canonical) = &archiver {
                    canonical.append(raw_bytes);
                }
            }
            if let Some(tap) = tap {
                tap.append_pcm(raw_bytes);
            }
        }
        if plain_input {
            if let Some(pcm_bytes) = raw_pcm {
                let level = super::pcm_rms_level(&pcm_bytes);
                consumer.consume_pcm_chunk(&pcm_bytes);
                if write_processed {
                    if let Some(archiver) = &archiver {
                        archiver.append(&pcm_bytes);
                    }
                }
                level_handler(level);
            }
            return;
        }
        let reference = if processing.echo_cancellation_enabled {
            reference_slot.lock().clone()
        } else {
            None
        };
        let render = reference.and_then(|buffer| {
            buffer.take_for_input_at(
                winning.len(),
                openless_core::DICTATION_SAMPLE_RATE,
                captured_at,
            )
        });
        if let Some(chunk) = processor.process_with_reference(
            winning,
            1,
            openless_core::DICTATION_SAMPLE_RATE,
            render.as_deref(),
        ) {
            consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
            if write_processed {
                if let Some(archiver) = &archiver {
                    archiver.append(&chunk.pcm_i16_le);
                }
            }
            level_handler(chunk.level);
        }
    };

    let mut faulted_all = false;
    while let Ok(msg) = rx.recv() {
        if cancel_flag.load(Ordering::Acquire) {
            mixer.cancel();
            break;
        }
        match msg {
            WorkerMsg::Frame {
                channel_id,
                samples,
                channels,
                sample_rate,
                captured_at,
            } => {
                let output = mixer.push_frame(channel_id, &samples, channels, sample_rate);
                if let Some(status) = output.status_update {
                    publish_status(&status_handler_slot, &last_status, status);
                }
                emit_winning(&output.samples, captured_at, &mut processor);
                if mixer.healthy_count() == 0 && !faulted_all {
                    faulted_all = true;
                    let _ = runtime_error_tx.send(RecorderError::EngineFailed(
                        "all participating microphones disconnected".into(),
                    ));
                    stop_flag.store(true, Ordering::Release);
                    owner_thread.unpark();
                }
            }
            WorkerMsg::ChannelError { channel_id, error } => {
                log::warn!(
                    "[smart-mic] capture={capture_id} channel={channel_id} stream error: {error}"
                );
                let output = mixer.mark_channel_failed(channel_id);
                if let Some(status) = output.status_update {
                    publish_status(&status_handler_slot, &last_status, status);
                }
                emit_winning(&output.samples, Instant::now(), &mut processor);
                if mixer.healthy_count() == 0 && !faulted_all {
                    faulted_all = true;
                    let _ = runtime_error_tx.send(RecorderError::EngineFailed(
                        "all participating microphones disconnected".into(),
                    ));
                    stop_flag.store(true, Ordering::Release);
                    owner_thread.unpark();
                }
            }
            WorkerMsg::Stop => {
                let tail = mixer.finish();
                if let Some(status) = tail.status_update {
                    publish_status(&status_handler_slot, &last_status, status);
                }
                emit_winning(&tail.samples, Instant::now(), &mut processor);
                if let Some(chunk) = processor.finish() {
                    consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
                    if write_processed {
                        if let Some(archiver) = &archiver {
                            archiver.append(&chunk.pcm_i16_le);
                        }
                    }
                    level_handler(chunk.level);
                }
                break;
            }
            WorkerMsg::Cancel => {
                mixer.cancel();
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "smart_mic_tests.rs"]
mod tests;
