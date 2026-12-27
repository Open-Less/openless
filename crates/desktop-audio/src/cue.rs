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

// A hands-free caller waits for this full signal before speaking.
const HANDS_FREE: [CueTone; 2] = [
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
// Ordinary dictation waits for the DAC to drain before it can open the
// microphone. Preserve the two pitches and their attack, shorten the tail.
const START: [CueTone; 2] = [
    CueTone {
        duration_ms: 60.0,
        ..HANDS_FREE[0]
    },
    CueTone {
        start_ms: 40.0,
        duration_ms: 60.0,
        ..HANDS_FREE[1]
    },
];

static PLAYING: AtomicU64 = AtomicU64::new(0);
/// Hot standby must not feed our feedback tones into voice activity detection.
pub fn playing() -> bool {
    PLAYING.load(Ordering::Acquire) != 0
}

struct Playing;
impl Drop for Playing {
    fn drop(&mut self) {
        PLAYING.fetch_sub(1, Ordering::Release);
    }
}

const CUE_LIMIT: Duration = Duration::from_secs(2);
const DRAIN_PAD: Duration = Duration::from_millis(35);
const CUE_TIMEOUT: &str = "Audio output timed out";

/// Stop an incidental preview without touching a live recording's start cue.
pub fn stop() {
    crate::session::stop_preview();
}

pub fn play_start() {
    play(START);
}

pub fn play(tones: impl AsRef<[CueTone]> + Send + 'static) {
    let Some(playback) = crate::session::preview() else {
        return;
    };
    if let Err(error) = thread::Builder::new()
        .name("openless-cue-preview".into())
        .spawn(move || {
            let result = output(tones.as_ref(), playback.cancel.clone());
            drop(playback);
            if let Err(error) = result {
                log::debug!("[audio-cue] {error}");
            }
        })
    {
        log::debug!("[audio-cue] {error}");
    }
}

pub(crate) fn before_capture(
    playback: crate::session::Playback<'static>,
    cue: openless_domain::recording::StartCue,
    cancelled: &impl Fn() -> bool,
) -> Result<(), crate::StartError> {
    use openless_domain::recording::StartCue;
    let tones = match cue {
        StartCue::Off => return Ok(()),
        StartCue::Optional => &START,
        StartCue::Required => &HANDS_FREE,
    };
    play_and_wait(playback, cancelled, CUE_LIMIT, move |cancel| {
        output(tones, cancel)
    })
}

pub(crate) fn play_and_wait(
    playback: crate::session::Playback<'static>,
    cancelled: &impl Fn() -> bool,
    limit: Duration,
    run: impl FnOnce(Arc<AtomicBool>) -> Result<(), String> + Send + 'static,
) -> Result<(), crate::StartError> {
    use crate::StartError;
    use std::sync::mpsc::{sync_channel, RecvTimeoutError};
    let (tx, rx) = sync_channel(1);
    let cancel = playback.cancel.clone();
    let worker = thread::Builder::new()
        .name("openless-cue-start".into())
        .spawn(move || {
            let result = run(playback.cancel.clone());
            drop(playback);
            let _ = tx.send(result);
        })
        .map_err(|error| StartError::Cue(error.to_string()))?;
    let deadline = Instant::now() + limit;
    loop {
        let is_cancelled = cancelled();
        if is_cancelled || Instant::now() >= deadline {
            cancel.store(true, Ordering::Release);
            worker.thread().unpark();
            return Err(if is_cancelled {
                StartError::Cancelled
            } else {
                StartError::Cue(CUE_TIMEOUT.into())
            });
        }
        match rx.recv_timeout(Duration::from_millis(8)) {
            Ok(result) => return result.map_err(StartError::Cue),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(StartError::Cue("Playback stopped".into()))
            }
        }
    }
}

fn drain_time(latency: Duration, frames: usize, rate: u32) -> Duration {
    latency.min(CUE_LIMIT) + Duration::from_secs_f64(frames as f64 / rate.max(1) as f64) + DRAIN_PAD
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
    if tones != START && tones != HANDS_FREE {
        return render(tones, rate);
    }
    static CACHE: Mutex<Option<(u32, Arc<[f32]>)>> = Mutex::new(None);
    static HANDS_FREE_CACHE: Mutex<Option<(u32, Arc<[f32]>)>> = Mutex::new(None);
    let slot = if tones == START {
        &CACHE
    } else {
        &HANDS_FREE_CACHE
    };
    let mut cache = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_rate, pcm)) = &*cache {
        if *cached_rate == rate {
            return pcm.clone();
        }
    }
    let pcm = render(tones, rate);
    *cache = Some((rate, pcm.clone()));
    pcm
}

fn output(tones: &[CueTone], cancel: Arc<AtomicBool>) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let host = cpal::default_host();
    let device = host.default_output_device();
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let device = device.ok_or("No audio output")?;
    let device = crate::session_device(device);
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let device = device.map_err(|error| error.to_string())?;
    let supported = device.default_output_config();
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let supported = supported.map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let channels = usize::from(supported.channels()).max(1);
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    let pcm = samples(tones, rate);
    if pcm.is_empty() || cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let origin = Instant::now();
    let drain_until = Arc::new(AtomicU64::new(0));
    let failed = Arc::new(AtomicBool::new(false));
    let build = |format| {
        macro_rules! stream {
            ($ty:ty) => {{
                let mut offset = 0;
                let pcm = pcm.clone();
                let worker = thread::current();
                let drain_until = Arc::clone(&drain_until);
                let failed = Arc::clone(&failed);
                let cancel = Arc::clone(&cancel);
                let error_worker = worker.clone();
                device.build_output_stream(
                    config,
                    move |data: &mut [$ty], info: &cpal::OutputCallbackInfo| {
                        use cpal::Sample;
                        data.fill(<$ty>::EQUILIBRIUM);
                        if offset == pcm.len() || cancel.load(Ordering::Acquire) {
                            return;
                        }
                        let frames = (data.len() / channels).min(pcm.len() - offset);
                        for (frame, value) in data.chunks_exact_mut(channels).zip(&pcm[offset..]) {
                            frame.fill(<$ty>::from_sample(*value));
                        }
                        offset += frames;
                        if offset == pcm.len() {
                            // A submitted buffer has not necessarily reached the DAC.
                            // Wait for the estimated last audible frame plus a short tail.
                            let timestamp = info.timestamp();
                            let latency = timestamp.playback.duration_since(timestamp.callback);
                            let deadline = origin.elapsed() + drain_time(latency, frames, rate);
                            drain_until.store(deadline.as_nanos() as u64, Ordering::Release);
                            worker.unpark();
                        }
                    },
                    move |error| {
                        if crate::stream_has_failed(&error) {
                            failed.store(true, Ordering::Release);
                            error_worker.unpark();
                        }
                    },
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
    let stream = match build(format) {
        Ok(stream) => stream,
        Err(_) if cancel.load(Ordering::Acquire) => return Ok(()),
        Err(error) if format == cpal::SampleFormat::F32 => return Err(error.to_string()),
        Err(_) => build(cpal::SampleFormat::F32).map_err(|e| e.to_string())?,
    };
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    PLAYING.fetch_add(1, Ordering::AcqRel);
    let _playing = Playing;
    stream.play().map_err(|e| e.to_string())?;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        if failed.load(Ordering::Acquire) {
            return Err("Audio output failed".into());
        }
        let until = drain_until.load(Ordering::Acquire);
        let elapsed = origin.elapsed();
        if until != 0 && elapsed >= Duration::from_nanos(until) {
            return Ok(());
        }
        if elapsed >= CUE_LIMIT {
            return Err("Audio output timed out".into());
        }
        thread::park_timeout(Duration::from_millis(8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drain_includes_the_queued_hardware_latency_and_last_partial_buffer() {
        let queued = Duration::from_millis(65);
        assert_eq!(drain_time(queued, 480, 48_000), Duration::from_millis(110));
        assert_eq!(
            drain_time(Duration::ZERO, 441, 44_100),
            Duration::from_millis(45)
        );
    }

    #[test]
    fn start_chime_is_bounded_and_reuses_samples_at_the_device_rate() {
        let pcm = samples(&START, 48_000);
        assert_eq!(pcm.len(), 4_800);
        assert!(Arc::ptr_eq(&pcm, &samples(&START, 48_000)));
        let peak = pcm.iter().fold(0.0f32, |max, s| max.max(s.abs()));
        assert!((0.16..=0.34).contains(&peak));
        assert_eq!(pcm[0], 0.0);
        assert!(pcm.last().unwrap().abs() < 0.001);
        assert_eq!(samples(&START, 44_100).len(), 4_410);
    }

    #[test]
    fn short_feedback_keeps_both_attacks_and_never_shortens_the_required_cue() {
        for (rate, required_len) in [(48_000, 12_720), (44_100, 11_687)] {
            // Test envelopes without evicting another test's cached device rate.
            let ordinary = render(&START, rate);
            let required = render(&HANDS_FREE, rate);
            assert_eq!(required.len(), required_len);
            assert_eq!(ordinary.len() * 10, rate as usize);
            for tone in START {
                let start = (tone.start_ms * rate as f32 / 1_000.) as usize;
                let attack = &ordinary[start..start + rate as usize / 100];
                assert!(attack
                    .iter()
                    .any(|sample| sample.abs() > tone.peak_gain * 0.80));
            }
            assert_eq!(
                drain_time(Duration::ZERO, ordinary.len(), rate),
                Duration::from_millis(135)
            );
        }
    }

    #[test]
    fn pre_cancelled_output_never_opens_the_default_speaker() {
        output(&START, Arc::new(AtomicBool::new(true))).unwrap();
    }
}
