use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use futures_util::future::BoxFuture;
use openless_core::{
    select_participating_devices, ActiveRecording, AudioConsumer, AudioProcessingConfig,
    AudioProcessor, BackendError, BackendErrorCode, MicrophoneDevice, RecordingArchive,
    RecordingEvent, RecordingProgressSink, SessionId, SmartMicChannelSpec, SmartMicConfig,
    SmartMicMixer, SmartMicStatus,
};

use super::{
    audio_backend_order, capture_time, classify_audio_error, is_loopback_device_name,
    native_input_alternatives, set_monitor_passive, start_pulse_reference_fallback,
    start_reference_capture, start_reference_stream, EchoSlot, LinuxRecordingArchive,
    LinuxRecordingOptions, LinuxWavWriter, ReferenceCapture,
};

const SMART_MIC_QUEUE_CAPACITY: usize = 2048;

/// One opened Linux microphone or reference stream owned by the capture owner
/// thread. Intentionally does not require `Send` so native streams are always
/// paused and dropped on the thread that created them.
pub(super) trait LinuxSmartMicStreamHandle {
    fn stop_and_release(self: Box<Self>);
}

struct LinuxCpalStreamHandle {
    stream: cpal::Stream,
    device_name: String,
}

impl LinuxSmartMicStreamHandle for LinuxCpalStreamHandle {
    fn stop_and_release(self: Box<Self>) {
        if let Err(err) = self.stream.pause() {
            log::warn!(
                "[smart-mic] pause Linux stream failed for {}: {err}",
                self.device_name
            );
        }
        drop(self.stream);
        log::info!("[smart-mic] released Linux stream for {}", self.device_name);
    }
}

pub(super) type SmartMicFrameCallback = Arc<dyn Fn(Vec<f32>, usize, u32, Instant) + Send + Sync>;
pub(super) type SmartMicErrorCallback = Arc<dyn Fn(BackendError) + Send + Sync>;

pub(super) trait LinuxSmartMicDeviceBackend: Send + Sync + 'static {
    fn list_devices(&self) -> Result<Vec<MicrophoneDevice>, BackendError>;
    fn open_stream(
        &self,
        device_name: &str,
        on_frame: SmartMicFrameCallback,
        on_error: SmartMicErrorCallback,
    ) -> Result<Box<dyn LinuxSmartMicStreamHandle>, BackendError>;
    fn start_playback_reference(
        &self,
        _reference_slot: &EchoSlot,
        _stop: &Arc<AtomicBool>,
    ) -> Option<Box<dyn LinuxSmartMicStreamHandle>> {
        None
    }
}

#[derive(Default)]
struct LinuxCpalSmartMicBackend {
    selected_host: Mutex<Option<(&'static str, cpal::HostId)>>,
}

impl LinuxSmartMicDeviceBackend for LinuxCpalSmartMicBackend {
    fn list_devices(&self) -> Result<Vec<MicrophoneDevice>, BackendError> {
        let available = cpal::available_hosts();
        let mut fallback_empty: Option<(&'static str, cpal::HostId)> = None;
        let mut last_error: Option<BackendError> = None;

        for backend in audio_backend_order() {
            let Some(host_id) = available
                .iter()
                .copied()
                .find(|id| id.name().eq_ignore_ascii_case(backend))
            else {
                continue;
            };
            let host = match cpal::host_from_id(host_id) {
                Ok(host) => host,
                Err(error) => {
                    let err = classify_audio_error(
                        &format!("initialize {backend} backend"),
                        error.to_string(),
                    );
                    if err.code == BackendErrorCode::PermissionDenied {
                        return Err(err);
                    }
                    last_error = Some(err);
                    continue;
                }
            };
            match crate::capabilities::enumerate_microphones_on_host(&host) {
                Ok(devices) if !devices.is_empty() => {
                    *self
                        .selected_host
                        .lock()
                        .expect("Linux smart-mic host lock poisoned") = Some((backend, host_id));
                    return Ok(devices);
                }
                Ok(_) => {
                    if fallback_empty.is_none() {
                        fallback_empty = Some((backend, host_id));
                    }
                }
                Err(err) if err.code == BackendErrorCode::PermissionDenied => return Err(err),
                Err(err) => {
                    log::warn!(
                        "[smart-mic] {backend} device enumeration failed; trying next backend: {err}"
                    );
                    last_error = Some(err);
                }
            }
        }

        if let Some(selected) = fallback_empty {
            *self
                .selected_host
                .lock()
                .expect("Linux smart-mic host lock poisoned") = Some(selected);
            return Ok(Vec::new());
        }

        Err(last_error.unwrap_or_else(|| {
            BackendError::new(
                BackendErrorCode::Platform,
                "no Linux audio backend is available for Smart Microphone",
            )
        }))
    }

    fn open_stream(
        &self,
        device_name: &str,
        on_frame: SmartMicFrameCallback,
        on_error: SmartMicErrorCallback,
    ) -> Result<Box<dyn LinuxSmartMicStreamHandle>, BackendError> {
        let (backend, host) = match *self
            .selected_host
            .lock()
            .expect("Linux smart-mic host lock poisoned")
        {
            Some((backend, host_id)) => {
                let host = cpal::host_from_id(host_id).map_err(|error| {
                    classify_audio_error(
                        &format!("reopen {backend} backend"),
                        error.to_string(),
                    )
                })?;
                (backend, host)
            }
            None => ("default", cpal::default_host()),
        };

        let devices = host.input_devices().map_err(|error| {
            classify_audio_error("enumerate input devices", error.to_string())
        })?;
        let mut target = None;
        for device in devices {
            let name = device.to_string();
            if name == device_name && !is_loopback_device_name(&name) {
                target = Some(device);
                break;
            }
        }
        let Some(mut device) = target else {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("{backend} backend: input device not found: {device_name}"),
            ));
        };
        set_monitor_passive(&mut device, false);

        let mut default_cfg = None;
        let initial_err = match device.default_input_config() {
            Ok(config) => {
                default_cfg = Some(config);
                match open_linux_cpal_config(
                    &device,
                    backend,
                    device_name,
                    config,
                    &on_frame,
                    &on_error,
                ) {
                    Ok(handle) => return Ok(handle),
                    Err(err) if err.code == BackendErrorCode::PermissionDenied => return Err(err),
                    Err(err) => err,
                }
            }
            Err(error) => classify_audio_error("default input config", error.to_string()),
        };
        if initial_err.code == BackendErrorCode::PermissionDenied {
            return Err(initial_err);
        }
        let Ok(ranges) = device.supported_input_configs() else {
            return Err(initial_err);
        };
        let mut last_err = initial_err;
        for config in native_input_alternatives(default_cfg.as_ref(), ranges) {
            match open_linux_cpal_config(
                &device,
                backend,
                device_name,
                config,
                &on_frame,
                &on_error,
            ) {
                Ok(handle) => return Ok(handle),
                Err(err) if err.code == BackendErrorCode::PermissionDenied => return Err(err),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }

    fn start_playback_reference(
        &self,
        reference_slot: &EchoSlot,
        stop: &Arc<AtomicBool>,
    ) -> Option<Box<dyn LinuxSmartMicStreamHandle>> {
        let (backend, host_id) = (*self
            .selected_host
            .lock()
            .expect("Linux smart-mic host lock poisoned"))?;
        if backend == "alsa" {
            return None;
        }
        let host = cpal::host_from_id(host_id).ok()?;
        let stream = match start_reference_stream(&host, backend, reference_slot, stop) {
            Ok(stream) => Some(stream),
            Err(error) => {
                log::warn!(
                    "[smart-mic] {backend} playback monitor unavailable; recording without AEC: {error}"
                );
                if backend == "pipewire" {
                    start_pulse_reference_fallback(reference_slot, stop)
                } else {
                    None
                }
            }
        }?;
        Some(Box::new(LinuxCpalStreamHandle {
            stream,
            device_name: format!("{backend}-playback-monitor"),
        }))
    }
}

fn open_linux_cpal_config(
    device: &cpal::Device,
    backend: &str,
    device_name: &str,
    supported: cpal::SupportedStreamConfig,
    on_frame: &SmartMicFrameCallback,
    on_error: &SmartMicErrorCallback,
) -> Result<Box<dyn LinuxSmartMicStreamHandle>, BackendError> {
    let config = supported.config();
    let sample_rate = supported.sample_rate();
    let channels = usize::from(supported.channels());
    let accepting = Arc::new(AtomicBool::new(false));

    macro_rules! build_fmt {
        ($sample:ty, $to_f32:expr) => {{
            let on_frame = Arc::clone(on_frame);
            let on_error = Arc::clone(on_error);
            let accepting_audio = Arc::clone(&accepting);
            let accepting_error = Arc::clone(&accepting);
            device
                .build_input_stream::<$sample, _, _>(
                    config,
                    move |data: &[$sample], info| {
                        if !accepting_audio.load(Ordering::Acquire) {
                            return;
                        }
                        let samples: Vec<f32> = data.iter().copied().map($to_f32).collect();
                        on_frame(samples, channels, sample_rate, capture_time(info));
                    },
                    move |err| {
                        if !accepting_error.load(Ordering::Acquire) {
                            return;
                        }
                        on_error(classify_audio_error("smart-mic stream", err.to_string()));
                    },
                    None,
                )
                .map_err(|err| classify_audio_error("build smart-mic stream", err.to_string()))
        }};
    }

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => build_fmt!(f32, |s: f32| s),
        cpal::SampleFormat::F64 => build_fmt!(f64, |s: f64| s as f32),
        cpal::SampleFormat::I64 => build_fmt!(i64, |s: i64| (s as f64 / i64::MAX as f64) as f32),
        cpal::SampleFormat::U64 => {
            build_fmt!(u64, |s: u64| ((s as f64 / u64::MAX as f64) * 2.0 - 1.0) as f32)
        }
        cpal::SampleFormat::U32 => {
            build_fmt!(u32, |s: u32| (s as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32)
        }
        cpal::SampleFormat::I16 => build_fmt!(i16, |s: i16| s as f32 / i16::MAX as f32),
        cpal::SampleFormat::U16 => build_fmt!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0),
        cpal::SampleFormat::I32 => build_fmt!(i32, |s: i32| s as f32 / i32::MAX as f32),
        cpal::SampleFormat::I8 => build_fmt!(i8, |s: i8| s as f32 / i8::MAX as f32),
        cpal::SampleFormat::U8 => build_fmt!(u8, |s: u8| (s as f32 - 128.0) / 128.0),
        other => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            format!("unsupported Linux smart-mic sample format: {other:?}"),
        )),
    }?;
    stream
        .play()
        .map_err(|err| classify_audio_error("start smart-mic stream", err.to_string()))?;
    accepting.store(true, Ordering::Release);
    log::info!(
        "[smart-mic] opened Linux backend={backend} device={device_name} format={:?} rate={sample_rate}Hz channels={channels}",
        supported.sample_format()
    );
    Ok(Box::new(LinuxCpalStreamHandle {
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
        error: BackendError,
    },
    Stop,
    Cancel,
}

enum OwnerStartup {
    Started {
        archive: Option<Arc<LinuxRecordingArchive>>,
    },
    Fallback,
    Failed(BackendError),
}

pub(super) enum LinuxSmartMicStartOutcome {
    Started(Box<dyn ActiveRecording>),
    FallbackToStandard { total_count: usize },
}

struct LinuxSmartMicActiveRecording {
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    runtime_error: Arc<Mutex<Option<BackendError>>>,
    archive: Option<Arc<LinuxRecordingArchive>>,
    mute: Option<crate::audio_mute::AudioMuteGuard>,
    _media: Option<crate::mpris::MediaLease>,
    reference: Option<ReferenceCapture>,
}

impl LinuxSmartMicActiveRecording {
    fn shutdown_owner(&mut self, cancelled: bool) -> Result<(), BackendError> {
        if cancelled {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.stop.store(true, Ordering::SeqCst);
        let thread = self.thread.take();
        if let Some(handle) = &thread {
            handle.thread().unpark();
        }
        let join_result = if let Some(handle) = thread {
            handle.join().map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    "Linux Smart Microphone thread panicked while stopping",
                )
            })
        } else {
            Ok(())
        };
        drop(self.reference.take());
        self.mute.take();
        self._media.take();
        join_result
    }
}

impl Drop for LinuxSmartMicActiveRecording {
    fn drop(&mut self) {
        if self.thread.is_some() {
            let _ = self.shutdown_owner(true);
        } else {
            drop(self.reference.take());
            self.mute.take();
            self._media.take();
        }
    }
}

impl ActiveRecording for LinuxSmartMicActiveRecording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive
            .as_ref()
            .map(|archive| Arc::clone(archive) as Arc<dyn RecordingArchive>)
    }

    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let runtime_error = Arc::clone(&self.runtime_error);
            tokio::task::spawn_blocking(move || {
                self.shutdown_owner(false)?;
                runtime_error
                    .lock()
                    .expect("Linux smart-mic error lock poisoned")
                    .take()
                    .map_or(Ok(()), Err)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("Linux smart-mic stop task failed: {error}"),
                )
            })?
        })
    }
}

pub(super) fn start_linux_smart_mic_recording(
    session_id: SessionId,
    options: LinuxRecordingOptions,
    config: SmartMicConfig,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
) -> Result<LinuxSmartMicStartOutcome, BackendError> {
    start_linux_smart_mic_with_backend(
        Arc::new(LinuxCpalSmartMicBackend::default()),
        session_id,
        options,
        config,
        consumer,
        progress,
        true,
    )
}

pub(super) fn start_linux_smart_mic_with_backend(
    backend: Arc<dyn LinuxSmartMicDeviceBackend>,
    session_id: SessionId,
    options: LinuxRecordingOptions,
    config: SmartMicConfig,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    enable_system_hooks: bool,
) -> Result<LinuxSmartMicStartOutcome, BackendError> {
    let devices = match backend.list_devices() {
        Ok(devices) => devices,
        Err(error) if error.code == BackendErrorCode::PermissionDenied => {
            if enable_system_hooks {
                crate::notifications::publish(crate::notifications::Notice::AuthorizationFailed);
            }
            return Err(error);
        }
        Err(error) => {
            log::warn!(
                "[smart-mic] Linux list_devices failed ({error}); falling back to standard single-mic"
            );
            return Ok(LinuxSmartMicStartOutcome::FallbackToStandard { total_count: 0 });
        }
    };

    let participating = select_participating_devices(
        &devices,
        options.preferred_device_name.as_deref(),
        &config.excluded_devices,
    );
    if participating.is_empty() {
        log::warn!(
            "[smart-mic] no participating Linux microphones available (detected={}); falling back to standard single-mic",
            devices.len()
        );
        return Ok(LinuxSmartMicStartOutcome::FallbackToStandard {
            total_count: devices.len(),
        });
    }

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

    let far_end = if enable_system_hooks
        && !audio_processing.echo_cancellation_enabled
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
    let cancel = Arc::new(AtomicBool::new(false));
    let capture_guard = crate::session_lifecycle::admit_capture(&stop)?;
    let runtime_error = Arc::new(Mutex::new(None));
    let (startup_tx, startup_rx) = sync_channel::<OwnerStartup>(1);
    let total_attempted = participating.len();

    let owner_stop = Arc::clone(&stop);
    let owner_cancel = Arc::clone(&cancel);
    let owner_runtime_error = Arc::clone(&runtime_error);
    let thread = thread::Builder::new()
        .name("openless-linux-smart-mic-owner".into())
        .spawn(move || {
            let _capture = capture_guard;
            if owner_stop.load(Ordering::Acquire) {
                let _ = startup_tx.send(OwnerStartup::Failed(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Linux Smart Microphone capture stopped before startup",
                )));
                return;
            }
            run_smart_mic_owner_thread(
                session_id,
                backend,
                participating,
                preferred_device_name,
                recordings_dir,
                require_archive,
                archive_processed,
                archive_raw,
                audio_processing,
                far_end,
                consumer,
                progress,
                enable_system_hooks,
                owner_stop,
                owner_cancel,
                owner_runtime_error,
                startup_tx,
            );
        })
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to spawn Linux Smart Microphone thread: {error}"),
            )
        })?;

    match startup_rx.recv() {
        Ok(OwnerStartup::Started { archive }) => {
            let mute = if enable_system_hooks && mute_during_recording {
                match crate::audio_mute::AudioMuteGuard::activate() {
                    Ok(guard) => Some(guard),
                    Err(error) => {
                        log::warn!(
                            "[audio-mute] failed to mute output; capture continues: {error}"
                        );
                        None
                    }
                }
            } else {
                None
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
            let media = enable_system_hooks
                .then(|| crate::mpris::MediaLease::start(&stop))
                .flatten();
            Ok(LinuxSmartMicStartOutcome::Started(Box::new(
                LinuxSmartMicActiveRecording {
                    stop,
                    cancel,
                    thread: Some(thread),
                    runtime_error,
                    archive,
                    mute,
                    _media: media,
                    reference,
                },
            )))
        }
        Ok(OwnerStartup::Fallback) => {
            let _ = thread.join();
            Ok(LinuxSmartMicStartOutcome::FallbackToStandard {
                total_count: total_attempted,
            })
        }
        Ok(OwnerStartup::Failed(error)) => {
            let _ = thread.join();
            if enable_system_hooks {
                crate::notifications::publish(if error.code == BackendErrorCode::PermissionDenied {
                    crate::notifications::Notice::AuthorizationFailed
                } else {
                    crate::notifications::Notice::DeviceLost
                });
            }
            Err(error)
        }
        Err(error) => {
            let _ = thread.join();
            Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("Linux Smart Microphone owner thread exited during startup: {error}"),
            ))
        }
    }
}

struct CreatedArchives {
    writer: Option<Arc<Mutex<LinuxWavWriter>>>,
    archive: Option<Arc<LinuxRecordingArchive>>,
    raw_writer: Option<Arc<Mutex<LinuxWavWriter>>>,
}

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
                            Ok((raw_writer, _raw_archive)) => Some(Arc::new(Mutex::new(raw_writer))),
                            Err(error) => {
                                log::warn!("failed to create Linux smart-mic raw archive: {error}");
                                None
                            }
                        }
                    } else {
                        None
                    };
                    Ok(CreatedArchives {
                        writer: Some(Arc::new(Mutex::new(writer))),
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
                    log::warn!("failed to create Linux smart-mic recording archive: {error}");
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

#[allow(clippy::too_many_arguments)]
fn run_smart_mic_owner_thread(
    session_id: SessionId,
    backend: Arc<dyn LinuxSmartMicDeviceBackend>,
    participating: Vec<MicrophoneDevice>,
    preferred_device_name: Option<String>,
    recordings_dir: Option<std::path::PathBuf>,
    require_archive: bool,
    archive_processed: bool,
    archive_raw: bool,
    audio_processing: AudioProcessingConfig,
    far_end: Option<openless_core::FarEndQueue>,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    enable_system_hooks: bool,
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    runtime_error: Arc<Mutex<Option<BackendError>>>,
    startup_tx: SyncSender<OwnerStartup>,
) {
    let total_attempted = participating.len();
    let (msg_tx, msg_rx) = sync_channel::<WorkerMsg>(SMART_MIC_QUEUE_CAPACITY);
    let accepting_audio = Arc::new(AtomicBool::new(true));
    let preferred = preferred_device_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut opened_streams: Vec<Box<dyn LinuxSmartMicStreamHandle>> = Vec::new();
    let mut opened_specs: Vec<SmartMicChannelSpec> = Vec::new();

    for device in &participating {
        let channel_id = opened_specs.len();
        let tx_frame = msg_tx.clone();
        let accepting_frame = Arc::clone(&accepting_audio);
        let on_frame: SmartMicFrameCallback =
            Arc::new(move |samples, channels, sample_rate, captured_at| {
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
        let on_error: SmartMicErrorCallback = Arc::new(move |error| {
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
            Err(error) if error.code == BackendErrorCode::PermissionDenied => {
                accepting_audio.store(false, Ordering::Release);
                for handle in opened_streams {
                    handle.stop_and_release();
                }
                let _ = startup_tx.send(OwnerStartup::Failed(error));
                return;
            }
            Err(error) => {
                log::warn!(
                    "[smart-mic] Linux failed to open {}: {error}",
                    device.name
                );
            }
        }
    }

    if opened_streams.is_empty() {
        log::warn!(
            "[smart-mic] Linux failed to open any participating device (attempted={total_attempted}); requesting standard fallback"
        );
        let _ = startup_tx.send(OwnerStartup::Fallback);
        return;
    }

    let CreatedArchives {
        writer,
        archive,
        raw_writer,
    } = match create_archives(
        session_id,
        recordings_dir,
        require_archive,
        archive_processed,
        archive_raw,
    ) {
        Ok(created) => created,
        Err(error) => {
            accepting_audio.store(false, Ordering::Release);
            for handle in opened_streams {
                handle.stop_and_release();
            }
            let _ = startup_tx.send(OwnerStartup::Failed(error));
            return;
        }
    };

    let reference_slot: EchoSlot = Arc::new(Mutex::new(None));
    let reference_stream = if enable_system_hooks && audio_processing.echo_cancellation_enabled {
        backend.start_playback_reference(&reference_slot, &stop)
    } else {
        None
    };

    let mixer = SmartMicMixer::new(opened_specs, total_attempted);
    let initial_status = mixer.initial_status();
    let last_status = Arc::new(Mutex::new(None::<SmartMicStatus>));
    publish_status(&progress, &last_status, initial_status);

    let worker_ref = Arc::clone(&reference_slot);
    let worker_stop = Arc::clone(&stop);
    let worker_cancel = Arc::clone(&cancel);
    let worker_runtime_error = Arc::clone(&runtime_error);
    let owner_thread = thread::current();

    let worker_handle = match thread::Builder::new()
        .name("openless-linux-smart-mic-worker".into())
        .spawn(move || {
            run_smart_mic_worker(
                mixer,
                msg_rx,
                audio_processing,
                consumer,
                progress,
                last_status,
                writer,
                archive_processed,
                raw_writer,
                far_end,
                worker_ref,
                enable_system_hooks,
                worker_runtime_error,
                worker_stop,
                worker_cancel,
                owner_thread,
            );
        }) {
        Ok(handle) => handle,
        Err(error) => {
            accepting_audio.store(false, Ordering::Release);
            for handle in opened_streams {
                handle.stop_and_release();
            }
            reference_slot
                .lock()
                .expect("Linux echo reference lock poisoned")
                .take();
            if let Some(reference) = reference_stream {
                reference.stop_and_release();
            }
            let _ = startup_tx.send(OwnerStartup::Failed(BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to spawn Linux Smart Microphone worker: {error}"),
            )));
            return;
        }
    };

    let _ = startup_tx.send(OwnerStartup::Started { archive });

    while !stop.load(Ordering::Acquire) {
        thread::park_timeout(Duration::from_millis(25));
    }

    accepting_audio.store(false, Ordering::Release);
    for handle in opened_streams {
        handle.stop_and_release();
    }
    reference_slot
        .lock()
        .expect("Linux echo reference lock poisoned")
        .take();
    if let Some(reference) = reference_stream {
        reference.stop_and_release();
    }
    log::info!("[smart-mic] Linux all streams released");

    let shutdown_msg = if cancel.load(Ordering::Acquire) {
        WorkerMsg::Cancel
    } else {
        WorkerMsg::Stop
    };
    let _ = msg_tx.send(shutdown_msg);
    drop(msg_tx);
    if let Err(err) = worker_handle.join() {
        log::warn!("[smart-mic] Linux worker join failed: {err:?}");
    }
}

fn publish_status(
    progress: &Arc<dyn RecordingProgressSink>,
    last: &Arc<Mutex<Option<SmartMicStatus>>>,
    status: SmartMicStatus,
) {
    {
        let mut prev = last.lock().expect("Linux smart-mic status lock poisoned");
        if prev.as_ref() == Some(&status) {
            return;
        }
        *prev = Some(status.clone());
    }
    let _ = progress.publish(RecordingEvent::SmartMic(status));
}

fn pcm_rms_level(pcm_i16_le: &[u8]) -> f32 {
    let samples = pcm_i16_le.as_chunks::<2>().0;
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&bytes| {
            let s = i16::from_le_bytes(bytes) as f64 / i16::MAX as f64;
            s * s
        })
        .sum();
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    if rms.is_finite() {
        rms.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
fn run_smart_mic_worker(
    mut mixer: SmartMicMixer,
    rx: Receiver<WorkerMsg>,
    audio_processing: AudioProcessingConfig,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    last_status: Arc<Mutex<Option<SmartMicStatus>>>,
    writer: Option<Arc<Mutex<LinuxWavWriter>>>,
    write_processed: bool,
    raw_writer: Option<Arc<Mutex<LinuxWavWriter>>>,
    far_end: Option<openless_core::FarEndQueue>,
    reference_slot: EchoSlot,
    enable_system_hooks: bool,
    runtime_error: Arc<Mutex<Option<BackendError>>>,
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    owner_thread: thread::Thread,
) {
    let started = Instant::now();
    let mut processor = AudioProcessor::new(audio_processing);
    if let Some(queue) = far_end.clone() {
        processor.attach_far_end(queue);
    }
    let plain_input = !audio_processing.enhancement_enabled
        && !audio_processing.echo_cancellation_enabled
        && far_end.is_none();

    let append_archive = |sink: &Option<Arc<Mutex<LinuxWavWriter>>>, pcm: &[u8], label: &str| {
        let Some(writer) = sink.as_ref() else {
            return;
        };
        if let Err(error) = writer
            .lock()
            .expect("Linux WAV writer lock poisoned")
            .append(pcm)
        {
            log::warn!("Linux smart-mic {label} write failed: {error}");
        }
    };

    let emit_winning =
        |winning: &[f32], captured_at: Instant, processor: &mut AudioProcessor| {
            if winning.is_empty() {
                return;
            }
            let need_raw =
                plain_input || raw_writer.is_some() || (!write_processed && writer.is_some());
            let raw_pcm = need_raw.then(|| openless_core::pcm_f32_to_i16_le(winning));
            if let Some(raw_bytes) = &raw_pcm {
                if raw_writer.is_some() {
                    append_archive(&raw_writer, raw_bytes, "raw archive");
                }
                if !write_processed {
                    append_archive(&writer, raw_bytes, "recording archive");
                }
            }
            if plain_input {
                if let Some(pcm_bytes) = raw_pcm {
                    let level = pcm_rms_level(&pcm_bytes);
                    consumer.consume_pcm_chunk(&pcm_bytes);
                    if write_processed {
                        append_archive(&writer, &pcm_bytes, "recording archive");
                    }
                    let _ = progress.publish_level(started.elapsed().as_millis() as u64, level);
                }
                return;
            }
            let reference = if audio_processing.echo_cancellation_enabled {
                reference_slot
                    .lock()
                    .expect("Linux echo reference lock poisoned")
                    .clone()
            } else {
                None
            };
            let reference_samples = reference.as_ref().and_then(|buffer| {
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
                reference_samples.as_deref(),
            ) {
                consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
                if write_processed {
                    append_archive(&writer, &chunk.pcm_i16_le, "recording archive");
                }
                let _ = progress.publish_level(started.elapsed().as_millis() as u64, chunk.level);
            }
        };

    let mut faulted_all = false;
    let handle_all_failed = |faulted_all: &mut bool| {
        if *faulted_all {
            return;
        }
        *faulted_all = true;
        let err = BackendError::new(
            BackendErrorCode::Platform,
            "all participating Linux microphones disconnected",
        );
        if enable_system_hooks {
            crate::notifications::publish(crate::notifications::Notice::DeviceLost);
        }
        {
            let mut slot = runtime_error
                .lock()
                .expect("Linux smart-mic error lock poisoned");
            if slot.is_none() {
                *slot = Some(err.clone());
            }
        }
        let _ = progress.publish(RecordingEvent::Fatal(err));
        stop.store(true, Ordering::Release);
        owner_thread.unpark();
    };

    while let Ok(msg) = rx.recv() {
        if cancel.load(Ordering::Acquire) || crate::session_lifecycle::capture_blocked() {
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
                    publish_status(&progress, &last_status, status);
                }
                emit_winning(&output.samples, captured_at, &mut processor);
                if mixer.healthy_count() == 0 {
                    handle_all_failed(&mut faulted_all);
                }
            }
            WorkerMsg::ChannelError { channel_id, error } => {
                log::warn!("[smart-mic] Linux channel={channel_id} stream error: {error}");
                let output = mixer.mark_channel_failed(channel_id);
                if let Some(status) = output.status_update {
                    publish_status(&progress, &last_status, status);
                }
                emit_winning(&output.samples, Instant::now(), &mut processor);
                if mixer.healthy_count() == 0 {
                    handle_all_failed(&mut faulted_all);
                }
            }
            WorkerMsg::Stop => {
                let tail = mixer.finish();
                if let Some(status) = tail.status_update {
                    publish_status(&progress, &last_status, status);
                }
                emit_winning(&tail.samples, Instant::now(), &mut processor);
                if let Some(chunk) = processor.finish() {
                    consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
                    if write_processed {
                        append_archive(&writer, &chunk.pcm_i16_le, "recording archive");
                    }
                    let _ =
                        progress.publish_level(started.elapsed().as_millis() as u64, chunk.level);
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
