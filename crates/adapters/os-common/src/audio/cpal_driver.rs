use super::*;
use cpal::{
    Device, ErrorKind, Host, Sample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::time::Duration;

const STARTUP: Option<Duration> = Some(Duration::from_secs(4));

/// An output endpoint opened for input needs its playback format for loopback.
pub enum Route {
    Input(Device),
    Loopback(Device),
}

pub trait Endpoints: Send + Sync {
    fn is_monitor(&self, _: &Device) -> bool {
        false
    }
    fn prepare(&self, device: Device, _: Source) -> Result<Device, AudioError> {
        Ok(device)
    }
    fn reference(&self, host: &Host) -> Result<Route, AudioError>;
    fn output(&self, host: &Host) -> Result<Device, AudioError> {
        host.default_output_device().ok_or(AudioError::DeviceLost)
    }
}

pub fn native_error(error: cpal::Error) -> AudioError {
    match error.kind() {
        ErrorKind::PermissionDenied => AudioError::PermissionDenied,
        ErrorKind::DeviceNotAvailable
        | ErrorKind::DeviceChanged
        | ErrorKind::StreamInvalidated
        | ErrorKind::HostUnavailable => AudioError::DeviceLost,
        ErrorKind::UnsupportedConfig
        | ErrorKind::UnsupportedOperation
        | ErrorKind::InvalidInput => AudioError::UnsupportedFormat,
        _ => AudioError::Interrupted,
    }
}

pub struct Cpal<E> {
    endpoints: E,
    selected: Mutex<Option<String>>,
}

impl<E: Endpoints> Cpal<E> {
    pub fn new(endpoints: E, selected: Option<String>) -> Self {
        Self {
            endpoints,
            selected: Mutex::new(selected),
        }
    }

    fn source(&self, host: &Host, source: Source) -> Result<Route, AudioError> {
        if source == Source::Reference {
            return self.endpoints.reference(host);
        }
        // Never silently substitute another microphone when the selected one disappears.
        let device = match &*self.selected.lock().map_err(|_| AudioError::Interrupted)? {
            Some(id) => host.device_by_id(&id.parse().map_err(native_error)?),
            None => host.default_input_device(),
        }
        .ok_or(AudioError::DeviceLost)?;
        let device = self.endpoints.prepare(device, source)?;
        if self.endpoints.is_monitor(&device) || !device.supports_input() {
            return Err(AudioError::DeviceLost);
        }
        Ok(Route::Input(device))
    }
}

fn report(mut fault: Fault) -> impl FnMut(cpal::Error) + Send {
    move |error| {
        if error.kind() != ErrorKind::RealtimeDenied {
            fault(native_error(error));
        }
    }
}

fn start(stream: Result<cpal::Stream, cpal::Error>) -> Result<Lease, AudioError> {
    let stream = stream.map_err(native_error)?;
    stream.play().map_err(native_error)?;
    Ok(Box::new(stream))
}

fn input<T: SizedSample>(
    device: Device,
    config: cpal::StreamConfig,
    mut input: Input,
    fault: Fault,
) -> Result<Lease, AudioError>
where
    f32: cpal::FromSample<T>,
{
    let (rate, channels) = (config.sample_rate, config.channels);
    start(device.build_input_stream(
        config,
        move |data: &[T], info| {
            let stamp = info.timestamp();
            let latency = stamp.callback.duration_since(stamp.capture);
            let capture = MonotonicTick(crate::now().0.saturating_sub(latency.as_nanos() as u64));
            input.push(
                capture,
                rate,
                channels,
                data.iter().copied().map(f32::from_sample).collect(),
            );
        },
        report(fault),
        STARTUP,
    ))
}

fn output<T: SizedSample + cpal::FromSample<i16>>(
    device: Device,
    config: cpal::StreamConfig,
    mut output: Output,
    fault: Fault,
) -> Result<Lease, AudioError> {
    let (rate, channels) = (config.sample_rate, config.channels);
    start(device.build_output_stream(
        config,
        move |data: &mut [T], _| output.fill(rate, channels, data),
        report(fault),
        STARTUP,
    ))
}

macro_rules! open_stream {
    ($build:ident, $device:ident, $config:ident, $callback:ident, $fault:ident) => {{
        let format = $config.sample_format();
        let config = $config.config();
        match format {
            SampleFormat::F32 => $build::<f32>($device, config, $callback, $fault),
            SampleFormat::F64 => $build::<f64>($device, config, $callback, $fault),
            SampleFormat::I16 => $build::<i16>($device, config, $callback, $fault),
            SampleFormat::U16 => $build::<u16>($device, config, $callback, $fault),
            SampleFormat::I24 => $build::<cpal::I24>($device, config, $callback, $fault),
            SampleFormat::I32 => $build::<i32>($device, config, $callback, $fault),
            _ => Err(AudioError::UnsupportedFormat),
        }
    }};
}

impl<E: Endpoints> Driver for Cpal<E> {
    fn select(&self, id: Option<String>) -> Result<(), AudioError> {
        *self.selected.lock().map_err(|_| AudioError::Interrupted)? = id;
        Ok(())
    }

    fn microphones(&self) -> Result<Vec<Microphone>, AudioError> {
        // A CPAL device can be apartment-bound. Only move stable IDs across threads.
        let host = cpal::default_host();
        let preferred = host
            .default_input_device()
            .and_then(|device| device.id().ok());
        let devices = host.input_devices().map_err(native_error)?;
        Ok(devices
            .filter(|d| !self.endpoints.is_monitor(d))
            .filter_map(|d| {
                let id = d.id().ok()?;
                Some(Microphone {
                    is_default: preferred.as_ref() == Some(&id),
                    id: id.to_string(),
                    name: d.description().ok()?.name().to_owned(),
                })
            })
            .collect())
    }

    fn record(&self, source: Source, samples: Input, fault: Fault) -> Result<Lease, AudioError> {
        let (device, config) = match self.source(&cpal::default_host(), source)? {
            Route::Input(device) => {
                let config = device.default_input_config().map_err(native_error)?;
                (device, config)
            }
            Route::Loopback(device) => {
                let config = device.default_output_config().map_err(native_error)?;
                (device, config)
            }
        };
        open_stream!(input, device, config, samples, fault)
    }

    fn play(&self, samples: Output, fault: Fault) -> Result<Lease, AudioError> {
        let device = self.endpoints.output(&cpal::default_host())?;
        let config = device.default_output_config().map_err(native_error)?;
        open_stream!(output, device, config, samples, fault)
    }
}
