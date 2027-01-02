use crate::Platform;
use openless_dictation_contract::{Gesture, Key, Shortcut, Side};
use openless_lifecycle_contract::*;
use openless_values::LanguageTag;

impl Platform {
    pub fn default_shortcuts(self) -> Vec<(HotkeyAction, Shortcut)> {
        let dictation = match self {
            Self::MacOs => Key::Named("Fn".into()),
            Self::Windows | Self::Linux => Key::Alt(Side::Right),
        };
        let skip = match self {
            Self::Windows => vec![Key::Control(Side::Left), Key::Named("Space".into())],
            Self::MacOs | Self::Linux => vec![Key::Alt(Side::Left)],
        };
        [
            (HotkeyAction::Dictation, vec![dictation]),
            (HotkeyAction::SkipAutoStyle, skip),
        ]
        .into_iter()
        .map(|(action, chord)| {
            (
                action,
                Shortcut {
                    chord,
                    gesture: Gesture::Toggle,
                },
            )
        })
        .collect()
    }

    pub fn default_preferences(self, language: LanguageTag) -> Preferences {
        let mut capture = CaptureSettings {
            shortcuts: self.default_shortcuts(),
            ..Default::default()
        };
        capture.insertion.at_cursor = self == Self::MacOs;
        Preferences {
            capture,
            desktop: DesktopSettings::default(),
            appearance: Appearance::System,
            language,
            launch_at_login: false,
            voice_activation: false,
            translation_language: None,
            onboarding: Onboarding::Welcome,
        }
    }
}
