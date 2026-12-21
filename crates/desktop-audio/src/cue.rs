//! Desktop chimes share the same envelope, sample cache and playback lifetime.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CueTone {
    pub freq_hz: f32,
    pub start_ms: f32,
    pub duration_ms: f32,
    pub peak_gain: f32,
}

const START: [CueTone; 2] = [
    CueTone {
        freq_hz: 880.0,
        start_ms: 0.0,
        duration_ms: 130.0,
        peak_gain: 0.16,
    },
    CueTone {
        freq_hz: 1108.73,
        start_ms: 95.0,
        duration_ms: 170.0,
        peak_gain: 0.18,
    },
];
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn stop() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn play_start() {
    play(START);
}

pub fn play(tones: impl AsRef<[CueTone]> + Send + 'static) {
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    if let Err(error) = thread::Builder::new()
        .name("openless-cue".into())
        .spawn(move || {
            if let Err(error) = output(tones.as_ref(), generation) {
                log::debug!("[audio-cue] {error}");
            }
        })
    {
        log::debug!("[audio-cue] {error}");
    }
}

#[cfg(target_os = "linux")]
pub fn terminal_start_cue() -> Result<(), String> {
    output(&START, GENERATION.fetch_add(1, Ordering::Relaxed) + 1)
}

fn render(tones: &[CueTone], rate: u32) -> Arc<[f32]> {
    const FLOOR: f32 = 0.0001;
    let sr = rate as f32;
    let length = tones
        .iter()
        .map(|t| t.start_ms + t.duration_ms)
        .fold(0.0, f32::max);
    let mut samples = vec![0.0; (length / 1000.0 * sr).ceil() as usize];
    for tone in tones {
        let offset = (tone.start_ms / 1000.0 * sr).round() as usize;
        let duration = tone.duration_ms / 1000.0;
        let attack = duration.min(0.005);
        let decay = (duration - attack).max(f32::EPSILON);
        for (index, sample) in samples.iter_mut().skip(offset).enumerate() {
            let time = index as f32 / sr;
            if time >= duration {
                break;
            }
            let gain = if time < attack {
                FLOOR * (tone.peak_gain / FLOOR).powf(time / attack)
            } else {
                tone.peak_gain * (FLOOR / tone.peak_gain).powf((time - attack) / decay)
            };
            *sample += (std::f32::consts::TAU * tone.freq_hz * time).sin() * gain;
        }
    }
    samples.into()
}

fn samples(tones: &[CueTone], rate: u32) -> Arc<[f32]> {
    if tones != START {
        return render(tones, rate);
    }
    static CACHE: Mutex<Option<(u32, Arc<[f32]>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_rate, pcm)) = &*cache {
        if *cached_rate == rate {
            return pcm.clone();
        }
    }
    let pcm = render(tones, rate);
    *cache = Some((rate, pcm.clone()));
    pcm
}

fn output(tones: &[CueTone], generation: u64) -> Result<(), String> {
    if GENERATION.load(Ordering::Relaxed) != generation {
        return Ok(());
    }
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("No audio output")?;
    let device = crate::session_device(device).map_err(|error| error.to_string())?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let channels = usize::from(supported.channels()).max(1);
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    let pcm = samples(tones, rate);
    if pcm.is_empty() || GENERATION.load(Ordering::Relaxed) != generation {
        return Ok(());
    }
    let done = Arc::new(AtomicBool::new(false));
    let build = |format| {
        macro_rules! stream {
            ($ty:ty) => {{
                let mut offset = 0;
                let pcm = pcm.clone();
                let worker = thread::current();
                let done = done.clone();
                device.build_output_stream(
                    config,
                    move |data: &mut [$ty], _: &cpal::OutputCallbackInfo| {
                        use cpal::Sample;
                        // Wait for the callback after the last buffer before closing the device.
                        if offset == pcm.len() || GENERATION.load(Ordering::Relaxed) != generation {
                            data.fill(<$ty>::EQUILIBRIUM);
                            if !done.swap(true, Ordering::Release) {
                                worker.unpark();
                            }
                            return;
                        }
                        for frame in data.chunks_mut(channels) {
                            let Some(&value) = pcm.get(offset) else {
                                frame.fill(<$ty>::EQUILIBRIUM);
                                continue;
                            };
                            frame.fill(<$ty>::from_sample(value));
                            offset += 1;
                        }
                    },
                    |error| log::debug!("[audio-cue] {error}"),
                    None,
                )
            }};
        }
        match format {
            cpal::SampleFormat::I16 => stream!(i16),
            cpal::SampleFormat::U16 => stream!(u16),
            cpal::SampleFormat::I24 => stream!(cpal::I24),
            cpal::SampleFormat::I32 => stream!(i32),
            cpal::SampleFormat::F64 => stream!(f64),
            _ => stream!(f32),
        }
    };
    let stream = build(format)
        .or_else(|error| {
            if format == cpal::SampleFormat::F32 {
                Err(error)
            } else {
                build(cpal::SampleFormat::F32)
            }
        })
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !done.load(Ordering::Acquire) {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err("Audio output timed out".into());
        };
        thread::park_timeout(remaining);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_chime_is_bounded_and_reuses_samples_at_the_device_rate() {
        let pcm = samples(&START, 48_000);
        assert_eq!(pcm.len(), 12_720);
        assert!(Arc::ptr_eq(&pcm, &samples(&START, 48_000)));
        let peak = pcm.iter().fold(0.0f32, |max, s| max.max(s.abs()));
        assert!((0.16..=0.34).contains(&peak));
        assert_eq!(pcm[0], 0.0);
        assert!(pcm.last().unwrap().abs() < 0.001);
        assert_eq!(samples(&START, 44_100).len(), 11_687);
    }
}
