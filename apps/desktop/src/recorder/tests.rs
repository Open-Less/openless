use super::*;
use std::sync::{Arc, Mutex as StdMutex};

fn archive_test_path(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{}.wav",
        std::process::id(),
        NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed),
    ))
}

#[test]
fn wav_archive_keeps_every_frame_when_disk_worker_is_delayed() {
    let path = archive_test_path("openless-archive");
    let archiver = WavArchiver::create(&path).unwrap();
    let (sender, receiver) = channel();
    let start = Arc::new(std::sync::Barrier::new(2));
    let worker_start = start.clone();
    let queued_bytes = Arc::new(AtomicUsize::new(0));
    let worker_queued = Arc::clone(&queued_bytes);
    let status = WavArchiveStatus::default();
    let worker_status = status.clone();
    let join_handle = thread::spawn(move || {
        worker_start.wait();
        run_wav_archive_writer(archiver, receiver, worker_queued, worker_status);
    });
    let writer = WavArchiveWriter {
        sender,
        join_handle: Mutex::new(Some(join_handle)),
        queue_full_warned: AtomicBool::new(false),
        queued_bytes,
        max_queue_bytes: MAX_ARCHIVE_QUEUE_BYTES,
        status,
    };
    let mut expected = Vec::new();
    for index in 0..1024_u16 {
        let pcm = index.to_le_bytes().repeat(320);
        writer.append(&pcm);
        expected.extend_from_slice(&pcm);
    }
    start.wait();
    writer.finish();
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(&wav[44..], expected);
    assert_eq!(
        u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize,
        expected.len()
    );
    std::fs::remove_file(path).unwrap();
}

#[derive(Default)]
struct RecordingConsumer {
    chunks: StdMutex<Vec<Vec<u8>>>,
    segment_flushes: StdMutex<usize>,
}

impl AudioConsumer for RecordingConsumer {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.chunks.lock().unwrap().push(pcm.to_vec());
    }

    fn finish_segment(&self) {
        *self.segment_flushes.lock().unwrap() += 1;
    }
}

#[test]
fn raw_only_archive_keeps_staged_prefix_without_duplicating_live_processed_pcm() {
    for warm in [false, true] {
        let path = archive_test_path("openless-prefix");
        let writer = Arc::new(WavArchiveWriter::create(&path).unwrap());
        let raw = Arc::new(RawTap::new(Some(writer.clone()), None, false));
        let consumer = Arc::new(RecordingConsumer::default());
        let prefix = openless_core::pcm_f32_to_i16_le(&[0.1, 0.2]);
        let live_raw = [0.3, 0.4];
        let live_processed = openless_core::pcm_f32_to_i16_le(&[0.31, 0.41]);
        if warm {
            let sink = WarmCaptureSink::new(64);
            sink.arm(17, false).unwrap();
            sink.consume_pcm_chunk(&prefix);
            sink.promote(
                17,
                consumer.clone(),
                Arc::new(|_| {}),
                Some(writer.clone()),
                Some(raw.clone()),
            )
            .unwrap();
            raw.append_pcm(&openless_core::pcm_f32_to_i16_le(&live_raw));
            sink.consume_pcm_chunk(&live_processed);
        } else {
            let sink = CaptureSink::new(64);
            sink.consume_pcm_chunk(&prefix);
            sink.promote(
                consumer.clone(),
                Arc::new(|_| {}),
                Some(writer.clone()),
                Some(raw.clone()),
            )
            .unwrap();
            raw.append_pcm(&openless_core::pcm_f32_to_i16_le(&live_raw));
            sink.consume_pcm_chunk(&live_processed);
        }
        writer.finish();
        let wav = std::fs::read(&path).unwrap();
        let mut expected = prefix.clone();
        expected.extend(openless_core::pcm_f32_to_i16_le(&live_raw));
        assert_eq!(&wav[44..], expected);
        assert_eq!(
            consumer.chunks.lock().unwrap().concat(),
            [prefix, live_processed].concat()
        );
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn raw_archive_normalizes_native_stereo_rate_to_the_canonical_wav_format() {
    let path = archive_test_path("openless-raw-format");
    let writer = Arc::new(WavArchiveWriter::create(&path).unwrap());
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start_with_targets(
        Default::default(),
        consumer.clone(),
        Arc::new(|_| {}),
        Some(writer.clone()),
        None,
        Arc::new(StreamState::new()),
        false,
        None,
        None,
    )
    .unwrap();
    let epoch = std::time::Instant::now();
    for index in 0..100 {
        sender
            .send(AudioProcessingMessage::Frame(RawAudioFrame {
                captured_at: epoch + std::time::Duration::from_millis(index * 10),
                samples: [0.2_f32, 0.4].repeat(480),
                channels: 2,
                input_sample_rate: 48_000,
                generation: 0,
            }))
            .unwrap();
    }
    drop(sender);
    worker.finish();
    writer.finish();
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(wav.len(), 44 + 16_000 * 2);
    assert_eq!(&wav[44..], consumer.chunks.lock().unwrap().concat());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn raw_archive_resampling_restarts_with_each_warm_recording_segment() {
    let path = archive_test_path("openless-raw-segments");
    let writer = Arc::new(WavArchiveWriter::create(&path).unwrap());
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start_with_targets(
        Default::default(),
        consumer.clone(),
        Arc::new(|_| {}),
        Some(writer.clone()),
        None,
        Arc::new(StreamState::new()),
        false,
        None,
        None,
    )
    .unwrap();
    for _ in 0..2 {
        sender
            .send(AudioProcessingMessage::Frame(RawAudioFrame {
                captured_at: std::time::Instant::now(),
                samples: vec![0.3; 1001],
                channels: 1,
                input_sample_rate: 44_100,
                generation: 0,
            }))
            .unwrap();
        let (done, ack) = channel();
        sender.send(AudioProcessingMessage::Flush(done)).unwrap();
        ack.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    }
    drop(sender);
    worker.finish();
    writer.finish();
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(&wav[44..], consumer.chunks.lock().unwrap().concat());
    assert_eq!(wav.len() - 44, 364 * 2 * 2);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn audio_processing_budget_is_duration_based_and_released_on_disconnect() {
    for samples in [48, 480, 4800] {
        let (tx, rx) = sync_channel(AUDIO_PROCESSING_QUEUE_CAPACITY);
        let sender = AudioProcessingSender {
            sender: tx,
            backlog: Arc::new(AudioProcessingBacklog::default()),
        };
        let frame = || {
            AudioProcessingMessage::Frame(RawAudioFrame {
                captured_at: std::time::Instant::now(),
                samples: vec![0.25; samples],
                channels: 1,
                input_sample_rate: 48_000,
                generation: 0,
            })
        };
        let frames = 3 * 48_000 / samples;
        for _ in 0..frames {
            assert!(sender.try_send(frame()).is_ok());
        }
        assert!(matches!(
            sender.try_send(frame()),
            Err(TrySendError::Full(_))
        ));
        assert_eq!(sender.backlog.micros.load(Ordering::Acquire), 3_000_000);
        assert_eq!(sender.backlog.bytes.load(Ordering::Acquire), 3 * 48_000 * 4);
        drop(rx);
        assert_eq!(sender.backlog.micros.load(Ordering::Acquire), 0);
        assert_eq!(sender.backlog.bytes.load(Ordering::Acquire), 0);
        assert!(matches!(
            sender.try_send(frame()),
            Err(TrySendError::Disconnected(_))
        ));
        assert_eq!(sender.backlog.micros.load(Ordering::Acquire), 0);
        assert_eq!(sender.backlog.bytes.load(Ordering::Acquire), 0);
    }
}

#[test]
fn audio_processing_budget_also_bounds_large_multichannel_frames() {
    let (tx, _rx) = sync_channel(AUDIO_PROCESSING_QUEUE_CAPACITY);
    let sender = AudioProcessingSender {
        sender: tx,
        backlog: Arc::new(AudioProcessingBacklog::default()),
    };
    let frame = AudioProcessingMessage::Frame(RawAudioFrame {
        captured_at: std::time::Instant::now(),
        samples: vec![0.0; 48_000 * 64],
        channels: 64,
        input_sample_rate: 48_000,
        generation: 0,
    });
    assert!(matches!(sender.try_send(frame), Err(TrySendError::Full(_))));
    assert_eq!(sender.backlog.micros.load(Ordering::Acquire), 0);
    assert_eq!(sender.backlog.bytes.load(Ordering::Acquire), 0);
}

#[test]
fn audio_processing_backlog_sheds_enhancement_without_losing_pcm() {
    let consumer = Arc::new(RecordingConsumer::default());
    let (entered_tx, entered_rx) = channel();
    let (resume_tx, resume_rx) = channel();
    let resume_rx = Mutex::new(resume_rx);
    let block_next_level = Arc::new(AtomicBool::new(false));
    let block_for_level = Arc::clone(&block_next_level);
    let level_handler = Arc::new(move |_| {
        if block_for_level.swap(false, Ordering::AcqRel) {
            entered_tx.send(()).unwrap();
            resume_rx
                .lock()
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        }
    });
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig {
            enhancement_enabled: true,
            ..Default::default()
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        level_handler,
        None,
        Arc::new(StreamState::new()),
    )
    .unwrap();
    for _ in 0..2 {
        block_next_level.store(true, Ordering::Release);
        sender
            .send(AudioProcessingMessage::Frame(RawAudioFrame {
                captured_at: std::time::Instant::now(),
                samples: vec![0.25; 997],
                channels: 1,
                input_sample_rate: TARGET_SAMPLE_RATE,
                generation: 0,
            }))
            .unwrap();
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        for _ in 0..100 {
            assert!(sender
                .try_send(AudioProcessingMessage::Frame(RawAudioFrame {
                    captured_at: std::time::Instant::now(),
                    samples: vec![0.5; 160],
                    channels: 1,
                    input_sample_rate: TARGET_SAMPLE_RATE,
                    generation: 0,
                }))
                .is_ok());
        }
        resume_tx.send(()).unwrap();
        let (done_tx, done_rx) = channel();
        sender.send(AudioProcessingMessage::Flush(done_tx)).unwrap();
        done_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }
    worker.finish();
    let delivered: Vec<u8> = consumer
        .chunks
        .lock()
        .unwrap()
        .iter()
        .flatten()
        .copied()
        .collect();
    let segment_samples = 997 + 160 * 100;
    assert_eq!(delivered.len(), segment_samples * 2 * 2);
    let decoded = decode_i16_le(&delivered);
    assert_eq!(&decoded[..segment_samples], &decoded[segment_samples..]);
    assert!(decoded[..997].iter().any(|sample| *sample != 8191));
    assert!(decoded[997..segment_samples]
        .iter()
        .all(|sample| *sample == 16383));
    assert_eq!(sender.backlog.micros.load(Ordering::Acquire), 0);
    assert_eq!(sender.backlog.bytes.load(Ordering::Acquire), 0);
}

#[test]
fn playback_reference_uses_capture_times_after_an_early_start() {
    let epoch = std::time::Instant::now();
    let state = Arc::new(StreamState::new());
    let reference = Arc::new(openless_core::ReferenceAudioBuffer::new(16_000));
    reference.push_interleaved_at(&[0.9; 160], 1, epoch);
    reference.push_interleaved_at(
        &[0.0; 1280],
        1,
        epoch + std::time::Duration::from_millis(10),
    );
    *state.reference.lock() = Some(reference);
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig {
            echo_cancellation_enabled: true,
            ..Default::default()
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        state,
    )
    .unwrap();
    for index in 1..=8 {
        sender
            .send(AudioProcessingMessage::Frame(RawAudioFrame {
                captured_at: epoch + std::time::Duration::from_millis(index * 10),
                samples: vec![0.25; 160],
                channels: 1,
                input_sample_rate: 16_000,
                generation: 0,
            }))
            .unwrap();
    }
    drop(sender);
    worker.finish();
    let chunks = consumer.chunks.lock().unwrap();
    assert_eq!(chunks.len(), 8);
    assert!(chunks
        .iter()
        .all(|chunk| decode_i16_le(chunk) == vec![8191; 160]));
}

#[test]
fn transient_audio_callbacks_keep_live_and_reopening_streams_usable() {
    let state = StreamState::new();
    state.accepting_audio.store(true, Ordering::Release);
    let live = state.current_stream_generation.load(Ordering::Acquire);
    let candidate = Mutex::new(InputReopenCandidate::Waiting);
    let (sender, receiver) = channel();
    for kind in [
        cpal::ErrorKind::Xrun,
        cpal::ErrorKind::DeviceChanged,
        cpal::ErrorKind::RealtimeDenied,
    ] {
        handle_microphone_stream_error(&state, live, None, kind.into(), &sender);
        handle_microphone_stream_error(&state, live + 1, Some(&candidate), kind.into(), &sender);
        assert!(matches!(*candidate.lock(), InputReopenCandidate::Waiting));
        assert!(receiver.try_recv().is_err());
    }
    handle_microphone_stream_error(
        &state,
        live + 1,
        Some(&candidate),
        cpal::ErrorKind::DeviceNotAvailable.into(),
        &sender,
    );
    assert!(matches!(*candidate.lock(), InputReopenCandidate::Failed(_)));
    assert!(receiver.try_recv().is_err());
}

#[test]
fn only_live_microphone_errors_reach_the_recorder() {
    let first = StreamState::new();
    let (sender, receiver) = channel();
    first.accepting_audio.store(false, Ordering::Release);
    handle_microphone_stream_error(
        &first,
        first.current_stream_generation.load(Ordering::Acquire),
        None,
        cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable),
        &sender,
    );
    assert!(receiver.try_recv().is_err());
    first.accepting_audio.store(true, Ordering::Release);
    handle_microphone_stream_error(
        &first,
        first.current_stream_generation.load(Ordering::Acquire),
        None,
        cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable),
        &sender,
    );
    assert!(matches!(
        receiver.try_recv(),
        Ok(RecorderError::NoInputDevice)
    ));
    handle_microphone_stream_error(
        &first,
        first.current_stream_generation.load(Ordering::Acquire),
        None,
        cpal::Error::with_message(cpal::ErrorKind::PermissionDenied, "拒绝访问"),
        &sender,
    );
    assert!(matches!(
        receiver.try_recv(),
        Ok(RecorderError::PermissionDenied)
    ));
    handle_microphone_stream_error(
        &first,
        first.current_stream_generation.load(Ordering::Acquire),
        None,
        cpal::Error::with_message(
            cpal::ErrorKind::BackendError,
            "device denied the requested format",
        ),
        &sender,
    );
    assert!(matches!(
        receiver.try_recv(),
        Ok(RecorderError::EngineFailed(_))
    ));
}

#[test]
fn audio_processing_worker_drains_accepted_frames_before_join() {
    let consumer = Arc::new(RecordingConsumer::default());
    let state = Arc::new(StreamState::new());
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig {
            enhancement_enabled: true,
            ..Default::default()
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        state,
    )
    .unwrap();
    sender
        .send(AudioProcessingMessage::Frame(RawAudioFrame {
            captured_at: std::time::Instant::now(),
            samples: vec![0.25, -0.25],
            channels: 1,
            input_sample_rate: TARGET_SAMPLE_RATE,
            generation: 0,
        }))
        .unwrap();
    drop(sender);
    worker.finish();

    let chunks = consumer.chunks.lock().unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(decode_i16_le(&chunks[0]).len(), 2);
}

#[test]
fn audio_processing_flush_delivers_tail_to_asr_and_archive_before_reset() {
    let consumer = Arc::new(RecordingConsumer::default());
    let path = std::env::temp_dir().join(format!(
        "openless-dsp-tail-{}-{}.wav",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let archive = Arc::new(WavArchiveWriter::create(&path).unwrap());
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig {
            enhancement_enabled: true,
            ..Default::default()
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        Some(archive.clone()),
        Arc::new(StreamState::new()),
    )
    .unwrap();
    sender
        .send(AudioProcessingMessage::Frame(RawAudioFrame {
            captured_at: std::time::Instant::now(),
            samples: vec![0.15; 317],
            channels: 1,
            input_sample_rate: TARGET_SAMPLE_RATE,
            generation: 0,
        }))
        .unwrap();
    let (done_tx, done_rx) = channel();
    sender.send(AudioProcessingMessage::Flush(done_tx)).unwrap();
    done_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert_eq!(
        consumer
            .chunks
            .lock()
            .unwrap()
            .iter()
            .map(Vec::len)
            .sum::<usize>(),
        317 * 2
    );
    sender
        .send(AudioProcessingMessage::Frame(RawAudioFrame {
            captured_at: std::time::Instant::now(),
            samples: vec![-0.15; 211],
            channels: 1,
            input_sample_rate: TARGET_SAMPLE_RATE,
            generation: 0,
        }))
        .unwrap();
    worker.finish();
    archive.finish();
    let delivered: Vec<u8> = consumer
        .chunks
        .lock()
        .unwrap()
        .iter()
        .flatten()
        .copied()
        .collect();
    assert_eq!(delivered.len(), (317 + 211) * 2);
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(&wav[44..], delivered);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn audio_processing_shutdown_drains_frames_with_a_retained_native_sender() {
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig {
            enhancement_enabled: false,
            ..Default::default()
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        Arc::new(StreamState::new()),
    )
    .unwrap();
    for _ in 0..8 {
        sender
            .send(AudioProcessingMessage::Frame(RawAudioFrame {
                captured_at: std::time::Instant::now(),
                samples: vec![0.25, -0.25],
                channels: 1,
                input_sample_rate: TARGET_SAMPLE_RATE,
                generation: 0,
            }))
            .unwrap();
    }
    let retained_native_sender = sender.clone();
    drop(sender);
    let (done_tx, done_rx) = channel();
    let stopped = thread::spawn(move || {
        worker.finish();
        let _ = done_tx.send(());
    });
    let result = done_rx.recv_timeout(std::time::Duration::from_secs(2));
    drop(retained_native_sender);
    assert!(
        result.is_ok(),
        "stopping must not depend on callback destruction"
    );
    stopped.join().unwrap();
    assert_eq!(consumer.chunks.lock().unwrap().len(), 8);
}

fn decode_i16_le(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&chunk| i16::from_le_bytes(chunk))
        .collect()
}

#[test]
fn warm_promotion_replays_staged_prefix_to_finish_consumer() {
    let sink = WarmCaptureSink::new(STAGED_CAPTURE_MAX_BYTES);
    let formal = Arc::new(RecordingConsumer::default());
    let finish = Arc::new(RecordingConsumer::default());
    sink.arm_with_limit(7, false, VOICE_STAGED_CAPTURE_MAX_BYTES)
        .unwrap();
    sink.set_activation_consumer_during_capture(
        Some(Arc::clone(&finish) as Arc<dyn AudioConsumer>),
    );
    let speech = [0x00, 0x40].repeat(16_000);
    sink.consume_pcm_chunk(&speech);

    sink.promote(
        7,
        Arc::clone(&formal) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        None,
    )
    .unwrap();

    assert_eq!(formal.chunks.lock().unwrap().as_slice(), &[speech.to_vec()]);
    assert_eq!(finish.chunks.lock().unwrap().as_slice(), &[speech.to_vec()]);
}

#[test]
fn promotion_after_a_feedback_cue_starts_with_the_first_clean_frame() {
    let sink = WarmCaptureSink::new(STAGED_CAPTURE_MAX_BYTES);
    let formal = Arc::new(RecordingConsumer::default());
    let finish = Arc::new(RecordingConsumer::default());
    sink.consume_pcm_chunk(&[1, 2]);
    sink.arm_with_limit(10, true, STAGED_CAPTURE_MAX_BYTES)
        .unwrap();
    sink.set_activation_consumer_during_capture(
        Some(Arc::clone(&finish) as Arc<dyn AudioConsumer>),
    );
    sink.consume_pcm_chunk(&[3, 4]);
    sink.discard_feedback_prefix(10);
    sink.consume_pcm_chunk(&[5, 6]);
    sink.promote(
        10,
        Arc::clone(&formal) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        None,
    )
    .unwrap();
    sink.consume_pcm_chunk(&[7, 8]);
    assert_eq!(formal.chunks.lock().unwrap().concat(), [5, 6, 7, 8]);
    assert_eq!(finish.chunks.lock().unwrap().concat(), [5, 6, 7, 8]);
}

#[test]
fn dropping_a_late_capture_closes_the_native_stream_and_releases_warm_claims() {
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop_flag);
    let (released, observed) = channel();
    let worker = std::thread::spawn(move || {
        while !stopped.load(Ordering::Acquire) {
            std::thread::park_timeout(Duration::from_millis(10));
        }
        released.send(()).unwrap();
    });
    drop(Recorder {
        stop_flag,
        join_handle: Mutex::new(Some(worker)),
        archive_writer: None,
        raw_archive_writer: None,
        state: Arc::new(StreamState::new()),
    });
    observed
        .try_recv()
        .expect("drop must wait for stream close");

    let hub = WarmCaptureHub::new();
    hub.sink.arm(5, false).unwrap();
    drop(WarmActiveCapture {
        hub: Arc::clone(&hub),
        press_id: 5,
        archive_status: None,
    });
    assert!(!hub.sink.has_claims());
}

#[test]
fn settings_meter_taps_standby_and_yields_to_press_time_capture_without_restart() {
    let hub = WarmCaptureHub::new();
    let stopped = Arc::new(AtomicBool::new(false));
    *hub.recorder.lock() = Some(Recorder {
        stop_flag: Arc::clone(&stopped),
        join_handle: Mutex::new(None),
        archive_writer: None,
        raw_archive_writer: None,
        state: Arc::new(StreamState::new()),
    });
    *hub.device_name.lock() = Some("Desk".into());
    let worker = Arc::clone(&hub);
    let (released, closed) = channel();
    let mut meter = openless_desktop_audio::preview::InputPreview::start(move |session| {
        let result = worker.preview_input(Some("Desk"), session);
        let _ = released.send(());
        result
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while meter.read().unwrap().is_none() {
        assert!(Instant::now() < deadline, "meter did not attach to standby");
        thread::park_timeout(Duration::from_millis(2));
    }
    assert!(!hub.sink.has_claims());
    hub.sink.publish_level(0.4);
    let level = meter.read().unwrap().unwrap();
    assert!(level > 0. && level < 0.4);
    let capture = openless_desktop_audio::CaptureLease::try_arm().unwrap();
    closed.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(hub.sink.preview.lock().is_none());
    assert!(meter.read().unwrap().is_none());
    assert!(!stopped.load(Ordering::Acquire));
    drop(meter);
    drop(capture);
    drop(hub);
}

#[test]
fn warm_promotion_replays_bounded_preroll_to_formal_consumer() {
    let sink = WarmCaptureSink::new(STAGED_CAPTURE_MAX_BYTES);
    let formal = Arc::new(RecordingConsumer::default());
    let prefix = vec![1, 2, 3, 4];
    let speech = vec![0x00, 0x40, 0x00, 0x40];
    sink.consume_pcm_chunk(&prefix);
    sink.arm_with_limit(8, true, STAGED_CAPTURE_MAX_BYTES)
        .unwrap();
    sink.consume_pcm_chunk(&speech);

    sink.promote(
        8,
        Arc::clone(&formal) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        None,
    )
    .unwrap();

    assert_eq!(
        formal.chunks.lock().unwrap().as_slice(),
        &[vec![1, 2, 3, 4, 0x00, 0x40, 0x00, 0x40]]
    );
}
#[test]
fn low_latency_or_voice_activation_enables_warm_capture() {
    assert!(warm_capture_enabled(true, false));
    assert!(warm_capture_enabled(false, true));
    assert!(!warm_capture_enabled(false, false));
}

#[test]
fn linked_pause_overrides_prewarm_saved_configuration_and_cold_recovery() {
    let hub = WarmCaptureHub::new();
    hub.set_capture_paused(1, true);
    hub.configure(true, None, openless_core::AudioProcessingConfig::default());
    assert!(!hub.enabled.load(Ordering::Acquire));
    assert!(hub.recorder.lock().is_none());
    hub.begin_cold_capture().unwrap();
    hub.configure(true, None, openless_core::AudioProcessingConfig::default());
    hub.end_cold_capture();
    hub.resume_after_cold_capture();
    assert!(!hub.enabled.load(Ordering::Acquire));
    assert!(hub.recorder.lock().is_none());
    hub.set_capture_paused(0, false);
    assert!(hub.standby_policy.lock().1);
    assert!(hub
        .arm(99, None, openless_core::AudioProcessingConfig::default())
        .is_err());
}

#[test]
fn linked_pause_keeps_staged_voice_body_until_promotion_and_finalization() {
    let hub = WarmCaptureHub::new();
    let key = voice_capture_key(9);
    let consumer = Arc::new(RecordingConsumer::default());
    let body = [0x00, 0x40].repeat(160);
    hub.sink
        .arm_with_limit(key, false, STAGED_CAPTURE_MAX_BYTES)
        .unwrap();
    hub.sink.consume_pcm_chunk(&body);
    hub.enabled.store(true, Ordering::Release);
    hub.set_capture_paused(1, true);
    hub.configure(true, None, openless_core::AudioProcessingConfig::default());
    assert!(hub.sink.staging_claim_ids().contains(&key));
    assert!(!hub.runtime_fallback_claims.lock().contains(&key));
    hub.sink
        .promote(key, consumer.clone(), Arc::new(|_| {}), None, None)
        .unwrap();
    assert_eq!(consumer.chunks.lock().unwrap().concat(), body);
    hub.release_claim(key);
    assert!(!hub.enabled.load(Ordering::Acquire));
    assert!(hub.recorder.lock().is_none());
}

#[test]
fn linked_pause_preserves_promoted_recording_until_its_claim_releases() {
    let hub = WarmCaptureHub::new();
    let consumer = Arc::new(RecordingConsumer::default());
    hub.sink
        .arm_with_limit(7, false, STAGED_CAPTURE_MAX_BYTES)
        .unwrap();
    hub.sink
        .promote(7, consumer, Arc::new(|_| {}), None, None)
        .unwrap();
    hub.enabled.store(true, Ordering::Release);
    hub.set_capture_paused(1, true);
    assert!(hub.sink.has_promoted_claims());
    hub.configure(true, None, openless_core::AudioProcessingConfig::default());
    assert!(hub.sink.has_promoted_claims());
    hub.release_claim(7);
    assert!(!hub.enabled.load(Ordering::Acquire));
    assert!(hub.recorder.lock().is_none());
}

#[test]
fn activation_vad_skips_silence_and_preserves_speech_onset() {
    let sink = WarmCaptureSink::new(STAGED_CAPTURE_MAX_BYTES);
    let activation = Arc::new(RecordingConsumer::default());
    sink.set_activation_consumer(Some(Arc::clone(&activation) as Arc<dyn AudioConsumer>));
    let silence = vec![0; 320];
    sink.consume_pcm_chunk(&silence);
    assert!(activation.chunks.lock().unwrap().is_empty());

    let speech = vec![0x00, 0x40, 0x00, 0x40];
    sink.consume_pcm_chunk(&speech);
    let chunks = activation.chunks.lock().unwrap();
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].ends_with(&speech));
}

#[test]
fn activation_vad_preserves_large_blocks_and_does_not_replay_forwarded_audio() {
    let mut vad = ActivationVad::default();
    let silence = vec![0; ACTIVATION_VAD_PRE_ROLL_BYTES + 320];
    assert!(vad.gate(&silence).pcm.is_none());
    let speech = [0x00, 0x40].repeat(16_000);
    let first = vad.gate(&speech).pcm.unwrap();
    assert_eq!(first.len(), ACTIVATION_VAD_PRE_ROLL_BYTES + speech.len());
    assert_eq!(
        &first[..ACTIVATION_VAD_PRE_ROLL_BYTES],
        &silence[..ACTIVATION_VAD_PRE_ROLL_BYTES]
    );
    assert_eq!(&first[ACTIVATION_VAD_PRE_ROLL_BYTES..], &speech);
    assert_eq!(vad.gate(&speech[..320]).pcm.unwrap(), speech[..320]);
    for _ in 0..ACTIVATION_VAD_HANGOVER_CHUNKS {
        assert_eq!(vad.gate(&[0; 320]).pcm.unwrap(), [0; 320]);
    }
    assert!(vad.gate(&[0; 320]).end_of_speech);
    let next = vad.gate(&speech[..320]).pcm.unwrap();
    assert_eq!(next.len(), 640);
    assert_eq!(&next[320..], &speech[..320]);
}

#[test]
fn activation_vad_hangover_is_bounded() {
    let mut vad = ActivationVad::default();
    let speech = vec![0x00, 0x40, 0x00, 0x40];
    assert!(vad.gate(&speech).pcm.is_some());
    for _ in 0..ACTIVATION_VAD_HANGOVER_CHUNKS {
        let output = vad.gate(&[0, 0, 0, 0]);
        assert!(output.pcm.is_some());
        assert!(!output.end_of_speech);
    }
    let output = vad.gate(&[0, 0, 0, 0]);
    assert!(output.pcm.is_none());
    assert!(output.end_of_speech);
    let output = vad.gate(&[0, 0, 0, 0]);
    assert!(output.pcm.is_none());
    assert!(!output.end_of_speech);
}

#[test]
fn activation_vad_flushes_after_hangover_without_flushing_sustained_silence() {
    let sink = WarmCaptureSink::new(STAGED_CAPTURE_MAX_BYTES);
    let activation = Arc::new(RecordingConsumer::default());
    sink.set_activation_consumer(Some(Arc::clone(&activation) as Arc<dyn AudioConsumer>));
    let speech = vec![0x00, 0x40, 0x00, 0x40];
    sink.consume_pcm_chunk(&speech);
    for _ in 0..=ACTIVATION_VAD_HANGOVER_CHUNKS {
        sink.consume_pcm_chunk(&[0, 0, 0, 0]);
    }
    sink.consume_pcm_chunk(&[0, 0, 0, 0]);

    assert_eq!(*activation.segment_flushes.lock().unwrap(), 1);
    assert!(!activation.chunks.lock().unwrap().is_empty());
}
#[test]
fn activation_fault_handler_uses_voice_generation_not_stream_generation() {
    let hub = WarmCaptureHub::new();
    let called = Arc::new(AtomicBool::new(false));
    let called_for_handler = Arc::clone(&called);
    hub.set_activation_generation(41);
    hub.set_activation_fault_handler(
        41,
        Some(Arc::new(move |_| {
            called_for_handler.store(true, Ordering::Release);
        })),
    );

    hub.stop_after_runtime_error(0, RecorderError::EngineFailed("stream failed".into()));

    assert!(called.load(Ordering::Acquire));
}

fn dropout_signal(secs: f64, channels: usize, rate: u32, amplitude: f32) -> Vec<f32> {
    let frames = (secs * f64::from(rate)).round() as usize;
    (0..frames * channels)
        .map(|i| if i % 2 == 0 { amplitude } else { -amplitude })
        .collect()
}

fn dropout_zeros(secs: f64, channels: usize, rate: u32) -> Vec<f32> {
    vec![0.0; (secs * f64::from(rate)).round() as usize * channels]
}

fn pcm_signal(secs: f64, amplitude: i16) -> Vec<u8> {
    (0..(secs * 16_000.0).round() as usize)
        .flat_map(|i| (if i % 2 == 0 { amplitude } else { -amplitude }).to_le_bytes())
        .collect()
}

fn pcm_zeros(secs: f64) -> Vec<u8> {
    vec![0; (secs * 16_000.0).round() as usize * 2]
}

fn dropout_firings(detector: &mut InputDropoutDetector, buffer: &[u8]) -> Vec<(f64, f64)> {
    buffer
        .chunks(320)
        .enumerate()
        .filter_map(|(index, pcm)| {
            detector
                .feed(pcm)
                .map(|zeros| ((index + 1) as f64 * 0.01, zeros))
        })
        .collect()
}

#[test]
fn dropout_detector_fires_once_two_seconds_into_zero_output_after_signal() {
    let mut detector = InputDropoutDetector::default();
    let mut buffer = pcm_signal(2.0, 8_000);
    buffer.extend(pcm_zeros(3.0));
    let firings = dropout_firings(&mut detector, &buffer);
    assert_eq!(firings.len(), 1, "{firings:?}");
    let (at, zeros) = firings[0];
    assert!((at - 4.0).abs() <= 0.011, "fired at {at}s");
    assert!((zeros - 2.0).abs() <= 0.011, "reported {zeros}s");
}

#[test]
fn dropout_detector_ignores_preroll_zeros_and_short_clicks() {
    let mut detector = InputDropoutDetector::default();
    let mut buffer = pcm_zeros(3.0);
    buffer.extend(pcm_signal(0.1, 8_000));
    buffer.extend(pcm_zeros(2.5));
    buffer.extend(pcm_signal(2.0, 8_000));
    assert!(dropout_firings(&mut detector, &buffer).is_empty());
}

#[test]
fn dropout_detector_ignores_pauses_shorter_than_the_window() {
    let mut detector = InputDropoutDetector::default();
    let mut buffer = pcm_signal(1.0, 8_000);
    for _ in 0..5 {
        buffer.extend(pcm_zeros(1.9));
        buffer.extend(pcm_signal(0.3, 8_000));
    }
    assert!(dropout_firings(&mut detector, &buffer).is_empty());
}

#[test]
fn dropout_detector_counts_only_nonzero_output_samples_as_signal() {
    let mut quiet = InputDropoutDetector::default();
    let mut buffer = pcm_signal(1.0, 8_000);
    buffer.extend(pcm_signal(3.0, 1));
    assert!(dropout_firings(&mut quiet, &buffer).is_empty());

    let mut detector = InputDropoutDetector::default();
    assert!(dropout_firings(&mut detector, &pcm_zeros(3.0)).is_empty());
}

#[test]
fn dropout_detector_fires_again_only_after_rearm() {
    let mut detector = InputDropoutDetector::default();
    let mut dropout = pcm_signal(2.0, 8_000);
    dropout.extend(pcm_zeros(3.0));
    assert_eq!(dropout_firings(&mut detector, &dropout).len(), 1);
    assert!(dropout_firings(&mut detector, &pcm_zeros(3.0)).is_empty());

    detector.rearm();
    let firings = dropout_firings(&mut detector, &dropout);
    assert_eq!(firings.len(), 1, "{firings:?}");
    assert!(
        (firings[0].0 - 4.0).abs() <= 0.011,
        "fired at {}s",
        firings[0].0
    );

    detector.rearm();
    let firings = dropout_firings(&mut detector, &pcm_zeros(3.0));
    assert_eq!(firings.len(), 1, "{firings:?}");
    assert!(
        (firings[0].0 - 2.0).abs() <= 0.011,
        "fired at {}s",
        firings[0].0
    );
}

#[test]
fn enhancement_restarts_after_the_input_format_changes() {
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig {
            enhancement_enabled: true,
            ..Default::default()
        },
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        Arc::new(StreamState::new()),
    )
    .unwrap();
    for rate in [24_000_u32, 16_000] {
        for _ in 0..100 {
            sender
                .send(AudioProcessingMessage::Frame(RawAudioFrame {
                    captured_at: std::time::Instant::now(),
                    samples: dropout_signal(0.01, 1, rate, 0.25),
                    channels: 1,
                    input_sample_rate: rate,
                    generation: 0,
                }))
                .unwrap();
            while sender.backlog.micros.load(Ordering::Acquire) != 0 {
                thread::yield_now();
            }
        }
    }
    drop(sender);
    worker.finish();
    let delivered: usize = consumer.chunks.lock().unwrap().iter().map(Vec::len).sum();
    assert!(
        delivered / 2 >= 30_000,
        "delivered {} samples",
        delivered / 2
    );
}

fn dropout_worker() -> (
    Arc<StreamState>,
    AudioProcessingWorker,
    AudioProcessingSender,
) {
    let state = Arc::new(StreamState::new());
    let (worker, sender) = AudioProcessingWorker::start(
        Default::default(),
        Arc::new(RecordingConsumer::default()) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        None,
        Arc::clone(&state),
    )
    .unwrap();
    (state, worker, sender)
}

fn send_mono_16k(sender: &AudioProcessingSender, samples: Vec<f32>) {
    send_mono_16k_from(sender, 0, samples);
}

fn send_mono_16k_from(sender: &AudioProcessingSender, generation: u64, samples: Vec<f32>) {
    for callback in samples.chunks(1_600) {
        let frame = RawAudioFrame {
            captured_at: std::time::Instant::now(),
            samples: callback.to_vec(),
            channels: 1,
            input_sample_rate: 16_000,
            generation,
        };
        sender.send(AudioProcessingMessage::Frame(frame)).unwrap();
        settle(sender);
    }
}

fn settle(sender: &AudioProcessingSender) {
    while sender.backlog.micros.load(Ordering::Acquire) != 0 {
        thread::yield_now();
    }
}

#[test]
fn flush_resets_the_dropout_detector_and_the_reopen_budget() {
    let (state, worker, sender) = dropout_worker();
    send_mono_16k(&sender, dropout_signal(0.5, 1, 16_000, 0.25));
    state.input_reopen_attempts.store(2, Ordering::Release);
    let (done, ack) = channel();
    sender.send(AudioProcessingMessage::Flush(done)).unwrap();
    ack.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert_eq!(state.input_reopen_attempts.load(Ordering::Acquire), 0);
    send_mono_16k(&sender, dropout_zeros(3.0, 1, 16_000));
    settle(&sender);
    assert!(state.input_reopen_request.lock().is_none());
    drop(sender);
    worker.finish();
}

#[test]
fn dropout_detection_can_be_switched_off_per_stream() {
    let (state, worker, sender) = dropout_worker();
    state
        .input_dropout_detection
        .store(false, Ordering::Release);
    send_mono_16k(&sender, dropout_signal(0.5, 1, 16_000, 0.25));
    send_mono_16k(&sender, dropout_zeros(3.0, 1, 16_000));
    settle(&sender);
    assert!(state.input_reopen_request.lock().is_none());
    drop(sender);
    worker.finish();
}

#[test]
fn slow_reopen_build_does_not_rearm_the_detector_early() {
    let (state, worker, sender) = dropout_worker();
    send_mono_16k(&sender, dropout_signal(0.5, 1, 16_000, 0.25));
    send_mono_16k(&sender, dropout_zeros(2.5, 1, 16_000));
    settle(&sender);
    assert!(state.input_reopen_request.lock().is_some());
    let (stop, mut stream) = (AtomicBool::new(false), "old");
    handle_input_reopen_request(
        &state,
        &stop,
        &mut stream,
        |generation, candidate| {
            send_mono_16k(&sender, dropout_zeros(3.0, 1, 16_000));
            settle(&sender);
            ready_reopen(&candidate, generation);
            Ok(("new", String::new()))
        },
        |_| true,
        |_| {},
    );
    send_mono_16k_from(&sender, 1, dropout_zeros(0.1, 1, 16_000));
    settle(&sender);
    handle_input_reopen_request(
        &state,
        &stop,
        &mut stream,
        |_, _| panic!("zeros from before the switch must not request a second reopen"),
        |_| panic!("nothing to enqueue"),
        |_| {},
    );
    assert_eq!(stream, "new");
    assert_eq!(state.input_reopen_attempts.load(Ordering::Acquire), 1);
    drop(sender);
    worker.finish();
}

fn tone_24k(secs: f64) -> Vec<f32> {
    (0..(secs * 24_000.0).round() as usize)
        .map(|i| 0.1 * (std::f32::consts::TAU * 440.0 * i as f32 / 24_000.0).sin())
        .collect()
}

fn reopen_requested_after(segments: Vec<Vec<f32>>) -> bool {
    let (state, worker, sender) = dropout_worker();
    for samples in segments {
        for callback in samples.chunks(240) {
            let frame = RawAudioFrame {
                captured_at: std::time::Instant::now(),
                samples: callback.to_vec(),
                channels: 1,
                input_sample_rate: 24_000,
                generation: 0,
            };
            sender.send(AudioProcessingMessage::Frame(frame)).unwrap();
            settle(&sender);
        }
    }
    drop(sender);
    worker.finish();
    let requested = state.input_reopen_request.lock().is_some();
    requested
}

#[test]
fn worker_requests_a_reopen_when_the_output_is_zero_but_the_input_is_not() {
    let sparse = (0..8 * 24_000).map(|i| if i % 512 == 0 { 1e-5 } else { 0.0 });
    let cases: [(&str, Vec<f32>); 4] = [
        ("alternating 1e-6", dropout_signal(8.0, 1, 24_000, 1e-6)),
        ("denormals", dropout_signal(8.0, 1, 24_000, 1e-40)),
        ("NaN", vec![f32::NAN; 8 * 24_000]),
        ("one 1e-5 sample per buffer", sparse.collect()),
    ];
    let missed: Vec<_> = (cases.iter())
        .filter(|(_, dead)| !reopen_requested_after(vec![tone_24k(3.0), dead.clone()]))
        .map(|(name, _)| *name)
        .collect();
    assert!(missed.is_empty(), "no reopen requested for: {missed:?}");
}

#[test]
fn worker_ignores_quiet_rooms_and_zero_runs_under_two_seconds() {
    let mut seed = 0x2545_f491_u32;
    let noise: Vec<f32> = (0..5 * 24_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0) * 3e-4
        })
        .collect();
    assert!(
        !reopen_requested_after(vec![tone_24k(3.0), noise]),
        "quiet noise is signal"
    );
    for pause in [0.9, 1.9] {
        let dictation = vec![
            tone_24k(3.0),
            dropout_zeros(pause, 1, 24_000),
            tone_24k(2.0),
        ];
        assert!(
            !reopen_requested_after(dictation),
            "{pause} s of exact zeros is a pause"
        );
    }
}

struct ReopenHarness {
    state: StreamState,
    stop: AtomicBool,
    stream: &'static str,
    released: Vec<&'static str>,
    built: Vec<u64>,
    first_frames: Vec<u64>,
}

fn ready_reopen(candidate: &Mutex<InputReopenCandidate>, generation: u64) {
    let received_at = Instant::now();
    *candidate.lock() = InputReopenCandidate::FirstFrame(
        RawAudioFrame {
            captured_at: received_at,
            samples: vec![0.25; 160],
            channels: 1,
            input_sample_rate: 16_000,
            generation,
        },
        received_at,
    );
}

impl ReopenHarness {
    fn new() -> Self {
        Self {
            state: StreamState::new(),
            stop: AtomicBool::new(false),
            stream: "original",
            released: Vec::new(),
            built: Vec::new(),
            first_frames: Vec::new(),
        }
    }

    fn attempts(&self) -> u32 {
        self.state.input_reopen_attempts.load(Ordering::Acquire)
    }

    fn request(&mut self, outcome: Result<&'static str, ()>) {
        *self.state.input_reopen_request.lock() = Some(1);
        handle_input_reopen_request(
            &self.state,
            &self.stop,
            &mut self.stream,
            |generation, candidate| {
                self.built.push(generation);
                let new_stream = outcome.map_err(|()| RecorderError::NoInputDevice)?;
                ready_reopen(&candidate, generation);
                Ok((new_stream, "device=test".to_string()))
            },
            |frame| {
                self.first_frames.push(frame.generation);
                true
            },
            |old| self.released.push(old),
        );
        assert!(self.state.input_reopen_request.lock().is_none());
    }
}

#[test]
fn input_reopen_requests_reopen_twice_then_only_log() {
    let mut harness = ReopenHarness::new();
    handle_input_reopen_request(
        &harness.state,
        &harness.stop,
        &mut harness.stream,
        |_, _| panic!("no request, no reopen"),
        |_| panic!("nothing to enqueue"),
        |_| panic!("nothing to release"),
    );
    for stream in ["first", "second", "third"] {
        harness.request(Ok(stream));
    }
    assert_eq!(harness.built.len(), 2, "the third request only logs");
    assert_eq!(harness.stream, "second");
    assert_eq!(harness.released, vec!["original", "first"]);
    assert_eq!(harness.attempts(), 2);
}

#[test]
fn failed_reopen_keeps_the_old_stream_current_and_delivering() {
    let mut harness = ReopenHarness::new();
    let last_callback = Instant::now() - Duration::from_secs(10);
    *harness.state.last_callback_time.lock() = Some(last_callback);
    harness.request(Err(()));
    assert_eq!(harness.stream, "original");
    assert!(harness.released.is_empty());
    assert!(
        harness.state.is_current_stream(0),
        "old stream stays current"
    );
    assert!(!harness.state.is_current_stream(harness.built[0]));
    assert!(harness.state.accepting_audio.load(Ordering::Acquire));
    assert_eq!(
        *harness.state.last_callback_time.lock(),
        Some(last_callback)
    );
    assert_eq!(harness.attempts(), 1);
    harness.request(Ok("second"));
    assert_eq!(harness.stream, "second");
}

#[test]
fn successful_reopen_switches_frames_to_the_new_generation() {
    let mut harness = ReopenHarness::new();
    assert!(harness.state.is_current_stream(0));
    harness.request(Ok("first"));
    assert!(
        !harness.state.is_current_stream(0),
        "old callbacks are dropped"
    );
    assert!(harness.state.is_current_stream(harness.built[0]));
    assert_eq!(harness.first_frames, harness.built);
    assert_eq!(harness.released, vec!["original"]);
    assert!(harness.state.accepting_audio.load(Ordering::Acquire));
}

#[test]
fn candidate_without_a_callback_or_with_an_error_keeps_the_old_stream() {
    for status in [
        InputReopenCandidate::Waiting,
        InputReopenCandidate::Failed(cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable)),
    ] {
        let mut harness = ReopenHarness::new();
        *harness.state.input_reopen_request.lock() = Some(1);
        let last_callback = Instant::now();
        *harness.state.last_callback_time.lock() = Some(last_callback);

        handle_input_reopen_request(
            &harness.state,
            &harness.stop,
            &mut harness.stream,
            |_, candidate| {
                *candidate.lock() = status;
                Ok(("unusable", String::new()))
            },
            |_| panic!("the candidate has no usable frame"),
            |unused| harness.released.push(unused),
        );

        assert_eq!(harness.stream, "original");
        assert_eq!(harness.released, vec!["unusable"]);
        assert!(harness.state.is_current_stream(0));
        assert_eq!(
            *harness.state.last_callback_time.lock(),
            Some(last_callback)
        );
        assert_eq!(harness.state.input_reopen_rearms.load(Ordering::Acquire), 1);
        harness.request(Ok("second"));
        assert_eq!(harness.stream, "second");
        assert_eq!(harness.attempts(), 2);
    }
}

#[test]
fn resumed_pcm_cancels_the_reopen_before_the_audio_thread_builds() {
    let (state, worker, sender) = dropout_worker();
    send_mono_16k(&sender, dropout_signal(0.5, 1, 16_000, 0.25));
    send_mono_16k(&sender, dropout_zeros(2.5, 1, 16_000));
    assert!(state.input_reopen_request.lock().is_some());

    send_mono_16k(&sender, vec![0.25; 160]);
    handle_input_reopen_request(
        &state,
        &AtomicBool::new(false),
        &mut "original",
        |_, _| panic!("the original stream recovered"),
        |_| panic!("nothing to enqueue"),
        |_| panic!("nothing to release"),
    );
    assert_eq!(state.input_reopen_attempts.load(Ordering::Acquire), 0);
    drop(sender);
    worker.finish();
}

#[test]
fn recovery_during_build_keeps_the_old_stream_and_preserves_a_new_request() {
    let (state, worker, sender) = dropout_worker();
    send_mono_16k(&sender, dropout_signal(0.5, 1, 16_000, 0.25));
    send_mono_16k(&sender, dropout_zeros(2.5, 1, 16_000));
    let request = *state.input_reopen_request.lock();
    assert!(request.is_some());

    let mut stream = "original";
    let mut released = None;
    handle_input_reopen_request(
        &state,
        &AtomicBool::new(false),
        &mut stream,
        |generation, candidate| {
            send_mono_16k(&sender, vec![0.25; 160]);
            assert!(state.input_reopen_request.lock().is_none());
            send_mono_16k(&sender, dropout_zeros(2.5, 1, 16_000));
            ready_reopen(&candidate, generation);
            Ok(("obsolete", String::new()))
        },
        |_| panic!("the candidate was opened for an obsolete zero run"),
        |unused| released = Some(unused),
    );

    assert_eq!(stream, "original");
    assert_eq!(released, Some("obsolete"));
    assert!(matches!(*state.input_reopen_request.lock(), Some(next) if Some(next) != request));
    drop(sender);
    worker.finish();
}

#[test]
fn reopen_is_skipped_once_stop_is_requested() {
    let mut harness = ReopenHarness::new();
    harness.stop.store(true, Ordering::SeqCst);
    harness.request(Ok("first"));
    assert!(harness.built.is_empty());
    assert_eq!(harness.attempts(), 0);
}

#[test]
fn queued_zeros_of_the_old_stream_do_not_count_toward_the_new_streams_silence() {
    let (state, worker, sender) = dropout_worker();
    send_mono_16k(&sender, dropout_signal(0.5, 1, 16_000, 0.25));
    send_mono_16k(&sender, dropout_zeros(2.5, 1, 16_000));
    settle(&sender);
    assert!(state.input_reopen_request.lock().is_some());
    let (stop, mut stream) = (AtomicBool::new(false), "old");
    handle_input_reopen_request(
        &state,
        &stop,
        &mut stream,
        |generation, candidate| {
            ready_reopen(&candidate, generation);
            Ok(("new", String::new()))
        },
        |_| true,
        |_| {},
    );
    send_mono_16k(&sender, dropout_zeros(2.5, 1, 16_000));
    send_mono_16k_from(&sender, 1, dropout_signal(0.5, 1, 16_000, 0.25));
    settle(&sender);
    assert!(
        state.input_reopen_request.lock().is_none(),
        "stale zeros requested a reopen on a healthy stream"
    );
    assert_eq!(state.input_reopen_attempts.load(Ordering::Acquire), 1);
    drop(sender);
    worker.finish();
}

#[test]
fn late_frames_of_the_old_stream_are_dropped_after_the_switch() {
    let path = archive_test_path("openless-late-old-frames");
    let writer = Arc::new(WavArchiveWriter::create(&path).unwrap());
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start_with_targets(
        Default::default(),
        consumer.clone(),
        Arc::new(|_| {}),
        Some(writer.clone()),
        None,
        Arc::new(StreamState::new()),
        false,
        None,
        None,
    )
    .unwrap();
    for (generation, level) in [(0, 0.7_f32), (1, 0.3), (0, 0.7), (1, 0.3)] {
        send_mono_16k_from(&sender, generation, vec![level; 1_600]);
    }
    drop(sender);
    worker.finish();
    writer.finish();
    let loud = |pcm: &[u8]| {
        pcm.as_chunks::<2>()
            .0
            .iter()
            .filter(|&&s| i16::from_le_bytes(s) > 16_000)
            .count()
    };
    let delivered = consumer.chunks.lock().unwrap().concat();
    assert_eq!(
        delivered.len(),
        3 * 1_600 * 2,
        "the late frame is not delivered"
    );
    assert_eq!(loud(&delivered), 1_600);
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(
        &wav[44..],
        delivered,
        "the archive matches the delivered audio"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn stop_during_a_reopen_build_releases_the_new_stream_unused() {
    let mut harness = ReopenHarness::new();
    *harness.state.input_reopen_request.lock() = Some(1);
    handle_input_reopen_request(
        &harness.state,
        &harness.stop,
        &mut harness.stream,
        |generation, candidate| {
            harness.built.push(generation);
            ready_reopen(&candidate, generation);
            harness.stop.store(true, Ordering::SeqCst);
            Ok(("new", String::new()))
        },
        |_| panic!("the stopped capture must not queue the new frame"),
        |unused| harness.released.push(unused),
    );
    assert_eq!(
        harness.stream, "original",
        "the old stream stays for the normal shutdown"
    );
    assert_eq!(harness.released, vec!["new"]);
    assert!(harness.state.is_current_stream(0));
    assert!(!harness.state.is_current_stream(harness.built[0]));
}

#[test]
fn a_retry_raised_after_the_switch_survives_the_attempt_cleanup() {
    let mut harness = ReopenHarness::new();
    *harness.state.input_reopen_request.lock() = Some(1);
    let state = &harness.state;
    let built = &mut harness.built;
    let released = &mut harness.released;
    handle_input_reopen_request(
        state,
        &harness.stop,
        &mut harness.stream,
        |generation, candidate| {
            built.push(generation);
            ready_reopen(&candidate, generation);
            Ok(("new", String::new()))
        },
        |_| true,
        |old| {
            released.push(old);
            *state.input_reopen_request.lock() = Some(2);
        },
    );
    assert_eq!(harness.stream, "new");
    assert!(
        harness.state.input_reopen_request.lock().is_some(),
        "a retry raised after the switch must survive the attempt's cleanup"
    );
}

#[test]
fn staged_sink_is_bounded_and_keeps_complete_samples() {
    let sink = CaptureSink::new(6);
    sink.consume_pcm_chunk(&[1, 2, 3, 4, 5, 6, 7, 8]);
    sink.consume_pcm_chunk(&[9]);

    let state = sink.state.lock();
    let CaptureSinkState::Staging { pcm } = &*state else {
        panic!("sink was promoted unexpectedly");
    };
    assert_eq!(pcm.len(), 6);
    assert_eq!(
        pcm.iter().copied().collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6]
    );
}

#[test]
fn staged_sink_promotes_prefix_before_live_pcm_and_levels() {
    let sink = CaptureSink::new(32);
    let consumer = Arc::new(RecordingConsumer::default());
    let levels = Arc::new(StdMutex::new(Vec::new()));
    let levels_for_handler = Arc::clone(&levels);
    sink.consume_pcm_chunk(&[1, 2]);
    sink.consume_pcm_chunk(&[3, 4]);
    sink.promote(
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(move |level| levels_for_handler.lock().unwrap().push(level)),
        None,
        None,
    )
    .unwrap();
    sink.consume_pcm_chunk(&[5, 6]);
    sink.publish_level(0.5);

    assert_eq!(
        consumer.chunks.lock().unwrap().as_slice(),
        &[vec![1, 2, 3, 4], vec![5, 6]]
    );
    let levels = levels.lock().unwrap();
    assert_eq!(levels.len(), 2);
    assert!(levels[0] > 0.0);
    assert_eq!(levels[1], 0.5);
}

#[test]
fn discarded_staged_sink_never_forwards_pcm() {
    let sink = CaptureSink::new(32);
    let consumer = Arc::new(RecordingConsumer::default());
    sink.consume_pcm_chunk(&[1, 2]);
    sink.discard();
    assert!(sink
        .promote(
            consumer as Arc<dyn AudioConsumer>,
            Arc::new(|_| {}),
            None,
            None
        )
        .is_err());
    sink.consume_pcm_chunk(&[3, 4]);
    let is_discarded = matches!(&*sink.state.lock(), CaptureSinkState::Discarded);
    assert!(is_discarded);
}

#[test]
fn warm_sink_captures_bounded_preroll_and_post_press_audio_in_order() {
    let sink = WarmCaptureSink::new(8);
    sink.consume_pcm_chunk(&[1, 2, 3, 4, 5, 6, 7, 8]);
    sink.arm(17, true).unwrap();
    sink.consume_pcm_chunk(&[9, 10]);
    sink.publish_level(0.75);

    let levels = Arc::new(StdMutex::new(Vec::new()));
    let levels_for_handler = Arc::clone(&levels);
    let consumer = Arc::new(RecordingConsumer::default());
    sink.promote(
        17,
        consumer.clone(),
        Arc::new(move |level| levels_for_handler.lock().unwrap().push(level)),
        None,
        None,
    )
    .unwrap();
    sink.consume_pcm_chunk(&[11, 12]);
    sink.publish_level(0.5);

    assert_eq!(
        consumer.chunks.lock().unwrap().as_slice(),
        &[vec![3, 4, 5, 6, 7, 8, 9, 10], vec![11, 12]]
    );
    assert_eq!(levels.lock().unwrap().as_slice(), &[0.75, 0.5]);
}

#[test]
fn warm_sink_activation_consumer_receives_standby_pcm_without_claiming_archive() {
    let sink = WarmCaptureSink::new(16);
    let consumer = Arc::new(RecordingConsumer::default());
    sink.set_activation_consumer(Some(consumer.clone() as Arc<dyn AudioConsumer>));
    sink.consume_pcm_chunk(&[1, 2, 3, 4]);
    sink.set_activation_consumer(None);
    sink.consume_pcm_chunk(&[5, 6]);

    assert_eq!(
        consumer.chunks.lock().unwrap().as_slice(),
        &[vec![1, 2, 3, 4]]
    );
    assert!(matches!(
        &*sink.state.lock(),
        WarmCaptureSinkState::Ring { .. }
    ));
}

#[test]
fn warm_sink_activation_arm_excludes_wake_preroll() {
    let sink = WarmCaptureSink::new(16);
    sink.consume_pcm_chunk(&[1, 2, 3, 4]);
    sink.arm(19, false).unwrap();
    sink.consume_pcm_chunk(&[5, 6]);
    let consumer = Arc::new(RecordingConsumer::default());
    sink.promote(19, consumer.clone(), Arc::new(|_| {}), None, None)
        .unwrap();
    assert_eq!(consumer.chunks.lock().unwrap().as_slice(), &[vec![5, 6]]);
}
#[test]
fn warm_sink_staging_is_bounded_to_the_capture_capacity() {
    let sink = WarmCaptureSink::new(8);
    sink.consume_pcm_chunk(&[1, 2, 3, 4, 5, 6, 7, 8]);
    sink.arm(17, true).unwrap();
    sink.consume_pcm_chunk(&[9, 10, 11, 12, 13, 14, 15, 16]);
    sink.consume_pcm_chunk(&[17, 18, 19, 20, 21, 22]);

    let consumer = Arc::new(RecordingConsumer::default());
    sink.promote(17, consumer.clone(), Arc::new(|_| {}), None, None)
        .unwrap();

    assert_eq!(
        consumer.chunks.lock().unwrap().as_slice(),
        &[vec![9, 10, 11, 12, 13, 14, 15, 16]]
    );
}

#[test]
fn warm_sink_without_preroll_keeps_latest_post_wake_audio() {
    let sink = WarmCaptureSink::new(8);
    sink.arm(17, false).unwrap();
    sink.consume_pcm_chunk(&[1, 2, 3, 4, 5, 6, 7, 8]);
    sink.consume_pcm_chunk(&[9, 10, 11, 12, 13, 14, 15, 16]);
    sink.consume_pcm_chunk(&[17, 18, 19, 20, 21, 22]);

    let consumer = Arc::new(RecordingConsumer::default());
    sink.promote(17, consumer.clone(), Arc::new(|_| {}), None, None)
        .unwrap();

    assert_eq!(
        consumer.chunks.lock().unwrap().as_slice(),
        &[vec![15, 16, 17, 18, 19, 20, 21, 22]]
    );
}

#[test]
fn warm_sink_discard_removes_only_matching_generation() {
    let sink = WarmCaptureSink::new(16);
    sink.consume_pcm_chunk(&[1, 2]);
    sink.arm(17, true).unwrap();
    sink.arm(18, true).unwrap();
    sink.discard(17);
    sink.consume_pcm_chunk(&[3, 4]);

    let first = Arc::new(RecordingConsumer::default());
    let second = Arc::new(RecordingConsumer::default());
    sink.promote(18, second.clone(), Arc::new(|_| {}), None, None)
        .unwrap();
    sink.consume_pcm_chunk(&[5, 6]);

    assert!(first.chunks.lock().unwrap().is_empty());
    assert_eq!(
        second.chunks.lock().unwrap().as_slice(),
        &[vec![1, 2, 3, 4], vec![5, 6]]
    );
    assert!(sink
        .promote(17, first, Arc::new(|_| {}), None, None)
        .is_err());
}

fn complete_hub_operation(operation: impl FnOnce() + Send + 'static) {
    let (finished, completion) = std::sync::mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        operation();
        finished.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("capture lifecycle operation did not finish");
    worker.join().unwrap();
}

#[test]
fn cold_capture_applies_deferred_configuration_without_deadlock() {
    let hub = WarmCaptureHub::new();
    hub.begin_cold_capture().unwrap();
    hub.configure(
        false,
        Some("next microphone".into()),
        openless_core::AudioProcessingConfig::default(),
    );
    assert!(hub.pending_configuration.lock().is_some());
    assert!(hub.device_name.lock().is_none());

    let worker_hub = Arc::clone(&hub);
    complete_hub_operation(move || worker_hub.end_cold_capture());
    assert!(hub.pending_configuration.lock().is_none());
    assert!(!hub.enabled.load(Ordering::Acquire));
    assert_eq!(hub.device_name.lock().as_deref(), Some("next microphone"));
    hub.begin_cold_capture().unwrap();
    hub.end_cold_capture();
    assert!(hub.pending_configuration.lock().is_none());
}

#[test]
fn warm_config_change_keeps_staged_claim_on_cold_fallback() {
    let hub = WarmCaptureHub::new();
    hub.enabled.store(true, Ordering::Release);
    hub.sink.arm(42, true).unwrap();

    hub.configure(
        false,
        Some("next microphone".into()),
        openless_core::AudioProcessingConfig::default(),
    );

    assert!(hub.runtime_fallback_claims.lock().contains(&42));
    assert!(hub.pending_configuration.lock().is_some());
    assert!(!hub.sink.has_claims());
    hub.release_claim(42);
}

#[test]
fn last_warm_capture_applies_deferred_configuration_without_deadlock() {
    for claim_count in [1, 2] {
        let hub = WarmCaptureHub::new();
        hub.enabled.store(true, Ordering::Release);
        for press_id in 1..=claim_count {
            hub.sink.arm(press_id, true).unwrap();
            hub.sink
                .promote(
                    press_id,
                    Arc::new(RecordingConsumer::default()),
                    Arc::new(|_| {}),
                    None,
                    None,
                )
                .unwrap();
        }
        hub.configure(
            false,
            Some("next microphone".into()),
            openless_core::AudioProcessingConfig::default(),
        );
        if claim_count == 2 {
            hub.release_claim(1);
            assert!(hub.enabled.load(Ordering::Acquire));
            assert!(hub.pending_configuration.lock().is_some());
            assert!(hub.device_name.lock().is_none());
        }

        let worker_hub = Arc::clone(&hub);
        complete_hub_operation(move || worker_hub.release_claim(claim_count));
        assert!(hub.pending_configuration.lock().is_none());
        assert!(!hub.enabled.load(Ordering::Acquire));
        assert_eq!(hub.device_name.lock().as_deref(), Some("next microphone"));
        assert!(!hub.sink.has_claims());
        hub.release_claim(claim_count);
        hub.begin_cold_capture().unwrap();
        hub.end_cold_capture();
        assert!(hub.pending_configuration.lock().is_none());
    }
}

#[test]
fn wav_archive_queue_overflow_never_blocks_and_latches_status() {
    let path = archive_test_path("openless-archive-overflow");
    let archiver = WavArchiver::create(&path).unwrap();
    let (sender, receiver) = channel();
    let start = Arc::new(std::sync::Barrier::new(2));
    let worker_start = Arc::clone(&start);
    let queued_bytes = Arc::new(AtomicUsize::new(0));
    let worker_queued = Arc::clone(&queued_bytes);
    let status = WavArchiveStatus::default();
    let worker_status = status.clone();
    let join_handle = thread::spawn(move || {
        worker_start.wait();
        run_wav_archive_writer(archiver, receiver, worker_queued, worker_status);
    });
    let writer = WavArchiveWriter {
        sender,
        join_handle: Mutex::new(Some(join_handle)),
        queue_full_warned: AtomicBool::new(false),
        queued_bytes,
        max_queue_bytes: 1024,
        status: status.clone(),
    };

    let first = [1u8, 2u8].repeat(512);
    writer.append(&first);
    assert!(status.is_ok());

    writer.append(&[3, 4]);
    assert!(!status.is_ok());
    assert!(status.error().is_some());
    writer.append(&[5, 6]);

    start.wait();
    writer.finish();
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(&wav[44..], first.as_slice());
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 1024);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn wav_archiver_write_failure_truncates_partial_frame_and_latches_error() {
    let path = archive_test_path("openless-archiver-fail");
    {
        let mut archiver = WavArchiver::create(&path).unwrap();
        archiver.append(&[1, 2, 3, 4]).unwrap();
        archiver.file = Some(std::fs::File::open(&path).unwrap());
        let err = archiver.append(&[5, 6, 7, 8]).unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(archiver.append(&[9, 10]).unwrap_err(), err);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 48);
    }
    assert!(checked_wav_header(u64::from(u32::MAX) - 35).is_none());
    assert!(checked_wav_header(u64::from(u32::MAX) - 36).is_some());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn wav_archiver_failure_finalizes_retained_prefix_without_clearing_error() {
    use std::io::{Seek, SeekFrom, Write};
    for explicit_finalize in [false, true] {
        let path = archive_test_path("openless-archive-retained-prefix");
        let pcm = [1u8, 2].repeat(1_600);
        let mut archiver = WavArchiver::create(&path).unwrap();
        archiver.append(&pcm).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert_eq!(&before[40..44], &0u32.to_le_bytes());
        archiver.file = Some(std::fs::File::open(&path).unwrap());
        let original_error = archiver.append(&[3, 4]).unwrap_err();
        let mut raw_file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        raw_file.seek(SeekFrom::End(0)).unwrap();
        raw_file.write_all(&[0x7f]).unwrap();
        archiver.file = Some(raw_file);
        assert_eq!(archiver.append(&[5, 6]).unwrap_err(), original_error);
        if explicit_finalize {
            assert_eq!(archiver.finalize().unwrap_err(), original_error);
            assert_eq!(archiver.finalize().unwrap_err(), original_error);
            assert_eq!(archiver.failed.as_deref(), Some(original_error.as_str()));
        }
        drop(archiver);
        let wav = std::fs::read(&path).unwrap();
        assert_eq!(
            openless_core::audio::decode_dictation_wav(&wav).unwrap(),
            pcm
        );
        assert_eq!(wav.len(), 44 + pcm.len());
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn wav_archiver_header_repair_keeps_the_first_failure() {
    let path = archive_test_path("openless-archive-header-repair");
    let mut archiver = WavArchiver::create(&path).unwrap();
    archiver.append(&[1, 2, 3, 4]).unwrap();
    archiver.file = Some(std::fs::File::open(&path).unwrap());
    let original_error = archiver.append(&[5, 6]).unwrap_err();
    assert_eq!(archiver.checkpoint_header().unwrap_err(), original_error);
    archiver.file = Some(std::fs::OpenOptions::new().write(true).open(&path).unwrap());
    assert_eq!(archiver.finalize().unwrap_err(), original_error);
    drop(archiver);
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(
        openless_core::audio::decode_dictation_wav(&wav).unwrap(),
        [1, 2, 3, 4]
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn wav_archive_writer_drop_finishes_and_backfills_wav_header() {
    let path = archive_test_path("openless-archive-drop");
    let status = {
        let writer = WavArchiveWriter::create(&path).unwrap();
        let status = writer.status();
        writer.append(&[11, 22, 33, 44, 55, 66]);
        status
    };
    assert!(status.is_ok());
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(&wav[44..], &[11, 22, 33, 44, 55, 66]);
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn wav_archive_removes_empty_placeholder_when_stopped_before_first_frame() {
    let empty_path = archive_test_path("openless-archive-empty");
    let writer = WavArchiveWriter::create(&empty_path).unwrap();
    let status = writer.status();
    assert!(empty_path.exists());
    writer.finish();
    assert_eq!(status.written_bytes(), 0);
    assert!(status.is_ok());
    assert!(!empty_path.exists());

    let overflow_path = archive_test_path("openless-archive-empty-overflow");
    let writer = WavArchiveWriter::create_with_max_queue(&overflow_path, 8).unwrap();
    let status = writer.status();
    writer.append(&[1; 16]);
    writer.finish();
    assert_eq!(status.written_bytes(), 0);
    assert!(!status.is_ok());
    assert!(status.error().is_some());
    assert!(!overflow_path.exists());
}

#[test]
fn audio_processing_queue_full_and_disconnect_latch_archive_error() {
    let frame = || RawAudioFrame {
        captured_at: Instant::now(),
        samples: vec![0.25; 160],
        channels: 1,
        input_sample_rate: TARGET_SAMPLE_RATE,
        generation: 0,
    };

    // Overflow before any frame is archived removes the empty placeholder and keeps the error.
    let empty_path = archive_test_path("openless-processing-full-empty");
    let writer = WavArchiveWriter::create(&empty_path).unwrap();
    let status = writer.status();
    let state = StreamState::new();
    state.register_archive_status(status.clone());
    let stop_flag = AtomicBool::new(false);
    let (error_tx, error_rx) = channel();
    let (tx, _rx) = sync_channel(1);
    let sender = AudioProcessingSender {
        sender: tx,
        backlog: Arc::new(AudioProcessingBacklog::default()),
    };
    enqueue_audio_frame(&sender, frame(), &state, &stop_flag, &error_tx);
    enqueue_audio_frame(&sender, frame(), &state, &stop_flag, &error_tx);
    assert!(!state.accepting_audio.load(Ordering::Acquire));
    assert!(stop_flag.load(Ordering::Acquire));
    let RecorderError::EngineFailed(err_msg) = error_rx.try_recv().unwrap() else {
        panic!("expected EngineFailed on processing queue overflow");
    };
    assert!(err_msg.contains("backlog exceeded limit"), "{err_msg}");
    assert_eq!(status.error().as_deref(), Some(err_msg.as_str()));
    let late_status = WavArchiveStatus::default();
    state.register_archive_status(late_status.clone());
    assert_eq!(late_status.error().as_deref(), Some(err_msg.as_str()));
    writer.finish();
    assert!(!empty_path.exists());

    // Overflow after frames were written keeps the retained prefix while flagging incompleteness.
    let prefix_path = archive_test_path("openless-processing-full-prefix");
    let writer = WavArchiveWriter::create(&prefix_path).unwrap();
    let status = writer.status();
    writer.append(&[1, 2, 3, 4]);
    let state = StreamState::new();
    state.register_archive_status(status.clone());
    state.record_archive_error("audio processing backlog exceeded limit");
    writer.finish();
    assert!(!status.is_ok());
    let wav = std::fs::read(&prefix_path).unwrap();
    assert_eq!(&wav[44..], &[1, 2, 3, 4]);
    std::fs::remove_file(prefix_path).unwrap();

    // Worker disconnect while accepting audio also latches the archive error.
    let disconnect_status = WavArchiveStatus::default();
    let state = StreamState::new();
    state.register_archive_status(disconnect_status.clone());
    let stop_flag = AtomicBool::new(false);
    let (error_tx, error_rx) = channel();
    let (tx, rx) = sync_channel(1);
    drop(rx);
    let sender = AudioProcessingSender {
        sender: tx,
        backlog: Arc::new(AudioProcessingBacklog::default()),
    };
    enqueue_audio_frame(&sender, frame(), &state, &stop_flag, &error_tx);
    assert!(matches!(
        error_rx.try_recv(),
        Ok(RecorderError::EngineFailed(msg)) if msg == "audio processing worker disconnected"
    ));
    assert_eq!(
        disconnect_status.error().as_deref(),
        Some("audio processing worker disconnected")
    );
}

#[test]
fn cold_capture_stop_after_real_frame_reliably_archives_pcm() {
    let path = archive_test_path("openless-cold-real-frame");
    let writer = Arc::new(WavArchiveWriter::create(&path).unwrap());
    let status = writer.status();
    let consumer = Arc::new(RecordingConsumer::default());
    let (worker, sender) = AudioProcessingWorker::start(
        openless_core::AudioProcessingConfig::default(),
        Arc::clone(&consumer) as Arc<dyn AudioConsumer>,
        Arc::new(|_| {}),
        Some(Arc::clone(&writer)),
        Arc::new(StreamState::new()),
    )
    .unwrap();
    sender
        .send(AudioProcessingMessage::Frame(RawAudioFrame {
            captured_at: Instant::now(),
            samples: vec![0.25, -0.25, 0.5, -0.5],
            channels: 1,
            input_sample_rate: TARGET_SAMPLE_RATE,
            generation: 0,
        }))
        .unwrap();
    drop(sender);
    worker.finish();
    writer.finish();

    let delivered = consumer.chunks.lock().unwrap().concat();
    assert!(!delivered.is_empty());
    assert!(status.is_ok());
    assert_eq!(status.written_bytes(), delivered.len() as u64);
    let wav = std::fs::read(&path).unwrap();
    assert_eq!(
        openless_core::audio::decode_dictation_wav(&wav).unwrap(),
        delivered
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn warm_stop_after_runtime_error_latches_archive_error_only_when_frames_were_dropped() {
    for drop_error in [None, Some("audio processing backlog exceeded limit")] {
        let hub = WarmCaptureHub::new();
        let state = Arc::new(StreamState::new());
        if let Some(message) = drop_error {
            state.record_archive_error(message);
        }
        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop_flag);
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_millis(10));
            }
        });
        *hub.recorder.lock() = Some(Recorder {
            stop_flag,
            join_handle: Mutex::new(Some(worker)),
            archive_writer: None,
            raw_archive_writer: None,
            state,
        });
        let path = archive_test_path("openless-warm-runtime-error");
        let writer = Arc::new(WavArchiveWriter::create(&path).unwrap());
        let status = writer.status();
        writer.append(&[1, 2, 3, 4]);
        hub.sink.arm(7, false).unwrap();
        hub.sink
            .promote(
                7,
                Arc::new(RecordingConsumer::default()),
                Arc::new(|_| {}),
                Some(writer),
                None,
            )
            .unwrap();

        hub.stop_after_runtime_error(0, RecorderError::NoInputDevice);

        assert_eq!(status.error().as_deref(), drop_error);
        let wav = std::fs::read(&path).unwrap();
        assert_eq!(&wav[44..], &[1, 2, 3, 4]);
        std::fs::remove_file(path).unwrap();
    }
}
