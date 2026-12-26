//! Local, real-time multi-room Smart Microphone selector.
//!
//! Concurrently evaluates multiple participating microphone inputs in memory
//! during user-initiated recording and emits only the winning 16 kHz mono
//! speech stream into the existing recognition/archiving pipeline.
//!
//! Unselected channel audio is kept strictly inside a short bounded in-memory
//! lookahead window (100 ms) and discarded immediately on every 10 ms tick; it
//! is never emitted, saved, or uploaded.

use std::collections::VecDeque;
use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

use crate::audio::DICTATION_SAMPLE_RATE;
use crate::audio_dsp::SpeechResampler;
use crate::domains::MicrophoneDevice;

pub const SMART_MIC_SAMPLE_RATE: u32 = DICTATION_SAMPLE_RATE;
/// 10 ms frame at 16 kHz.
pub const FRAME_SAMPLES: usize = 160;
/// 20 ms overlapping analysis window (previous 10 ms + current 10 ms).
const ANALYSIS_WINDOW: usize = 320;
/// Zero-padded FFT size (16 kHz / 512 = 31.25 Hz per bin).
const FFT_SIZE: usize = 512;
/// 100 ms lookahead window so speech onsets are never clipped and switching
/// never produces gaps or duplicates.
pub const LOOKAHEAD_FRAMES: usize = 10;
/// Max extra frames a fast/healthy channel can accumulate before advancing
/// past a lagging/stalled peer (40 ms max wait).
const MAX_LEAD_FRAMES: usize = 4;
/// Hard per-channel buffer ceiling (250 ms) to bound clock drift and memory.
const MAX_BUFFERED_FRAMES: usize = 25;
/// Consecutive missed 10 ms ticks before a silent/stalled peer is marked
/// disconnected (600 ms).
const STALL_TIMEOUT_FRAMES: usize = 60;
/// Number of 2 ms sub-blocks per 10 ms frame for cross-channel lag analysis.
const SUB_ENV_PER_FRAME: usize = 5;
const SUB_ENV_SAMPLES: usize = FRAME_SAMPLES / SUB_ENV_PER_FRAME; // 32 samples = 2 ms
/// 250 ms of 2 ms envelope history for echo/bleed lag cross-correlation.
const SUB_ENV_HISTORY_LEN: usize = 125;
/// 400 ms of 10 ms speech-band envelope history for modulation depth / reverb.
const MOD_HISTORY_LEN: usize = 40;
/// Minimum dwell time (400 ms) before switching away from an actively speaking
/// microphone, preventing flapping.
const MIN_DWELL_FRAMES: usize = 40;
/// Shorter dwell (140 ms) when the currently active microphone has gone silent
/// and another room begins speaking clearly.
const IDLE_SWITCH_DWELL_FRAMES: usize = 14;
/// Consecutive ticks a challenger must beat an actively speaking mic.
const ACTIVE_CONFIRM_FRAMES: usize = 6;
/// Consecutive ticks a challenger must lead when the active mic is silent.
const IDLE_CONFIRM_FRAMES: usize = 3;
/// Minimum additive score margin to switch away from an actively speaking mic.
const SWITCH_SCORE_MARGIN: f32 = 0.14;
/// Minimum relative score ratio to switch away from an actively speaking mic.
const SWITCH_SCORE_RATIO: f32 = 1.18;
/// Hangover frames (200 ms) keeping speech state warm across inter-word gaps.
const SPEECH_HANGOVER_FRAMES: usize = 20;
/// Target speech RMS for gentle cross-mic loudness matching (~ -18 dBFS).
const TARGET_SPEECH_RMS: f32 = 0.125;
const MIN_LEVEL_GAIN: f32 = 0.45;
const MAX_LEVEL_GAIN: f32 = 2.4;

/// Session-frozen configuration for the experimental Smart Microphone feature.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SmartMicConfig {
    pub enabled: bool,
    pub excluded_devices: Vec<String>,
}

/// Operating mode of Smart Microphone during a recording session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmartMicMode {
    /// Two or more participating microphones are live and being compared.
    MultiMic,
    /// Only one participating microphone is available; capturing directly.
    SingleDeviceFallback,
    /// At least one microphone failed or disconnected; continuing with remaining
    /// healthy microphone(s).
    DegradedFallback,
    /// Multi-microphone capture could not start; fell back to standard
    /// single-microphone capture.
    StandardFallback,
}

/// Reason why Smart Microphone entered a single-device or degraded fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmartMicFallbackReason {
    /// Only one participating microphone is connected or enabled.
    SingleDevice,
    /// Some participating microphones failed to open at recording start.
    PartialOpenFailed,
    /// One or more microphones disconnected or stalled mid-recording.
    DeviceDisconnected,
    /// Multi-microphone capture could not start; fell back to preferred/default mic.
    FallbackToDefault,
}

/// Observable runtime status surfaced to the recording capsule and settings UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartMicStatus {
    pub mode: SmartMicMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_device: Option<String>,
    pub healthy_count: usize,
    pub total_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<SmartMicFallbackReason>,
}

impl SmartMicStatus {
    pub fn standard_fallback(active_device: Option<String>, total_count: usize) -> Self {
        Self {
            mode: SmartMicMode::StandardFallback,
            active_device,
            healthy_count: 1,
            total_count: total_count.max(1),
            fallback_reason: Some(SmartMicFallbackReason::FallbackToDefault),
        }
    }

    pub fn is_fallback(&self) -> bool {
        self.mode != SmartMicMode::MultiMic || self.fallback_reason.is_some()
    }
}

/// Filter and stably order participating input devices for Smart Microphone.
///
/// Preferred device (if participating) is placed first so it acts as the initial
/// tie-breaker during silence; system default comes next, followed by remaining
/// non-excluded devices.
pub fn select_participating_devices(
    devices: &[MicrophoneDevice],
    preferred_device: Option<&str>,
    excluded: &[String],
) -> Vec<MicrophoneDevice> {
    let preferred = preferred_device.map(str::trim).filter(|s| !s.is_empty());
    let is_excluded = |name: &str| {
        let trimmed = name.trim();
        excluded.iter().any(|item| item.trim() == trimmed)
    };
    let mut seen = std::collections::HashSet::new();
    let mut participating: Vec<MicrophoneDevice> = devices
        .iter()
        .filter(|device| !device.name.trim().is_empty())
        .filter(|device| !is_excluded(&device.name))
        .filter(|device| seen.insert(device.name.clone()))
        .cloned()
        .collect();
    participating.sort_by_key(|device| {
        let is_pref = preferred.is_some_and(|pref| pref == device.name.as_str());
        (!is_pref, !device.is_default)
    });
    participating
}

/// Descriptor for one participating microphone registered with [`SmartMicMixer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartMicChannelSpec {
    pub name: String,
    pub is_preferred: bool,
}

/// Output produced by [`SmartMicMixer`] after pushing input audio or finishing.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SmartMicOutput {
    /// Winning 16 kHz mono f32 samples ready for downstream DSP / ASR.
    pub samples: Vec<f32>,
    /// Present only when the observable Smart Microphone status changed.
    pub status_update: Option<SmartMicStatus>,
}

#[derive(Debug, Clone)]
struct FrameMetrics {
    speech_rms: f32,
    snr_db: f32,
    speech_prob: f32,
    clarity: f32,
    raw_score: f32,
}

impl Default for FrameMetrics {
    fn default() -> Self {
        Self {
            speech_rms: 0.0,
            snr_db: 0.0,
            speech_prob: 0.0,
            clarity: 0.0,
            raw_score: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
struct BufferedFrame {
    samples: [f32; FRAME_SAMPLES],
    metrics: FrameMetrics,
}

struct ChannelState {
    name: String,
    is_preferred: bool,
    healthy: bool,
    input_rate: u32,
    resampler: Option<SpeechResampler>,
    resample_scratch: Vec<f32>,
    resampled_pending: VecDeque<f32>,
    lookahead: VecDeque<BufferedFrame>,
    prev_frame: [f32; FRAME_SAMPLES],
    hp_prev_in: f32,
    hp_prev_out: f32,
    frames_seen: u64,
    missed_ticks: usize,

    // Adaptive noise floor & envelopes
    noise_floor_rms: f32,
    min_floor_window: VecDeque<f32>,
    prev_frame_rms: f32,
    fast_env: f32,
    slow_env: f32,
    mod_history: VecDeque<f32>,
    sub_env_history: VecDeque<f32>,
    prev_spectrum_norm: [f32; 104], // bins 6..=109
    spectral_flux_ema: f32,

    // Decision smoothing & gentle loudness matching
    ema_score: f32,
    speech_prob_ema: f32,
    hangover_frames: usize,
    echo_penalty_ema: f32,
    speech_rms_ema: f32,
    level_gain: f32,
}

impl ChannelState {
    fn new(spec: SmartMicChannelSpec) -> Self {
        Self {
            name: spec.name,
            is_preferred: spec.is_preferred,
            healthy: true,
            input_rate: 0,
            resampler: None,
            resample_scratch: Vec::with_capacity(FRAME_SAMPLES * 2),
            resampled_pending: VecDeque::with_capacity(FRAME_SAMPLES * 4),
            lookahead: VecDeque::with_capacity(MAX_BUFFERED_FRAMES),
            prev_frame: [0.0; FRAME_SAMPLES],
            hp_prev_in: 0.0,
            hp_prev_out: 0.0,
            frames_seen: 0,
            missed_ticks: 0,
            noise_floor_rms: 1e-4,
            min_floor_window: VecDeque::with_capacity(200),
            prev_frame_rms: 0.0,
            fast_env: 0.0,
            slow_env: 0.0,
            mod_history: VecDeque::with_capacity(MOD_HISTORY_LEN),
            sub_env_history: VecDeque::with_capacity(SUB_ENV_HISTORY_LEN),
            prev_spectrum_norm: [0.0; 104],
            spectral_flux_ema: 0.15,
            ema_score: 0.0,
            speech_prob_ema: 0.0,
            hangover_frames: 0,
            echo_penalty_ema: 0.0,
            speech_rms_ema: TARGET_SPEECH_RMS,
            level_gain: 1.0,
        }
    }

    fn push_raw(&mut self, samples: &[f32], channels: usize, sample_rate: u32) {
        if !self.healthy || samples.is_empty() || channels == 0 || sample_rate == 0 {
            return;
        }
        let complete = samples.len() / channels * channels;
        if complete == 0 {
            return;
        }
        let mut mono = Vec::with_capacity(complete / channels);
        if channels == 1 {
            for &s in &samples[..complete] {
                mono.push(if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 });
            }
        } else {
            let inv = 1.0 / channels as f32;
            for frame in samples[..complete].chunks_exact(channels) {
                let mut sum = 0.0f32;
                for &s in frame {
                    if s.is_finite() {
                        sum += s.clamp(-1.0, 1.0);
                    }
                }
                mono.push(sum * inv);
            }
        }

        if sample_rate == SMART_MIC_SAMPLE_RATE {
            if self.input_rate != sample_rate {
                self.input_rate = sample_rate;
                self.resampler = None;
            }
            self.resampled_pending.extend(mono);
        } else {
            if self.input_rate != sample_rate || self.resampler.is_none() {
                self.input_rate = sample_rate;
                self.resampler = Some(SpeechResampler::new(sample_rate, SMART_MIC_SAMPLE_RATE));
            }
            self.resample_scratch.clear();
            if let Some(resampler) = &mut self.resampler {
                resampler.push_into(&mono, false, &mut self.resample_scratch);
            }
            self.resampled_pending
                .extend(self.resample_scratch.iter().copied());
        }

        self.slice_pending_frames();
    }

    fn flush_resampler(&mut self) {
        if let Some(resampler) = &mut self.resampler {
            self.resample_scratch.clear();
            resampler.push_into(&[], true, &mut self.resample_scratch);
            self.resampled_pending
                .extend(self.resample_scratch.iter().copied());
        }
        self.slice_pending_frames();
    }

    fn slice_pending_frames(&mut self) {
        while self.resampled_pending.len() >= FRAME_SAMPLES {
            let mut frame = [0.0f32; FRAME_SAMPLES];
            for slot in &mut frame {
                *slot = self.resampled_pending.pop_front().unwrap_or(0.0);
            }
            let metrics = self.analyze_frame(&frame);
            self.prev_frame = frame;
            self.frames_seen += 1;
            self.missed_ticks = 0;
            if self.lookahead.len() >= MAX_BUFFERED_FRAMES {
                let _ = self.lookahead.pop_front();
            }
            self.lookahead.push_back(BufferedFrame {
                samples: frame,
                metrics,
            });
        }
    }

    fn analyze_frame(&mut self, frame: &[f32; FRAME_SAMPLES]) -> FrameMetrics {
        // 1. Update 2 ms high-passed sub-frame envelopes for cross-channel echo lag.
        for sub in frame.as_chunks::<SUB_ENV_SAMPLES>().0 {
            let mut sum_sq = 0.0f32;
            for &x in sub {
                let hp = x - self.hp_prev_in + 0.92 * self.hp_prev_out;
                self.hp_prev_in = x;
                self.hp_prev_out = hp;
                sum_sq += hp * hp;
            }
            let sub_rms = (sum_sq / SUB_ENV_SAMPLES as f32).sqrt();
            if self.sub_env_history.len() >= SUB_ENV_HISTORY_LEN {
                self.sub_env_history.pop_front();
            }
            self.sub_env_history.push_back(sub_rms);
        }

        // 2. Build 20 ms analysis window (prev 10 ms + current 10 ms).
        let mut window = [0.0f32; ANALYSIS_WINDOW];
        window[..FRAME_SAMPLES].copy_from_slice(&self.prev_frame);
        window[FRAME_SAMPLES..].copy_from_slice(frame);

        // Time-domain RMS and crest factor on current 10 ms frame.
        let mut frame_sum_sq = 0.0f32;
        let mut frame_peak = 0.0f32;
        for &s in frame {
            frame_sum_sq += s * s;
            let a = s.abs();
            if a > frame_peak {
                frame_peak = a;
            }
        }
        let frame_rms = (frame_sum_sq / FRAME_SAMPLES as f32).sqrt();
        let crest = frame_peak / (frame_rms + 1e-6);
        let attack_ratio = frame_rms / (self.prev_frame_rms + 1e-5);
        self.prev_frame_rms = frame_rms;

        // 3. 512-point Hann-windowed FFT.
        let mut re = [0.0f32; FFT_SIZE];
        let mut im = [0.0f32; FFT_SIZE];
        let mut hann_energy = 0.0f32;
        let denom = (ANALYSIS_WINDOW - 1) as f32;
        for i in 0..ANALYSIS_WINDOW {
            let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / denom).cos());
            hann_energy += w * w;
            re[i] = window[i] * w;
        }
        fft_in_place(&mut re, &mut im);

        let scale = 2.0 / (FFT_SIZE as f32 * hann_energy.max(1.0));
        let mut sub_power = 0.0f32;
        let mut low_speech_power = 0.0f32;
        let mut mid_speech_power = 0.0f32;
        let mut high_power = 0.0f32;

        // Bins 1..=5: 31..156 Hz (rumble / hum)
        for k in 1..=5 {
            sub_power += (re[k] * re[k] + im[k] * im[k]) * scale;
        }
        // Bins 6..=109: 187.5..3406 Hz (human speech band)
        let mut log_sum = 0.0f64;
        let mut speech_bin_powers = [0.0f32; 104];
        let mut top3 = [0.0f32; 3];
        for (idx, k) in (6..=109).enumerate() {
            let p = (re[k] * re[k] + im[k] * im[k]) * scale;
            speech_bin_powers[idx] = p;
            if k <= 25 {
                low_speech_power += p;
            } else {
                mid_speech_power += p;
            }
            log_sum += ((p as f64) + 1e-12).ln();
            if p > top3[0] {
                top3[2] = top3[1];
                top3[1] = top3[0];
                top3[0] = p;
            } else if p > top3[1] {
                top3[2] = top3[1];
                top3[1] = p;
            } else if p > top3[2] {
                top3[2] = p;
            }
        }
        // Bins 110..=255: 3437..7969 Hz (hiss / clicks / air noise)
        for k in 110..=255 {
            high_power += (re[k] * re[k] + im[k] * im[k]) * scale;
        }

        let speech_power = low_speech_power + mid_speech_power;
        let total_power = sub_power + speech_power + high_power + 1e-12;
        let speech_band_ratio = (speech_power / total_power).clamp(0.0, 1.0);
        let mid_to_low_ratio = (mid_speech_power / (speech_power + 1e-12)).clamp(0.0, 1.0);
        let speech_rms = speech_power.sqrt();

        let mean_speech_bin = (speech_power / 104.0) as f64;
        let geom_speech_bin = (log_sum / 104.0).exp();
        let flatness = ((geom_speech_bin / (mean_speech_bin + 1e-12)) as f32).clamp(0.0, 1.0);
        let top3_ratio = ((top3[0] + top3[1] + top3[2]) / (speech_power + 1e-12)).clamp(0.0, 1.0);

        // Spectral flux across speech bins (normalized L1 change).
        let mut flux = 0.0f32;
        if speech_power > 1e-10 {
            let inv_p = 1.0 / speech_power;
            for (&power, prev) in speech_bin_powers
                .iter()
                .zip(self.prev_spectrum_norm.iter_mut())
            {
                let norm = power * inv_p;
                flux += (norm - *prev).abs();
                *prev = norm;
            }
            flux *= 0.5;
        }
        self.spectral_flux_ema = 0.85 * self.spectral_flux_ema + 0.15 * flux;

        // 4. Pitch periodicity via normalized autocorrelation (80..400 Hz -> lags 40..200).
        let pitch_score = if speech_rms > 3e-4 {
            normalized_pitch_correlation(&window)
        } else {
            0.0
        };

        // 5. Envelopes & syllabic modulation depth (distinguishes direct speech from
        //    stationary noise and smeared reverberation).
        self.fast_env = 0.60 * self.fast_env + 0.40 * speech_rms;
        self.slow_env = 0.94 * self.slow_env + 0.06 * speech_rms;
        if self.mod_history.len() >= MOD_HISTORY_LEN {
            self.mod_history.pop_front();
        }
        self.mod_history.push_back(self.fast_env);
        let envelope_mod = compute_modulation_index(&self.mod_history);

        // 6. Stationary tone / hum detection (e.g. steady single-frequency buzzer/hum).
        let is_stationary_tone = self.frames_seen >= 20
            && top3_ratio > 0.86
            && self.spectral_flux_ema < 0.08
            && envelope_mod < 0.10;

        // 7. Adaptive per-channel noise floor (gain-invariant SNR!).
        let acoustic_speech_like = speech_rms > 3e-4
            && speech_band_ratio >= 0.48
            && !is_stationary_tone
            && ((pitch_score >= 0.34 && flatness <= 0.42)
                || (flatness <= 0.28 && self.spectral_flux_ema >= 0.08));
        let clearly_broadband_noise = flatness >= 0.44 && pitch_score < 0.28;

        if self.frames_seen == 0 {
            if acoustic_speech_like {
                // Recording started mid-utterance: do not mistake speech for noise floor.
                self.noise_floor_rms = (speech_rms * 0.08).clamp(1e-4, 0.004);
            } else {
                self.noise_floor_rms = speech_rms.max(1e-4);
            }
        } else if speech_rms < self.noise_floor_rms {
            self.noise_floor_rms = (0.78 * self.noise_floor_rms + 0.22 * speech_rms).max(1e-5);
        } else if clearly_broadband_noise || is_stationary_tone {
            // Absorb constant fan/AC/broadband noise or stationary hum into the floor quickly.
            self.noise_floor_rms = (0.92 * self.noise_floor_rms + 0.08 * speech_rms).max(1e-5);
        } else if !acoustic_speech_like {
            // Very slow upward drift during non-speech ambient changes.
            self.noise_floor_rms = (0.988 * self.noise_floor_rms + 0.012 * speech_rms).max(1e-5);
        }

        // Sliding minimum floor guard over 2 s so sustained speech never pulls floor up.
        if self.min_floor_window.len() >= 200 {
            self.min_floor_window.pop_front();
        }
        self.min_floor_window.push_back(speech_rms.max(1e-5));
        if self.frames_seen >= 30 && !clearly_broadband_noise && !is_stationary_tone {
            let min_recent = self
                .min_floor_window
                .iter()
                .copied()
                .fold(f32::INFINITY, f32::min);
            if min_recent.is_finite() && min_recent < self.noise_floor_rms {
                self.noise_floor_rms = 0.90 * self.noise_floor_rms + 0.10 * min_recent;
            }
        }

        let snr_db = if speech_rms <= 2.5e-4 {
            0.0
        } else {
            (20.0 * ((speech_rms + 1e-6) / (self.noise_floor_rms + 1e-6)).log10())
                .clamp(0.0, 36.0)
        };

        // 8. Transient impulse penalty (claps, door slams, keyboard clicks).
        let mut transient_penalty = 0.0f32;
        if (crest > 5.0 || attack_ratio > 4.0) && pitch_score < 0.34 {
            transient_penalty += 0.35;
        }
        if high_power > speech_power * 0.9 && pitch_score < 0.30 {
            transient_penalty += 0.20;
        }
        if sub_power > speech_power * 1.1 && pitch_score < 0.30 {
            transient_penalty += 0.20;
        }
        transient_penalty = transient_penalty.clamp(0.0, 0.70);

        // 9. Frame speech probability combining SNR, band ratio, pitch, tonality, modulation.
        let snr_factor = ((snr_db - 4.0) / 14.0).clamp(0.0, 1.0);
        let band_factor = ((speech_band_ratio - 0.30) / 0.50).clamp(0.0, 1.0);
        let pitch_factor = ((pitch_score - 0.18) / 0.45).clamp(0.0, 1.0);
        let structure_factor = ((0.65 - flatness) / 0.45).clamp(0.0, 1.0);
        let flux_factor = (self.spectral_flux_ema / 0.16).clamp(0.0, 1.0);

        let mut speech_prob = if speech_rms <= 3e-4 || is_stationary_tone || clearly_broadband_noise
        {
            0.0
        } else {
            let harmonic_cue = 0.55 * pitch_factor + 0.45 * structure_factor;
            let raw_prob = snr_factor
                * (0.35 * band_factor + 0.45 * harmonic_cue + 0.20 * flux_factor)
                - 0.65 * transient_penalty;
            raw_prob.clamp(0.0, 1.0)
        };
        if snr_db < 3.5 {
            speech_prob *= 0.2;
        }

        // 10. Direct-to-reverberant speech clarity score.
        // Direct close speech has clearer mid-high formants (800..3400 Hz) and
        // deeper syllabic modulation valleys than reverberant far-room bleed.
        let presence_clarity = ((mid_to_low_ratio - 0.12) / 0.48).clamp(0.0, 1.0);
        let modulation_clarity = ((envelope_mod - 0.08) / 0.42).clamp(0.0, 1.0);
        let reverb_tail_ratio = if self.fast_env > 1e-5 {
            (self.slow_env / (self.fast_env + 1e-5)).clamp(0.0, 3.0)
        } else {
            1.0
        };
        let tail_clarity = (1.0 - ((reverb_tail_ratio - 1.15) / 1.1).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let clarity = (0.42 * presence_clarity + 0.38 * modulation_clarity + 0.20 * tail_clarity)
            .clamp(0.0, 1.0);

        // Combined frame score (gain-invariant via SNR + clarity + speech likelihood).
        let norm_snr = (snr_db / 26.0).clamp(0.0, 1.2);
        let raw_score =
            (speech_prob * (0.58 * norm_snr + 0.42 * clarity) - transient_penalty).max(0.0);

        FrameMetrics {
            speech_rms,
            snr_db,
            speech_prob,
            clarity,
            raw_score,
        }
    }

    fn lookahead_summary(&self) -> LookaheadSummary {
        if self.lookahead.is_empty() {
            return LookaheadSummary::default();
        }
        let n = self.lookahead.len().min(LOOKAHEAD_FRAMES);
        let mut speech_frames = 0usize;
        let mut score_sum = 0.0f32;
        let mut snr_sum = 0.0f32;
        let mut clarity_sum = 0.0f32;
        let mut prob_sum = 0.0f32;
        let mut peak_score = 0.0f32;
        for frame in self.lookahead.iter().take(n) {
            if frame.metrics.speech_prob >= 0.36 {
                speech_frames += 1;
            }
            score_sum += frame.metrics.raw_score;
            snr_sum += frame.metrics.snr_db;
            clarity_sum += frame.metrics.clarity;
            prob_sum += frame.metrics.speech_prob;
            if frame.metrics.raw_score > peak_score {
                peak_score = frame.metrics.raw_score;
            }
        }
        let inv = 1.0 / n as f32;
        LookaheadSummary {
            speech_frames,
            mean_score: score_sum * inv,
            peak_score,
            mean_snr_db: snr_sum * inv,
            mean_clarity: clarity_sum * inv,
            mean_prob: prob_sum * inv,
        }
    }

    fn update_level_gain(&mut self, metrics: &FrameMetrics) {
        if metrics.speech_prob >= 0.50 && metrics.snr_db >= 10.0 && metrics.speech_rms >= 0.005 {
            self.speech_rms_ema = 0.94 * self.speech_rms_ema + 0.06 * metrics.speech_rms;
            let desired = (TARGET_SPEECH_RMS / self.speech_rms_ema.max(0.004))
                .clamp(MIN_LEVEL_GAIN, MAX_LEVEL_GAIN);
            self.level_gain = 0.92 * self.level_gain + 0.08 * desired;
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct LookaheadSummary {
    speech_frames: usize,
    mean_score: f32,
    peak_score: f32,
    mean_snr_db: f32,
    mean_clarity: f32,
    mean_prob: f32,
}

/// Real-time multi-microphone speech selector and seamless audio router.
pub struct SmartMicMixer {
    channels: Vec<ChannelState>,
    total_attempted: usize,
    partial_open_failed: bool,
    had_disconnect: bool,
    active_index: usize,
    emitted_frames: u64,
    frames_since_switch: usize,
    challenger_index: Option<usize>,
    challenger_streak: usize,
    last_published_status: Option<SmartMicStatus>,
    switch_count: u64,
}

impl SmartMicMixer {
    /// Create a mixer for the opened participating channels.
    ///
    /// `total_attempted` may exceed `specs.len()` when some participating
    /// devices failed to open at recording start (triggers `PartialOpenFailed`).
    pub fn new(specs: Vec<SmartMicChannelSpec>, total_attempted: usize) -> Self {
        let initial_active = specs
            .iter()
            .position(|spec| spec.is_preferred)
            .unwrap_or(0);
        let opened_count = specs.len();
        let channels = specs.into_iter().map(ChannelState::new).collect();
        let total_attempted = total_attempted.max(opened_count);
        let partial_open_failed = total_attempted > opened_count && opened_count > 0;
        let mut mixer = Self {
            channels,
            total_attempted,
            partial_open_failed,
            had_disconnect: false,
            active_index: initial_active,
            emitted_frames: 0,
            frames_since_switch: MIN_DWELL_FRAMES,
            challenger_index: None,
            challenger_streak: 0,
            last_published_status: None,
            switch_count: 0,
        };
        mixer.last_published_status = Some(mixer.current_status());
        mixer
    }

    pub fn initial_status(&self) -> SmartMicStatus {
        self.current_status()
    }

    pub fn active_channel_index(&self) -> Option<usize> {
        self.channels
            .get(self.active_index)
            .filter(|ch| ch.healthy)
            .map(|_| self.active_index)
    }

    pub fn active_device_name(&self) -> Option<&str> {
        self.active_channel_index()
            .and_then(|idx| self.channels.get(idx))
            .map(|ch| ch.name.as_str())
    }

    pub fn healthy_count(&self) -> usize {
        self.channels.iter().filter(|ch| ch.healthy).count()
    }

    pub fn switch_count(&self) -> u64 {
        self.switch_count
    }

    pub fn emitted_samples(&self) -> u64 {
        self.emitted_frames * FRAME_SAMPLES as u64
    }

    pub fn current_status(&self) -> SmartMicStatus {
        let healthy = self.healthy_count();
        let active_device = self.active_device_name().map(str::to_owned);
        let (mode, fallback_reason) = if healthy == 0 {
            (
                SmartMicMode::StandardFallback,
                Some(SmartMicFallbackReason::DeviceDisconnected),
            )
        } else if self.had_disconnect {
            if healthy == 1 {
                (
                    SmartMicMode::SingleDeviceFallback,
                    Some(SmartMicFallbackReason::DeviceDisconnected),
                )
            } else {
                (
                    SmartMicMode::DegradedFallback,
                    Some(SmartMicFallbackReason::DeviceDisconnected),
                )
            }
        } else if self.partial_open_failed {
            if healthy == 1 {
                (
                    SmartMicMode::SingleDeviceFallback,
                    Some(SmartMicFallbackReason::PartialOpenFailed),
                )
            } else {
                (
                    SmartMicMode::DegradedFallback,
                    Some(SmartMicFallbackReason::PartialOpenFailed),
                )
            }
        } else if healthy == 1 {
            (
                SmartMicMode::SingleDeviceFallback,
                Some(SmartMicFallbackReason::SingleDevice),
            )
        } else {
            (SmartMicMode::MultiMic, None)
        };
        SmartMicStatus {
            mode,
            active_device,
            healthy_count: healthy,
            total_count: self.total_attempted,
            fallback_reason,
        }
    }

    /// Push raw audio from one participating device and drain any ready winning
    /// 16 kHz mono frames.
    pub fn push_frame(
        &mut self,
        channel_id: usize,
        samples: &[f32],
        channels: usize,
        sample_rate: u32,
    ) -> SmartMicOutput {
        if let Some(ch) = self.channels.get_mut(channel_id) {
            ch.push_raw(samples, channels, sample_rate);
        }
        let mut output = SmartMicOutput::default();
        self.drain_ready(&mut output, false);
        output
    }

    /// Mark a participating device as failed/disconnected mid-recording.
    /// Immediately fails over if it was the active device and drains ready frames.
    pub fn mark_channel_failed(&mut self, channel_id: usize) -> SmartMicOutput {
        let mut output = SmartMicOutput::default();
        let Some(ch) = self.channels.get_mut(channel_id) else {
            return output;
        };
        if !ch.healthy {
            return output;
        }
        ch.healthy = false;
        ch.lookahead.clear();
        ch.resampled_pending.clear();
        self.had_disconnect = true;
        if self.active_index == channel_id {
            if let Some(next) = self.best_healthy_fallback() {
                self.active_index = next;
                self.frames_since_switch = 0;
                self.challenger_index = None;
                self.challenger_streak = 0;
                self.switch_count += 1;
            }
        }
        self.drain_ready(&mut output, false);
        self.maybe_attach_status(&mut output);
        output
    }

    /// Flush remaining lookahead and winning-channel resampler tail on normal stop.
    pub fn finish(&mut self) -> SmartMicOutput {
        for ch in &mut self.channels {
            if ch.healthy {
                ch.flush_resampler();
            }
        }
        let mut output = SmartMicOutput::default();
        self.drain_ready(&mut output, true);
        // Clear any leftover unselected buffers immediately.
        for ch in &mut self.channels {
            ch.lookahead.clear();
            ch.resampled_pending.clear();
        }
        output
    }

    /// Discard all buffered audio immediately on cancel without emitting tails.
    pub fn cancel(&mut self) {
        for ch in &mut self.channels {
            ch.lookahead.clear();
            ch.resampled_pending.clear();
        }
    }

    fn best_healthy_fallback(&self) -> Option<usize> {
        self.channels
            .iter()
            .enumerate()
            .filter(|(_, ch)| ch.healthy)
            .max_by(|(_, a), (_, b)| {
                a.ema_score
                    .partial_cmp(&b.ema_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.is_preferred.cmp(&b.is_preferred))
            })
            .map(|(idx, _)| idx)
    }

    fn drain_ready(&mut self, output: &mut SmartMicOutput, flushing: bool) {
        loop {
            let healthy_indices: Vec<usize> = self
                .channels
                .iter()
                .enumerate()
                .filter(|(_, ch)| ch.healthy)
                .map(|(idx, _)| idx)
                .collect();
            if healthy_indices.is_empty() {
                break;
            }

            if healthy_indices.len() == 1 {
                let only = healthy_indices[0];
                if self.active_index != only {
                    self.active_index = only;
                    self.frames_since_switch = 0;
                }
                if self.channels[only].lookahead.is_empty() {
                    break;
                }
                let frame = self.channels[only].lookahead.pop_front().unwrap();
                self.channels[only].update_level_gain(&frame.metrics);
                // In single-device fallback, pass through cleanly without altering gain.
                output.samples.extend_from_slice(&frame.samples);
                self.emitted_frames += 1;
                self.frames_since_switch = self.frames_since_switch.saturating_add(1);
                continue;
            }

            let min_len = healthy_indices
                .iter()
                .map(|&idx| self.channels[idx].lookahead.len())
                .min()
                .unwrap_or(0);
            let max_len = healthy_indices
                .iter()
                .map(|&idx| self.channels[idx].lookahead.len())
                .max()
                .unwrap_or(0);

            if flushing {
                if max_len == 0 {
                    break;
                }
            } else {
                let all_have_lookahead = min_len >= LOOKAHEAD_FRAMES;
                let peer_lagging = max_len >= LOOKAHEAD_FRAMES + MAX_LEAD_FRAMES;
                if !all_have_lookahead && !peer_lagging {
                    break;
                }
            }

            self.step_multi_mic(&healthy_indices, flushing, output);
        }
        self.maybe_attach_status(output);
    }

    fn step_multi_mic(
        &mut self,
        healthy_indices: &[usize],
        flushing: bool,
        output: &mut SmartMicOutput,
    ) {
        // 1. Detect stalled peers if we advanced because a healthy peer hit MAX_LEAD_FRAMES.
        if !flushing {
            let mut newly_stalled = Vec::new();
            for &idx in healthy_indices {
                if self.channels[idx].lookahead.is_empty() {
                    self.channels[idx].missed_ticks += 1;
                    if self.channels[idx].missed_ticks >= STALL_TIMEOUT_FRAMES {
                        newly_stalled.push(idx);
                    }
                }
            }
            if !newly_stalled.is_empty() {
                for idx in newly_stalled {
                    self.channels[idx].healthy = false;
                    self.channels[idx].lookahead.clear();
                    self.channels[idx].resampled_pending.clear();
                    self.had_disconnect = true;
                }
                if !self
                    .channels
                    .get(self.active_index)
                    .is_some_and(|ch| ch.healthy)
                {
                    if let Some(next) = self.best_healthy_fallback() {
                        self.active_index = next;
                        self.frames_since_switch = 0;
                        self.challenger_index = None;
                        self.challenger_streak = 0;
                        self.switch_count += 1;
                    }
                }
            }
        }

        // Re-collect healthy channels that still have data on this tick.
        let active_healthy: Vec<usize> = self
            .channels
            .iter()
            .enumerate()
            .filter(|(_, ch)| ch.healthy)
            .map(|(idx, _)| idx)
            .collect();
        if active_healthy.is_empty() {
            return;
        }
        if !self.channels[self.active_index].healthy {
            if let Some(next) = self.best_healthy_fallback() {
                self.active_index = next;
                self.frames_since_switch = 0;
            }
        }

        // 2. Gather lookahead summaries across all healthy channels.
        let mut summaries = vec![LookaheadSummary::default(); self.channels.len()];
        for &idx in &active_healthy {
            summaries[idx] = self.channels[idx].lookahead_summary();
        }

        // 3. Cross-channel acoustic bleed / echo lag suppression.
        let mut instant_echo_penalties = vec![0.0f32; self.channels.len()];
        for a_pos in 0..active_healthy.len() {
            for b_pos in (a_pos + 1)..active_healthy.len() {
                let i = active_healthy[a_pos];
                let j = active_healthy[b_pos];
                let si = summaries[i];
                let sj = summaries[j];
                // Only run pair correlation when both channels show non-trivial speech energy.
                if (si.mean_prob < 0.14 && si.mean_snr_db < 6.0)
                    || (sj.mean_prob < 0.14 && sj.mean_snr_db < 6.0)
                {
                    continue;
                }
                if let Some((lagging, corr)) = detect_lagging_bleed(
                    &self.channels[i].sub_env_history,
                    &self.channels[j].sub_env_history,
                    i,
                    j,
                ) {
                    let leading = if lagging == i { j } else { i };
                    let s_lead = summaries[leading];
                    let s_lag = summaries[lagging];
                    // If the lagging channel is dramatically cleaner (+12 dB SNR and much
                    // higher clarity), assume OS USB buffer offset rather than acoustic echo.
                    let usb_offset_override =
                        s_lag.mean_snr_db > s_lead.mean_snr_db + 12.0
                            && s_lag.mean_clarity > s_lead.mean_clarity + 0.16;
                    if !usb_offset_override {
                        let base = ((corr - 0.50) / 0.35).clamp(0.25, 1.0) * 0.45;
                        let clarity_boost = if s_lead.mean_clarity >= s_lag.mean_clarity - 0.04 {
                            0.15
                        } else {
                            0.0
                        };
                        let penalty = (base + clarity_boost).clamp(0.0, 0.58);
                        if penalty > instant_echo_penalties[lagging] {
                            instant_echo_penalties[lagging] = penalty;
                        }
                    }
                }
            }
        }

        // 4. Update per-channel smoothed scores and speech hangover.
        for &idx in &active_healthy {
            let s = summaries[idx];
            let ch = &mut self.channels[idx];
            let p_inst = instant_echo_penalties[idx];
            if p_inst > ch.echo_penalty_ema {
                ch.echo_penalty_ema = 0.55 * ch.echo_penalty_ema + 0.45 * p_inst;
            } else {
                ch.echo_penalty_ema = 0.88 * ch.echo_penalty_ema + 0.12 * p_inst;
            }
            let sustained = s.speech_frames >= 4 || (flushing && s.speech_frames >= 1);
            let effective_window_score = if sustained {
                (0.75 * s.mean_score + 0.25 * s.peak_score - ch.echo_penalty_ema).max(0.0)
            } else {
                // Short impulse / silence does not accumulate sustained score.
                (s.mean_score * 0.25 - ch.echo_penalty_ema).max(0.0)
            };

            if effective_window_score > ch.ema_score {
                let alpha = if sustained { 0.38 } else { 0.10 };
                ch.ema_score = (1.0 - alpha) * ch.ema_score + alpha * effective_window_score;
            } else {
                // Slower decay across inter-word pauses prevents flapping.
                ch.ema_score = 0.90 * ch.ema_score + 0.10 * effective_window_score;
            }
            ch.speech_prob_ema = 0.75 * ch.speech_prob_ema + 0.25 * s.mean_prob;
            if s.speech_frames >= 4 {
                ch.hangover_frames = SPEECH_HANGOVER_FRAMES;
            } else {
                ch.hangover_frames = ch.hangover_frames.saturating_sub(1);
            }
        }

        // 5. Decide winning channel for this timeline tick.
        let previous_active = self.active_index;
        let next_active = self.choose_winner(&active_healthy, &summaries, flushing);
        let switched = next_active != previous_active;
        if switched {
            self.active_index = next_active;
            self.frames_since_switch = 0;
            self.challenger_index = None;
            self.challenger_streak = 0;
            self.switch_count += 1;
        } else {
            self.frames_since_switch = self.frames_since_switch.saturating_add(1);
        }

        // 6. Pop one time-aligned frame from EVERY healthy channel and emit ONLY the winner!
        let mut prev_frame_opt: Option<([f32; FRAME_SAMPLES], f32)> = None;
        let mut active_frame_opt: Option<([f32; FRAME_SAMPLES], f32)> = None;

        for &idx in &active_healthy {
            if let Some(frame) = self.channels[idx].lookahead.pop_front() {
                self.channels[idx].update_level_gain(&frame.metrics);
                let gain = self.channels[idx].level_gain;
                if idx == next_active {
                    active_frame_opt = Some((frame.samples, gain));
                } else if switched && idx == previous_active {
                    prev_frame_opt = Some((frame.samples, gain));
                }
                // Unselected frames are dropped right here at the end of the loop iteration.
            }
        }

        if let Some((active_samples, active_gain)) = active_frame_opt {
            if switched {
                if let Some((prev_samples, prev_gain)) = prev_frame_opt {
                    for i in 0..FRAME_SAMPLES {
                        let fade = 0.5 * (1.0 - (PI * i as f32 / FRAME_SAMPLES as f32).cos());
                        let mixed = prev_samples[i] * prev_gain * (1.0 - fade)
                            + active_samples[i] * active_gain * fade;
                        output.samples.push(soft_limit(mixed));
                    }
                } else {
                    // Previous channel disconnected/empty: short fade-in from zero to avoid click.
                    for (i, &sample) in active_samples.iter().enumerate() {
                        let fade = 0.5 * (1.0 - (PI * i as f32 / FRAME_SAMPLES as f32).cos());
                        output.samples.push(soft_limit(sample * active_gain * fade));
                    }
                }
            } else {
                for &sample in &active_samples {
                    output.samples.push(soft_limit(sample * active_gain));
                }
            }
            self.emitted_frames += 1;
        }
    }

    fn choose_winner(
        &mut self,
        healthy: &[usize],
        summaries: &[LookaheadSummary],
        flushing: bool,
    ) -> usize {
        // Pick the best healthy channel that actually has data queued.
        let mut best_idx = self.active_index;
        let mut best_score = -1.0f32;
        for &idx in healthy {
            if self.channels[idx].lookahead.is_empty() {
                continue;
            }
            let score = self.channels[idx].ema_score;
            if score > best_score {
                best_score = score;
                best_idx = idx;
            }
        }

        // If the active channel has no queued frame (e.g. lagging/flushing), switch cleanly.
        if self.channels[self.active_index].lookahead.is_empty() {
            return best_idx;
        }

        // On the very first emitted frame, immediately lock onto any clearly speaking room
        // observed inside the 100 ms lookahead so the beginning of speech is never clipped!
        if self.emitted_frames == 0 {
            let best_summary = summaries[best_idx];
            if best_summary.speech_frames >= 4 && best_score >= 0.16 {
                return best_idx;
            }
            return self.active_index;
        }

        // If nobody has sustained speech in the lookahead window, hold steady during silence!
        let max_speech_frames = healthy
            .iter()
            .map(|&idx| summaries[idx].speech_frames)
            .max()
            .unwrap_or(0);
        if max_speech_frames < 4 || (flushing && max_speech_frames < 2) {
            self.challenger_index = None;
            self.challenger_streak = 0;
            return self.active_index;
        }

        if best_idx == self.active_index {
            self.challenger_index = None;
            self.challenger_streak = 0;
            return self.active_index;
        }

        let active_ch = &self.channels[self.active_index];
        let active_summary = summaries[self.active_index];
        let best_summary = summaries[best_idx];

        let active_is_silent = active_summary.speech_frames < 3 && active_ch.hangover_frames == 0;
        let challenger_has_speech = best_summary.speech_frames >= 5 && best_score >= 0.18;

        let beats_active = if active_is_silent {
            challenger_has_speech && best_score > active_ch.ema_score + 0.08
        } else {
            challenger_has_speech
                && best_score > active_ch.ema_score + SWITCH_SCORE_MARGIN
                && best_score > active_ch.ema_score * SWITCH_SCORE_RATIO
        };

        if !beats_active {
            self.challenger_index = None;
            self.challenger_streak = 0;
            return self.active_index;
        }

        if self.challenger_index == Some(best_idx) {
            self.challenger_streak += 1;
        } else {
            self.challenger_index = Some(best_idx);
            self.challenger_streak = 1;
        }

        let required_dwell = if active_is_silent {
            IDLE_SWITCH_DWELL_FRAMES
        } else {
            MIN_DWELL_FRAMES
        };
        let required_confirm = if active_is_silent {
            IDLE_CONFIRM_FRAMES
        } else {
            ACTIVE_CONFIRM_FRAMES
        };

        if self.frames_since_switch >= required_dwell && self.challenger_streak >= required_confirm
        {
            best_idx
        } else {
            self.active_index
        }
    }

    fn maybe_attach_status(&mut self, output: &mut SmartMicOutput) {
        let status = self.current_status();
        if self.last_published_status.as_ref() != Some(&status) {
            self.last_published_status = Some(status.clone());
            output.status_update = Some(status);
        }
    }
}

/// Detect whether one channel's 2 ms speech-band envelope is a delayed echo/bleed
/// copy of another channel (lags 4 ms .. 44 ms).
fn detect_lagging_bleed(
    env_a: &VecDeque<f32>,
    env_b: &VecDeque<f32>,
    idx_a: usize,
    idx_b: usize,
) -> Option<(usize, f32)> {
    const MIN_POINTS: usize = 60; // 120 ms
    const MAX_LAG: usize = 22; // 44 ms
    const MIN_LAG: usize = 2; // 4 ms

    let len = env_a.len().min(env_b.len());
    if len < MIN_POINTS + MAX_LAG {
        return None;
    }
    let window = len - MAX_LAG;
    let a: Vec<f32> = env_a.iter().skip(env_a.len() - len).copied().collect();
    let b: Vec<f32> = env_b.iter().skip(env_b.len() - len).copied().collect();

    let corr_at = |lead: &[f32], lag_sig: &[f32], lag: usize| -> f32 {
        let mut mean_l = 0.0f32;
        let mut mean_r = 0.0f32;
        for k in 0..window {
            mean_l += lead[k];
            mean_r += lag_sig[k + lag];
        }
        let inv = 1.0 / window as f32;
        mean_l *= inv;
        mean_r *= inv;

        let mut num = 0.0f32;
        let mut den_l = 0.0f32;
        let mut den_r = 0.0f32;
        for k in 0..window {
            let dl = lead[k] - mean_l;
            let dr = lag_sig[k + lag] - mean_r;
            num += dl * dr;
            den_l += dl * dl;
            den_r += dr * dr;
        }
        let denom = (den_l * den_r).sqrt();
        if denom < 1e-9 {
            0.0
        } else {
            (num / denom).clamp(-1.0, 1.0)
        }
    };

    let r_zero = corr_at(&a, &b, 0);
    let mut best_b_lags_a = 0.0f32;
    let mut best_a_lags_b = 0.0f32;
    for lag in MIN_LAG..=MAX_LAG {
        let r_ba = corr_at(&a, &b, lag);
        if r_ba > best_b_lags_a {
            best_b_lags_a = r_ba;
        }
        let r_ab = corr_at(&b, &a, lag);
        if r_ab > best_a_lags_b {
            best_a_lags_b = r_ab;
        }
    }

    if best_b_lags_a >= 0.56
        && best_b_lags_a > best_a_lags_b + 0.06
        && best_b_lags_a > r_zero + 0.02
    {
        Some((idx_b, best_b_lags_a))
    } else if best_a_lags_b >= 0.56
        && best_a_lags_b > best_b_lags_a + 0.06
        && best_a_lags_b > r_zero + 0.02
    {
        Some((idx_a, best_a_lags_b))
    } else {
        None
    }
}

/// Normalized autocorrelation peak across human vocal fundamental pitch range
/// (80 Hz .. 400 Hz -> lags 40 .. 200 samples at 16 kHz).
fn normalized_pitch_correlation(window: &[f32; ANALYSIS_WINDOW]) -> f32 {
    let mean = window.iter().copied().sum::<f32>() / ANALYSIS_WINDOW as f32;
    let mut centered = [0.0f32; ANALYSIS_WINDOW];
    for (dst, &src) in centered.iter_mut().zip(window.iter()) {
        *dst = src - mean;
    }

    let eval_lag = |lag: usize| -> f32 {
        let n = ANALYSIS_WINDOW - lag;
        let mut num = 0.0f32;
        let mut e1 = 0.0f32;
        let mut e2 = 0.0f32;
        for i in 0..n {
            let x = centered[i];
            let y = centered[i + lag];
            num += x * y;
            e1 += x * x;
            e2 += y * y;
        }
        let denom = (e1 * e2).sqrt();
        if denom < 1e-9 {
            0.0
        } else {
            (num / denom).clamp(0.0, 1.0)
        }
    };

    let mut best_lag = 40usize;
    let mut best_r = 0.0f32;
    let mut lag = 40usize;
    while lag <= 200 {
        let r = eval_lag(lag);
        if r > best_r {
            best_r = r;
            best_lag = lag;
        }
        lag += 2;
    }
    // Refine ±1 around coarse peak.
    for candidate in [best_lag.saturating_sub(1), best_lag + 1] {
        if (40..=200).contains(&candidate) {
            let r = eval_lag(candidate);
            if r > best_r {
                best_r = r;
            }
        }
    }
    best_r
}

fn compute_modulation_index(history: &VecDeque<f32>) -> f32 {
    if history.len() < 8 {
        return 0.25;
    }
    let n = history.len() as f32;
    let mean = history.iter().copied().sum::<f32>() / n;
    if mean < 1e-5 {
        return 0.0;
    }
    let var = history
        .iter()
        .map(|&v| {
            let d = v - mean;
            d * d
        })
        .sum::<f32>()
        / n;
    (var.sqrt() / mean).clamp(0.0, 1.5)
}

#[inline]
fn soft_limit(sample: f32) -> f32 {
    if !sample.is_finite() {
        return 0.0;
    }
    let abs = sample.abs();
    if abs <= 0.90 {
        sample
    } else {
        let sign = sample.signum();
        let excess = (abs - 0.90) / 0.10;
        sign * (0.90 + 0.095 * excess.tanh())
    }
}

/// Iterative in-place radix-2 Cooley-Tukey FFT (`FFT_SIZE = 512`).
fn fft_in_place(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE]) {
    let n = FFT_SIZE;
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let angle = -2.0 * PI / len as f32;
        let wlen_re = angle.cos();
        let wlen_im = angle.sin();
        let mut start = 0usize;
        while start < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let u = start + k;
                let v = u + half;
                let t_re = re[v] * w_re - im[v] * w_im;
                let t_im = re[v] * w_im + im[v] * w_re;
                re[v] = re[u] - t_re;
                im[v] = im[u] - t_im;
                re[u] += t_re;
                im[u] += t_im;
                let next_w_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_w_re;
            }
            start += len;
        }
        len <<= 1;
    }
}

#[cfg(test)]
#[path = "smart_mic_tests.rs"]
mod tests;
