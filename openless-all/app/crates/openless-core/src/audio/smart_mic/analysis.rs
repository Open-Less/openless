//! Per-input acoustic features. No device, routing, or output state lives here.
use super::{FrameMetrics, FRAME_SAMPLES};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::LazyLock;

/// 20 ms overlapping analysis window (previous 10 ms + current 10 ms).
const ANALYSIS_WINDOW: usize = 320;
/// Zero-padded FFT size (16 kHz / 512 = 31.25 Hz per bin).
const FFT_SIZE: usize = 512;
/// Number of 2 ms sub-blocks per 10 ms frame for cross-channel lag analysis.
const SUB_ENV_PER_FRAME: usize = 5;
const SUB_ENV_SAMPLES: usize = FRAME_SAMPLES / SUB_ENV_PER_FRAME; // 32 samples = 2 ms
/// 250 ms of 2 ms envelope history for echo/bleed lag cross-correlation.
const SUB_ENV_HISTORY_LEN: usize = 125;
/// 400 ms of 10 ms speech-band envelope history for modulation depth / reverb.
const MOD_HISTORY_LEN: usize = 40;

pub(super) struct SpeechAnalysis {
    prev_frame: [f32; FRAME_SAMPLES],
    hp_prev_in: f32,
    hp_prev_out: f32,
    frames_seen: u64,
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
}

impl Default for SpeechAnalysis {
    fn default() -> Self {
        Self {
            prev_frame: [0.0; FRAME_SAMPLES],
            hp_prev_in: 0.0,
            hp_prev_out: 0.0,
            frames_seen: 0,
            noise_floor_rms: 1e-4,
            min_floor_window: VecDeque::with_capacity(200),
            prev_frame_rms: 0.0,
            fast_env: 0.0,
            slow_env: 0.0,
            mod_history: VecDeque::with_capacity(MOD_HISTORY_LEN),
            sub_env_history: VecDeque::with_capacity(SUB_ENV_HISTORY_LEN),
            prev_spectrum_norm: [0.0; 104],
            spectral_flux_ema: 0.15,
        }
    }
}

impl SpeechAnalysis {
    pub(super) fn envelope(&self) -> &[f32] {
        // analyze_frame makes the envelope contiguous once per input, so
        // pairwise correlation can borrow slices without copying either side.
        self.sub_env_history.as_slices().0
    }

    pub(super) fn analyze_frame(&mut self, frame: &[f32; FRAME_SAMPLES]) -> FrameMetrics {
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
        static HANN: LazyLock<[f32; ANALYSIS_WINDOW]> = LazyLock::new(|| {
            std::array::from_fn(|i| {
                0.5 * (1.0 - (2.0 * PI * i as f32 / (ANALYSIS_WINDOW - 1) as f32).cos())
            })
        });
        for i in 0..ANALYSIS_WINDOW {
            re[i] = window[i] * HANN[i];
        }
        fft_in_place(&mut re, &mut im);

        // Sum of squared coefficients for a symmetric Hann window.
        let hann_energy = 0.375 * (ANALYSIS_WINDOW - 1) as f32;
        let scale = 2.0 / (FFT_SIZE as f32 * hann_energy);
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
            (20.0 * ((speech_rms + 1e-6) / (self.noise_floor_rms + 1e-6)).log10()).clamp(0.0, 36.0)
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
        let tail_clarity =
            (1.0 - ((reverb_tail_ratio - 1.15) / 1.1).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let clarity = (0.42 * presence_clarity + 0.38 * modulation_clarity + 0.20 * tail_clarity)
            .clamp(0.0, 1.0);

        // Combined frame score (gain-invariant via SNR + clarity + speech likelihood).
        let norm_snr = (snr_db / 26.0).clamp(0.0, 1.2);
        let raw_score =
            (speech_prob * (0.58 * norm_snr + 0.42 * clarity) - transient_penalty).max(0.0);

        self.sub_env_history.make_contiguous();
        self.prev_frame = *frame;
        self.frames_seen += 1;
        FrameMetrics {
            speech_rms,
            snr_db,
            speech_prob,
            clarity,
            raw_score,
        }
    }
}

/// Detect whether one channel's 2 ms speech-band envelope is a delayed echo/bleed
/// copy of another channel (lags 4 ms .. 44 ms).
pub(super) fn detect_lagging_bleed(
    env_a: &[f32],
    env_b: &[f32],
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
    // Histories are made contiguous once per channel before the pair loop.
    let a = &env_a[env_a.len() - len..];
    let b = &env_b[env_b.len() - len..];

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

    let r_zero = corr_at(a, b, 0);
    let mut best_b_lags_a = 0.0f32;
    let mut best_a_lags_b = 0.0f32;
    for lag in MIN_LAG..=MAX_LAG {
        let r_ba = corr_at(a, b, lag);
        if r_ba > best_b_lags_a {
            best_b_lags_a = r_ba;
        }
        let r_ab = corr_at(b, a, lag);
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
