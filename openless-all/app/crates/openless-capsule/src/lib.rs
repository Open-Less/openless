pub mod motion;
#[cfg(feature = "picker")]
pub mod picker;
#[cfg(feature = "picker")]
pub mod style_menu;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CapsulePopupState {
    pub reference_count: u32,
    pub reference_notice: Option<String>,
    pub phase: String,
    pub text: String,
    pub audio_level: Option<f32>,
    pub translation_active: bool,
    pub warming: bool,
    pub operating: bool,
    pub inserted_chars: Option<u32>,
    pub selection_polish: bool,
    pub qa: bool,
    pub translation_target: Option<String>,
    pub skip_auto_style: bool,
    pub style_pack_id: Option<String>,
    pub style_pack_name: Option<String>,
    pub smart_mic_device: Option<String>,
    pub smart_mic_fallback: bool,
    pub smart_mic_fallback_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TranscriptStyle {
    #[default]
    Default,
    Aurora,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub session_id: String,
    pub sequence: u64,
    pub state: CapsulePopupState,
    pub transcript: String,
    pub show_transcript: bool,
    pub transcript_hidden: bool,
    pub transcript_font_size: f32,
    pub transcript_style: TranscriptStyle,
    pub processing_count: usize,
    pub processing_translation: bool,
    pub processing_session_id: Option<String>,
    pub theme: ThemeMode,
    pub leaving: bool,
    pub interactive: bool,
}

impl Frame {
    pub fn accepts(&self, session_id: &str, sequence: u64, action: Action) -> bool {
        self.interactive
            && !self.leaving
            && (self.session_id == session_id
                || (action == Action::Cancel
                    && matches!(
                        self.state.phase.as_str(),
                        "recording" | "transcribing" | "polishing"
                    )
                    && self.processing_session_id.as_deref() == Some(session_id)))
            && sequence <= self.sequence
            && match action {
                Action::Confirm => self.state.phase == "recording",
                Action::Cancel => matches!(
                    self.state.phase.as_str(),
                    "recording" | "transcribing" | "polishing" | "inserting"
                ),
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Cancel,
    Confirm,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame() -> Frame {
        Frame {
            session_id: "new".into(),
            sequence: 42,
            state: CapsulePopupState {
                phase: "recording".into(),
                ..Default::default()
            },
            transcript: String::new(),
            show_transcript: true,
            transcript_hidden: false,
            transcript_font_size: 15.0,
            transcript_style: TranscriptStyle::Default,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            theme: ThemeMode::System,
            leaving: false,
            interactive: true,
        }
    }
    #[test]
    fn delayed_buttons_cannot_cancel_a_new_session_or_a_completed_session() {
        let mut frame = frame();
        assert!(frame.accepts("new", 42, Action::Cancel));
        assert!(!frame.accepts("old", 42, Action::Cancel));
        assert!(frame.accepts("new", 41, Action::Cancel));
        assert!(!frame.accepts("new", 43, Action::Cancel));
        frame.state.phase = "transcribing".into();
        assert!(!frame.accepts("new", 42, Action::Confirm));
        frame.state.phase = "completed".into();
        assert!(!frame.accepts("new", 42, Action::Cancel));
    }

    #[test]
    fn background_cancel_only_accepts_the_displayed_job_without_cancelling_capture() {
        let mut recording = frame();
        recording.processing_count = 1;
        recording.processing_session_id = Some("background-a".into());
        assert!(recording.accepts("background-a", 42, Action::Cancel));
        assert!(!recording.accepts("background-a", 42, Action::Confirm));
        assert!(recording.accepts("new", 42, Action::Cancel));
        for phase in ["transcribing", "polishing"] {
            recording.state.phase = phase.into();
            assert!(recording.accepts("new", 42, Action::Cancel));
            assert!(recording.accepts("background-a", 42, Action::Cancel));
            assert!(!recording.accepts("background-a", 42, Action::Confirm));
            assert!(!recording.accepts("unknown", 42, Action::Cancel));
        }
        recording.processing_session_id = Some("background-b".into());
        assert!(!recording.accepts("background-a", 42, Action::Cancel));
        recording.state.phase = "completed".into();
        assert!(!recording.accepts("background-b", 42, Action::Cancel));
    }

    #[test]
    fn default_capsule_state_has_no_smart_mic_badge_for_off_mode() {
        let state = CapsulePopupState::default();
        assert!(state.smart_mic_device.is_none());
        assert!(!state.smart_mic_fallback);
        assert!(state.smart_mic_fallback_reason.is_none());
    }
}
