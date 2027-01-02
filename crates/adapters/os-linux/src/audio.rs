use cpal::{Device, Host, platform::DeviceInner, traits::HostTrait};
use openless_dictation_contract::AudioError;
use openless_os_common::audio::{Audio, Cpal, Endpoints, Route, Source, native_error};

struct Linux;
impl Endpoints for Linux {
    fn is_monitor(&self, device: &Device) -> bool {
        match device.as_inner() {
            DeviceInner::PipeWire(node) => node.is_playback_monitor(),
            DeviceInner::PulseAudio(node) => node.is_playback_monitor(),
            _ => false,
        }
    }
    fn prepare(&self, mut device: Device, source: Source) -> Result<Device, AudioError> {
        if let DeviceInner::PipeWire(node) = device.as_inner_mut() {
            node.set_passive(source != Source::Microphone);
        }
        Ok(device)
    }
    fn reference(&self, host: &Host) -> Result<Route, AudioError> {
        let source = host
            .input_devices()
            .map_err(native_error)?
            .find(|d| self.is_monitor(d))
            .ok_or(AudioError::DeviceLost)?;
        Ok(Route::Input(self.prepare(source, Source::Reference)?))
    }
}

pub fn audio(microphone: Option<String>) -> Audio {
    Audio::new(Cpal::new(Linux, microphone))
}
