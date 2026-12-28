use super::*;
use std::f32::consts::TAU;

struct DeterministicRng(u64);

impl DeterministicRng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_f32_signed(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        ((x >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0
    }
}

/// Synthesize repeatable, human-like syllabic formant speech at `sample_rate`.
///
/// Includes pitched vocal harmonics (F0 ~140-185 Hz), shifting formant weights
/// across F1/F2/F3 (500-2600 Hz), and ~4.5 Hz syllabic amplitude modulation
/// with clear inter-syllable valleys.
fn synth_speech(
    sample_rate: u32,
    duration_ms: usize,
    amplitude: f32,
    base_f0: f32,
    phase_offset_s: f32,
) -> Vec<f32> {
    let total = (sample_rate as usize * duration_ms) / 1000;
    let mut out = Vec::with_capacity(total);
    let mut phase = 0.0f32;
    let dt = 1.0 / sample_rate as f32;
    for i in 0..total {
        let t = i as f32 * dt + phase_offset_s;
        // Syllabic modulation at ~4.5 Hz with sharp voiced peaks and clean pauses.
        let syl_wave = (TAU * 4.5 * t).sin();
        let syl_env = if syl_wave > -0.25 {
            ((syl_wave + 0.25) / 1.25).powf(0.85)
        } else {
            0.03
        };
        // Natural pitch intonation contour.
        let f0 = base_f0 + 18.0 * (TAU * 1.1 * t).sin() + 7.0 * (TAU * 2.7 * t).cos();
        phase += TAU * f0 * dt;

        // Time-varying formant center frequencies (vowel transitions).
        let f1 = 550.0 + 180.0 * (TAU * 1.6 * t).sin();
        let f2 = 1550.0 + 420.0 * (TAU * 2.1 * t + 0.7).cos();
        let f3 = 2550.0 + 220.0 * (TAU * 1.3 * t + 1.4).sin();

        let mut sample = 0.0f32;
        let mut weight_sum = 0.0f32;
        for h in 1..=18 {
            let freq = f0 * h as f32;
            if freq > 3600.0 {
                break;
            }
            let g1 = (-((freq - f1) / 180.0).powi(2)).exp();
            let g2 = 0.85 * (-((freq - f2) / 260.0).powi(2)).exp();
            let g3 = 0.45 * (-((freq - f3) / 320.0).powi(2)).exp();
            let w = (g1 + g2 + g3 + 0.08 / h as f32) / (1.0 + 0.06 * h as f32);
            sample += w * (phase * h as f32).sin();
            weight_sum += w;
        }
        let normalized = if weight_sum > 0.0 {
            sample / weight_sum * 2.4
        } else {
            0.0
        };
        out.push((normalized * syl_env * amplitude).clamp(-0.98, 0.98));
    }
    out
}

fn synth_noise(sample_rate: u32, duration_ms: usize, rms_amp: f32, seed: u64) -> Vec<f32> {
    let total = (sample_rate as usize * duration_ms) / 1000;
    let mut rng = DeterministicRng::new(seed);
    let mut out = Vec::with_capacity(total);
    // Uniform [-1, 1] has RMS = 1/sqrt(3) ≈ 0.57735.
    let scale = rms_amp * 1.732_05;
    for _ in 0..total {
        out.push((rng.next_f32_signed() * scale).clamp(-0.98, 0.98));
    }
    out
}

fn synth_stationary_hum(sample_rate: u32, duration_ms: usize, freq_hz: f32, amp: f32) -> Vec<f32> {
    let total = (sample_rate as usize * duration_ms) / 1000;
    (0..total)
        .map(|i| (TAU * freq_hz * i as f32 / sample_rate as f32).sin() * amp)
        .collect()
}

/// Overlay a sharp transient clap / door slam burst (25 ms decaying noise impulse).
fn add_transient_burst(buf: &mut [f32], sample_rate: u32, at_ms: usize, peak_amp: f32, seed: u64) {
    let start = (sample_rate as usize * at_ms) / 1000;
    let len = (sample_rate as usize * 28) / 1000;
    let mut rng = DeterministicRng::new(seed);
    for k in 0..len {
        let Some(slot) = buf.get_mut(start + k) else {
            break;
        };
        let env = (-(k as f32) / (sample_rate as f32 * 0.006)).exp();
        let impulse = rng.next_f32_signed() * peak_amp * env;
        *slot = (*slot + impulse).clamp(-0.98, 0.98);
    }
}

/// Simulate distant room echo / reverberation / cross-room bleed:
/// acoustic delay + low-pass muffling + dense decaying reflection taps + gain scaling.
fn synth_echo_bleed(dry: &[f32], sample_rate: u32, delay_ms: usize, gain: f32) -> Vec<f32> {
    let delay = (sample_rate as usize * delay_ms) / 1000;
    let mut out = vec![0.0f32; dry.len()];
    // Multi-tap room reverberation taps (ms offset, amplitude weight).
    let taps: [(usize, f32); 10] = [
        (0, 0.55),
        (12, 0.45),
        (27, 0.38),
        (45, 0.33),
        (68, 0.28),
        (95, 0.23),
        (128, 0.19),
        (165, 0.15),
        (210, 0.11),
        (260, 0.08),
    ];
    for (tap_ms, weight) in taps {
        let offset = delay + (sample_rate as usize * tap_ms) / 1000;
        for i in offset..dry.len() {
            out[i] += dry[i - offset] * weight;
        }
    }
    // Single-pole low-pass filter (~750 Hz) to model wall/air absorption of high formants.
    let rc = 1.0 / (TAU * 750.0);
    let dt = 1.0 / sample_rate as f32;
    let alpha = dt / (rc + dt);
    let mut lp = 0.0f32;
    for s in &mut out {
        lp += alpha * (*s - lp);
        *s = (lp * gain).clamp(-0.98, 0.98);
    }
    out
}

fn mix_into(dst: &mut [f32], src: &[f32]) {
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        *d = (*d + s).clamp(-0.98, 0.98);
    }
}

fn rms_slice(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

/// Drive a mixer with synchronized 10 ms chunks from N mono 16 kHz streams.
fn drive_mono_16k(
    mixer: &mut SmartMicMixer,
    tracks: &[Vec<f32>],
) -> (Vec<f32>, Vec<SmartMicStatus>) {
    let total = tracks.iter().map(Vec::len).min().unwrap_or(0);
    let mut out = Vec::with_capacity(total);
    let mut statuses = vec![mixer.initial_status()];
    let mut pos = 0;
    while pos + FRAME_SAMPLES <= total {
        for (ch, track) in tracks.iter().enumerate() {
            let step = mixer.push_frame(ch, &track[pos..pos + FRAME_SAMPLES], 1, 16_000);
            out.extend_from_slice(&step.samples);
            if let Some(status) = step.status_update {
                statuses.push(status);
            }
        }
        pos += FRAME_SAMPLES;
    }
    let tail = mixer.finish();
    out.extend_from_slice(&tail.samples);
    if let Some(status) = tail.status_update {
        statuses.push(status);
    }
    (out, statuses)
}

#[test]
fn select_participating_devices_orders_preferred_then_default_and_excludes() {
    let devices = vec![
        MicrophoneDevice {
            id: "1".into(),
            name: "Kitchen USB".into(),
            is_default: false,
        },
        MicrophoneDevice {
            id: "2".into(),
            name: "Living Room".into(),
            is_default: true,
        },
        MicrophoneDevice {
            id: "3".into(),
            name: "Bedroom USB".into(),
            is_default: false,
        },
        MicrophoneDevice {
            id: "4".into(),
            name: "BlackHole 2ch".into(),
            is_default: false,
        },
        MicrophoneDevice {
            id: "5".into(),
            name: "Bedroom USB".into(),
            is_default: false,
        },
    ];
    let selected = select_participating_devices(
        &devices,
        Some("Bedroom USB"),
        &["BlackHole 2ch".to_string()],
    );
    let names: Vec<&str> = selected.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, vec!["Bedroom USB", "Living Room", "Kitchen USB"]);
}

#[test]
fn speaker_moves_between_rooms_without_clipped_start_gaps_duplicates_or_flapping() {
    // 0..1500 ms: speaker in Living Room (ch 0)
    // 1500..1900 ms: walking pause (silence)
    // 1900..3400 ms: speaker in Bedroom (ch 1)
    let total_ms = 3_400;
    let mut living = synth_noise(16_000, total_ms, 0.0015, 11);
    let mut bedroom = synth_noise(16_000, total_ms, 0.0015, 22);

    let speech_a = synth_speech(16_000, 1_500, 0.14, 150.0, 0.0);
    let speech_b = synth_speech(16_000, 1_500, 0.14, 175.0, 0.2);

    mix_into(&mut living[..speech_a.len()], &speech_a);
    let b_start = 1_900 * 16;
    mix_into(&mut bedroom[b_start..b_start + speech_b.len()], &speech_b);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, statuses) = drive_mono_16k(&mut mixer, &[living, bedroom]);

    // Exact sample continuity: zero gaps, zero duplicates.
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Bedroom"));
    // Exactly one clean room switch (no flapping during pause or speech!).
    assert_eq!(
        mixer.switch_count(),
        1,
        "expected exactly 1 clean switch, got statuses: {statuses:?}"
    );
    assert!(statuses
        .iter()
        .any(|s| s.active_device.as_deref() == Some("Living Room")));
    assert!(statuses
        .iter()
        .any(|s| s.active_device.as_deref() == Some("Bedroom")));

    // Verify opening of Bedroom utterance (1900..2020 ms) is NOT clipped!
    let b_onset_rms = rms_slice(&output[b_start..b_start + 120 * 16]);
    assert!(
        b_onset_rms > 0.03,
        "Bedroom utterance onset appeared clipped: rms={b_onset_rms}"
    );

    // Verify smooth crossfade: no extreme sample-to-sample jump across switch region.
    let max_jump = output
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        max_jump < 0.75,
        "unexpected audio pop/click: max_jump={max_jump}"
    );
}

#[test]
fn immediate_speech_on_non_default_mic_has_no_clipped_beginning() {
    // Preferred mic (Living Room) is silent; speaker starts immediately at t=0 in Bedroom!
    let total_ms = 1_200;
    let living = synth_noise(16_000, total_ms, 0.001, 31);
    let mut bedroom = synth_noise(16_000, total_ms, 0.001, 32);
    let speech_b = synth_speech(16_000, total_ms, 0.14, 165.0, 0.0);
    mix_into(&mut bedroom, &speech_b);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[living, bedroom]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Bedroom"));
    // Because of lookahead, the very first 100 ms already carries Bedroom speech!
    let first_100ms_rms = rms_slice(&output[..100 * 16]);
    assert!(
        first_100ms_rms > 0.03,
        "opening 100 ms was clipped when speaking immediately on non-default mic: rms={first_100ms_rms}"
    );
}

#[test]
fn loud_constant_noise_does_not_beat_quieter_clear_speech() {
    let total_ms = 2_000;
    let mut living = synth_noise(16_000, total_ms, 0.001, 41);
    let speech = synth_speech(16_000, total_ms, 0.055, 155.0, 0.0);
    mix_into(&mut living, &speech);

    // Bedroom has loud constant AC / fan broadband noise (>5x louder RMS than Living Room!).
    let bedroom = synth_noise(16_000, total_ms, 0.30, 42);
    assert!(rms_slice(&bedroom) > rms_slice(&living) * 4.0);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Bedroom (Noisy)".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Living Room (Clear)".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[bedroom, living]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Living Room (Clear)"));
}

#[test]
fn stationary_hum_does_not_beat_clear_speech() {
    let total_ms = 2_000;
    let mut clear_room = synth_noise(16_000, total_ms, 0.001, 51);
    let speech = synth_speech(16_000, total_ms, 0.07, 160.0, 0.0);
    mix_into(&mut clear_room, &speech);

    // Loud 360 Hz continuous tone / machinery hum.
    let hum_room = synth_stationary_hum(16_000, total_ms, 360.0, 0.30);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Hum Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Clear Room".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[hum_room, clear_room]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Clear Room"));
}

#[test]
fn transient_claps_do_not_hijack_active_speech() {
    let total_ms = 2_400;
    let mut living = synth_noise(16_000, total_ms, 0.0015, 61);
    let speech = synth_speech(16_000, total_ms, 0.11, 150.0, 0.0);
    mix_into(&mut living, &speech);

    let mut bedroom = synth_noise(16_000, total_ms, 0.0015, 62);
    // Three loud sharp claps / door slams on the idle bedroom mic.
    add_transient_burst(&mut bedroom, 16_000, 600, 0.90, 601);
    add_transient_burst(&mut bedroom, 16_000, 1_200, 0.95, 602);
    add_transient_burst(&mut bedroom, 16_000, 1_800, 0.90, 603);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[living, bedroom]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Living Room"));
    assert_eq!(mixer.switch_count(), 0);
}

#[test]
fn close_direct_mic_beats_higher_gain_delayed_echo_mic() {
    let total_ms = 2_400;
    let dry = synth_speech(16_000, total_ms, 0.08, 155.0, 0.0);

    // Close mic: modest hardware gain + quiet room noise floor.
    let mut close_mic = synth_noise(16_000, total_ms, 0.001, 71);
    mix_into(&mut close_mic, &dry);

    // Far room mic: 18 ms delayed reverberant muffled bleed, cranked gain (+8 dB louder RMS!).
    let mut far_echo = synth_echo_bleed(&dry, 16_000, 18, 2.4);
    let far_floor = synth_noise(16_000, total_ms, 0.006, 72);
    mix_into(&mut far_echo, &far_floor);
    assert!(rms_slice(&far_echo) > rms_slice(&close_mic) * 1.4);

    // Start with the far echoic mic as preferred to prove algorithm actively switches to close mic.
    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Far Echo Mic".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Close Direct Mic".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[far_echo, close_mic]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Close Direct Mic"));
}

#[test]
fn close_direct_mic_beats_equal_floor_pure_delayed_echo_with_higher_gain() {
    let total_ms = 2_400;
    let dry = synth_speech(16_000, total_ms, 0.08, 155.0, 0.0);

    let mut close_mic = synth_noise(16_000, total_ms, 0.001, 75);
    mix_into(&mut close_mic, &dry);

    // Same quiet noise floor as close mic, but 16 ms delayed reverberant echo with 1.8x louder RMS.
    let mut far_echo = synth_echo_bleed(&dry, 16_000, 16, 2.2);
    let far_floor = synth_noise(16_000, total_ms, 0.001, 76);
    mix_into(&mut far_echo, &far_floor);
    assert!(rms_slice(&far_echo) > rms_slice(&close_mic) * 1.25);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Far Echo Mic".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Close Direct Mic".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[far_echo, close_mic]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Close Direct Mic"));
}

#[test]
fn low_gain_clean_mic_beats_high_gain_noisy_mic() {
    let total_ms = 2_000;
    // Mic A: low preamp gain (-14 dB) but super clean SNR (+30 dB).
    let mut low_gain_clean = synth_noise(16_000, total_ms, 0.0006, 81);
    let quiet_speech = synth_speech(16_000, total_ms, 0.032, 160.0, 0.0);
    mix_into(&mut low_gain_clean, &quiet_speech);

    // Mic B: high preamp gain, 5x louder raw RMS, but noisy floor (~5 dB SNR).
    let mut high_gain_noisy = synth_noise(16_000, total_ms, 0.09, 82);
    let loud_speech = synth_speech(16_000, total_ms, 0.15, 160.0, 0.0);
    mix_into(&mut high_gain_noisy, &loud_speech);
    assert!(rms_slice(&high_gain_noisy) > rms_slice(&low_gain_clean) * 4.0);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "High-Gain Noisy".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Low-Gain Clean".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[high_gain_noisy, low_gain_clean]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Low-Gain Clean"));
}

#[test]
fn silence_does_not_flap_across_multiple_microphones() {
    let total_ms = 3_000;
    let mic_a = synth_noise(16_000, total_ms, 0.0012, 91);
    let mic_b = synth_noise(16_000, total_ms, 0.0015, 92);
    let mic_c = synth_noise(16_000, total_ms, 0.0010, 93);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
            SmartMicChannelSpec {
                name: "Study".into(),
                is_preferred: false,
            },
        ],
        3,
    );

    let (output, statuses) = drive_mono_16k(&mut mixer, &[mic_a, mic_b, mic_c]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.switch_count(), 0);
    assert_eq!(statuses.len(), 1);
    assert_eq!(mixer.active_device_name(), Some("Living Room"));
}

#[test]
fn hysteresis_prevents_flapping_on_similar_competing_signals() {
    let total_ms = 3_000;
    let base = synth_speech(16_000, total_ms, 0.12, 155.0, 0.0);
    let mut mic_a = synth_noise(16_000, total_ms, 0.002, 101);
    let mut mic_b = synth_noise(16_000, total_ms, 0.002, 102);

    // Slightly oscillate gain ±6% every 80 ms out of phase to provoke flapping.
    for i in 0..base.len() {
        let t = i as f32 / 16_000.0;
        let wobble = 0.06 * (TAU * 6.0 * t).sin();
        mic_a[i] = (mic_a[i] + base[i] * (1.0 + wobble)).clamp(-0.98, 0.98);
        mic_b[i] = (mic_b[i] + base[i] * (1.0 - wobble)).clamp(-0.98, 0.98);
    }

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Mic A".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Mic B".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[mic_a, mic_b]);
    assert_eq!(output.len(), total_ms * 16);
    assert!(
        mixer.switch_count() <= 1,
        "hysteresis should prevent flapping; switches={}",
        mixer.switch_count()
    );
}

#[test]
fn handles_mixed_sample_rates_and_channel_counts() {
    // Mic 0: 48 kHz stereo (speaks 0..1200 ms)
    // Mic 1: 44.1 kHz mono (speaks 1400..2600 ms)
    // Mic 2: 16 kHz mono (quiet)
    let total_ms = 2_600;
    let mut mono_48k = synth_noise(48_000, total_ms, 0.001, 111);
    let speech_48k = synth_speech(48_000, 1_200, 0.14, 150.0, 0.0);
    mix_into(&mut mono_48k[..speech_48k.len()], &speech_48k);
    // Interleave stereo for Mic 0.
    let mut stereo_48k = Vec::with_capacity(mono_48k.len() * 2);
    for s in mono_48k {
        stereo_48k.push(s);
        stereo_48k.push(s);
    }

    let mut mono_44k = synth_noise(44_100, total_ms, 0.001, 112);
    let speech_44k = synth_speech(44_100, 1_200, 0.14, 175.0, 0.1);
    let start_44k = (44_100 * 1_400) / 1000;
    let copy_len = speech_44k.len().min(mono_44k.len() - start_44k);
    mix_into(
        &mut mono_44k[start_44k..start_44k + copy_len],
        &speech_44k[..copy_len],
    );

    let mono_16k = synth_noise(16_000, total_ms, 0.001, 113);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "USB 48k Stereo".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Headset 44.1k".into(),
                is_preferred: false,
            },
            SmartMicChannelSpec {
                name: "Built-in 16k".into(),
                is_preferred: false,
            },
        ],
        3,
    );

    let mut out = Vec::new();
    let ticks = total_ms / 10;
    let mut pos_48 = 0usize;
    let mut pos_44 = 0usize;
    let mut pos_16 = 0usize;
    for t in 0..ticks {
        let next_48 = ((t + 1) * 480) * 2;
        let next_44 = ((t + 1) * 44_100) / 100;
        let next_16 = (t + 1) * 160;
        out.extend_from_slice(
            &mixer
                .push_frame(
                    0,
                    &stereo_48k[pos_48..next_48.min(stereo_48k.len())],
                    2,
                    48_000,
                )
                .samples,
        );
        out.extend_from_slice(
            &mixer
                .push_frame(1, &mono_44k[pos_44..next_44.min(mono_44k.len())], 1, 44_100)
                .samples,
        );
        out.extend_from_slice(
            &mixer
                .push_frame(2, &mono_16k[pos_16..next_16.min(mono_16k.len())], 1, 16_000)
                .samples,
        );
        pos_48 = next_48;
        pos_44 = next_44;
        pos_16 = next_16;
    }
    out.extend_from_slice(&mixer.finish().samples);

    assert_eq!(mixer.active_device_name(), Some("Headset 44.1k"));
    // Expected ~2.6s * 16000 = 41600 samples (±2 frames for resampler alignment).
    let expected = total_ms * 16;
    assert!(
        out.len().abs_diff(expected) <= FRAME_SAMPLES * 2,
        "output length {} drifted from expected {}",
        out.len(),
        expected
    );
}

#[test]
fn mid_recording_disconnect_fails_over_and_reports_fallback() {
    let total_ms = 1_600;
    let mut living = synth_noise(16_000, total_ms, 0.001, 121);
    let speech_a = synth_speech(16_000, total_ms, 0.14, 150.0, 0.0);
    mix_into(&mut living, &speech_a);

    let mut bedroom = synth_noise(16_000, total_ms, 0.001, 122);
    let speech_b = synth_speech(16_000, total_ms, 0.09, 170.0, 0.3);
    mix_into(&mut bedroom, &speech_b);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let mut out = Vec::new();
    let mut statuses = vec![mixer.initial_status()];
    for tick in 0..(total_ms / 10) {
        let start = tick * FRAME_SAMPLES;
        let end = start + FRAME_SAMPLES;
        if tick == 60 {
            let failed = mixer.mark_channel_failed(0);
            out.extend_from_slice(&failed.samples);
            if let Some(s) = failed.status_update {
                statuses.push(s);
            }
        }
        if tick < 60 {
            let step = mixer.push_frame(0, &living[start..end], 1, 16_000);
            out.extend_from_slice(&step.samples);
            if let Some(s) = step.status_update {
                statuses.push(s);
            }
        }
        let step = mixer.push_frame(1, &bedroom[start..end], 1, 16_000);
        out.extend_from_slice(&step.samples);
        if let Some(s) = step.status_update {
            statuses.push(s);
        }
    }
    let tail = mixer.finish();
    out.extend_from_slice(&tail.samples);
    if let Some(s) = tail.status_update {
        statuses.push(s);
    }

    assert_eq!(mixer.active_device_name(), Some("Bedroom"));
    assert_eq!(mixer.healthy_count(), 1);
    let last = statuses.last().unwrap();
    assert_eq!(last.mode, SmartMicMode::SingleDeviceFallback);
    assert_eq!(
        last.fallback_reason,
        Some(SmartMicFallbackReason::DeviceDisconnected)
    );
    assert_eq!(last.active_device.as_deref(), Some("Bedroom"));
    assert!(out.len() >= (total_ms - 120) * 16);
}

#[test]
fn stalled_microphone_does_not_block_and_degrades_after_timeout() {
    let total_ms = 1_400;
    let living = synth_speech(16_000, total_ms, 0.14, 150.0, 0.0);
    let bedroom = synth_speech(16_000, total_ms, 0.12, 165.0, 0.2);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let mut out = Vec::new();
    let mut saw_disconnect = false;
    for tick in 0..(total_ms / 10) {
        let start = tick * FRAME_SAMPLES;
        let end = start + FRAME_SAMPLES;
        // Living Room stalls silently after 200 ms without an explicit error callback.
        if tick < 20 {
            let step = mixer.push_frame(0, &living[start..end], 1, 16_000);
            out.extend_from_slice(&step.samples);
            if let Some(status) = step.status_update {
                if status.fallback_reason == Some(SmartMicFallbackReason::DeviceDisconnected) {
                    saw_disconnect = true;
                }
            }
        }
        let step = mixer.push_frame(1, &bedroom[start..end], 1, 16_000);
        out.extend_from_slice(&step.samples);
        if let Some(status) = step.status_update {
            if status.fallback_reason == Some(SmartMicFallbackReason::DeviceDisconnected) {
                saw_disconnect = true;
            }
        }
    }
    out.extend_from_slice(&mixer.finish().samples);

    assert!(
        saw_disconnect,
        "expected stalled channel to trigger DeviceDisconnected"
    );
    assert_eq!(mixer.healthy_count(), 1);
    assert_eq!(mixer.active_device_name(), Some("Bedroom"));
    assert!(out.len() > 16_000);
}

#[test]
fn single_device_and_partial_open_report_clear_fallback_states() {
    let mut single = SmartMicMixer::new(
        vec![SmartMicChannelSpec {
            name: "Only Mic".into(),
            is_preferred: true,
        }],
        1,
    );
    let status = single.initial_status();
    assert_eq!(status.mode, SmartMicMode::SingleDeviceFallback);
    assert_eq!(
        status.fallback_reason,
        Some(SmartMicFallbackReason::SingleDevice)
    );
    assert_eq!(status.active_device.as_deref(), Some("Only Mic"));

    // Emits immediately without lookahead lag when only 1 device is present.
    let frame = vec![0.1f32; FRAME_SAMPLES];
    let step = single.push_frame(0, &frame, 1, 16_000);
    assert_eq!(step.samples.len(), FRAME_SAMPLES);

    let partial = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Mic A".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Mic B".into(),
                is_preferred: false,
            },
        ],
        3,
    );
    let partial_status = partial.initial_status();
    assert_eq!(partial_status.mode, SmartMicMode::DegradedFallback);
    assert_eq!(
        partial_status.fallback_reason,
        Some(SmartMicFallbackReason::PartialOpenFailed)
    );
    assert_eq!(partial_status.healthy_count, 2);
    assert_eq!(partial_status.total_count, 3);
}

#[test]
fn unselected_track_never_leaks_and_cancel_discards_buffered_audio() {
    let total_ms = 1_200;
    let mut winner = synth_noise(16_000, total_ms, 0.001, 131);
    let speech = synth_speech(16_000, total_ms, 0.14, 155.0, 0.0);
    mix_into(&mut winner, &speech);

    // Unselected channel carries a distinctive 6200 Hz out-of-band marker tone.
    // If unselected samples were ever mixed/leaked into output, 6200 Hz energy would spike.
    let loser = synth_stationary_hum(16_000, total_ms, 6_200.0, 0.40);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Winner".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Unselected".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[winner, loser]);
    assert_eq!(mixer.active_device_name(), Some("Winner"));

    // Measure 6200 Hz Goertzel/DFT amplitude in output — must be near zero!
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for (i, &s) in output.iter().enumerate() {
        let angle = std::f64::consts::TAU * 6_200.0 * i as f64 / 16_000.0;
        re += s as f64 * angle.cos();
        im += s as f64 * angle.sin();
    }
    let marker_mag = (2.0 * (re * re + im * im).sqrt() / output.len() as f64) as f32;
    assert!(
        marker_mag < 0.005,
        "unselected channel 6200 Hz marker leaked into output: mag={marker_mag}"
    );

    // Verify cancel() discards lookahead buffers without emitting anything.
    let mut cancel_mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Mic 1".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Mic 2".into(),
                is_preferred: false,
            },
        ],
        2,
    );
    let short = vec![0.1f32; FRAME_SAMPLES * 5];
    let _ = cancel_mixer.push_frame(0, &short, 1, 16_000);
    let _ = cancel_mixer.push_frame(1, &short, 1, 16_000);
    cancel_mixer.cancel();
    let after_cancel = cancel_mixer.finish();
    assert!(
        after_cancel.samples.is_empty(),
        "cancel() must discard all buffered audio"
    );
}

#[test]
fn continuous_speech_walk_without_pause_and_three_room_handoff() {
    // Speaker walks continuously across 3 rooms without pausing:
    // 0..1200 ms: Living Room
    // 1200..2400 ms: Kitchen (crossfade walk)
    // 2400..3600 ms: Bedroom
    let total_ms = 3_600;
    let base_speech = synth_speech(16_000, total_ms, 0.14, 155.0, 0.0);
    let mut living = synth_noise(16_000, total_ms, 0.0012, 141);
    let mut kitchen = synth_noise(16_000, total_ms, 0.0012, 142);
    let mut bedroom = synth_noise(16_000, total_ms, 0.0012, 143);

    for i in 0..base_speech.len() {
        let ms = i / 16;
        let (w_l, w_k, w_b) = if ms < 1_050 {
            (1.0, 0.05, 0.01)
        } else if ms < 1_350 {
            let t = (ms - 1_050) as f32 / 300.0;
            (1.0 - 0.92 * t, 0.05 + 0.95 * t, 0.02)
        } else if ms < 2_250 {
            (0.05, 1.0, 0.05)
        } else if ms < 2_550 {
            let t = (ms - 2_250) as f32 / 300.0;
            (0.02, 1.0 - 0.92 * t, 0.05 + 0.95 * t)
        } else {
            (0.01, 0.05, 1.0)
        };
        living[i] = (living[i] + base_speech[i] * w_l).clamp(-0.98, 0.98);
        kitchen[i] = (kitchen[i] + base_speech[i] * w_k).clamp(-0.98, 0.98);
        bedroom[i] = (bedroom[i] + base_speech[i] * w_b).clamp(-0.98, 0.98);
    }

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Kitchen".into(),
                is_preferred: false,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        3,
    );

    let (output, statuses) = drive_mono_16k(&mut mixer, &[living, kitchen, bedroom]);
    assert_eq!(output.len(), total_ms * 16);
    assert_eq!(mixer.active_device_name(), Some("Bedroom"));
    assert!(
        statuses
            .iter()
            .any(|s| s.active_device.as_deref() == Some("Kitchen")),
        "expected intermediate Kitchen handoff in statuses: {statuses:?}"
    );
    assert!(
        mixer.switch_count() <= 3,
        "continuous 3-room walk should not flap; switches={}",
        mixer.switch_count()
    );
}

#[test]
fn short_recording_under_lookahead_flushes_cleanly_on_finish() {
    let total_ms = 60; // < 100 ms lookahead
    let living = synth_speech(16_000, total_ms, 0.14, 155.0, 0.0);
    let bedroom = synth_noise(16_000, total_ms, 0.001, 151);

    let mut mixer = SmartMicMixer::new(
        vec![
            SmartMicChannelSpec {
                name: "Living Room".into(),
                is_preferred: true,
            },
            SmartMicChannelSpec {
                name: "Bedroom".into(),
                is_preferred: false,
            },
        ],
        2,
    );

    let (output, _) = drive_mono_16k(&mut mixer, &[living, bedroom]);
    assert_eq!(output.len(), total_ms * 16);
    assert!(rms_slice(&output) > 0.02);
}

fn mixer_with_inputs(count: usize) -> SmartMicMixer {
    SmartMicMixer::new(
        (0..count)
            .map(|index| SmartMicChannelSpec {
                name: index.to_string(),
                is_preferred: index == 0,
            })
            .collect(),
        count,
    )
}

#[test]
fn single_input_preserves_large_callback_and_partial_tail_exactly() {
    let mut mixer = mixer_with_inputs(1);
    let input: Vec<_> = (0..(FRAME_SAMPLES * 36 + 37))
        .map(|i| i as f32 / 8192.)
        .collect();
    let mut output = mixer.push_frame(0, &input, 1, 16000).samples;
    output.extend(mixer.finish().samples);
    assert_eq!(output.len(), input.len());
    assert_eq!(output, input);
    assert_eq!(mixer.emitted_samples(), input.len() as u64);
    assert!(mixer.finish().samples.is_empty());
}

#[test]
fn late_peer_cannot_replay_time_already_emitted() {
    let mut mixer = mixer_with_inputs(2);
    let input = vec![0.02; FRAME_SAMPLES * 22 + 59];
    let mut output = mixer.push_frame(0, &input, 1, 16000).samples;
    output.extend(mixer.push_frame(1, &input, 1, 16000).samples);
    output.extend(mixer.finish().samples);
    assert_eq!(output.len(), input.len());
}

#[test]
fn first_decision_never_fades_in_from_a_losing_input() {
    let mut mixer = mixer_with_inputs(2);
    let loser = synth_stationary_hum(16000, 200, 6200., 0.6);
    let winner = synth_speech(16000, 200, 0.14, 165., 0.);
    let (out, _) = drive_mono_16k(&mut mixer, &[loser, winner.clone()]);
    assert_eq!(mixer.active_channel_index(), Some(1));
    let first = &out[..FRAME_SAMPLES];
    assert!(first.iter().zip(winner).all(|(a, b)| (a - b).abs() < 0.01));
}

#[test]
fn sequential_open_aligns_first_callback_and_preserves_aec_time() {
    let mut mixer = mixer_with_inputs(2);
    let at = Instant::now();
    let mut out = vec![];
    for tick in 0..50 {
        let now = at + Duration::from_millis(tick * 10);
        out.extend(
            mixer
                .push_frame_at(0, &[0.01; FRAME_SAMPLES], 1, 16000, now)
                .samples,
        );
        if tick >= 20 {
            out.extend(
                mixer
                    .push_frame_at(1, &[0.02; FRAME_SAMPLES], 1, 16000, now)
                    .samples,
            );
        }
        assert_eq!(
            mixer.output_time(),
            Some(at + Duration::from_millis(out.len() as u64 / 16))
        );
    }
    out.extend(mixer.finish().samples);
    assert_eq!(out.len(), 50 * FRAME_SAMPLES);
    assert_eq!(mixer.healthy_count(), 2);
    assert_eq!(mixer.output_time(), Some(at + Duration::from_millis(500)));
}

#[test]
fn startup_backlog_does_not_time_out_a_late_input_that_can_win() {
    // The worker starts after the last open, with one second of audio from
    // the first device already queued. No wall-clock sleeps are needed.
    let opened = Instant::now();
    let mut mixer = mixer_with_inputs(2);
    let mut output = mixer
        .push_frame_at(0, &[0.; 16_000], 1, 16_000, opened - Duration::from_secs(1))
        .samples;
    assert_eq!(mixer.healthy_count(), 2);

    let speech = synth_speech(16_000, 800, 0.16, 155., 0.);
    for (tick, frame) in speech.as_chunks::<FRAME_SAMPLES>().0.iter().enumerate() {
        let now = opened + Duration::from_millis(tick as u64 * 10);
        output.extend(
            mixer
                .push_frame_at(0, &[0.; FRAME_SAMPLES], 1, 16_000, now)
                .samples,
        );
        output.extend(mixer.push_frame_at(1, frame, 1, 16_000, now).samples);
    }
    output.extend(mixer.finish().samples);
    assert_eq!(mixer.active_channel_index(), Some(1));
    assert_eq!(output.len(), 16_000 + speech.len());
    assert!(rms_slice(&output[16_000..]) > 0.02);
}

#[test]
fn input_with_no_callback_still_times_out_after_open() {
    let mut mixer = mixer_with_inputs(2);
    let start = Instant::now();
    mixer.push_frame_at(0, &[0.; 16_000], 1, 16_000, start);
    assert_eq!(mixer.healthy_count(), 1);
    assert_eq!(
        mixer.current_status().fallback_reason,
        Some(SmartMicFallbackReason::DeviceDisconnected)
    );
}

#[test]
fn earlier_buffer_arriving_second_rebases_audio_and_reference_clock() {
    let at = Instant::now();
    let mut mixer = mixer_with_inputs(2);
    // B delivers a short buffer first, but A started 50 ms earlier.
    assert!(mixer
        .push_frame_at(1, &[0.02; 800], 1, 16_000, at + Duration::from_millis(50))
        .samples
        .is_empty());
    let mut audio = mixer.push_frame_at(0, &[0.01; 1600], 1, 16_000, at).samples;
    assert_eq!(mixer.output_time(), Some(at));
    audio.extend(
        mixer
            .push_frame_at(1, &[0.02; 800], 1, 16_000, at + Duration::from_millis(100))
            .samples,
    );
    audio.extend(mixer.finish().samples);
    assert_eq!(audio.len(), 2400);
    assert!(audio[..800].iter().all(|s| *s == 0.01));
    assert_eq!(mixer.output_time(), Some(at + Duration::from_millis(150)));
}

#[test]
fn earlier_buffer_after_emission_trims_already_consumed_stereo_samples() {
    let at = Instant::now();
    let mut mixer = mixer_with_inputs(2);
    let mut audio = mixer.push_frame_at(0, &[0.01; 3200], 1, 16_000, at).samples;
    assert!(!audio.is_empty());
    let mut stereo = vec![0.02; 4000 * 2];
    stereo[..800 * 2].fill(0.7);
    audio.extend(
        mixer
            .push_frame_at(1, &stereo, 2, 16_000, at - Duration::from_millis(50))
            .samples,
    );
    audio.extend(mixer.finish().samples);
    assert_eq!(audio.len(), 3200);
    assert!(audio.iter().all(|s| s.abs() < 0.1));
    assert_eq!(mixer.output_time(), Some(at + Duration::from_millis(200)));
}
