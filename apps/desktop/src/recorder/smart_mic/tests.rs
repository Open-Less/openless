use super::*;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex as StdMutex;

use openless_core::{SmartMicFallbackReason, SmartMicMode};

enum SmartMicStartOutcome {
    Started {
        recorder: SmartMicRecorder,
        runtime_errors: Receiver<RecorderError>,
        archive_active: bool,
    },
    FallbackToStandard {
        total_count: usize,
    },
}

#[allow(clippy::too_many_arguments)]
fn start_mock(
    backend: Arc<dyn SmartMicDeviceBackend>,
    preferred: Option<String>,
    config: SmartMicConfig,
    consumer: Arc<dyn AudioConsumer>,
    level: Arc<dyn Fn(f32) + Send + Sync>,
    status: Option<SmartMicStatusHandler>,
    archives: ArchiveTargets,
    processing: AudioProcessingConfig,
) -> Result<SmartMicStartOutcome, RecorderError> {
    match SmartMicStagedRecorder::start_with_backend(
        backend,
        preferred,
        config,
        64000,
        processing,
        false,
        || false,
    )? {
        SmartMicStagedStartOutcome::Started(staged) => {
            let (recorder, runtime_errors, archive_active) = staged.commit(
                consumer,
                level,
                status.unwrap_or_else(|| Arc::new(|_| {})),
                archives,
            )?;
            Ok(SmartMicStartOutcome::Started {
                recorder,
                runtime_errors,
                archive_active,
            })
        }
        SmartMicStagedStartOutcome::FallbackToStandard { total_count } => {
            Ok(SmartMicStartOutcome::FallbackToStandard { total_count })
        }
    }
}

fn test_archive_path(prefix: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{}.wav",
        std::process::id(),
        NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed),
    ))
}

struct MockDeviceSpec {
    name: String,
    is_default: bool,
    open_error: Option<RecorderError>,
}

struct MockStreamCallbacks {
    on_frame: FrameCallback,
    on_error: ErrorCallback,
}

struct MockSmartMicBackend {
    devices: Vec<MockDeviceSpec>,
    list_error: Option<RecorderError>,
    interrupted: AtomicBool,
    opened_names: StdMutex<Vec<String>>,
    open_count: Arc<AtomicUsize>,
    released_count: Arc<AtomicUsize>,
    callbacks: StdMutex<HashMap<String, MockStreamCallbacks>>,
}

impl MockSmartMicBackend {
    fn new(devices: Vec<MockDeviceSpec>) -> Arc<Self> {
        Arc::new(Self {
            devices,
            list_error: None,
            interrupted: AtomicBool::new(false),
            opened_names: StdMutex::new(Vec::new()),
            open_count: Arc::new(AtomicUsize::new(0)),
            released_count: Arc::new(AtomicUsize::new(0)),
            callbacks: StdMutex::new(HashMap::new()),
        })
    }

    fn push_audio(&self, device_name: &str, samples: Vec<f32>, channels: usize, sample_rate: u32) {
        let cb = self
            .callbacks
            .lock()
            .unwrap()
            .get(device_name)
            .map(|c| Arc::clone(&c.on_frame));
        if let Some(cb) = cb {
            cb(samples, channels, sample_rate, Instant::now());
        }
    }

    fn trigger_error(&self, device_name: &str, error: RecorderError) {
        let cb = self
            .callbacks
            .lock()
            .unwrap()
            .get(device_name)
            .map(|c| Arc::clone(&c.on_error));
        if let Some(cb) = cb {
            cb(error);
        }
    }

    fn opened_count(&self) -> usize {
        self.open_count.load(Ordering::Acquire)
    }

    fn released_count(&self) -> usize {
        self.released_count.load(Ordering::Acquire)
    }

    fn opened_names(&self) -> Vec<String> {
        self.opened_names.lock().unwrap().clone()
    }
}

struct MockStreamHandle {
    owner: thread::ThreadId,
    released_count: Arc<AtomicUsize>,
}

impl SmartMicStreamHandle for MockStreamHandle {
    fn stop_and_release(self: Box<Self>) {
        assert_eq!(self.owner, thread::current().id());
        self.released_count.fetch_add(1, Ordering::AcqRel);
    }
}

impl SmartMicDeviceBackend for MockSmartMicBackend {
    fn session_interrupted(&self) -> bool {
        self.interrupted.load(Ordering::Acquire)
    }

    fn list_devices(&self) -> Result<Vec<CoreMicrophoneDevice>, RecorderError> {
        if let Some(err) = &self.list_error {
            return Err(err.clone());
        }
        Ok(self
            .devices
            .iter()
            .map(|d| CoreMicrophoneDevice {
                id: d.name.clone(),
                name: d.name.clone(),
                is_default: d.is_default,
            })
            .collect())
    }

    fn open_stream(
        &self,
        device_name: &str,
        on_frame: FrameCallback,
        on_error: ErrorCallback,
    ) -> Result<Box<dyn SmartMicStreamHandle>, RecorderError> {
        let spec = self
            .devices
            .iter()
            .find(|d| d.name == device_name)
            .ok_or_else(|| RecorderError::EngineFailed(format!("missing device {device_name}")))?;
        if let Some(err) = &spec.open_error {
            return Err(err.clone());
        }
        self.opened_names
            .lock()
            .unwrap()
            .push(device_name.to_owned());
        self.open_count.fetch_add(1, Ordering::AcqRel);
        self.callbacks.lock().unwrap().insert(
            device_name.to_owned(),
            MockStreamCallbacks { on_frame, on_error },
        );
        Ok(Box::new(MockStreamHandle {
            owner: thread::current().id(),
            released_count: Arc::clone(&self.released_count),
        }))
    }
}

#[derive(Default)]
struct CaptureBufferConsumer {
    bytes: StdMutex<Vec<u8>>,
}

impl CaptureBufferConsumer {
    fn pcm(&self) -> Vec<u8> {
        self.bytes.lock().unwrap().clone()
    }
}

impl AudioConsumer for CaptureBufferConsumer {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.bytes.lock().unwrap().extend_from_slice(pcm);
    }
}

fn synth_speech(sample_rate: u32, duration_ms: usize, amplitude: f32, base_f0: f32) -> Vec<f32> {
    let total = (sample_rate as usize * duration_ms) / 1000;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0f32;
    let dt = 1.0 / sample_rate as f32;
    for i in 0..total {
        let t = i as f32 * dt;
        let syl_wave = (TAU * 4.5 * t).sin();
        let syl_env = if syl_wave > -0.25 {
            ((syl_wave + 0.25) / 1.25).powf(0.85)
        } else {
            0.03
        };
        let f0 = base_f0 + 16.0 * (TAU * 1.2 * t).sin();
        phase += TAU * f0 * dt;
        let f1 = 560.0 + 160.0 * (TAU * 1.5 * t).sin();
        let f2 = 1600.0 + 380.0 * (TAU * 2.0 * t).cos();
        let mut s = 0.0f32;
        let mut w_sum = 0.0f32;
        for h in 1..=16 {
            let freq = f0 * h as f32;
            if freq > 3500.0 {
                break;
            }
            let g1 = (-((freq - f1) / 180.0).powi(2)).exp();
            let g2 = 0.85 * (-((freq - f2) / 260.0).powi(2)).exp();
            let w = (g1 + g2 + 0.08 / h as f32) / (1.0 + 0.06 * h as f32);
            s += w * (phase * h as f32).sin();
            w_sum += w;
        }
        out.push(((s / w_sum.max(1e-6) * 2.4) * syl_env * amplitude).clamp(-0.98, 0.98));
    }
    out
}

fn synth_noise(sample_rate: u32, duration_ms: usize, rms_amp: f32, mut state: u64) -> Vec<f32> {
    let total = (sample_rate as usize * duration_ms) / 1000;
    let scale = rms_amp * 1.732_05;
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let v = ((state >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0;
        out.push((v * scale).clamp(-0.98, 0.98));
    }
    out
}

fn synth_marker_tone(sample_rate: u32, duration_ms: usize, freq: f32, amp: f32) -> Vec<f32> {
    let total = (sample_rate as usize * duration_ms) / 1000;
    (0..total)
        .map(|i| (TAU * freq * i as f32 / sample_rate as f32).sin() * amp)
        .collect()
}

fn tone_magnitude_16k_pcm(pcm_i16_le: &[u8], freq_hz: f64) -> f32 {
    let samples = pcm_i16_le.as_chunks::<2>().0;
    if samples.is_empty() {
        return 0.0;
    }
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for (i, &bytes) in samples.iter().enumerate() {
        let s = i16::from_le_bytes(bytes) as f64 / i16::MAX as f64;
        let angle = std::f64::consts::TAU * freq_hz * i as f64 / 16_000.0;
        re += s * angle.cos();
        im += s * angle.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / samples.len() as f64) as f32
}

#[test]
fn mock_multi_mic_mixed_rates_archives_only_winning_track_and_releases_all() {
    let backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Living Room 48k".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Bedroom 44.1k".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let consumer = Arc::new(CaptureBufferConsumer::default());
    let statuses = Arc::new(StdMutex::new(Vec::<SmartMicStatus>::new()));
    let status_slot = Arc::clone(&statuses);
    let processed_path = test_archive_path("smart-mic-processed");
    let raw_path = processed_path.with_extension("raw.wav");

    let outcome = start_mock(
        Arc::clone(&backend) as Arc<dyn SmartMicDeviceBackend>,
        Some("Living Room 48k".into()),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        Some(Arc::new(move |status| {
            status_slot.lock().unwrap().push(status);
        })),
        ArchiveTargets {
            processed: Some(processed_path.clone()),
            raw: Some(raw_path.clone()),
            write_processed: true,
        },
        AudioProcessingConfig::default(),
    )
    .unwrap();

    let SmartMicStartOutcome::Started {
        recorder,
        runtime_errors,
        archive_active,
    } = outcome
    else {
        panic!("expected SmartMicStartOutcome::Started");
    };
    assert!(archive_active);
    assert_eq!(backend.opened_count(), 2);

    // Living Room carries clear 48 kHz stereo speech; Bedroom carries a distinct 6200 Hz
    // out-of-band unselected marker tone at 44.1 kHz mono.
    let total_ms = 1_200;
    let living_mono = synth_speech(48_000, total_ms, 0.14, 155.0);
    let mut living_stereo = Vec::with_capacity(living_mono.len() * 2);
    for s in living_mono {
        living_stereo.push(s);
        living_stereo.push(s);
    }
    let bedroom_marker = synth_marker_tone(44_100, total_ms, 6_200.0, 0.35);

    let mut pos_48 = 0usize;
    let mut pos_44 = 0usize;
    for t in 0..(total_ms / 10) {
        let next_48 = ((t + 1) * 480) * 2;
        let next_44 = ((t + 1) * 44_100) / 100;
        backend.push_audio(
            "Living Room 48k",
            living_stereo[pos_48..next_48.min(living_stereo.len())].to_vec(),
            2,
            48_000,
        );
        backend.push_audio(
            "Bedroom 44.1k",
            bedroom_marker[pos_44..next_44.min(bedroom_marker.len())].to_vec(),
            1,
            44_100,
        );
        pos_48 = next_48;
        pos_44 = next_44;
    }

    recorder.stop();
    assert_eq!(
        backend.released_count(),
        2,
        "must release all streams on stop"
    );
    assert!(runtime_errors.try_recv().is_err());

    let pcm = consumer.pcm();
    assert!(pcm.len() >= 16_000 * 2, "expected winning PCM delivered");
    // Unselected 6200 Hz track must NEVER appear in consumer PCM or either archive!
    assert!(
        tone_magnitude_16k_pcm(&pcm, 6_200.0) < 0.005,
        "unselected track leaked into consumer PCM"
    );

    let processed_wav = std::fs::read(&processed_path).unwrap();
    let raw_wav = std::fs::read(&raw_path).unwrap();
    let processed_pcm = openless_core::audio::decode_dictation_wav(&processed_wav).unwrap();
    let raw_pcm = openless_core::audio::decode_dictation_wav(&raw_wav).unwrap();
    assert_eq!(processed_pcm, pcm.as_slice());
    assert_eq!(raw_pcm, pcm.as_slice());
    assert!(tone_magnitude_16k_pcm(processed_pcm, 6_200.0) < 0.005);
    assert!(tone_magnitude_16k_pcm(raw_pcm, 6_200.0) < 0.005);

    let recorded_statuses = statuses.lock().unwrap().clone();
    assert!(recorded_statuses
        .iter()
        .any(|s| s.mode == SmartMicMode::MultiMic
            && s.active_device.as_deref() == Some("Living Room 48k")));

    let _ = std::fs::remove_file(processed_path);
    let _ = std::fs::remove_file(raw_path);
}

#[test]
fn mock_mid_recording_disconnect_fails_over_and_all_fail_reports_runtime_error() {
    let backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Living Room".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Bedroom".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let consumer = Arc::new(CaptureBufferConsumer::default());
    let (fallback_tx, fallback_rx) = channel();

    let SmartMicStartOutcome::Started {
        recorder,
        runtime_errors,
        ..
    } = start_mock(
        Arc::clone(&backend) as Arc<dyn SmartMicDeviceBackend>,
        Some("Living Room".into()),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        Some(Arc::new(move |status| {
            if status.healthy_count == 1 {
                fallback_tx.send(status).unwrap();
            }
        })),
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .unwrap()
    else {
        panic!("expected Started");
    };

    let speech_a = synth_speech(16_000, 600, 0.14, 150.0);
    let speech_b = synth_speech(16_000, 1_000, 0.12, 175.0);
    for t in 0..40 {
        let s = t * 160;
        backend.push_audio("Living Room", speech_a[s..s + 160].to_vec(), 1, 16_000);
        backend.push_audio("Bedroom", speech_b[s..s + 160].to_vec(), 1, 16_000);
    }

    // Disconnect Living Room mid-recording -> must fail over to Bedroom without fatal error!
    backend.trigger_error(
        "Living Room",
        RecorderError::EngineFailed("USB device unplugged".into()),
    );
    for t in 40..80 {
        let s = t * 160;
        backend.push_audio("Bedroom", speech_b[s..s + 160].to_vec(), 1, 16_000);
    }
    // Wait for the worker to consume the disconnect, independent of how
    // long the queued audio takes to process on a shared CI runner.
    let fallback = fallback_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("expected failover to the remaining microphone");
    assert_eq!(fallback.mode, SmartMicMode::SingleDeviceFallback);
    assert_eq!(
        fallback.fallback_reason,
        Some(SmartMicFallbackReason::DeviceDisconnected)
    );
    assert_eq!(fallback.active_device.as_deref(), Some("Bedroom"));
    assert!(matches!(
        runtime_errors.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));

    // Now disconnect the last remaining mic -> must emit a fatal runtime error!
    backend.trigger_error(
        "Bedroom",
        RecorderError::EngineFailed("second device unplugged".into()),
    );
    let fatal = runtime_errors
        .recv_timeout(Duration::from_secs(2))
        .expect("expected fatal error when all mics disconnect");
    assert!(fatal.to_string().contains("disconnected"));

    recorder.stop();
    assert_eq!(consumer.pcm().len(), 80 * 160 * 2);
    assert_eq!(backend.released_count(), 2);
}

#[test]
fn mock_partial_open_single_device_all_fail_and_permission_denied() {
    // 1. Partial open failure (2 of 3 open -> DegradedFallback / PartialOpenFailed).
    let partial_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Mic A".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Broken Mic".into(),
            is_default: false,
            open_error: Some(RecorderError::EngineFailed("busy".into())),
        },
        MockDeviceSpec {
            name: "Mic C".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let statuses = Arc::new(StdMutex::new(Vec::<SmartMicStatus>::new()));
    let slot = Arc::clone(&statuses);
    let SmartMicStartOutcome::Started { recorder, .. } = start_mock(
        Arc::clone(&partial_backend) as Arc<dyn SmartMicDeviceBackend>,
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(|_| {}),
        Some(Arc::new(move |s| slot.lock().unwrap().push(s))),
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .unwrap() else {
        panic!("expected partial start to continue");
    };
    recorder.stop();
    assert_eq!(partial_backend.opened_count(), 2);
    assert_eq!(partial_backend.released_count(), 2);
    assert!(statuses.lock().unwrap().iter().any(|s| {
        s.mode == SmartMicMode::DegradedFallback
            && s.fallback_reason == Some(SmartMicFallbackReason::PartialOpenFailed)
            && s.healthy_count == 2
            && s.total_count == 3
    }));

    // 2. Single non-excluded device (virtual cable excluded -> never opened!).
    let single_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Built-in Mic".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "BlackHole 2ch".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let single_statuses = Arc::new(StdMutex::new(Vec::<SmartMicStatus>::new()));
    let slot = Arc::clone(&single_statuses);
    let SmartMicStartOutcome::Started { recorder, .. } = start_mock(
        Arc::clone(&single_backend) as Arc<dyn SmartMicDeviceBackend>,
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: vec!["BlackHole 2ch".into()],
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(|_| {}),
        Some(Arc::new(move |s| slot.lock().unwrap().push(s))),
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .unwrap() else {
        panic!("expected single device start");
    };
    recorder.stop();
    assert_eq!(single_backend.opened_names(), vec!["Built-in Mic"]);
    assert_eq!(single_backend.released_count(), 1);
    assert!(single_statuses.lock().unwrap().iter().any(|s| {
        s.mode == SmartMicMode::SingleDeviceFallback
            && s.fallback_reason == Some(SmartMicFallbackReason::SingleDevice)
    }));

    // 3. All participating devices fail to open -> graceful FallbackToStandard.
    let fail_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Bad 1".into(),
            is_default: true,
            open_error: Some(RecorderError::EngineFailed("err1".into())),
        },
        MockDeviceSpec {
            name: "Bad 2".into(),
            is_default: false,
            open_error: Some(RecorderError::EngineFailed("err2".into())),
        },
    ]);
    let outcome = start_mock(
        Arc::clone(&fail_backend) as Arc<dyn SmartMicDeviceBackend>,
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(|_| {}),
        None,
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .unwrap();
    assert!(matches!(
        outcome,
        SmartMicStartOutcome::FallbackToStandard { total_count: 2 }
    ));
    assert_eq!(fail_backend.opened_count(), 0);
    assert_eq!(fail_backend.released_count(), 0);

    // 4. PermissionDenied aborts immediately and releases any already-opened stream.
    let perm_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "First OK".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Second Denied".into(),
            is_default: false,
            open_error: Some(RecorderError::PermissionDenied),
        },
    ]);
    let err = start_mock(
        Arc::clone(&perm_backend) as Arc<dyn SmartMicDeviceBackend>,
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(|_| {}),
        None,
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .err()
    .expect("expected PermissionDenied");
    assert!(matches!(err, RecorderError::PermissionDenied));
    assert_eq!(perm_backend.opened_count(), 1);
    assert_eq!(
        perm_backend.released_count(),
        1,
        "already-opened stream must be released on PermissionDenied"
    );
}

#[test]
fn mock_staged_commit_discard_and_cancel_release_all_streams() {
    // Discard path: opens 2 streams, discards without committing -> releases both, emits nothing.
    let discard_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Room A".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Room B".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let SmartMicStagedStartOutcome::Started(staged) = SmartMicStagedRecorder::start_with_backend(
        Arc::clone(&discard_backend) as Arc<dyn SmartMicDeviceBackend>,
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        64_000,
        AudioProcessingConfig::default(),
        false,
        || false,
    )
    .unwrap() else {
        panic!("expected staged smart mic");
    };
    assert_eq!(discard_backend.opened_count(), 2);
    staged.discard().unwrap();
    assert_eq!(
        discard_backend.released_count(),
        2,
        "discard() must release every opened stream"
    );

    // Commit path: preserves staged audio, publishes initial status on commit, releases all on stop.
    let commit_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Room A".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Room B".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let SmartMicStagedStartOutcome::Started(staged) = SmartMicStagedRecorder::start_with_backend(
        Arc::clone(&commit_backend) as Arc<dyn SmartMicDeviceBackend>,
        Some("Room A".into()),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        64_000,
        AudioProcessingConfig::default(),
        false,
        || false,
    )
    .unwrap() else {
        panic!("expected staged smart mic");
    };
    let speech = synth_speech(16_000, 400, 0.14, 155.0);
    let quiet = synth_noise(16_000, 400, 0.001, 201);
    for t in 0..25 {
        let s = t * 160;
        commit_backend.push_audio("Room A", speech[s..s + 160].to_vec(), 1, 16_000);
        commit_backend.push_audio("Room B", quiet[s..s + 160].to_vec(), 1, 16_000);
    }
    let processed = test_archive_path("staged");
    let raw = processed.with_extension("raw.wav");

    let consumer = Arc::new(CaptureBufferConsumer::default());
    let statuses = Arc::new(StdMutex::new(Vec::<SmartMicStatus>::new()));
    let slot = Arc::clone(&statuses);
    let (recorder, _, _) = staged
        .commit(
            Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
            Arc::new(|_| {}),
            Arc::new(move |s| slot.lock().unwrap().push(s)),
            ArchiveTargets {
                processed: Some(processed.clone()),
                raw: Some(raw.clone()),
                write_processed: true,
            },
        )
        .unwrap();
    recorder.stop();
    assert_eq!(consumer.pcm().len(), 25 * 160 * 2);
    for path in [processed, raw] {
        let wav = std::fs::read(&path).unwrap();
        assert_eq!(
            openless_core::audio::decode_dictation_wav(&wav).unwrap(),
            consumer.pcm()
        );
        std::fs::remove_file(path).unwrap();
    }
    assert_eq!(commit_backend.released_count(), 2);
    assert!(!consumer.pcm().is_empty());
    assert!(
        !statuses.lock().unwrap().is_empty(),
        "commit must publish cached SmartMicStatus immediately"
    );

    // Cancel path: <100 ms buffered lookahead is discarded without emitting samples.
    let cancel_backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Room A".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Room B".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let cancel_consumer = Arc::new(CaptureBufferConsumer::default());
    let SmartMicStartOutcome::Started { recorder, .. } = start_mock(
        Arc::clone(&cancel_backend) as Arc<dyn SmartMicDeviceBackend>,
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&cancel_consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .unwrap() else {
        panic!("expected Started");
    };
    for _ in 0..4 {
        cancel_backend.push_audio("Room A", vec![0.1; 160], 1, 16_000);
        cancel_backend.push_audio("Room B", vec![0.1; 160], 1, 16_000);
    }
    recorder.cancel();
    assert_eq!(cancel_backend.released_count(), 2);
    assert!(
        cancel_consumer.pcm().is_empty(),
        "cancel() must discard lookahead without flushing"
    );
}

#[test]
fn mock_smart_mic_works_with_downstream_voice_enhancement_dsp() {
    let backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Desk 48k".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Sofa 44.1k".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let consumer = Arc::new(CaptureBufferConsumer::default());
    let processing = AudioProcessingConfig {
        enhancement_enabled: true,
        echo_cancellation_enabled: false,
        dsp: openless_core::audio_dsp::AudioDspConfig::default(),
    };
    let SmartMicStartOutcome::Started { recorder, .. } = start_mock(
        Arc::clone(&backend) as Arc<dyn SmartMicDeviceBackend>,
        Some("Desk 48k".into()),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        ArchiveTargets::default(),
        processing,
    )
    .unwrap() else {
        panic!("expected Started");
    };
    let total_ms = 800;
    let desk = synth_speech(48_000, total_ms, 0.14, 155.0);
    let sofa = synth_noise(44_100, total_ms, 0.002, 301);
    let mut p48 = 0;
    let mut p44 = 0;
    for t in 0..(total_ms / 10) {
        let n48 = (t + 1) * 480;
        let n44 = ((t + 1) * 44_100) / 100;
        backend.push_audio(
            "Desk 48k",
            desk[p48..n48.min(desk.len())].to_vec(),
            1,
            48_000,
        );
        backend.push_audio(
            "Sofa 44.1k",
            sofa[p44..n44.min(sofa.len())].to_vec(),
            1,
            44_100,
        );
        p48 = n48;
        p44 = n44;
    }
    recorder.stop();
    assert_eq!(backend.released_count(), 2);
    assert!(
        consumer.pcm().len() >= 12_000 * 2,
        "downstream DSP enhancement must produce canonical 16 kHz PCM"
    );
}

#[test]
fn mock_speaker_movement_and_noise_rejection_through_full_recorder() {
    let backend = MockSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Living Room".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Bedroom".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let consumer = Arc::new(CaptureBufferConsumer::default());
    let statuses = Arc::new(StdMutex::new(Vec::<SmartMicStatus>::new()));
    let slot = Arc::clone(&statuses);

    let SmartMicStartOutcome::Started { recorder, .. } = start_mock(
        Arc::clone(&backend) as Arc<dyn SmartMicDeviceBackend>,
        Some("Living Room".into()),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        Some(Arc::new(move |s| slot.lock().unwrap().push(s))),
        ArchiveTargets::default(),
        AudioProcessingConfig::default(),
    )
    .unwrap() else {
        panic!("expected Started");
    };

    // 0..1000 ms: speaker in Living Room, Bedroom has loud constant fan + transient clap.
    // 1000..1300 ms: walking pause.
    // 1300..2300 ms: speaker moves to Bedroom while Living Room is quiet.
    let total_ms = 2_300;
    let mut living = synth_noise(16_000, total_ms, 0.001, 401);
    let speech_a = synth_speech(16_000, 1_000, 0.12, 150.0);
    for (d, s) in living.iter_mut().zip(speech_a.iter()) {
        *d = (*d + *s).clamp(-0.98, 0.98);
    }

    let mut bedroom = synth_noise(16_000, total_ms, 0.001, 402);
    // Loud fan noise in Bedroom during first 900 ms (before speaker enters Bedroom).
    let fan = synth_noise(16_000, 900, 0.28, 403);
    bedroom[..fan.len()].copy_from_slice(&fan);
    // Sharp clap at 400 ms on Bedroom mic.
    for k in 0..320 {
        let env = (-(k as f32) / 96.0).exp();
        bedroom[400 * 16 + k] = (bedroom[400 * 16 + k] + 0.85 * env).clamp(-0.98, 0.98);
    }
    // Clear speech in Bedroom from 1300..2300 ms.
    let speech_b = synth_speech(16_000, 1_000, 0.14, 175.0);
    for (i, &s) in speech_b.iter().enumerate() {
        let idx = 1_300 * 16 + i;
        bedroom[idx] = (bedroom[idx] + s).clamp(-0.98, 0.98);
    }

    for t in 0..(total_ms / 10) {
        let s = t * 160;
        backend.push_audio("Living Room", living[s..s + 160].to_vec(), 1, 16_000);
        backend.push_audio("Bedroom", bedroom[s..s + 160].to_vec(), 1, 16_000);
    }

    recorder.stop();
    assert_eq!(backend.released_count(), 2);

    let history = statuses.lock().unwrap().clone();
    assert_eq!(
        history.first().and_then(|s| s.active_device.as_deref()),
        Some("Living Room")
    );
    assert_eq!(
        history.last().and_then(|s| s.active_device.as_deref()),
        Some("Bedroom")
    );
    // Should only switch once (Living Room -> Bedroom), never during loud fan/clap!
    let switches = history
        .windows(2)
        .filter(|w| w[0].active_device != w[1].active_device)
        .count();
    assert_eq!(
        switches, 1,
        "expected exactly 1 room transition, got history: {history:?}"
    );
    // Exact canonical PCM duration: 2.3 s * 16000 * 2 bytes = 73600 bytes.
    assert_eq!(consumer.pcm().len(), total_ms * 16 * 2);
}

#[test]
fn lock_permission_revocation_and_stalled_drivers_release_every_input_without_stop() {
    for cause in ["lock", "permission", "stalled"] {
        let backend = MockSmartMicBackend::new(
            ["A", "B"]
                .map(|name| MockDeviceSpec {
                    name: name.into(),
                    is_default: name == "A",
                    open_error: None,
                })
                .into(),
        );
        let consumer = Arc::new(CaptureBufferConsumer::default());
        let SmartMicStartOutcome::Started {
            recorder,
            runtime_errors,
            ..
        } = start_mock(
            backend.clone(),
            None,
            SmartMicConfig {
                enabled: true,
                excluded_devices: vec![],
            },
            consumer.clone(),
            Arc::new(|_| {}),
            None,
            ArchiveTargets::default(),
            AudioProcessingConfig::default(),
        )
        .unwrap()
        else {
            panic!("mock start failed")
        };
        backend.push_audio("A", vec![0.2; 160], 1, 16000);
        match cause {
            "lock" => backend.interrupted.store(true, Ordering::Release),
            "permission" => backend.trigger_error("B", RecorderError::PermissionDenied),
            _ => {}
        }
        let err = runtime_errors.recv_timeout(Duration::from_secs(4)).unwrap();
        assert_eq!(
            matches!(err, RecorderError::PermissionDenied),
            cause == "permission"
        );
        let deadline = Instant::now() + Duration::from_secs(1);
        while backend.released_count() != 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(backend.released_count(), 2, "{cause}");
        drop(recorder);
        assert!(consumer.pcm().is_empty());
    }
}

#[test]
fn voice_handoff_delivers_preroll_once_before_selected_audio_and_finish_detection() {
    use super::super::{
        voice_capture_key, AudioConsumerFanout, WarmCaptureHub, WarmStagedRecorder,
    };
    let hub = WarmCaptureHub::new();
    let key = voice_capture_key(47);
    let before_wake = [0x00, 0x30].repeat(160);
    let after_wake = [0x00, 0x40].repeat(160);
    hub.sink.consume_pcm_chunk(&before_wake);
    hub.sink.arm(key, true).unwrap();
    let finish = Arc::new(CaptureBufferConsumer::default());
    hub.set_activation_consumer_during_capture(Some(finish.clone()));
    hub.sink.consume_pcm_chunk(&after_wake);
    let warm = WarmStagedRecorder {
        hub: hub.clone(),
        press_id: key,
        consumed: false,
    };
    let handoff = warm.into_smart_handoff().unwrap();
    assert!(hub.is_cold_capture_active());
    assert!(!hub.sink.has_claims());
    assert!(finish.pcm().is_empty());

    let backend = MockSmartMicBackend::new(
        ["A", "B"]
            .map(|name| MockDeviceSpec {
                name: name.into(),
                is_default: name == "A",
                open_error: None,
            })
            .into(),
    );
    let SmartMicStagedStartOutcome::Started(staged) = SmartMicStagedRecorder::start_with_backend(
        backend.clone(),
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: vec![],
        },
        16_000,
        AudioProcessingConfig::default(),
        false,
        || false,
    )
    .unwrap() else {
        panic!("expected mock capture")
    };
    let speech = synth_speech(16_000, 400, 0.18, 165.);
    for block in speech.as_chunks::<160>().0 {
        backend.push_audio("A", vec![0.; 160], 1, 16_000);
        backend.push_audio("B", block.to_vec(), 1, 16_000);
    }
    let consumer = Arc::new(CaptureBufferConsumer::default());
    let target = AudioConsumerFanout::new(vec![consumer.clone(), handoff.finish.unwrap()]);
    let (tx, rx) = channel();
    let processed = test_archive_path("voice-smart");
    let raw = processed.with_extension("raw.wav");
    let (recorder, _, _) = staged
        .with_warm_prefix(handoff.prefix)
        .commit(
            target,
            Arc::new(|_| {}),
            Arc::new(move |status| {
                tx.send(status).unwrap();
            }),
            ArchiveTargets {
                processed: Some(processed.clone()),
                raw: Some(raw.clone()),
                write_processed: true,
            },
        )
        .unwrap();
    recorder.stop();
    hub.end_cold_capture();
    assert!(!hub.is_cold_capture_active());
    assert_eq!(backend.released_count(), 2);
    assert!(rx
        .try_iter()
        .any(|s| s.active_device.as_deref() == Some("B")));
    let pcm = consumer.pcm();
    let prefix = [before_wake, after_wake].concat();
    assert!(pcm.starts_with(&prefix));
    assert_eq!(pcm.len(), prefix.len() + speech.len() * 2);
    assert_eq!(finish.pcm(), pcm);
    for path in [processed, raw] {
        let wav = std::fs::read(&path).unwrap();
        assert_eq!(
            openless_core::audio::decode_dictation_wav(&wav).unwrap(),
            pcm
        );
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn stale_wake_cannot_take_another_sessions_audio_or_block_the_next_capture() {
    use super::super::{voice_capture_key, WarmCaptureHub, WarmStagedRecorder};
    let hub = WarmCaptureHub::new();
    let current = voice_capture_key(2);
    hub.sink.arm(current, true).unwrap();
    let stale = WarmStagedRecorder {
        hub: hub.clone(),
        press_id: voice_capture_key(1),
        consumed: false,
    };
    assert!(stale.into_smart_handoff().is_err());
    assert!(!hub.is_cold_capture_active());
    assert_eq!(hub.sink.staging_claim_ids(), vec![current]);
}

#[test]
fn cancelled_smart_start_does_not_leave_a_stream_or_offer_a_fallback() {
    let backend = MockSmartMicBackend::new(vec![MockDeviceSpec {
        name: "Office".into(),
        is_default: true,
        open_error: None,
    }]);
    let result = SmartMicStagedRecorder::start_with_backend(
        backend.clone(),
        None,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        64_000,
        AudioProcessingConfig::default(),
        false,
        || true,
    );
    assert!(matches!(result, Err(RecorderError::Cancelled)));
    assert_eq!(backend.opened_count(), backend.released_count());
}
