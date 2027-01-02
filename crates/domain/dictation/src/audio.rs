use crate::Settings;
use crate::dsp;
use openless_dictation_contract::*;
use openless_values::{AudioFrame, NormalizedPcm};
use std::collections::VecDeque;

pub(crate) const RATE: usize = 16_000;
const BLOCK: usize = RATE / 100;

pub fn wav(data: &NormalizedPcm) -> Result<Vec<u8>, AudioError> {
    let bytes = u32::try_from(data.0.len())
        .ok()
        .and_then(|n| n.checked_mul(2))
        .filter(|n| *n <= u32::MAX - 36)
        .ok_or(AudioError::UnsupportedFormat)?;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((bytes + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend((RATE as u32).to_le_bytes());
    out.extend((2 * RATE as u32).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(data.0.iter().flat_map(|value| value.to_le_bytes()));
    Ok(out)
}

#[derive(Default)]
struct Converter {
    format: Option<(u32, u16)>,
    previous: Option<u64>,
    phase: u32,
    sum: f64,
}

impl Converter {
    // Integrate the interleaved source over exact output sample intervals.
    // Carry fractional frames across callbacks, including non-integer rate ratios.
    fn convert(&mut self, frame: AudioFrame) -> Result<Vec<f32>, AudioError> {
        let rate = frame.sample_rate.get();
        let channels = frame.channels.get();
        if !(8000..=384000).contains(&rate)
            || !frame.samples.len().is_multiple_of(channels as usize)
            || frame.samples.iter().any(|s| !s.is_finite())
            || self.format.is_some_and(|f| f != (rate, channels))
        {
            return Err(AudioError::UnsupportedFormat);
        }
        if frame.discontinuity
            || self
                .previous
                .is_some_and(|prev| prev.checked_add(1) != Some(frame.sequence.0))
        {
            return Err(AudioError::Interrupted);
        }
        self.format = Some((rate, channels));
        self.previous = Some(frame.sequence.0);
        let mut samples = Vec::new();
        for input in frame.samples.chunks_exact(channels as usize) {
            let mono =
                input.iter().map(|&x| x.clamp(-1., 1.) as f64).sum::<f64>() / f64::from(channels);
            let mut span = RATE as u32;
            while span > 0 {
                let width = span.min(rate - self.phase);
                self.phase += width;
                span -= width;
                self.sum += mono * f64::from(width);
                if self.phase == rate {
                    samples.push((self.sum / f64::from(rate)) as f32);
                    self.phase = 0;
                    self.sum = 0.;
                }
            }
        }
        Ok(samples)
    }
}

/// Continuous downmix and resampling for TTS, exports and retained recordings.
#[derive(Default)]
pub struct Normalizer(Converter);

impl Normalizer {
    pub fn push(&mut self, frame: AudioFrame) -> Result<NormalizedPcm, AudioError> {
        self.0.convert(frame).map(|samples| {
            NormalizedPcm(
                samples
                    .into_iter()
                    .map(|v| (v * 32768.).round() as i16)
                    .collect(),
            )
        })
    }

    pub fn finish(self) -> NormalizedPcm {
        let mut tail = Vec::new();
        if self.0.phase > 0 {
            tail.push((self.0.sum / f64::from(self.0.phase) * 32768.).round() as i16);
        }
        NormalizedPcm(tail)
    }
}

#[derive(Default)]
struct Reference {
    converter: Converter,
    samples: VecDeque<(u64, f32)>,
    gain: f32,
}

fn index(frame: &AudioFrame) -> u64 {
    frame.timestamp.0 / 62_500
}

impl Reference {
    fn queue(&mut self, frame: AudioFrame) -> Result<(), AudioError> {
        let start = index(&frame);
        if frame.discontinuity {
            *self = Self::default();
            return self.queue(AudioFrame {
                discontinuity: false,
                ..frame
            });
        }
        if self.samples.back().is_some_and(|(at, _)| *at > start) {
            return Err(AudioError::Interrupted);
        }
        for (i, s) in self.converter.convert(frame)?.into_iter().enumerate() {
            if self.samples.len() == RATE * 2 {
                self.samples.pop_front();
            }
            self.samples.push_back((start + i as u64, s));
        }
        Ok(())
    }

    fn suppress(&mut self, at: u64, signal: f32) -> f32 {
        while self.samples.front().is_some_and(|(t, _)| *t < at) {
            self.samples.pop_front();
        }
        let Some(&(time, reference)) = self.samples.front() else {
            return signal;
        };
        if time != at || reference.abs() < 0.001 {
            return signal;
        }
        let residual = signal - reference * self.gain;
        // Freeze adaptation during louder near-end speech.
        if signal.abs() < 2.5 * reference.abs() {
            self.gain = (self.gain
                + 0.12 * reference * residual / (reference * reference + 0.00001))
                .clamp(-2., 2.);
        }
        residual
    }
}

#[derive(Default)]
pub(crate) struct Capture {
    processor: dsp::Processor,
    mic: Converter,
    echo: Reference,
    pcm: VecDeque<i16>,
    speech_blocks: usize,
    silent_blocks: usize,
    blocks: usize,
    block_samples: usize,
    energy: f64,
    pub speech: bool,
    phrase: bool,
    pub level: u16,
    pub stop: bool,
    pub cancel: bool,
}

fn level(energy: f64, n: usize) -> u16 {
    (4000. * (energy / n.max(1) as f64).sqrt())
        .round()
        .min(1000.) as u16
}

impl Capture {
    pub fn reference(&mut self, frame: AudioFrame) -> Result<(), AudioError> {
        self.echo.queue(frame)
    }
    pub fn push(
        &mut self,
        frame: AudioFrame,
        settings: &Settings,
        voice: bool,
        host: Option<(openless_values::SessionId, &dyn CaptureEffects, bool)>,
    ) -> Result<(), AudioError> {
        let start = index(&frame);
        let (sequence, timestamp) = (frame.sequence, frame.timestamp);
        let mut samples = self.mic.convert(frame)?;
        let d = &settings.dsp;
        for &stage in &d.order {
            match stage {
                DspStage::Echo if settings.echo_cancellation && d.aec_mode != AecMode::Model => {
                    for (i, value) in samples.iter_mut().enumerate() {
                        *value = self.echo.suppress(start + i as u64, *value)
                    }
                }
                DspStage::Noise
                    if settings.noise_reduction && d.noise_reduction == NoiseAlgorithm::Off =>
                {
                    for value in &mut samples {
                        if value.abs() < 0.003 {
                            *value = 0.
                        }
                    }
                }
                DspStage::Echo if settings.echo_cancellation => {
                    let (id, host, _) = host.ok_or(AudioError::UnsupportedFormat)?;
                    let mut pcm = samples.iter().copied().map(dsp::pcm).collect::<Vec<_>>();
                    let mut reference = vec![0; pcm.len()];
                    while let Some(&(at, v)) = self.echo.samples.front() {
                        if at >= start.saturating_add(pcm.len() as u64) {
                            break;
                        }
                        self.echo.samples.pop_front();
                        if at >= start {
                            reference[(at - start) as usize] = dsp::pcm(v)
                        }
                    }
                    host.cancel_echo(id, &reference, &mut pcm)?;
                    for (dest, s) in samples.iter_mut().zip(pcm) {
                        *dest = f32::from(s) / 32768.
                    }
                }
                DspStage::Noise if settings.noise_reduction => {
                    let (id, host, _) = host.ok_or(AudioError::UnsupportedFormat)?;
                    let mut pcm = samples.iter().copied().map(dsp::pcm).collect::<Vec<_>>();
                    match host.filter(id, d.noise_reduction, d.noise_strength, &mut pcm) {
                        // Keep the unmodified input when a migrated model is unavailable.
                        Err(AudioError::UnsupportedFormat)
                            if matches!(
                                d.noise_reduction,
                                NoiseAlgorithm::Rnnoise | NoiseAlgorithm::Purevox
                            ) =>
                        {
                            continue;
                        }
                        result => result?,
                    }
                    for (dest, s) in samples.iter_mut().zip(pcm) {
                        *dest = f32::from(s) / 32768.
                    }
                }
                _ => self.processor.stage(stage, d, &mut samples),
            }
        }
        if let Some((id, host, true)) = host
            && !samples.is_empty()
        {
            host.archive(
                id,
                true,
                AudioFrame {
                    sequence,
                    timestamp,
                    sample_rate: 16000.try_into().unwrap(),
                    channels: std::num::NonZeroU16::MIN,
                    samples: samples.clone(),
                    discontinuity: false,
                },
            )?;
        }
        let mut energy = 0.;
        let mut count = 0;
        for value in samples {
            let power = f64::from(value).powi(2);
            self.pcm.push_back((value * 32768.).round() as i16);
            // Bound the backlog while a previous window is in flight.
            // Stable transcription explicitly requests the complete recording.
            if !settings.stable_transcription && self.pcm.len() > RATE * 120 {
                return Err(AudioError::Interrupted);
            }
            self.energy += power;
            self.block_samples += 1;
            energy += power;
            count += 1;
            if self.block_samples == BLOCK {
                let loud = level(self.energy, BLOCK) >= 20;
                self.energy = 0.;
                self.block_samples = 0;
                self.blocks += 1;
                if loud {
                    self.speech_blocks += 1;
                    if self.speech_blocks >= 3 {
                        self.speech = true;
                        self.phrase = true;
                    }
                    self.silent_blocks = 0;
                } else {
                    self.speech_blocks = 0;
                    self.silent_blocks += 1;
                }
                if let Some(ms) = settings.silence_ms.or(voice.then_some(1500)) {
                    self.stop = self.speech && self.silent_blocks >= ms.div_ceil(10) as usize;
                    self.cancel = !self.speech && self.blocks >= 1000;
                    if self.stop || self.cancel {
                        break;
                    }
                }
            }
        }
        self.level = level(energy, count);
        Ok(())
    }

    pub fn finish(&mut self) {
        if self.mic.phase > 0 {
            self.pcm
                .push_back((self.mic.sum / f64::from(self.mic.phase) * 32768.).round() as i16);
            self.mic.phase = 0;
        }
    }
    pub fn window(&mut self, remaining: usize, translate: bool) -> (NormalizedPcm, bool) {
        let n = self.pcm.len().min(remaining);
        let complete = n == remaining || (translate && self.phrase && self.silent_blocks >= 25);
        if complete {
            self.phrase = self.silent_blocks * BLOCK < self.pcm.len() - n;
        }
        (NormalizedPcm(self.pcm.drain(..n).collect()), complete)
    }
    pub fn drain(&mut self) -> NormalizedPcm {
        NormalizedPcm(self.pcm.drain(..).collect())
    }
    pub fn empty(&self) -> bool {
        self.pcm.is_empty()
    }
    pub fn take(
        &mut self,
        seconds: u16,
        finished: bool,
        translating: bool,
    ) -> Option<NormalizedPcm> {
        let max = seconds as usize * RATE;
        let n = self.pcm.len();
        if !finished && translating && self.phrase && self.silent_blocks >= 25 && n <= max {
            self.phrase = false;
            return Some(NormalizedPcm(self.pcm.drain(..).collect()));
        }
        // Keep enough headroom to rebalance an otherwise tiny final chunk.
        if n == 0 || (!finished && n < max + RATE.min(max / 2)) {
            return None;
        }
        let size = if n > max && n < max + RATE.min(max / 2) {
            n.div_ceil(2)
        } else {
            max.min(n)
        };
        self.phrase = self.silent_blocks * BLOCK < n - size;
        Some(NormalizedPcm(self.pcm.drain(..size).collect()))
    }
}
