//! Local, real-time multi-room Smart Microphone selector.
//!
//! Concurrently evaluates multiple participating microphone inputs in memory
//! during user-initiated recording and emits only the winning 16 kHz mono
//! speech stream into the existing recognition/archiving pipeline.
//!
//! Each decision consumes one tick on a shared timeline. A lagging input
//! cannot replay ticks that another microphone already supplied.

use std::collections::VecDeque;
use std::f32::consts::PI;
#[path = "smart_mic/analysis.rs"]
mod analysis;
use analysis::{detect_lagging_bleed, SpeechAnalysis};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::audio::DICTATION_SAMPLE_RATE;
use crate::audio_dsp::SpeechResampler;
use crate::domains::MicrophoneDevice;

pub const SMART_MIC_SAMPLE_RATE: u32 = DICTATION_SAMPLE_RATE;
/// 10 ms frame at 16 kHz.
pub const FRAME_SAMPLES: usize = 160;
/// 100 ms lookahead window so speech onsets are never clipped and switching
/// never produces gaps or duplicates.
pub const LOOKAHEAD_FRAMES: usize = 10;
/// Max extra frames a fast/healthy channel can accumulate before advancing
/// past a lagging/stalled peer (40 ms max wait).
const MAX_LEAD_FRAMES: usize = 4;
/// Consecutive missed 10 ms ticks before a silent/stalled peer is marked
/// disconnected (600 ms).
const STALL_TIMEOUT_FRAMES: usize = 60;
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

#[derive(Debug, Default)]
struct FrameMetrics {
    speech_rms: f32,
    snr_db: f32,
    speech_prob: f32,
    clarity: f32,
    raw_score: f32,
}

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
    mono: Vec<f32>,
    resample_scratch: Vec<f32>,
    resampled_pending: VecDeque<f32>,
    lookahead: VecDeque<BufferedFrame>,
    analysis: SpeechAnalysis,
    // Missing ticks already emitted by another input, and the opposite
    // case where a later-starting device has no samples for the prefix.
    missed_ticks: usize,
    starts_in: usize,

    // Decision smoothing & gentle loudness matching
    ema_score: f32,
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
            mono: Vec::new(),
            resample_scratch: Vec::with_capacity(FRAME_SAMPLES * 2),
            resampled_pending: VecDeque::with_capacity(FRAME_SAMPLES * 4),
            lookahead: VecDeque::with_capacity(LOOKAHEAD_FRAMES + MAX_LEAD_FRAMES),
            analysis: SpeechAnalysis::default(),
            missed_ticks: 0,
            starts_in: 0,
            ema_score: 0.0,
            hangover_frames: 0,
            echo_penalty_ema: 0.0,
            speech_rms_ema: TARGET_SPEECH_RMS,
            level_gain: 1.0,
        }
    }

    fn push_raw(&mut self, samples: &[f32], channels: usize, sample_rate: u32) {
        if samples.len() < channels {
            return;
        }
        self.mono.clear();
        self.mono
            .extend(samples.chunks_exact(channels).map(|frame| {
                frame
                    .iter()
                    .filter(|x| x.is_finite())
                    .map(|x| x.clamp(-1., 1.))
                    .sum::<f32>()
                    / channels as f32
            }));
        if self.input_rate != sample_rate {
            self.flush_resampler();
            self.input_rate = sample_rate;
            self.resampler = (sample_rate != SMART_MIC_SAMPLE_RATE)
                .then(|| SpeechResampler::new(sample_rate, SMART_MIC_SAMPLE_RATE));
        }
        if let Some(resampler) = &mut self.resampler {
            resampler.push_into(&self.mono, false, &mut self.resample_scratch);
            self.resampled_pending
                .extend(self.resample_scratch.drain(..));
            self.mono.clear();
        } else {
            self.resampled_pending.extend(self.mono.drain(..));
        }
    }

    fn flush_resampler(&mut self) {
        if let Some(mut resampler) = self.resampler.take() {
            resampler.push_into(&[], true, &mut self.resample_scratch);
            self.resampled_pending
                .extend(self.resample_scratch.drain(..));
        }
    }

    fn ready(&self) -> bool {
        self.starts_in == 0 && !self.lookahead.is_empty()
    }

    fn queue_tick(&mut self, analyze: bool) {
        let frame = std::array::from_fn(|_| self.resampled_pending.pop_front().unwrap());
        if self.missed_ticks > 0 {
            self.missed_ticks -= 1;
            return;
        }
        let metrics = if analyze {
            self.analysis.analyze_frame(&frame)
        } else {
            FrameMetrics::default()
        };
        self.lookahead.push_back(BufferedFrame {
            samples: frame,
            metrics,
        });
    }

    fn disconnect(&mut self) {
        self.healthy = false;
        self.lookahead.clear();
        self.resampled_pending.clear();
        self.resampler = None;
        self.analysis = SpeechAnalysis::default();
        self.mono.clear();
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

#[derive(Default)]
struct DecisionBuffers {
    healthy: Vec<usize>,
    summaries: Vec<LookaheadSummary>,
    penalties: Vec<f32>,
}

/// Real-time multi-microphone speech selector and seamless audio router.
pub struct SmartMicMixer {
    channels: Vec<ChannelState>,
    origin: Option<Instant>,
    all_open_at: Instant,
    scratch: DecisionBuffers,
    total_attempted: usize,
    partial_open_failed: bool,
    had_disconnect: bool,
    active_index: usize,
    emitted_samples: u64,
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
        let initial_active = specs.iter().position(|spec| spec.is_preferred).unwrap_or(0);
        let opened_count = specs.len();
        let channels = specs.into_iter().map(ChannelState::new).collect();
        let total_attempted = total_attempted.max(opened_count);
        let partial_open_failed = total_attempted > opened_count && opened_count > 0;
        let mut mixer = Self {
            channels,
            origin: None,
            all_open_at: Instant::now(),
            scratch: DecisionBuffers {
                healthy: Vec::with_capacity(opened_count),
                summaries: vec![LookaheadSummary::default(); opened_count],
                penalties: vec![0.; opened_count],
            },
            total_attempted,
            partial_open_failed,
            had_disconnect: false,
            active_index: initial_active,
            emitted_samples: 0,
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
        self.emitted_samples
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

    /// Time of the next selected sample, before lookahead and DSP delay.
    pub fn output_time(&self) -> Option<Instant> {
        self.sample_time(self.emitted_samples)
    }

    /// Timestamp on the selected timeline. Resolve after pushing the input:
    /// a first callback can move the origin until the first sample is emitted.
    pub fn sample_time(&self, index: u64) -> Option<Instant> {
        self.origin.map(|start| {
            start + Duration::from_secs_f64(index as f64 / SMART_MIC_SAMPLE_RATE as f64)
        })
    }

    /// Native inputs start sequentially. Anchor the first callback of each
    /// device to the capture clock, then follow its sample count to avoid
    /// turning callback scheduling jitter into duplicated/skipped ticks.
    pub fn push_frame_at(
        &mut self,
        channel_id: usize,
        samples: &[f32],
        channels: usize,
        sample_rate: u32,
        captured_at: Instant,
    ) -> SmartMicOutput {
        if channels == 0
            || sample_rate == 0
            || samples.len() < channels
            || !self.channels.get(channel_id).is_some_and(|ch| ch.healthy)
        {
            return SmartMicOutput::default();
        }
        let first = self.channels[channel_id].input_rate == 0;
        let mut start = *self.origin.get_or_insert(captured_at);
        if first && captured_at < start && self.emitted_samples == 0 {
            // A longer native buffer can arrive later but start earlier.
            // Shift only the channels which have already supplied audio.
            let shift = ((start.duration_since(captured_at).as_millis() + 5) / 10) as usize;
            for peer in &mut self.channels {
                if peer.input_rate != 0 {
                    peer.starts_in = peer.starts_in.saturating_add(shift);
                }
            }
            start = captured_at;
            self.origin = Some(start);
        }
        if first && self.emitted_samples != 0 {
            let next = self
                .output_time()
                .expect("timestamped input set the origin");
            if captured_at < next {
                // Never move the clock behind audio already handed to ASR.
                // Skip complete native frames before downmixing/resampling.
                let late = next.duration_since(captured_at).as_nanos();
                let skip = (late * sample_rate as u128 + 500_000_000) / 1_000_000_000;
                if skip >= (samples.len() / channels) as u128 {
                    return SmartMicOutput::default();
                }
                self.channels[channel_id].missed_ticks = 0;
                return self.push_frame(
                    channel_id,
                    &samples[skip as usize * channels..],
                    channels,
                    sample_rate,
                );
            }
        }
        let ch = &self.channels[channel_id];
        if ch.input_rate == 0 || ch.missed_ticks > 0 {
            let elapsed_ticks =
                ((captured_at.saturating_duration_since(start).as_millis() + 5) / 10) as usize;
            let emitted = (self.emitted_samples / FRAME_SAMPLES as u64) as usize;
            let other_ticks = self
                .channels
                .iter()
                .filter(|c| c.healthy)
                .map(|c| c.lookahead.len())
                .max()
                .unwrap_or(0);
            let ch = &mut self.channels[channel_id];
            ch.missed_ticks = ch.missed_ticks.min(emitted.saturating_sub(elapsed_ticks));
            ch.starts_in = elapsed_ticks.saturating_sub(emitted).min(other_ticks);
        }
        self.push_frame(channel_id, samples, channels, sample_rate)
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
        let mut output = SmartMicOutput::default();
        if !self.channels.get(channel_id).is_some_and(|ch| ch.healthy)
            || channels == 0
            || sample_rate == 0
        {
            return output;
        }
        // Drain incrementally even for large native callbacks. Overwriting the
        // front of a full queue loses the onset before we can score it.
        let chunk_size = (sample_rate as usize / 100).max(1).saturating_mul(channels);
        for chunk in samples.chunks(chunk_size) {
            self.channels[channel_id].push_raw(chunk, channels, sample_rate);
            while self.channels[channel_id].resampled_pending.len() >= FRAME_SAMPLES {
                let analyze = self.healthy_count() > 1;
                self.channels[channel_id].queue_tick(analyze);
                self.drain_ready(&mut output, false);
            }
        }
        self.maybe_attach_status(&mut output);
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
        ch.disconnect();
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
        let mut output = SmartMicOutput::default();
        let analyze = self.healthy_count() > 1;
        for ch in self.channels.iter_mut().filter(|ch| ch.healthy) {
            ch.flush_resampler();
            while ch.resampled_pending.len() >= FRAME_SAMPLES {
                ch.queue_tick(analyze);
            }
        }
        self.drain_ready(&mut output, true);
        // Only the active input owns the fractional last tick. Never pad it
        // or append another room's residual samples.
        if let Some(ch) = self
            .channels
            .get_mut(self.active_index)
            .filter(|ch| ch.healthy && ch.missed_ticks == 0)
        {
            self.emitted_samples += ch.resampled_pending.len() as u64;
            output
                .samples
                .extend(ch.resampled_pending.drain(..).map(|s| {
                    if analyze {
                        soft_limit(s * ch.level_gain)
                    } else {
                        s
                    }
                }));
        }
        for ch in &mut self.channels {
            ch.resampled_pending.clear();
        }
        self.maybe_attach_status(&mut output);
        output
    }

    /// Drop the resampler history as well as complete and partial ticks.
    pub fn cancel(&mut self) {
        for ch in &mut self.channels {
            ch.disconnect();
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
        let mut buffers = std::mem::take(&mut self.scratch);
        let healthy_indices = &mut buffers.healthy;
        healthy_indices.clear();
        healthy_indices.extend(
            self.channels
                .iter()
                .enumerate()
                .filter_map(|(i, ch)| ch.healthy.then_some(i)),
        );
        loop {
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
                self.emitted_samples += FRAME_SAMPLES as u64;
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

            if !healthy_indices.iter().any(|&i| self.channels[i].ready()) {
                // A peer owning the prefix was unplugged before it could be emitted.
                for &i in healthy_indices.iter() {
                    self.channels[i].starts_in = 0;
                }
            }
            self.step_multi_mic(
                healthy_indices,
                &mut buffers.summaries,
                &mut buffers.penalties,
                flushing,
                output,
            );
        }
        self.scratch = buffers;
    }

    fn step_multi_mic(
        &mut self,
        active_healthy: &mut Vec<usize>,
        summaries: &mut [LookaheadSummary],
        instant_echo_penalties: &mut [f32],
        flushing: bool,
        output: &mut SmartMicOutput,
    ) {
        if !flushing {
            // Both hosts construct the mixer after opening the streams in
            // sequence. Earlier inputs may already have a backlog. A device
            // without its first callback owes no ticks before that boundary.
            let before_open = self.output_time().is_some_and(|at| at < self.all_open_at);
            active_healthy.retain(|&idx| {
                let ch = &mut self.channels[idx];
                if ch.lookahead.is_empty() && !(before_open && ch.input_rate == 0) {
                    ch.missed_ticks += 1;
                    if ch.missed_ticks >= STALL_TIMEOUT_FRAMES {
                        ch.disconnect();
                        self.had_disconnect = true;
                    }
                }
                ch.healthy
            });
        }
        for &idx in active_healthy.iter() {
            let ch = &self.channels[idx];
            summaries[idx] = if ch.ready() {
                ch.lookahead_summary()
            } else {
                LookaheadSummary::default()
            };
        }
        instant_echo_penalties.fill(0.);

        // 3. Cross-channel acoustic bleed / echo lag suppression.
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
                    self.channels[i].analysis.envelope(),
                    self.channels[j].analysis.envelope(),
                    i,
                    j,
                ) {
                    let leading = if lagging == i { j } else { i };
                    let s_lead = summaries[leading];
                    let s_lag = summaries[lagging];
                    // If the lagging channel is dramatically cleaner (+12 dB SNR and much
                    // higher clarity), assume OS USB buffer offset rather than acoustic echo.
                    let usb_offset_override = s_lag.mean_snr_db > s_lead.mean_snr_db + 12.0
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
        for &idx in active_healthy.iter() {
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
            if s.speech_frames >= 4 {
                ch.hangover_frames = SPEECH_HANGOVER_FRAMES;
            } else {
                ch.hangover_frames = ch.hangover_frames.saturating_sub(1);
            }
        }

        // 5. Decide winning channel for this timeline tick.
        let previous_active = self.active_index;
        let next_active = self.choose_winner(active_healthy, summaries);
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

        for &idx in active_healthy.iter() {
            if self.channels[idx].starts_in > 0 {
                self.channels[idx].starts_in -= 1;
                continue;
            }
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
            if switched && self.emitted_samples != 0 {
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
            self.emitted_samples += FRAME_SAMPLES as u64;
        }
    }

    fn choose_winner(&mut self, healthy: &[usize], summaries: &[LookaheadSummary]) -> usize {
        // Pick the best healthy channel that actually has data queued.
        let mut best_idx = self.active_index;
        let mut best_score = -1.0f32;
        for &idx in healthy {
            if !self.channels[idx].ready() {
                continue;
            }
            let score = self.channels[idx].ema_score;
            if score > best_score {
                best_score = score;
                best_idx = idx;
            }
        }

        // If the active channel has no queued frame (e.g. lagging/flushing), switch cleanly.
        if !self.channels[self.active_index].ready() {
            return best_idx;
        }

        // On the very first emitted frame, immediately lock onto any clearly speaking room
        // observed inside the 100 ms lookahead so the beginning of speech is never clipped!
        if self.emitted_samples == 0 {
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
        if max_speech_frames < 4 {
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
        if self.last_published_status.as_ref().is_some_and(|last| {
            last.healthy_count == self.healthy_count()
                && last.active_device.as_deref() == self.active_device_name()
        }) {
            return;
        }
        let status = self.current_status();
        self.last_published_status = Some(status.clone());
        output.status_update = Some(status);
    }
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

#[cfg(test)]
#[path = "smart_mic_tests.rs"]
mod tests;
