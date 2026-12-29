use super::Session;
use crate::input::{
    classify_input_error, device_name, select_input_device, start_native_input, InputError,
};
use cpal::{
    traits::{DeviceTrait, StreamTrait},
    Sample, SampleFormat,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

fn rms<T>(samples: &[T], convert: impl Fn(&T) -> f32) -> f32 {
    if samples.is_empty() {
        return 0.;
    }
    let energy = samples
        .iter()
        .map(convert)
        .map(|x| {
            if x.is_finite() {
                x.clamp(-1., 1.).powi(2)
            } else {
                0.
            }
        })
        .sum::<f32>();
    (energy / samples.len() as f32).sqrt()
}

impl Session {
    /// A standalone settings meter needs no encoder, DSP, recording archive
    /// or speech service. Never display a different device under a saved name.
    pub fn listen_native(&self, preferred: Option<&str>) -> Result<(), InputError> {
        let device = select_input_device(&cpal::default_host(), preferred)?;
        if preferred.is_some_and(|name| device_name(&device).ok().as_deref() != Some(name)) {
            return Err(InputError::NoInputDevice);
        }
        let (stream, failed) = start_native_input(&device, |config| {
            if self.cancelled() {
                return Err(InputError::Cancelled);
            }
            let failed = Arc::new(AtomicBool::new(false));
            let failed_for_callback = failed.clone();
            let source = self.clone();
            let on_error = move |error| {
                if crate::stream_has_failed(&error) {
                    failed_for_callback.store(true, Ordering::Release);
                }
            };
            macro_rules! build {
                ($ty:ty) => {
                    device.build_input_stream::<$ty, _, _>(
                        config.config(),
                        move |samples, _| {
                            source.publish(rms(samples, |x| f32::from_sample(*x)));
                        },
                        on_error,
                        None,
                    )
                };
            }
            let stream = match config.sample_format() {
                SampleFormat::F32 => build!(f32),
                SampleFormat::F64 => build!(f64),
                SampleFormat::I8 => build!(i8),
                SampleFormat::I16 => build!(i16),
                SampleFormat::I24 => build!(cpal::I24),
                SampleFormat::I32 => build!(i32),
                SampleFormat::I64 => build!(i64),
                SampleFormat::U8 => build!(u8),
                SampleFormat::U16 => build!(u16),
                SampleFormat::U24 => build!(cpal::U24),
                SampleFormat::U32 => build!(u32),
                SampleFormat::U64 => build!(u64),
                format => {
                    return Err(InputError::EngineFailed(format!(
                        "unsupported input: {format}"
                    )))
                }
            }
            .map_err(|e| classify_input_error("build microphone preview", e))?;
            // Pair the cancellation check with the capture gate before the
            // driver can begin streaming, even if play itself races a hotkey.
            self.0.listening.store(true, Ordering::Release);
            if self.cancelled() {
                return Err(InputError::Cancelled);
            }
            stream
                .play()
                .map_err(|e| classify_input_error("play microphone preview", e))?;
            Ok((stream, failed))
        })?;
        let result = self.listen(|| !failed.load(Ordering::Acquire));
        let _ = stream.pause();
        drop(stream);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_uses_real_pcm_and_does_not_cancel_opposite_channels() {
        assert_eq!(rms(&[] as &[f32], |x| *x), 0.);
        assert_eq!(rms(&[0.25, -0.25], |x| *x), 0.25);
        assert_eq!(rms(&[0., f32::NAN, f32::INFINITY, -2.], |x| *x), 0.5);
        assert_eq!(rms(&[-16384i16, 16384], |x| f32::from_sample(*x)), 0.5);
        assert_eq!(rms(&[32768u16], |x| f32::from_sample(*x)), 0.);
    }
}
