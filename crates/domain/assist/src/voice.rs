use openless_assist_contract::{AssistError, Prompt};
use openless_dictation_contract::{Gesture, TranscriptUpdate};
use openless_values::SessionId;

/// The application supplies the final hypothesis of each segment from its
/// dictation session. Never mix provisional, incomplete or cross-session text.
pub(crate) fn resolve(prompt: Prompt, voice: &[TranscriptUpdate]) -> Result<String, AssistError> {
    let text = match prompt {
        Prompt::Text(text) => text,
        Prompt::Voice(session) => {
            let mut text = String::new();
            for (index, part) in voice.iter().enumerate() {
                if part.session != session || !part.is_final || part.segment.0 != index as u64 {
                    return Err(AssistError::Cancelled);
                }
                text.push_str(&part.text);
            }
            text
        }
    };
    if text.trim().is_empty() {
        return Err(AssistError::ExecutionFailed);
    }
    Ok(text)
}

#[derive(Debug, PartialEq, Eq)]
pub enum VoiceEffect {
    Start(SessionId),
    Stop(SessionId),
    Cancel(SessionId),
}

#[derive(Default)]
enum Capture {
    #[default]
    Idle,
    Listening(SessionId, Gesture),
    Transcribing(SessionId),
}

#[derive(Default)]
pub struct VoiceControl {
    capture: Capture,
    pressed: bool,
}

impl VoiceControl {
    /// Input is the configured hotkey's activation edge. For DoubleTap the
    /// caller forwards a recognized double tap, not each individual key press.
    pub fn hotkey(
        &mut self,
        session: SessionId,
        gesture: Gesture,
        pressed: bool,
    ) -> Result<Option<VoiceEffect>, AssistError> {
        match self.capture {
            Capture::Listening(active, held) if active != session || held != gesture => {
                return Err(AssistError::Cancelled);
            }
            Capture::Transcribing(_) if pressed => return Err(AssistError::Cancelled),
            _ => {}
        }
        if self.pressed == pressed {
            return Ok(None);
        }
        self.pressed = pressed;
        match self.capture {
            Capture::Idle if pressed => {
                self.capture = Capture::Listening(session, gesture);
                Ok(Some(VoiceEffect::Start(session)))
            }
            Capture::Listening(..) if pressed != (gesture == Gesture::Hold) => {
                self.capture = Capture::Transcribing(session);
                Ok(Some(VoiceEffect::Stop(session)))
            }
            _ => Ok(None),
        }
    }

    pub fn cancel(&mut self, session: SessionId) -> Result<VoiceEffect, AssistError> {
        if !matches!(self.capture, Capture::Listening(id, _) | Capture::Transcribing(id) if id == session)
        {
            return Err(AssistError::Cancelled);
        }
        self.capture = Capture::Idle;
        self.pressed = false;
        Ok(VoiceEffect::Cancel(session))
    }

    pub fn finish(&mut self, updates: &[TranscriptUpdate]) -> Result<String, AssistError> {
        let Capture::Transcribing(session) = self.capture else {
            return Err(AssistError::Cancelled);
        };
        let text = resolve(Prompt::Voice(session), updates)?;
        self.capture = Capture::Idle;
        Ok(text)
    }
}
