#[path = "../../../hosts/audio_cue.rs"]
mod cue;
pub use cue::{play_start, stop};

fn stream_config(config: &cpal::StreamConfig) -> (u32, &cpal::StreamConfig) {
    (config.sample_rate.0, config)
}
