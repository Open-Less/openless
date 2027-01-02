use cpal::{Host, traits::DeviceTrait};
use openless_dictation_contract::AudioError;
use openless_os_common::audio::{Audio, Cpal, Endpoints, Route};

struct CoreAudio;
impl Endpoints for CoreAudio {
    fn reference(&self, host: &Host) -> Result<Route, AudioError> {
        let device = self.output(host)?;
        // CPAL opens the microphone side of a duplex device in preference to a tap.
        if device.supports_input() {
            return Err(AudioError::UnsupportedFormat);
        }
        Ok(Route::Loopback(device))
    }
}

pub fn audio(microphone: Option<String>) -> Audio {
    Audio::new(Cpal::new(CoreAudio, microphone))
}
