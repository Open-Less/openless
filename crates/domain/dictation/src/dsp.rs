//! Per-session signal history. The capture converter supplies 16 kHz mono.
//! Host-backed filters receive the exact signal at their configured stage.
use super::*;
use std::f32::consts::TAU;

#[derive(Default)]
pub(super) struct Processor {
    filters: [[f32; 2]; 10],
    delayed: std::collections::VecDeque<f32>,
    power: f32,
}

pub(super) fn validate(dsp: &DspSettings) -> bool {
    dsp.order.len() == DspSettings::default().order.len()
        && dsp
            .order
            .iter()
            .enumerate()
            .all(|(i, s)| !dsp.order[..i].contains(s))
        && [
            dsp.noise_strength,
            dsp.dereverb_level,
            dsp.agc_target,
            dsp.agc_attack,
            dsp.agc_decay,
        ]
        .into_iter()
        .all(|n| n <= 100)
        && (-50..=50).contains(&dsp.gain_db)
        && (-120..=0).contains(&dsp.vad_threshold_db)
        && dsp.bands_db.iter().all(|v| (-24..=24).contains(v))
        && (-24..=24).contains(&dsp.equalizer_preamp_db)
}
fn amplitude(db: f32) -> f32 {
    10f32.powf(db / 20.)
}
pub(super) fn pcm(value: f32) -> i16 {
    (value * 32768.).round() as i16
}

impl Processor {
    pub(super) fn stage(&mut self, stage: DspStage, d: &DspSettings, signal: &mut [f32]) {
        match stage {
            DspStage::Gain if d.gain_db != 0 => scale(signal, amplitude(d.gain_db as f32)),
            DspStage::Agc if d.agc_enabled => {
                let target = f32::from(d.agc_target) / 100.;
                let rate = |v: u8| 1. - (-1. / (16. * (1. + f32::from(v)))).exp();
                let attack = rate(d.agc_attack);
                let release = rate(d.agc_decay);
                for value in signal {
                    let p = *value * *value;
                    self.power += (p - self.power) * if p > self.power { attack } else { release };
                    *value *= (target / self.power.sqrt().max(0.001)).clamp(0.1, 8.);
                }
            }
            DspStage::Dereverb if d.dereverb_level > 0 => {
                let amount = f32::from(d.dereverb_level) * 0.005;
                for value in signal {
                    let old = if self.delayed.len() == 320 {
                        self.delayed.pop_front().unwrap()
                    } else {
                        0.
                    };
                    self.delayed.push_back(*value);
                    *value -= old * amount;
                }
            }
            DspStage::Equalizer if d.equalizer_enabled => {
                scale(signal, amplitude(f32::from(d.equalizer_preamp_db)));
                for (i, &gain) in d.bands_db.iter().enumerate() {
                    if gain == 0 {
                        continue;
                    }
                    // Constant-Q peaking biquad in transposed direct form II.
                    let hz = [
                        31.25, 62.5, 125., 250., 500., 1000., 2000., 4000., 6000., 7500.,
                    ][i];
                    let (sin, cos) = (TAU * hz / 16000.).sin_cos();
                    let a = amplitude(f32::from(gain) / 2.);
                    let alpha = sin / (2. * std::f32::consts::SQRT_2);
                    let denominator = 1. + alpha / a;
                    let b0 = (1. + alpha * a) / denominator;
                    let b1 = -2. * cos / denominator;
                    let b2 = (1. - alpha * a) / denominator;
                    let a2 = (1. - alpha / a) / denominator;
                    let state = &mut self.filters[i];
                    for sample in signal.iter_mut() {
                        let out = b0 * *sample + state[0];
                        state[0] = b1 * (*sample - out) + state[1];
                        state[1] = b2 * *sample - a2 * out;
                        *sample = out;
                    }
                }
            }
            DspStage::Vad if d.vad_enabled => {
                let threshold = amplitude(f32::from(d.vad_threshold_db));
                for block in signal.chunks_mut(160) {
                    let power = block.iter().map(|v| v * v).sum::<f32>() / block.len() as f32;
                    if power < threshold * threshold {
                        block.fill(0.)
                    }
                }
            }
            _ => {}
        }
    }
}
fn scale(signal: &mut [f32], gain: f32) {
    for sample in signal {
        *sample *= gain
    }
}
