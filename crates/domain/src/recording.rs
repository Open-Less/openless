//! Feedback is frozen with the session. Delayed UI events cannot change the
//! policy of the next recording.

pub mod long_recording;
mod pcm;

pub use pcm::{DICTATION_BYTES_PER_MS, DICTATION_SAMPLE_RATE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartCue {
    #[default]
    Off,
    /// Dictation still works if the user has no usable speaker.
    Optional,
    /// A hands-free terminal client relies on this signal before speaking.
    Required,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureFeedback {
    pub cue: StartCue,
    pub mute_output: bool,
}

impl CaptureFeedback {
    pub fn microphone(cue_enabled: bool, mute_output: bool) -> Self {
        Self {
            cue: if cue_enabled {
                StartCue::Optional
            } else {
                StartCue::Off
            },
            mute_output,
        }
    }

    /// Capture may start during shortcut arbitration only when the user opted
    /// into pre-roll and no audible or mute transition must precede the stream.
    pub fn allows_early_capture(self, low_latency: bool) -> bool {
        low_latency && self.cue == StartCue::Off && !self.mute_output
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CaptureStartError {
    Cancelled,
    Busy,
    Cue(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_shortcut_never_opens_the_microphone_before_arbitration() {
        for cue in [StartCue::Off, StartCue::Optional, StartCue::Required] {
            for mute_output in [false, true] {
                let feedback = CaptureFeedback { cue, mute_output };
                assert!(!feedback.allows_early_capture(false));
                assert_eq!(
                    feedback.allows_early_capture(true),
                    cue == StartCue::Off && !mute_output
                );
            }
        }
    }
}
