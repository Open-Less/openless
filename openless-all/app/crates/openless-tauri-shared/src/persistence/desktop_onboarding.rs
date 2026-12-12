use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DESKTOP_ONBOARDING_FILE: &str = "desktop-onboarding.json";

/// One tutorial the user has already been shown on this device.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TutorialRecord {
    pub revision: u32,
    pub completed_at: String,
    pub app_version: String,
    /// The user dismissed the tutorial before its last page.
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopOnboardingState {
    pub finished: bool,
    /// One-shot marker so the default launch-at-login preference only enables OS autostart once;
    /// if the user later turns autostart off, subsequent launches keep it off.
    pub autostart_initialized: bool,
    /// Tutorial id -> record. Files written before tutorials existed deserialize to an empty map.
    pub tutorials: BTreeMap<String, TutorialRecord>,
}

fn state_path() -> Result<std::path::PathBuf> {
    Ok(super::data_dir()?.join(DESKTOP_ONBOARDING_FILE))
}

fn write_state(state: &DesktopOnboardingState) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(state)?;
    super::atomic_write(&state_path()?, &bytes)
}

pub fn desktop_onboarding_state() -> Result<DesktopOnboardingState> {
    super::read_or_default(&state_path()?)
}

pub fn set_desktop_onboarding_finished(finished: bool) -> Result<()> {
    let mut state = desktop_onboarding_state()?;
    state.finished = finished;
    write_state(&state)
}

pub fn mark_tutorial_seen(id: String, record: TutorialRecord) -> Result<()> {
    let mut state = desktop_onboarding_state()?;
    state.tutorials.insert(id, record);
    write_state(&state)
}

pub fn mark_autostart_initialized() -> Result<()> {
    let mut state = desktop_onboarding_state()?;
    if !state.autostart_initialized {
        state.autostart_initialized = true;
        write_state(&state)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DesktopOnboardingState, TutorialRecord};

    #[test]
    fn missing_state_defaults_to_unfinished() {
        let state = DesktopOnboardingState::default();
        assert!(!state.finished);
        assert!(state.tutorials.is_empty());
    }

    #[test]
    fn legacy_file_without_tutorials_still_loads() {
        let state: DesktopOnboardingState = serde_json::from_str(r#"{"finished":true}"#).unwrap();
        assert!(state.finished);
        assert!(state.tutorials.is_empty());
    }

    #[test]
    fn tutorial_records_round_trip_in_camel_case() {
        let mut state = DesktopOnboardingState::default();
        state.tutorials.insert(
            "desktop-guide".into(),
            TutorialRecord {
                revision: 1,
                completed_at: "2026-11-30T12:00:00.000Z".into(),
                app_version: "2.0.3-Beta.4".into(),
                skipped: false,
            },
        );
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("\"completedAt\"") && json.contains("\"appVersion\""));
        let back: DesktopOnboardingState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.tutorials["desktop-guide"].revision, 1);
    }
}
