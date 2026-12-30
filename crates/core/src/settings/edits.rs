//! Preference changes with coupled fields or input constraints.

use super::canonical_translation_target;
use crate::{
    settings::patch::PreferencePatch,
    shared_types::{UpdateChannel, UserPreferences, WindowsInsertionMode},
    BackendError, DesktopPlatform, OpenLessBackend, RemoteInputConfig,
};
use serde_json::json;
use std::ops::RangeInclusive;

#[derive(Clone, Copy)]
pub enum StorageLimit {
    Days,
    Entries,
    Minutes,
}

impl StorageLimit {
    pub fn key(self) -> &'static str {
        match self {
            Self::Days => "/historyRetentionDays",
            Self::Entries => "/historyMaxEntries",
            Self::Minutes => "/polishContextWindowMinutes",
        }
    }

    pub fn current(self, prefs: &UserPreferences) -> Option<u32> {
        match self {
            Self::Days => Some(prefs.history_retention_days),
            Self::Entries => prefs
                .history_max_entries
                .map(openless_domain::history::history_entry_limit),
            Self::Minutes => Some(prefs.polish_context_window_minutes),
        }
    }

    pub fn bounds(self) -> RangeInclusive<u32> {
        match self {
            Self::Days => 0..=365,
            Self::Entries => {
                openless_domain::history::MIN_HISTORY_ENTRIES..=crate::HISTORY_CAP as u32
            }
            Self::Minutes => 0..=60,
        }
    }

    pub fn parse(self, raw: &str) -> Result<Option<u32>, BackendError> {
        let raw = raw.trim();
        if matches!(self, Self::Entries) && raw.is_empty() {
            return Ok(None);
        }
        raw.parse::<u32>()
            .ok()
            .filter(|n| self.bounds().contains(n))
            .map(Some)
            .ok_or_else(|| {
                BackendError::new(
                    crate::BackendErrorCode::InvalidArgument,
                    "invalid storage limit",
                )
            })
    }
}

#[derive(Clone, Copy)]
pub enum NumberSetting {
    VoiceActivationTimeout,
    AutoEnterDelay,
    AudioRecordingLimit,
    PolishSkipMaxChars,
    RemoteInputPort,
}

impl NumberSetting {
    pub fn key(self) -> &'static str {
        match self {
            Self::VoiceActivationTimeout => "/voiceActivationTimeoutSeconds",
            Self::AutoEnterDelay => "/autoEnterAfterInsertDelayMs",
            Self::AudioRecordingLimit => "/audioRecordingMaxEntries",
            Self::PolishSkipMaxChars => "/polishSkipMaxChars",
            Self::RemoteInputPort => "/remoteInputPort",
        }
    }

    pub fn bounds(self) -> RangeInclusive<u32> {
        match self {
            Self::VoiceActivationTimeout => crate::MIN_TIMEOUT_SECONDS..=crate::MAX_TIMEOUT_SECONDS,
            Self::AutoEnterDelay => 0..=crate::AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS,
            Self::AudioRecordingLimit => 1..=crate::HISTORY_CAP as u32,
            Self::PolishSkipMaxChars => 0..=50,
            Self::RemoteInputPort => 1024..=u32::from(u16::MAX),
        }
    }

    pub fn current(self, prefs: &UserPreferences) -> u32 {
        match self {
            Self::VoiceActivationTimeout => prefs.voice_activation_timeout_seconds,
            Self::AutoEnterDelay => prefs.auto_enter_after_insert_delay_ms,
            Self::AudioRecordingLimit => {
                crate::recording_retention::session_cap(prefs.audio_recording_max_entries) as u32
            }
            Self::PolishSkipMaxChars => prefs.polish_skip_max_chars,
            Self::RemoteInputPort => u32::from(prefs.remote_input_port),
        }
    }

    pub fn parse(self, raw: &str) -> Option<u32> {
        raw.trim()
            .parse()
            .ok()
            .filter(|value| self.bounds().contains(value))
    }
}

#[derive(Clone, Copy)]
pub enum ArchiveOption {
    Enabled,
    Processed,
    Raw,
}

impl ArchiveOption {
    pub fn patch(self, prefs: &UserPreferences, on: bool) -> PreferencePatch {
        let (field, other) = match self {
            Self::Enabled => {
                let mut patch = PreferencePatch::from([("/recordAudioForDebug".into(), json!(on))]);
                if on && !prefs.debug_archive_processed && !prefs.debug_archive_raw {
                    patch.insert("/debugArchiveProcessed".into(), json!(true));
                }
                return patch;
            }
            Self::Processed => ("/debugArchiveProcessed", prefs.debug_archive_raw),
            Self::Raw => ("/debugArchiveRaw", prefs.debug_archive_processed),
        };
        let mut patch = PreferencePatch::from([(field.into(), json!(on))]);
        if !on && !other {
            patch.insert("/recordAudioForDebug".into(), json!(false));
        }
        patch
    }
}

impl UserPreferences {
    pub fn effective_update_channel(&self, pre_release_build: bool) -> UpdateChannel {
        if self.update_channel_explicit {
            self.update_channel
        } else if pre_release_build {
            UpdateChannel::Beta
        } else {
            UpdateChannel::Stable
        }
    }

    pub fn working_language_edit(&self, name: &str, enabled: bool) -> Option<PreferencePatch> {
        let mut values = self.working_languages.clone();
        let name = canonical_translation_target(name);
        if enabled {
            if values
                .iter()
                .any(|value| canonical_translation_target(value) == name)
            {
                return None;
            }
            values.push(name);
        } else {
            values.retain(|value| canonical_translation_target(value) != name);
        }
        Some(PreferencePatch::from([(
            "/workingLanguages".into(),
            json!(values),
        )]))
    }
}

pub fn update_channel_edit(channel: UpdateChannel) -> PreferencePatch {
    PreferencePatch::from([
        ("/updateChannel".into(), json!(channel)),
        ("/updateChannelExplicit".into(), json!(true)),
    ])
}

pub fn windows_insertion_edit(mode: WindowsInsertionMode) -> PreferencePatch {
    PreferencePatch::from([
        ("/windowsInsertionMode".into(), json!(mode)),
        (
            "/windowsSendInputInsertionOnly".into(),
            json!(mode == WindowsInsertionMode::SendInput),
        ),
    ])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSettings {
    config: RemoteInputConfig,
    locale: String,
}

impl RemoteSettings {
    pub fn enabled(&self) -> bool {
        self.config.enabled
    }

    fn reconfigure(&self, previous: Option<&Self>, platform: DesktopPlatform) -> bool {
        // Linux applies the listener in the host runtime.
        platform != DesktopPlatform::Linux
            && previous.map_or(self.enabled(), |old| {
                old.enabled() != self.enabled()
                    || self.enabled() && old.config.port != self.config.port
            })
    }
}

impl OpenLessBackend {
    pub fn remote_settings(&self, locale: &str) -> RemoteSettings {
        let prefs = self.get_preferences();
        RemoteSettings {
            config: RemoteInputConfig {
                enabled: prefs.remote_input_enabled,
                port: prefs.remote_input_port,
            },
            locale: locale.to_owned(),
        }
    }

    pub async fn apply_remote_settings(
        &self,
        desired: RemoteSettings,
        previous: Option<RemoteSettings>,
        platform: DesktopPlatform,
    ) -> Result<(), BackendError> {
        let api = &self.services().remote_input;
        let reconfigure = desired.reconfigure(previous.as_ref(), platform);
        if desired.enabled() {
            api.set_locale(desired.locale).await?;
        }
        if reconfigure {
            api.configure(desired.config).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::patch::patch_preferences;

    #[test]
    fn storage_limits_preserve_optional_reset_and_reject_out_of_range_edits() {
        use StorageLimit::*;
        assert_eq!(Entries.parse(" "), Ok(None));
        for (setting, low, high) in [(Days, 0, 365), (Entries, 5, 200), (Minutes, 0, 60)] {
            for value in [low, high] {
                assert_eq!(setting.parse(&value.to_string()), Ok(Some(value)));
            }
            assert!(setting.parse(&(high + 1).to_string()).is_err());
            assert!(setting.parse("-1").is_err());
            assert!(setting.parse("5.5").is_err());
        }
        assert!(Entries.parse("4").is_err());
        assert!(Days.parse("").is_err());
        assert!(Minutes.parse("").is_err());
    }

    #[test]
    fn history_limits_show_effective_counts_and_keep_the_reset_state() {
        for (stored, expected) in [
            (None, None),
            (Some(0), Some(5)),
            (Some(19), Some(19)),
            (Some(800), Some(200)),
        ] {
            let prefs = UserPreferences {
                history_max_entries: stored,
                ..UserPreferences::default()
            };
            assert_eq!(StorageLimit::Entries.current(&prefs), expected);
        }
    }

    #[test]
    fn recording_limit_shows_the_number_of_sessions_actually_retained() {
        for (stored, expected) in [
            (None, 200),
            (Some(0), 1),
            (Some(1), 1),
            (Some(48), 48),
            (Some(200), 200),
            (Some(201), 200),
            (Some(u32::MAX), 200),
        ] {
            let prefs = UserPreferences {
                audio_recording_max_entries: stored,
                ..UserPreferences::default()
            };
            assert_eq!(NumberSetting::AudioRecordingLimit.current(&prefs), expected);
        }
    }

    #[test]
    fn numbers_reject_out_of_range_or_invalid_inputs() {
        for (field, min, max) in [
            (NumberSetting::VoiceActivationTimeout, 5, 300),
            (
                NumberSetting::AutoEnterDelay,
                0,
                crate::AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS,
            ),
            (NumberSetting::PolishSkipMaxChars, 0, 50),
            (NumberSetting::AudioRecordingLimit, 1, 200),
            (NumberSetting::RemoteInputPort, 1024, 65535),
        ] {
            assert_eq!(field.parse(&format!(" {min} ")), Some(min));
            assert_eq!(field.parse(&max.to_string()), Some(max));
            assert_eq!(field.parse(&(max + 1).to_string()), None);
            assert_eq!(field.parse("-1"), None);
        }
        assert_eq!(NumberSetting::RemoteInputPort.parse("1023"), None);
    }

    #[test]
    fn disabling_the_last_archive_disables_recording_and_enabling_restores_a_destination() {
        let profile = crate::PlatformProfile::portable();
        let prefs = UserPreferences {
            debug_archive_processed: false,
            debug_archive_raw: false,
            ..Default::default()
        };
        let updated = patch_preferences(
            &prefs,
            &ArchiveOption::Enabled.patch(&prefs, true),
            &profile,
        )
        .unwrap();
        assert!(updated.record_audio_for_debug && updated.debug_archive_processed);
        let disabled = patch_preferences(
            &updated,
            &ArchiveOption::Processed.patch(&updated, false),
            &profile,
        )
        .unwrap();
        assert!(!disabled.record_audio_for_debug);
    }

    #[test]
    fn working_language_aliases_do_not_add_duplicates_or_change_the_translation_target() {
        let prefs = UserPreferences {
            working_languages: vec!["en".into(), "custom".into()],
            ..Default::default()
        };
        assert!(prefs.working_language_edit("English", true).is_none());
        let patch = prefs.working_language_edit("English", false).unwrap();
        assert_eq!(patch["/workingLanguages"], json!(["custom"]));
        assert_eq!(patch.len(), 1);
    }

    #[test]
    fn remote_listener_reacts_to_binding_changes_not_language_changes() {
        let current = RemoteSettings {
            config: RemoteInputConfig {
                enabled: true,
                port: 4156,
            },
            locale: "en".into(),
        };
        let mut next = current.clone();
        next.locale = "fr".into();
        assert!(!next.reconfigure(Some(&current), DesktopPlatform::MacOs));
        next.config.port += 1;
        assert!(next.reconfigure(Some(&current), DesktopPlatform::Windows));
        assert!(!next.reconfigure(Some(&current), DesktopPlatform::Linux));
        next.config.enabled = false;
        assert!(next.reconfigure(Some(&current), DesktopPlatform::MacOs));
        assert!(!next.reconfigure(None, DesktopPlatform::MacOs));
    }

    #[test]
    fn recorded_channel_preference_wins_over_the_build_and_insert_modes_update_legacy_flags() {
        let prefs = UserPreferences {
            update_channel_explicit: false,
            ..Default::default()
        };
        assert_eq!(prefs.effective_update_channel(true), UpdateChannel::Beta);
        let profile = crate::PlatformProfile::portable();
        let saved = patch_preferences(
            &prefs,
            &update_channel_edit(UpdateChannel::Stable),
            &profile,
        )
        .unwrap();
        assert_eq!(saved.effective_update_channel(true), UpdateChannel::Stable);
        for mode in [
            WindowsInsertionMode::Paste,
            WindowsInsertionMode::Tsf,
            WindowsInsertionMode::SendInput,
        ] {
            let patch = windows_insertion_edit(mode);
            assert_eq!(
                patch["/windowsSendInputInsertionOnly"],
                mode == WindowsInsertionMode::SendInput
            );
        }
    }
}
