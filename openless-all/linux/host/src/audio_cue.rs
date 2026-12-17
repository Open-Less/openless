#[cfg(target_os = "linux")]
#[path = "../../../app/hosts/audio_cue.rs"]
mod cue;
#[cfg(target_os = "linux")]
pub use cue::{play_start as play_cue_start, stop as play_cue_stop, terminal_start_cue, CueTone};

#[cfg(target_os = "linux")]
fn stream_config(config: &cpal::StreamConfig) -> (u32, cpal::StreamConfig) {
    (config.sample_rate, *config)
}

#[derive(Clone, Copy, Debug)]
pub enum TerminalCue {
    Stop,
    Complete,
    Error,
    Cancel,
}

#[cfg(target_os = "linux")]
pub fn play_terminal_cue(event: TerminalCue) {
    let frequencies: &[f32] = match event {
        TerminalCue::Stop => &[1108.73, 880.0],
        TerminalCue::Complete => &[1320.0],
        TerminalCue::Error => &[330.0, 330.0],
        TerminalCue::Cancel => &[440.0],
    };
    cue::play(
        frequencies
            .iter()
            .enumerate()
            .map(|(i, frequency)| CueTone {
                freq_hz: *frequency,
                start_ms: i as f32 * 110.0,
                duration_ms: 90.0,
                peak_gain: 0.12,
            })
            .collect::<Vec<_>>(),
    );
}

#[cfg(not(target_os = "linux"))]
pub fn play_cue_start() {}
#[cfg(not(target_os = "linux"))]
pub fn play_cue_stop() {}
#[cfg(not(target_os = "linux"))]
pub fn play_terminal_cue(_: TerminalCue) {}
#[cfg(not(target_os = "linux"))]
pub fn terminal_start_cue() -> Result<(), String> {
    Err("Audio cue playback requires Linux".into())
}
