//! Session-frozen speech enhancement, adapted from MicYou's 48 kHz DSP chain.
use crate::shared_types::NumericSetting;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoiseReduction {
    Off,
    #[default]
    Rnnoise,
    Purevox,
    Spectral,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AecMode {
    #[default]
    Off,
    Light,
    Model,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioDspStage {
    /// Requires playback reference samples.
    AcousticEchoCancellation,
    NoiseReduction,
    Dereverb,
    Equalizer,
    Amplifier,
    Agc,
    Vad,
}

impl AudioDspStage {
    fn name(self) -> &'static str {
        match self {
            Self::AcousticEchoCancellation => "AEC",
            Self::NoiseReduction => "NoiseReduction",
            Self::Dereverb => "Dereverb",
            Self::Equalizer => "Equalizer",
            Self::Amplifier => "Amplifier",
            Self::Agc => "AGC",
            Self::Vad => "VAD",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioDspConfig {
    #[serde(default, deserialize_with = "deserialize_aec_mode")]
    pub aec_mode: AecMode,
    pub noise_reduction: NoiseReduction,
    pub noise_strength: u8,
    pub gain_db: i8,
    pub agc_enabled: bool,
    /// Target peak envelope as a percentage of full scale.
    pub agc_target: u8,
    pub agc_attack: u8,
    pub agc_decay: u8,
    pub vad_enabled: bool,
    pub vad_threshold_db: i8,
    /// Optional comb filter, not a learned room dereverberation model.
    pub dereverb_level: u8,
    pub equalizer_enabled: bool,
    pub equalizer_preamp_db: i8,
    pub equalizer_bands_db: [i8; 10],
    /// Older saved chains omit the echo canceller.
    #[serde(
        default = "default_processing_order",
        deserialize_with = "deserialize_processing_order"
    )]
    pub processing_order: [AudioDspStage; 7],
    /// Android AudioRecord effects. Other hosts ignore these local choices.
    pub android_aec_enabled: bool,
    pub android_noise_suppression_enabled: bool,
    pub android_agc_enabled: bool,
}

fn default_processing_order() -> [AudioDspStage; 7] {
    AudioDspConfig::default().processing_order
}

fn deserialize_processing_order<'de, D>(
    deserializer: D,
) -> Result<[AudioDspStage; 7], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let stored = Vec::<AudioDspStage>::deserialize(deserializer)?;
    let defaults = default_processing_order();
    if stored.len() == defaults.len() - 1 && !stored.contains(&AudioDspStage::AcousticEchoCancellation)
    {
        let mut order = [AudioDspStage::AcousticEchoCancellation; 7];
        for (slot, stage) in stored.into_iter().enumerate() {
            order[slot + 1] = stage;
        }
        return Ok(order);
    }
    let mut order = defaults;
    for (slot, stage) in order.iter_mut().enumerate() {
        *stage = stored.get(slot).copied().unwrap_or(defaults[slot]);
    }
    Ok(order)
}

/// Legacy `aecEnabled: true` selects the lightweight filter.
fn deserialize_aec_mode<'de, D>(deserializer: D) -> Result<AecMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Mode(AecMode),
        Enabled(bool),
    }
    Ok(match Wire::deserialize(deserializer)? {
        Wire::Mode(mode) => mode,
        Wire::Enabled(true) => AecMode::Light,
        Wire::Enabled(false) => AecMode::Off,
    })
}

impl Default for AudioDspConfig {
    fn default() -> Self {
        use AudioDspStage::*;
        Self {
            aec_mode: AecMode::Off,
            noise_reduction: crate::audio_dsp::NoiseReduction::Rnnoise,
            noise_strength: 80,
            gain_db: 0,
            agc_enabled: true,
            agc_target: 35,
            agc_attack: 50,
            agc_decay: 50,
            vad_enabled: false,
            vad_threshold_db: -50,
            dereverb_level: 0,
            equalizer_enabled: false,
            equalizer_preamp_db: 0,
            equalizer_bands_db: [0; 10],
            processing_order: [
                AcousticEchoCancellation,
                NoiseReduction,
                Dereverb,
                Equalizer,
                Amplifier,
                Agc,
                Vad,
            ],
            android_aec_enabled: false,
            android_noise_suppression_enabled: false,
            android_agc_enabled: false,
        }
    }
}

#[derive(Deserialize)]
struct EqualizerCatalog {
    frequencies: [String; 10],
    presets: Vec<(String, [i8; 10])>,
}

static EQUALIZER: LazyLock<EqualizerCatalog> =
    LazyLock::new(|| serde_json::from_str(include_str!("equalizer.json")).expect("audio presets"));

#[derive(Clone, Copy, Debug)]
pub enum StageDirection {
    Earlier,
    Later,
}

/// A valid adjacent move can be applied to the latest order at click time.
#[derive(Clone, Copy, Debug)]
pub struct StageMove {
    from: usize,
    to: usize,
}

impl StageMove {
    pub fn apply(self, config: &AudioDspConfig) -> [AudioDspStage; 7] {
        let mut order = config.processing_order;
        order.swap(self.from, self.to);
        order
    }
}

impl AudioDspConfig {
    pub const NOISE_STRENGTH: NumericSetting<u8> = NumericSetting::new("noiseStrength", 0, 100);
    pub const GAIN_DB: NumericSetting<i8> = NumericSetting::new("gainDb", -50, 50);
    pub const AGC_TARGET: NumericSetting<u8> = NumericSetting::new("agcTarget", 0, 100);
    pub const AGC_ATTACK: NumericSetting<u8> = NumericSetting::new("agcAttack", 1, 100);
    pub const AGC_DECAY: NumericSetting<u8> = NumericSetting::new("agcDecay", 1, 100);
    pub const VAD_THRESHOLD_DB: NumericSetting<i8> = NumericSetting::new("vadThresholdDb", -100, 0);
    pub const DEREVERB_LEVEL: NumericSetting<u8> = NumericSetting::new("dereverbLevel", 0, 100);
    pub const EQUALIZER_PREAMP_DB: NumericSetting<i8> =
        NumericSetting::new("equalizerPreampDb", -20, 20);
    pub const EQUALIZER_BANDS_DB: NumericSetting<i8> =
        NumericSetting::new("equalizerBandsDb", -15, 15);

    pub fn stage_move(&self, from: usize, direction: StageDirection) -> Option<StageMove> {
        self.processing_order.get(from)?;
        let to = match direction {
            StageDirection::Earlier => from.checked_sub(1)?,
            StageDirection::Later => from + 1,
        };
        self.processing_order.get(to)?;
        Some(StageMove { from, to })
    }

    pub fn equalizer_presets(&self) -> impl Iterator<Item = (&'static str, bool)> + '_ {
        EQUALIZER
            .presets
            .iter()
            .map(|(name, bands)| (name.as_str(), *bands == self.equalizer_bands_db))
    }

    pub fn preset_bands(index: usize) -> Option<[i8; 10]> {
        EQUALIZER.presets.get(index).map(|(_, bands)| *bands)
    }

    pub fn equalizer_bands(&self) -> impl Iterator<Item = (&'static str, i8)> {
        EQUALIZER
            .frequencies
            .iter()
            .map(String::as_str)
            .zip(self.equalizer_bands_db)
    }

    pub fn normalized(mut self) -> Self {
        self.noise_strength = Self::NOISE_STRENGTH.clamp(self.noise_strength);
        self.gain_db = Self::GAIN_DB.clamp(self.gain_db);
        self.agc_target = Self::AGC_TARGET.clamp(self.agc_target);
        self.agc_attack = Self::AGC_ATTACK.clamp(self.agc_attack);
        self.agc_decay = Self::AGC_DECAY.clamp(self.agc_decay);
        self.vad_threshold_db = Self::VAD_THRESHOLD_DB.clamp(self.vad_threshold_db);
        self.dereverb_level = Self::DEREVERB_LEVEL.clamp(self.dereverb_level);
        self.equalizer_preamp_db = Self::EQUALIZER_PREAMP_DB.clamp(self.equalizer_preamp_db);
        self.equalizer_bands_db = self
            .equalizer_bands_db
            .map(|gain| Self::EQUALIZER_BANDS_DB.clamp(gain));
        if self
            .processing_order
            .iter()
            .enumerate()
            .any(|(i, stage)| self.processing_order[..i].contains(stage))
        {
            self.processing_order = Self::default().processing_order;
        }
        self
    }

    pub(crate) fn model_delay(self) -> usize {
        if self.noise_strength > 0
            && matches!(
                self.noise_reduction,
                NoiseReduction::Rnnoise | NoiseReduction::Purevox
            )
        {
            480
        } else {
            0
        }
    }

    pub(crate) fn settings(self) -> micyou_dsp::AudioDspSettings {
        let c = self.normalized();
        micyou_dsp::AudioDspSettings {
            aec_enabled: matches!(c.aec_mode, AecMode::Model),
            gain: c.gain_db as f32,
            ns_enabled: c.noise_reduction != NoiseReduction::Off && c.noise_strength > 0,
            ns_type: match c.noise_reduction {
                NoiseReduction::Purevox => "PureVox",
                NoiseReduction::Spectral => "Speexdsp",
                _ => "RNNoise",
            }
            .into(),
            ns_intensity: c.noise_strength as f32,
            dereverb_enabled: c.dereverb_level > 0,
            dereverb_level: c.dereverb_level as f32,
            agc_enabled: c.agc_enabled,
            agc_target: c.agc_target as f32 / 100.0 * 32767.0,
            agc_attack: c.agc_attack as f32,
            agc_decay: c.agc_decay as f32,
            vad_enabled: c.vad_enabled,
            vad_threshold: c.vad_threshold_db as f32,
            equalizer: micyou_dsp::EqualizerConfig {
                enabled: c.equalizer_enabled,
                pre_amp: c.equalizer_preamp_db as f32,
                gains: c.equalizer_bands_db.map(f32::from).to_vec(),
            },
            processing_chain: c.processing_order.map(|stage| stage.name().into()).to_vec(),
        }
    }
}

/// A streaming windowed-sinc resampler. Integer positions avoid callback-size
/// dependent phase drift; lookahead is flushed once at the end of a session.
pub(crate) struct SpeechResampler {
    source_rate: u32,
    target_rate: u32,
    samples: std::collections::VecDeque<f32>,
    base: i64,
    total: u64,
    emitted: u64,
    kernels: Vec<ResampleKernel>,
}

struct ResampleKernel {
    weights: [f64; 48],
    sum: f64,
}

impl SpeechResampler {
    const HALF: i64 = 24;

    pub fn new(source_rate: u32, target_rate: u32) -> Self {
        let mut a = source_rate;
        let mut b = target_rate;
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let phases = target_rate / a;
        let kernels = if phases <= 1024 {
            (0..phases)
                .map(|phase| Self::kernel(source_rate, target_rate, phase as f64 / phases as f64))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            source_rate,
            target_rate,
            samples: Default::default(),
            base: 0,
            total: 0,
            emitted: 0,
            kernels,
        }
    }

    fn kernel(source_rate: u32, target_rate: u32, fraction: f64) -> ResampleKernel {
        let cutoff = (target_rate as f64 / source_rate as f64).min(1.0) * 0.94;
        let weights = std::array::from_fn(|tap| {
            let distance = tap as f64 - Self::HALF as f64 + 1.0 - fraction;
            let x = std::f64::consts::PI * distance * cutoff;
            let sinc = if x.abs() < 1e-12 { 1.0 } else { x.sin() / x };
            let window = 0.5 + 0.5 * (std::f64::consts::PI * distance / Self::HALF as f64).cos();
            sinc * window * cutoff
        });
        ResampleKernel {
            sum: weights.iter().sum(),
            weights,
        }
    }

    /// Resample into caller-owned storage without per-frame allocations.
    pub fn push_into(&mut self, samples: &[f32], finish: bool, output: &mut Vec<f32>) {
        self.samples
            .extend(samples.iter().map(|s| if s.is_finite() { *s } else { 0.0 }));
        self.total += samples.len() as u64;
        let limit = (self.total * self.target_rate as u64).div_ceil(self.source_rate as u64);
        while self.emitted < limit {
            let numerator = self.emitted * self.source_rate as u64;
            let center = (numerator / self.target_rate as u64) as i64;
            if !finish && center + Self::HALF >= self.total as i64 {
                break;
            }
            let fraction = (numerator % self.target_rate as u64) as f64 / self.target_rate as f64;
            let uncached;
            let kernel = if self.kernels.is_empty() {
                uncached = Self::kernel(self.source_rate, self.target_rate, fraction);
                &uncached
            } else {
                let phase = ((numerator % self.target_rate as u64) * self.kernels.len() as u64
                    / self.target_rate as u64) as usize;
                &self.kernels[phase]
            };
            let mut value = 0.0;
            for (tap, weight) in kernel.weights.iter().enumerate() {
                let index = center - Self::HALF + 1 + tap as i64;
                let sample = if index >= self.base && index < self.total as i64 {
                    self.samples[(index - self.base) as usize] as f64
                } else {
                    0.0
                };
                value += sample * weight;
            }
            output.push((value / kernel.sum) as f32);
            self.emitted += 1;
        }
        let next_center = (self.emitted * self.source_rate as u64 / self.target_rate as u64) as i64;
        let retain_from = (next_center - Self::HALF).max(0);
        let discard = (retain_from - self.base).max(0) as usize;
        let discard = discard.min(self.samples.len());
        self.samples.drain(..discard);
        self.base += discard as i64;
    }
}

#[cfg(test)]
mod resampler_tests {
    use super::SpeechResampler;

    #[test]
    fn cached_phases_match_the_original_sinc_and_bound_unusual_clocks() {
        let input: Vec<f32> = (0..997).map(|i| (i as f32 * 0.037).sin() * 0.3).collect();
        for (source, target) in [
            (16_000, 48_000),
            (48_000, 16_000),
            (44_100, 48_000),
            (48_000, 48_000),
            (48_001, 48_000),
        ] {
            let mut resampler = SpeechResampler::new(source, target);
            assert!(resampler.kernels.len() <= 1024);
            if source == 48_001 {
                assert!(resampler.kernels.is_empty());
            }
            let mut actual = Vec::new();
            for block in input.chunks(71) {
                resampler.push_into(block, false, &mut actual);
            }
            resampler.push_into(&[], true, &mut actual);
            assert_eq!(
                actual.len(),
                (input.len() as u64 * target as u64).div_ceil(source as u64) as usize
            );
            for (i, sample) in actual.iter().enumerate() {
                let numerator = i as u64 * source as u64;
                let center = (numerator / target as u64) as i64;
                let fraction = (numerator % target as u64) as f64 / target as f64;
                let cutoff = (target as f64 / source as f64).min(1.0) * 0.94;
                let (mut value, mut sum) = (0.0, 0.0);
                for tap in center - 23..=center + 24 {
                    let distance = (tap - center) as f64 - fraction;
                    let x = std::f64::consts::PI * distance * cutoff;
                    let sinc = if x.abs() < 1e-12 { 1.0 } else { x.sin() / x };
                    let weight = sinc
                        * (0.5 + 0.5 * (std::f64::consts::PI * distance / 24.0).cos())
                        * cutoff;
                    value += input.get(tap as usize).copied().unwrap_or(0.0) as f64 * weight;
                    sum += weight;
                }
                assert!(
                    (*sample as f64 - value / sum).abs() < 1e-7,
                    "clock {source}/{target}, sample {i}"
                );
            }
        }
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn dsp_controls_match_the_saved_field_names_and_normalization_limits() {
        use AudioDspConfig as Config;
        let raw = serde_json::json!({
            "noiseStrength": 255,
            "gainDb": -51,
            "agcTarget": 255,
            "agcAttack": 0,
            "agcDecay": 101,
            "vadThresholdDb": -101,
            "dereverbLevel": 255,
            "equalizerPreampDb": 100,
            "equalizerBandsDb": [-16,16,0,1,2,3,4,5,6,7]
        });
        let config: Config = serde_json::from_value(raw).unwrap();
        let saved = serde_json::to_value(config.normalized()).unwrap();
        assert_eq!(saved[Config::NOISE_STRENGTH.field], 100);
        assert_eq!(saved[Config::GAIN_DB.field], -50);
        assert_eq!(saved[Config::AGC_TARGET.field], 100);
        assert_eq!(saved[Config::AGC_ATTACK.field], 1);
        assert_eq!(saved[Config::AGC_DECAY.field], 100);
        assert_eq!(saved[Config::VAD_THRESHOLD_DB.field], -100);
        assert_eq!(saved[Config::DEREVERB_LEVEL.field], 100);
        assert_eq!(saved[Config::EQUALIZER_PREAMP_DB.field], 20);
        assert_eq!(
            saved[Config::EQUALIZER_BANDS_DB.field],
            serde_json::json!([-15, 15, 0, 1, 2, 3, 4, 5, 6, 7])
        );
        assert_eq!(Config::GAIN_DB.values(), -50..=50);
        assert_eq!(Config::AGC_ATTACK.values(), 1..=100);
        assert_eq!(Config::AGC_DECAY.values(), 1..=100);
        assert_eq!(Config::VAD_THRESHOLD_DB.values(), -100..=0);
        assert_eq!(Config::EQUALIZER_PREAMP_DB.values(), -20..=20);
        assert_eq!(Config::EQUALIZER_BANDS_DB.values(), -15..=15);
        for level in [
            Config::NOISE_STRENGTH,
            Config::AGC_TARGET,
            Config::DEREVERB_LEVEL,
        ] {
            assert_eq!(level.values(), 0..=100);
        }
    }

    #[test]
    fn stage_moves_reject_edges_and_preserve_intervening_reorders() {
        use AudioDspStage::*;
        use StageDirection::*;
        let original = AudioDspConfig::default();
        assert!(original.stage_move(0, Earlier).is_none());
        assert!(original.stage_move(6, Later).is_none());
        assert!(original.stage_move(usize::MAX, Later).is_none());
        let delayed = original.stage_move(2, Earlier).unwrap();
        let mut current = original;
        current.processing_order = original.stage_move(5, Later).unwrap().apply(&original);
        current.processing_order = delayed.apply(&current);
        assert_eq!(
            current.processing_order,
            [
                AcousticEchoCancellation,
                Dereverb,
                NoiseReduction,
                Equalizer,
                Amplifier,
                Vad,
                Agc
            ]
        );
        assert_eq!(current.normalized(), current);
    }

    #[test]
    fn equalizer_presets_preserve_band_order_and_leave_custom_values_unselected() {
        let mut config = AudioDspConfig::default();
        assert_eq!(
            config.equalizer_presets().collect::<Vec<_>>(),
            [
                ("normal", true),
                ("brightVocal", false),
                ("deepVoice", false),
                ("podcast", false),
                ("vocalClarity", false),
                ("warmVocal", false)
            ]
        );
        assert!(AudioDspConfig::preset_bands(6).is_none());
        config.equalizer_bands_db = AudioDspConfig::preset_bands(3).unwrap();
        assert_eq!(config.equalizer_bands_db, [2, 3, 2, 0, -1, -1, 1, 2, 3, 2]);
        assert_eq!(
            config.equalizer_presets().find(|p| p.1),
            Some(("podcast", true))
        );
        assert_eq!(config.equalizer_bands().next(), Some(("31 Hz", 2)));
        assert_eq!(config.equalizer_bands().last(), Some(("16 kHz", 2)));
        config.equalizer_bands_db[0] = -15;
        assert!(config.equalizer_presets().all(|p| !p.1));
    }
}
