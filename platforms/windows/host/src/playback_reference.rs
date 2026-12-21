use super::{capture_time, RecorderError};
use openless_core::ReferenceAudioBuffer;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
pub(super) struct PlaybackReference(cpal::Stream);
impl Drop for PlaybackReference {
    fn drop(&mut self) {
        use cpal::traits::StreamTrait;
        if let Err(error) = self.0.pause() {
            log::warn!("[recorder] echo reference pause failed: {error}");
        }
    }
}

pub(super) fn start(
    stop: &Arc<AtomicBool>,
) -> Result<(PlaybackReference, Arc<ReferenceAudioBuffer>), RecorderError> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| RecorderError::EngineFailed("no playback output device".into()))?;
    let device = openless_desktop_audio::session_device(device)
        .map_err(|error| RecorderError::EngineFailed(format!("echo reference output: {error}")))?;
    let supported = device
        .default_output_config()
        .map_err(|e| RecorderError::EngineFailed(format!("echo reference output format: {e}")))?;
    let config = supported.config();
    let channels = config.channels as usize;
    let reference = Arc::new(ReferenceAudioBuffer::new(config.sample_rate));
    macro_rules! stream {
        ($t:ty,$convert:expr) => {{
            let reference = Arc::clone(&reference);
            let error_reference = Arc::clone(&reference);
            let stop = Arc::clone(stop);
            device.build_input_stream(
                config,
                move |data: &[$t], info| {
                    let captured_at = capture_time(info);
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    let samples = data.iter().copied().map($convert).collect::<Vec<f32>>();
                    reference.push_interleaved_at(&samples, channels, captured_at);
                },
                move |error| {
                    if openless_desktop_audio::reference_is_discontinuous(&error) {
                            error_reference.invalidate();
                        }
                    log::warn!("[recorder] echo reference stream error: {error}");
                },
                None,
            )
        }};
    }
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => stream!(f32, |s: f32| s),
        cpal::SampleFormat::F64 => stream!(f64, |s: f64| s as f32),
        cpal::SampleFormat::I24 => stream!(cpal::I24, |s: cpal::I24| {
            <f32 as cpal::Sample>::from_sample(s)
        }),
        cpal::SampleFormat::U24 => stream!(cpal::U24, |s: cpal::U24| {
            <f32 as cpal::Sample>::from_sample(s)
        }),
        cpal::SampleFormat::I16 => stream!(i16, |s: i16| s as f32 / i16::MAX as f32),
        cpal::SampleFormat::I32 => stream!(i32, |s: i32| s as f32 / i32::MAX as f32),
        cpal::SampleFormat::I64 => stream!(i64, |s: i64| (s as f64 / i64::MAX as f64) as f32),
        cpal::SampleFormat::U8 => stream!(u8, |s: u8| (s as f32 - 128.0) / 128.0),
        cpal::SampleFormat::U16 => stream!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0),
        cpal::SampleFormat::U32 => stream!(u32, |s: u32| (s as f64 / u32::MAX as f64 * 2.0 - 1.0)
            as f32),
        cpal::SampleFormat::U64 => stream!(u64, |s: u64| (s as f64 / u64::MAX as f64 * 2.0 - 1.0)
            as f32),
        cpal::SampleFormat::I8 => stream!(i8, |s: i8| s as f32 / i8::MAX as f32),
        _ => {
            return Err(RecorderError::EngineFailed(
                "unsupported playback reference sample format".into(),
            ))
        }
    }
    .map_err(super::classify_build_stream_err)?;
    stream
        .play()
        .map_err(|e| RecorderError::EngineFailed(format!("start playback reference: {e}")))?;
    Ok((PlaybackReference(stream), reference))
}
