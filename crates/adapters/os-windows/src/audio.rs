use cpal::{Device, Host, traits::HostTrait};
use openless_dictation_contract::AudioError;
use openless_os_common::audio::{Audio, Cpal, Endpoints, Route, Source, native_error};

struct Wasapi;
impl Endpoints for Wasapi {
    fn prepare(&self, device: Device, _: Source) -> Result<Device, AudioError> {
        device.snapshot_endpoint().map_err(native_error)
    }
    fn reference(&self, host: &Host) -> Result<Route, AudioError> {
        Ok(Route::Loopback(self.output(host)?))
    }
    fn output(&self, host: &Host) -> Result<Device, AudioError> {
        host.default_output_device()
            .ok_or(AudioError::DeviceLost)?
            .snapshot_endpoint()
            .map_err(native_error)
    }
}

pub fn audio(microphone: Option<String>) -> Audio {
    Audio::new(Cpal::new(Wasapi, microphone))
}
