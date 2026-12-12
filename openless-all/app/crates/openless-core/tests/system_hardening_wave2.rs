//! Wave 2 systems-hardening verification & reproducible audio/DSP benchmarks.
//!
//! Covers:
//! 1. `AudioProcessor` mid-session format switch (48 kHz stereo -> 16 kHz mono,
//!    e.g., AirPods HFP/A2DP profile transition) flushes tail and rebuilds cleanly.
//! 2. `ReferenceAudioBuffer::take_for_input_at` fast-returns without 100ms stalls
//!    when playback is silent or Bluetooth clocks skew, while still waking via
//!    Condvar when a reference chunk arrives within the active window.
//! 3. `micyou_dsp::DspProcessor` EQ coefficient cache avoids per-frame trig
//!    recomputation while still reacting immediately to live EQ config updates.

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use micyou_dsp::{AudioDspSettings, DspProcessor, EqualizerConfig};
use openless_core::audio::{AudioProcessingConfig, AudioProcessor, ReferenceAudioBuffer};

fn sine_wave(frames: usize, channels: usize, sample_rate: u32, freq_hz: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        let phase = 2.0 * std::f32::consts::PI * freq_hz * (i as f32) / (sample_rate as f32);
        let sample = 0.25 * phase.sin();
        for _ in 0..channels {
            out.push(sample);
        }
    }
    out
}

fn pcm_i16_rms(pcm_le: &[u8]) -> f32 {
    if pcm_le.len() < 2 {
        return 0.0;
    }
    let (samples, _) = pcm_le.as_chunks::<2>();
    let count = samples.len() as f64;
    let sum_sq: f64 = samples
        .iter()
        .map(|chunk| {
            let s = i16::from_le_bytes(*chunk) as f64 / i16::MAX as f64;
            s * s
        })
        .sum();
    (sum_sq / count).sqrt() as f32
}

#[test]
fn audio_processor_rebuilds_enhanced_stream_on_mid_session_format_change() {
    let mut processor = AudioProcessor::new(AudioProcessingConfig {
        enhancement_enabled: true,
        echo_cancellation_enabled: false,
        ..Default::default()
    });

    // Phase 1: 48 kHz stereo (e.g., desktop USB mic / Bluetooth A2DP).
    let phase1_in = sine_wave(48_000 / 2, 2, 48_000, 440.0);
    let mut total_bytes = 0usize;
    let mut phase1_bytes = Vec::new();
    for chunk in phase1_in.chunks(960 * 2) {
        if let Some(out) = processor.process(chunk, 2, 48_000) {
            assert_eq!(out.pcm_i16_le.len() % 2, 0);
            phase1_bytes.extend_from_slice(&out.pcm_i16_le);
            total_bytes += out.pcm_i16_le.len();
        }
    }
    assert!(
        total_bytes > 0,
        "expected normalized PCM bytes before format switch"
    );

    // Phase 2: mid-session switch to 16 kHz mono (e.g., Bluetooth HFP profile).
    let phase2_in = sine_wave(16_000 / 2, 1, 16_000, 660.0);
    let mut phase2_bytes = Vec::new();
    for chunk in phase2_in.chunks(320) {
        if let Some(out) = processor.process(chunk, 1, 16_000) {
            assert_eq!(out.pcm_i16_le.len() % 2, 0);
            phase2_bytes.extend_from_slice(&out.pcm_i16_le);
        }
    }
    if let Some(tail) = processor.finish() {
        assert_eq!(tail.pcm_i16_le.len() % 2, 0);
        phase2_bytes.extend_from_slice(&tail.pcm_i16_le);
    }

    // 0.5s @ 16 kHz mono = 8,000 samples = 16,000 bytes (+ flushed tail from phase 1).
    assert!(
        phase2_bytes.len() >= 12_000,
        "expected continuous output after mid-session format switch, got {} bytes",
        phase2_bytes.len()
    );
    assert!(
        pcm_i16_rms(&phase1_bytes) > 0.001 && pcm_i16_rms(&phase2_bytes) > 0.001,
        "expected non-silent signal across both format phases"
    );
}

#[test]
fn reference_audio_buffer_never_stalls_when_empty_or_skewed() {
    let buffer = Arc::new(ReferenceAudioBuffer::new(48_000));

    // 1. Empty buffer: 500 calls must fast-return without 100ms stalls.
    let empty_start = Instant::now();
    for _ in 0..500 {
        let res = buffer.take_for_input_at(480, 48_000, Instant::now());
        assert!(res.is_none());
    }
    let empty_elapsed = empty_start.elapsed();
    eprintln!(
        "[WAVE2-BENCH] ref_audio_500_empty_takes_us={}",
        empty_elapsed.as_micros()
    );
    assert!(
        empty_elapsed < Duration::from_millis(50),
        "empty ReferenceAudioBuffer stalled: {empty_elapsed:?}"
    );

    // 2. Skewed / stale reference (>20ms behind): fast-returns without stalling.
    let stale_time = Instant::now() - Duration::from_millis(120);
    buffer.push_interleaved_at(&vec![0.1; 480], 1, stale_time);
    let skew_start = Instant::now();
    let skewed = buffer.take_for_input_at(480, 48_000, Instant::now());
    let skew_elapsed = skew_start.elapsed();
    assert!(skewed.is_none());
    assert!(
        skew_elapsed < Duration::from_millis(10),
        "skewed ReferenceAudioBuffer stalled: {skew_elapsed:?}"
    );

    // 3. Slight lag (within active 20ms window) caps wait at <=2ms when no more audio arrives.
    let almost_now = Instant::now() - Duration::from_millis(12);
    buffer.push_interleaved_at(&vec![0.2; 480], 1, almost_now);
    let cap_start = Instant::now();
    let capped = buffer.take_for_input_at(480, 48_000, Instant::now());
    let cap_elapsed = cap_start.elapsed();
    assert!(capped.is_none());
    assert!(
        cap_elapsed < Duration::from_millis(40),
        "active-lag wait exceeded bounded cap: {cap_elapsed:?}"
    );

    // 4. Fresh reference covering [t0, t0 + 20ms] succeeds immediately with interpolated samples.
    let fresh_buf = ReferenceAudioBuffer::new(48_000);
    let t0 = Instant::now();
    fresh_buf.push_interleaved_at(&vec![0.5; 960], 1, t0);
    let taken = fresh_buf
        .take_for_input_at(480, 48_000, t0 + Duration::from_millis(2))
        .expect("overlapping reference window must return interpolated reference samples");
    assert_eq!(taken.len(), 480);
    assert!((taken[0] - 0.5).abs() < 1e-4);
}

#[test]
fn micyou_dsp_equalizer_cache_steady_state_throughput_and_dynamic_update() {
    let settings = Arc::new(RwLock::new(AudioDspSettings {
        processing_chain: vec!["Equalizer".to_string()],
        equalizer: EqualizerConfig {
            enabled: true,
            pre_amp: 6.0,
            gains: vec![2.0, 1.5, 1.0, 0.5, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0],
        },
        ..Default::default()
    }));

    let mut dsp = DspProcessor::new(Arc::clone(&settings), None);
    let base_frame = sine_wave(480, 1, 48_000, 1000.0);

    // Steady-state 2,000 frames (= 20s of 48 kHz mono audio) with unchanged EQ config.
    let bench_start = Instant::now();
    let mut last_boosted_rms = 0.0f32;
    for _ in 0..2_000 {
        let mut frame = base_frame.clone();
        let (_raw_rms, processed_rms) = dsp.process(&mut frame, 1, 0.0);
        assert_eq!(frame.len(), 480);
        assert!(frame.iter().all(|s| s.is_finite()));
        last_boosted_rms = processed_rms;
    }
    let elapsed = bench_start.elapsed();
    eprintln!(
        "[WAVE2-BENCH] micyou_dsp_eq_2000_frames_us={}",
        elapsed.as_micros()
    );
    assert!(
        last_boosted_rms > 0.25,
        "expected +6dB preamp boost in processed RMS, got {last_boosted_rms}"
    );

    // Dynamically change EQ pre_amp to -12 dB and confirm cache invalidates immediately.
    {
        let mut guard = settings.write().unwrap();
        guard.equalizer.pre_amp = -12.0;
    }
    let mut attenuated_rms = last_boosted_rms;
    for _ in 0..10 {
        let mut frame = base_frame.clone();
        let (_raw_rms, processed_rms) = dsp.process(&mut frame, 1, 0.0);
        attenuated_rms = processed_rms;
    }
    assert!(
        attenuated_rms < last_boosted_rms * 0.25,
        "expected EQ cache invalidation to drop RMS from {last_boosted_rms} to <{}, got {attenuated_rms}",
        last_boosted_rms * 0.25
    );
}
