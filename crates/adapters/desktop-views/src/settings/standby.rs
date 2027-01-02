use super::diagnostics::Optional;
use super::*;
use openless_facade::{
    dictation::{DictationCommand, StandbyState},
    lifecycle::CaptureSettings,
    providers::{LocalModelId, WAKE_MODEL_ID},
};

impl Desktop {
    pub(crate) fn read_standby(&mut self) {
        self.query(
            || SnapshotRequest::Standby,
            |d, p| {
                if let Projection::Standby(s) = p {
                    d.settings.standby = *s;
                }
            },
        );
    }
    fn set_standby(&mut self, listen: bool) {
        self.submit(
            Command::Dictation(DictationCommand::SetStandby(listen)),
            |d, _, _| d.read_standby(),
        )
    }
    pub(super) fn standby_card(&self, u: &Ui, p: &Preferences) -> Control {
        use StandbyState::*;
        let capture = &p.capture;
        let status = self.settings.standby;
        let mut body = vec![
            u.toggle(
                "settings.recording.voiceActivationLabel",
                p.voice_activation,
                |d, v| d.edit_preferences(move |p| p.voice_activation = v),
            )
            .tooltip(u.t("settings.recording.wakeDescription")),
            u.hint("settings.recording.wakePrivacy"),
        ];
        let (message, action) = match status {
            _ if p.voice_activation && self.dictating() => {
                ("settings.recording.voiceActivationDictating", None)
            }
            Disabled => ("settings.recording.voiceActivationDisabled", None),
            MissingModel => ("settings.recording.wakeModelMissing", None),
            Starting => ("settings.recording.voiceActivationStarting", None),
            Paused => (
                "settings.recording.voiceActivationPaused",
                Some(("settings.recording.voiceActivationResume", true)),
            ),
            Listening => (
                "settings.recording.voiceActivationListening",
                Some(("settings.recording.voiceActivationPause", false)),
            ),
            Prewarmed => (
                "settings.recording.microphoneReady",
                Some(("settings.recording.voiceActivationPause", false)),
            ),
            Failed => (
                "settings.recording.voiceActivationError",
                Some(("emptyStates.tryAgain", true)),
            ),
        };
        body.push(u.label(message));
        if matches!(status, MissingModel | Failed) {
            body.push(u.hint("settings.recording.manualStart"));
        }
        if let Some((label, listen)) = action {
            body.push(u.button(label, Button::Secondary, move |d| d.set_standby(listen)));
        }
        let wake = LocalModelId(WAKE_MODEL_ID.to_owned());
        if let Some(progress) = self.model_status(u, &wake) {
            body.extend(progress)
        } else if status == MissingModel {
            body.push(u.button(
                "settings.recording.wakeDownload",
                Button::Primary,
                move |d| d.install(wake.clone(), None),
            ));
        }
        if !p.voice_activation {
            return self.settings_rows(u, body);
        }
        body.extend([
            u.toggle(
                "settings.recording.voiceActivationHotkeyLinked",
                capture.link_shortcut,
                |d, v| d.edit_preferences(move |p| p.capture.link_shortcut = v),
            )
            .tooltip(u.t("settings.recording.voiceActivationHotkeyLinkedDesc")),
            u.toggle(
                "settings.recording.voiceActivationWakeEnabled",
                capture.wake_phrase.is_some(),
                |d, v| {
                    d.edit_preferences(move |p| {
                        p.capture.wake_phrase = if v {
                            CaptureSettings::default().wake_phrase
                        } else {
                            None
                        }
                    })
                },
            ),
        ]);
        if let Some(value) = &capture.wake_phrase {
            body.push(self.preference_input(
                u,
                "settings.recording.voiceActivationWakePhrase",
                value.clone(),
                |p, v: String| p.capture.wake_phrase = (!v.trim().is_empty()).then_some(v),
            ));
        }
        body.push(u.toggle(
            "settings.recording.voiceActivationFinishEnabled",
            capture.finish_phrase.is_some(),
            |d, v| {
                d.edit_preferences(move |p| {
                    p.capture.finish_phrase = if v {
                        CaptureSettings::default().finish_phrase
                    } else {
                        None
                    }
                })
            },
        ));
        if let Some(value) = &capture.finish_phrase {
            body.push(self.preference_input(
                u,
                "settings.recording.voiceActivationFinishPhrase",
                value.clone(),
                |p, v: String| p.capture.finish_phrase = (!v.trim().is_empty()).then_some(v),
            ));
        }
        body.push(u.toggle(
            "settings.recording.voiceActivationTimeoutEnabled",
            capture.voice_timeout_seconds.is_some(),
            |d, v| {
                d.edit_preferences(move |p| {
                    p.capture.voice_timeout_seconds = if v {
                        CaptureSettings::default().voice_timeout_seconds
                    } else {
                        None
                    }
                })
            },
        ));
        if let Some(seconds) = capture.voice_timeout_seconds {
            body.push(self.preference_input(
                u,
                "settings.recording.voiceActivationTimeoutSeconds",
                seconds.to_string(),
                |p, v: Optional| p.capture.voice_timeout_seconds = v.0,
            ));
        }
        self.settings_rows(u, body)
    }
}
