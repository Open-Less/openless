use super::*;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::atomic::AtomicUsize;

use openless_core::{AudioRecorder, SmartMicFallbackReason, SmartMicMode, SmartMicStatus};

struct MockDeviceSpec {
    name: String,
    is_default: bool,
    open_error: Option<BackendError>,
}

struct MockStreamCallbacks {
    on_frame: SmartMicFrameCallback,
    on_error: SmartMicErrorCallback,
}

struct MockLinuxSmartMicBackend {
    devices: Vec<MockDeviceSpec>,
    list_error: Option<BackendError>,
    opened_names: Mutex<Vec<String>>,
    open_count: Arc<AtomicUsize>,
    released_count: Arc<AtomicUsize>,
    callbacks: Mutex<HashMap<String, MockStreamCallbacks>>,
}

impl MockLinuxSmartMicBackend {
    fn new(devices: Vec<MockDeviceSpec>) -> Arc<Self> {
        Arc::new(Self {
            devices,
            list_error: None,
            opened_names: Mutex::new(Vec::new()),
            open_count: Arc::new(AtomicUsize::new(0)),
            released_count: Arc::new(AtomicUsize::new(0)),
            callbacks: Mutex::new(HashMap::new()),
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

    fn trigger_error(&self, device_name: &str, error: BackendError) {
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
    released_count: Arc<AtomicUsize>,
}

impl LinuxSmartMicStreamHandle for MockStreamHandle {
    fn stop_and_release(self: Box<Self>) {
        self.released_count.fetch_add(1, Ordering::AcqRel);
    }
}

impl LinuxSmartMicDeviceBackend for MockLinuxSmartMicBackend {
    fn list_devices(&self) -> Result<Vec<MicrophoneDevice>, BackendError> {
        if let Some(err) = &self.list_error {
            return Err(err.clone());
        }
        Ok(self
            .devices
            .iter()
            .enumerate()
            .map(|(i, d)| MicrophoneDevice {
                id: format!("mock:{i}:{}", d.name),
                name: d.name.clone(),
                is_default: d.is_default,
            })
            .collect())
    }

    fn open_stream(
        &self,
        device_name: &str,
        on_frame: SmartMicFrameCallback,
        on_error: SmartMicErrorCallback,
    ) -> Result<Box<dyn LinuxSmartMicStreamHandle>, BackendError> {
        let spec = self
            .devices
            .iter()
            .find(|d| d.name == device_name)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("missing mock device {device_name}"),
                )
            })?;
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
            released_count: Arc::clone(&self.released_count),
        }))
    }
}

#[derive(Default)]
struct CaptureBufferConsumer {
    bytes: Mutex<Vec<u8>>,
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

#[derive(Default)]
struct RecordingEventsProbe {
    statuses: Mutex<Vec<SmartMicStatus>>,
    fatals: Mutex<Vec<BackendError>>,
    levels: Mutex<Vec<f32>>,
}

impl RecordingEventsProbe {
    fn statuses(&self) -> Vec<SmartMicStatus> {
        self.statuses.lock().unwrap().clone()
    }

    fn fatals(&self) -> Vec<BackendError> {
        self.fatals.lock().unwrap().clone()
    }
}

impl RecordingProgressSink for RecordingEventsProbe {
    fn publish_level(&self, _elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
        self.levels.lock().unwrap().push(level);
        Ok(())
    }

    fn publish(&self, event: RecordingEvent) -> Result<(), BackendError> {
        match event {
            RecordingEvent::Level { level, .. } => self.levels.lock().unwrap().push(level),
            RecordingEvent::SmartMic(status) => self.statuses.lock().unwrap().push(status),
            RecordingEvent::Fatal(err) => self.fatals.lock().unwrap().push(err),
            _ => {}
        }
        Ok(())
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

fn base_options(
    preferred: Option<&str>,
    recordings_dir: Option<std::path::PathBuf>,
) -> LinuxRecordingOptions {
    LinuxRecordingOptions {
        preferred_device_name: preferred.map(str::to_owned),
        recordings_dir,
        require_archive: false,
        mute_during_recording: false,
        audio_processing: AudioProcessingConfig::default(),
        archive_processed: true,
        archive_raw: true,
        aec_reference_device_name: String::new(),
    }
}

#[tokio::test]
async fn linux_mock_multi_mic_mixed_rates_archives_only_winning_track_and_releases_all() {
    let backend = MockLinuxSmartMicBackend::new(vec![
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
    let progress = Arc::new(RecordingEventsProbe::default());
    let dir = tempfile::tempdir().unwrap();
    let session_id = SessionId::new();

    let outcome = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        session_id,
        base_options(Some("Living Room 48k"), Some(dir.path().to_path_buf())),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
        false,
    )
    .unwrap();

    let LinuxSmartMicStartOutcome::Started(recording) = outcome else {
        panic!("expected Started");
    };
    assert!(recording.archive().is_some());
    assert_eq!(backend.opened_count(), 2);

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

    recording.stop().await.unwrap();
    assert_eq!(
        backend.released_count(),
        2,
        "must release all streams on stop"
    );
    assert!(progress.fatals().is_empty());

    let pcm = consumer.pcm();
    assert!(pcm.len() >= 16_000 * 2);
    assert!(
        tone_magnitude_16k_pcm(&pcm, 6_200.0) < 0.005,
        "unselected 6.2 kHz track leaked into consumer PCM"
    );

    let processed_wav = std::fs::read(dir.path().join(format!("{session_id}.wav"))).unwrap();
    let raw_wav = std::fs::read(dir.path().join(format!("{session_id}.raw.wav"))).unwrap();
    let processed_pcm = openless_core::audio::decode_dictation_wav(&processed_wav).unwrap();
    let raw_pcm = openless_core::audio::decode_dictation_wav(&raw_wav).unwrap();
    assert_eq!(processed_pcm, pcm.as_slice());
    assert_eq!(raw_pcm, pcm.as_slice());
    assert!(tone_magnitude_16k_pcm(processed_pcm, 6_200.0) < 0.005);
    assert!(tone_magnitude_16k_pcm(raw_pcm, 6_200.0) < 0.005);

    assert!(progress.statuses().iter().any(|s| {
        s.mode == SmartMicMode::MultiMic && s.active_device.as_deref() == Some("Living Room 48k")
    }));
}

#[tokio::test]
async fn linux_mock_room_movement_and_noise_rejection_switches_cleanly() {
    let backend = MockLinuxSmartMicBackend::new(vec![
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
    let progress = Arc::new(RecordingEventsProbe::default());

    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        base_options(Some("Living Room"), None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
        false,
    )
    .unwrap() else {
        panic!("expected Started");
    };

    // Phase 1 (1.2s): Living Room clear speech vs Bedroom loud fan + transient claps.
    let p1_speech = synth_speech(16_000, 1_200, 0.14, 150.0);
    let mut p1_noise = synth_noise(16_000, 1_200, 0.22, 0x1111_2222);
    for clap_ms in [300, 700, 950] {
        let start = clap_ms * 16;
        for j in 0..80 {
            let decay = (-(j as f32) / 14.0).exp();
            p1_noise[start + j] = (p1_noise[start + j] + 0.90 * decay).clamp(-0.98, 0.98);
        }
    }
    for t in 0..120 {
        let s = t * 160;
        backend.push_audio("Living Room", p1_speech[s..s + 160].to_vec(), 1, 16_000);
        backend.push_audio("Bedroom", p1_noise[s..s + 160].to_vec(), 1, 16_000);
    }

    // Phase 2 (1.6s): Speaker moves to Bedroom; Living Room gets only weak distant bleed.
    let p2_speech = synth_speech(16_000, 1_600, 0.16, 170.0);
    let p2_noise_lr = synth_noise(16_000, 1_600, 0.008, 0x3333_4444);
    for t in 0..160 {
        let s = t * 160;
        let lr: Vec<f32> = (0..160)
            .map(|i| p2_noise_lr[s + i] + 0.08 * p2_speech[s + i])
            .collect();
        backend.push_audio("Living Room", lr, 1, 16_000);
        backend.push_audio("Bedroom", p2_speech[s..s + 160].to_vec(), 1, 16_000);
    }

    recording.stop().await.unwrap();
    assert_eq!(backend.released_count(), 2);

    let statuses = progress.statuses();
    assert!(
        statuses
            .iter()
            .any(|s| s.active_device.as_deref() == Some("Living Room")),
        "should select Living Room initially: {statuses:?}"
    );
    assert_eq!(
        statuses.last().and_then(|s| s.active_device.as_deref()),
        Some("Bedroom"),
        "should switch to Bedroom after room movement: {statuses:?}"
    );
    assert!(
        statuses.len() <= 4,
        "should switch cleanly without flapping: {statuses:?}"
    );
}

#[tokio::test]
async fn linux_mock_mid_recording_disconnect_fails_over_and_all_fail_reports_fatal() {
    let backend = MockLinuxSmartMicBackend::new(vec![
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
    let progress = Arc::new(RecordingEventsProbe::default());

    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        base_options(Some("Living Room"), None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
        false,
    )
    .unwrap() else {
        panic!("expected Started");
    };

    let speech_a = synth_speech(16_000, 600, 0.14, 150.0);
    let speech_b = synth_speech(16_000, 1_000, 0.12, 175.0);
    for t in 0..40 {
        let s = t * 160;
        backend.push_audio("Living Room", speech_a[s..s + 160].to_vec(), 1, 16_000);
        backend.push_audio("Bedroom", speech_b[s..s + 160].to_vec(), 1, 16_000);
    }

    // Disconnect active Living Room mic -> failover to Bedroom without fatal error.
    backend.trigger_error(
        "Living Room",
        BackendError::new(BackendErrorCode::Platform, "USB unplugged"),
    );
    for t in 40..90 {
        let s = t * 160;
        backend.push_audio("Bedroom", speech_b[s..s + 160].to_vec(), 1, 16_000);
    }
    let failover_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < failover_deadline {
        if progress.statuses().iter().any(|s| {
            s.mode == SmartMicMode::SingleDeviceFallback
                && s.fallback_reason == Some(SmartMicFallbackReason::DeviceDisconnected)
                && s.active_device.as_deref() == Some("Bedroom")
                && s.healthy_count == 1
        }) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(progress.fatals().is_empty());

    let statuses = progress.statuses();
    assert!(
        statuses.iter().any(|s| {
            s.mode == SmartMicMode::SingleDeviceFallback
                && s.fallback_reason == Some(SmartMicFallbackReason::DeviceDisconnected)
                && s.active_device.as_deref() == Some("Bedroom")
                && s.healthy_count == 1
        }),
        "expected DeviceDisconnected failover to Bedroom, got {statuses:?}"
    );

    // Disconnect last surviving mic -> must publish Fatal and return Err from stop().
    backend.trigger_error(
        "Bedroom",
        BackendError::new(BackendErrorCode::Platform, "PipeWire node lost"),
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while progress.fatals().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !progress.fatals().is_empty(),
        "expected RecordingEvent::Fatal"
    );

    let stop_result = recording.stop().await;
    assert!(
        stop_result.is_err(),
        "stop should surface all-mic-lost error"
    );
    assert_eq!(backend.released_count(), 2);
}

#[tokio::test]
async fn linux_mock_partial_open_single_device_all_fail_fallback_and_permission_denied() {
    // Case 1: partial open failure (2 of 3 open -> DegradedFallback / PartialOpenFailed)
    let backend = MockLinuxSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Built-in Mic".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Broken USB Mic".into(),
            is_default: false,
            open_error: Some(BackendError::new(BackendErrorCode::Platform, "device busy")),
        },
        MockDeviceSpec {
            name: "Bedroom Mic".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let progress = Arc::new(RecordingEventsProbe::default());
    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        base_options(None, None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
        false,
    )
    .unwrap() else {
        panic!("expected partial open to start in DegradedFallback");
    };
    recording.stop().await.unwrap();
    assert_eq!(backend.opened_count(), 2);
    assert_eq!(backend.released_count(), 2);
    assert!(progress.statuses().iter().any(|s| {
        s.mode == SmartMicMode::DegradedFallback
            && s.fallback_reason == Some(SmartMicFallbackReason::PartialOpenFailed)
            && s.healthy_count == 2
            && s.total_count == 3
            && s.active_device.as_deref() == Some("Built-in Mic")
    }));

    // Case 2: single participating device after exclusion -> SingleDeviceFallback
    let backend = MockLinuxSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Excluded Webcam".into(),
            is_default: false,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Desk Mic".into(),
            is_default: true,
            open_error: None,
        },
    ]);
    let progress = Arc::new(RecordingEventsProbe::default());
    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        base_options(None, None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: vec!["Excluded Webcam".into()],
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
        false,
    )
    .unwrap() else {
        panic!("expected single participating device to start");
    };
    assert_eq!(backend.opened_names(), vec!["Desk Mic".to_string()]);
    recording.stop().await.unwrap();
    assert_eq!(backend.released_count(), 1);
    assert!(progress.statuses().iter().any(|s| {
        s.mode == SmartMicMode::SingleDeviceFallback
            && s.fallback_reason == Some(SmartMicFallbackReason::SingleDevice)
    }));

    // Case 3: all devices fail to open -> FallbackToStandard without creating archives
    let dir = tempfile::tempdir().unwrap();
    let session_id = SessionId::new();
    let backend = MockLinuxSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Mic A".into(),
            is_default: true,
            open_error: Some(BackendError::new(BackendErrorCode::Platform, "busy A")),
        },
        MockDeviceSpec {
            name: "Mic B".into(),
            is_default: false,
            open_error: Some(BackendError::new(BackendErrorCode::Platform, "busy B")),
        },
    ]);
    let outcome = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        session_id,
        base_options(None, Some(dir.path().to_path_buf())),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(RecordingEventsProbe::default()),
        false,
    )
    .unwrap();
    assert!(matches!(
        outcome,
        LinuxSmartMicStartOutcome::FallbackToStandard { total_count: 2 }
    ));
    assert!(
        !dir.path().join(format!("{session_id}.wav")).exists(),
        "fallback must not leave an archive file that would block standard recorder create_new"
    );

    // Case 4: permission denied on second device releases first device immediately
    let backend = MockLinuxSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Mic A".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Mic B".into(),
            is_default: false,
            open_error: Some(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "portal denied",
            )),
        },
    ]);
    let err = match start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        base_options(None, None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(RecordingEventsProbe::default()),
        false,
    ) {
        Ok(_) => panic!("expected PermissionDenied"),
        Err(err) => err,
    };
    assert_eq!(err.code, BackendErrorCode::PermissionDenied);
    assert_eq!(backend.opened_count(), 1);
    assert_eq!(
        backend.released_count(),
        1,
        "must release already-opened stream on PermissionDenied"
    );
}

#[tokio::test]
async fn linux_mock_drop_without_stop_cancels_and_releases_all_streams() {
    let backend = MockLinuxSmartMicBackend::new(vec![
        MockDeviceSpec {
            name: "Mic A".into(),
            is_default: true,
            open_error: None,
        },
        MockDeviceSpec {
            name: "Mic B".into(),
            is_default: false,
            open_error: None,
        },
    ]);
    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        base_options(None, None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::new(CaptureBufferConsumer::default()),
        Arc::new(RecordingEventsProbe::default()),
        false,
    )
    .unwrap() else {
        panic!("expected Started");
    };
    assert_eq!(backend.opened_count(), 2);
    drop(recording);
    assert_eq!(
        backend.released_count(),
        2,
        "Drop without stop() must synchronously release all streams"
    );
}

#[tokio::test]
async fn linux_smart_mic_bypasses_single_mic_arm_and_supports_dsp_enhancement() {
    // arm_capture must bypass early single-mic arming when Smart Mic is enabled
    let recorder = super::super::LinuxCpalRecorder::default();
    let err = match recorder.arm_capture(openless_core::CaptureStartRequest {
        press_id: 1,
        pressed_at: Instant::now(),
        microphone_device_name: None,
        smart_microphone: SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        low_latency: true,
        pre_roll_ms: 100,
        audio_processing: AudioProcessingConfig::default(),
    }) {
        Ok(_) => panic!("expected Unsupported to bypass early single-mic arming"),
        Err(err) => err,
    };
    assert_eq!(err.code, BackendErrorCode::Unsupported);

    // Winning audio passes cleanly through AudioProcessor with enhancement enabled
    let backend = MockLinuxSmartMicBackend::new(vec![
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
    let mut opts = base_options(Some("Living Room"), None);
    opts.audio_processing.enhancement_enabled = true;

    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        Arc::clone(&backend) as Arc<dyn LinuxSmartMicDeviceBackend>,
        SessionId::new(),
        opts,
        SmartMicConfig {
            enabled: true,
            excluded_devices: Vec::new(),
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(RecordingEventsProbe::default()),
        false,
    )
    .unwrap() else {
        panic!("expected Started");
    };

    let speech = synth_speech(16_000, 800, 0.14, 155.0);
    let noise = synth_noise(16_000, 800, 0.005, 0x7777_8888);
    for t in 0..80 {
        let s = t * 160;
        backend.push_audio("Living Room", speech[s..s + 160].to_vec(), 1, 16_000);
        backend.push_audio("Bedroom", noise[s..s + 160].to_vec(), 1, 16_000);
    }

    recording.stop().await.unwrap();
    assert_eq!(backend.released_count(), 2);
    assert!(
        consumer.pcm().len() >= 16_000,
        "enhanced Smart Mic audio should reach consumer"
    );
}

#[tokio::test]
async fn linux_runtime_permission_revocation_stops_all_rooms_even_with_no_more_frames() {
    let devices = ["A", "B"].map(|name| MockDeviceSpec {
        name: name.into(),
        is_default: name == "A",
        open_error: None,
    });
    let backend = MockLinuxSmartMicBackend::new(devices.into());
    let consumer = Arc::new(CaptureBufferConsumer::default());
    let progress = Arc::new(RecordingEventsProbe::default());
    let LinuxSmartMicStartOutcome::Started(recording) = start_linux_smart_mic_with_backend(
        backend.clone(),
        SessionId::new(),
        base_options(None, None),
        SmartMicConfig {
            enabled: true,
            excluded_devices: vec![],
        },
        consumer.clone(),
        progress.clone(),
        false,
    )
    .unwrap() else {
        panic!("expected mock capture");
    };
    backend.push_audio("A", vec![0.1; 160], 1, 16000);
    backend.trigger_error(
        "B",
        BackendError::new(BackendErrorCode::PermissionDenied, "revoked"),
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while backend.released_count() < 2 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(backend.released_count(), 2);
    assert_eq!(
        recording.stop().await.unwrap_err().code,
        BackendErrorCode::PermissionDenied
    );
    assert_eq!(progress.fatals().len(), 1);
    assert!(consumer.pcm().is_empty());
}
