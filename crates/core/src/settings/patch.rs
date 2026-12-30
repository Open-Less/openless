//! Apply field edits to the latest Core revision through its strict transaction.
use std::collections::BTreeMap;

use crate::{BackendError, BackendErrorCode, PlatformProfile, UserPreferences};
use serde_json::Value;

pub fn patch_preferences(
    current: &UserPreferences,
    edits: &BTreeMap<String, Value>,
    profile: &PlatformProfile,
) -> Result<UserPreferences, BackendError> {
    let mut document = serde_json::to_value(current).map_err(invalid)?;
    for (pointer, value) in edits {
        let path = pointer
            .strip_prefix('/')
            .ok_or_else(|| invalid("expected preference pointer"))?;
        let key = path.split('/').next().unwrap_or_default();
        let extension = profile.preference_extension(key);
        if !extension.is_some_and(|spec| spec.editable)
            && crate::local_documents::registry::preference_field(key).is_none()
        {
            return Err(invalid(format!(
                "unknown or read-only preference: {pointer}"
            )));
        }
        if path == key {
            // Also establishes omitted fields such as translationShiftTapCount.
            document[key] = value.clone();
        } else if let Some(destination) = document.pointer_mut(pointer) {
            *destination = value.clone();
        } else if extension.is_some() {
            let (parent, name) = pointer.rsplit_once('/').expect("nested pointer");
            let object = document
                .pointer_mut(parent)
                .and_then(Value::as_object_mut)
                .ok_or_else(|| invalid(format!("missing preference object: {parent}")))?;
            object.insert(name.replace("~1", "/").replace("~0", "~"), value.clone());
        } else {
            return Err(invalid(format!("unknown preference: {pointer}")));
        }
    }
    if let Some(mode) = edits.get("/capsuleDisplayMode") {
        document["capsuleDisplayModeV2"] = mode.clone();
    }
    UserPreferences::decode_value_with_profile(document, profile).map_err(invalid)
}

fn invalid(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, error.to_string())
}

pub fn revision_conflict(error: &BackendError) -> bool {
    error.code == BackendErrorCode::Busy
        && error.details.as_ref().is_some_and(|details| {
            details["expectedPreferencesRevision"].is_u64()
                && details["actualPreferencesRevision"].is_u64()
        })
}

pub fn update_fields<T>(
    edits: &BTreeMap<String, Value>,
    mut read: impl FnMut() -> (UserPreferences, u64),
    mut save: impl FnMut(UserPreferences, u64) -> Result<T, BackendError>,
    profile: &PlatformProfile,
) -> Result<T, BackendError> {
    let mut retries = 2;
    loop {
        let (current, revision) = read();
        let draft = patch_preferences(&current, edits, profile)?;
        match save(draft, revision) {
            Err(error) if retries > 0 && revision_conflict(&error) => retries -= 1,
            outcome => return outcome,
        }
    }
}

pub type PreferencePatch = BTreeMap<String, Value>;

/// Local edits stay ahead of the persisted value while a previous save is in flight.
#[derive(Default)]
pub struct PreferenceEdits {
    queued: PreferencePatch,
    writing: Option<std::sync::Arc<PreferencePatch>>,
}

impl PreferenceEdits {
    pub fn has_changes(&self) -> bool {
        self.writing.is_some() || !self.queued.is_empty()
    }

    pub fn stage(
        &mut self,
        prefs: &UserPreferences,
        edits: PreferencePatch,
        profile: &PlatformProfile,
    ) -> Result<UserPreferences, BackendError> {
        let preview = patch_preferences(prefs, &edits, profile)?;
        for key in edits.keys() {
            self.queued.retain(|old, _| {
                !old.strip_prefix(key.as_str())
                    .is_some_and(|tail| tail.starts_with('/'))
            });
        }
        self.queued.extend(edits);
        Ok(preview)
    }

    pub fn preview(
        &self,
        mut prefs: UserPreferences,
        profile: &PlatformProfile,
    ) -> UserPreferences {
        for edits in self.writing.as_deref().into_iter().chain([&self.queued]) {
            if !edits.is_empty() {
                if let Ok(draft) = patch_preferences(&prefs, edits, profile) {
                    prefs = draft;
                }
            }
        }
        prefs
    }

    pub fn begin_save(&mut self) -> Option<std::sync::Arc<PreferencePatch>> {
        if self.writing.is_some() || self.queued.is_empty() {
            return None;
        }
        let batch = std::sync::Arc::new(std::mem::take(&mut self.queued));
        self.writing = Some(batch.clone());
        Some(batch)
    }

    pub fn finish_save(&mut self) {
        self.writing = None;
    }
}

impl crate::OpenLessBackend {
    /// A caller-supplied revision is strict. Locally queued fields can rebase on a newer document.
    pub fn commit_preference_patch<R: crate::SettingsRuntime + ?Sized>(
        &self,
        patch: &PreferencePatch,
        options: crate::SettingsUpdateOptions,
        runtime: &R,
    ) -> Result<(UserPreferences, u64), BackendError> {
        let save = |prefs, revision| {
            self.write_settings(prefs, options.at_revision(revision), runtime)
                .map(|(saved, revision)| (saved.preferences, revision))
        };
        let profile = self.platform_profile();
        if let Some(revision) = options.expected_preferences_revision {
            let draft = patch_preferences(&self.get_preferences(), patch, profile)?;
            return save(draft, revision);
        }
        update_fields(patch, || self.settings_snapshot(), save, profile)
    }
}

impl crate::BackendSnapshot {
    pub fn can_restart_after_dictation(&self) -> bool {
        use crate::DictationPhase::*;
        matches!(self.dictation.phase, Idle | Failed | Completed | Cancelled)
            && self.processing_dictations.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_profiles::HostProfiles;

    #[test]
    fn extension_edits_require_permission_at_the_root() {
        let profile = HostProfiles::linux().with_preference_extensions(vec![
            crate::PreferenceExtensionSpec {
                key: "rules".into(),
                editable: true,
                syncable: false,
            },
            crate::PreferenceExtensionSpec {
                key: "visible".into(),
                editable: false,
                syncable: true,
            },
        ]);
        let mut current = UserPreferences::decode_value_with_profile(
            serde_json::json!({"visible":{"v": 1}}),
            &profile,
        )
        .unwrap();
        for key in ["/visible", "/visible/v", "/diskOnly", ""] {
            let edits = BTreeMap::from([(key.into(), Value::Null)]);
            assert_eq!(
                patch_preferences(&current, &edits, &profile)
                    .unwrap_err()
                    .code,
                BackendErrorCode::InvalidArgument
            );
        }
        for (key, value) in [
            ("/rules", serde_json::json!({})),
            ("/rules/a~1b", serde_json::json!([{"match": "foo"}])),
        ] {
            current = patch_preferences(&current, &BTreeMap::from([(key.into(), value)]), &profile)
                .unwrap();
        }
        assert_eq!(current.host_extensions["rules"]["a/b"][0]["match"], "foo");
    }
    #[test]
    fn capsule_display_edits_establish_v2_without_opt_in_from_unrelated_edits() {
        let mut current = UserPreferences::default();
        let unrelated = BTreeMap::from([("/showCapsule".into(), Value::Bool(false))]);
        assert_eq!(
            patch_preferences(&current, &unrelated, &crate::PlatformProfile::portable())
                .unwrap()
                .capsule_display_mode_v2,
            None
        );
        for mode in [
            "primaryScreen",
            "foregroundWindowScreen",
            "allScreens",
            "cursorScreen",
        ] {
            current = patch_preferences(
                &current,
                &BTreeMap::from([("/capsuleDisplayMode".into(), Value::from(mode))]),
                &crate::PlatformProfile::portable(),
            )
            .unwrap();
            assert_eq!(
                serde_json::to_value(&current).unwrap()["capsuleDisplayModeV2"],
                mode
            );
            let next = patch_preferences(&current, &unrelated, &crate::PlatformProfile::portable())
                .unwrap();
            assert_eq!(next.capsule_display_mode, current.capsule_display_mode);
            assert_eq!(
                next.capsule_display_mode_v2,
                current.capsule_display_mode_v2
            );
        }
    }

    #[test]
    fn independent_field_edits_survive_conflicting_revisions() {
        let current = UserPreferences::default();
        let edits = BTreeMap::from([("/showCapsule".into(), Value::Bool(!current.show_capsule))]);
        let mut external = current.clone();
        external.microphone_device_name = "changed elsewhere".into();
        let result =
            patch_preferences(&external, &edits, &crate::PlatformProfile::portable()).unwrap();
        assert_eq!(result.microphone_device_name, "changed elsewhere");
        assert_ne!(result.show_capsule, current.show_capsule);
        assert!(patch_preferences(
            &current,
            &BTreeMap::from([("/unknown".into(), Value::Bool(true))]),
            &crate::PlatformProfile::portable(),
        )
        .is_err());
        assert!(patch_preferences(
            &current,
            &BTreeMap::from([("/remoteInputPort".into(), Value::from(100000))]),
            &crate::PlatformProfile::portable(),
        )
        .is_err());
        let busy = BackendError::new(BackendErrorCode::Busy, "native failure");
        assert!(!revision_conflict(&busy));
    }

    #[test]
    fn a_parent_edit_supersedes_pending_children_but_preserves_siblings_and_inflight_edits() {
        let profile = PlatformProfile::portable();
        let mut edits = PreferenceEdits::default();
        let prefs = UserPreferences::default();
        let first = edits
            .stage(
                &prefs,
                BTreeMap::from([("/showCapsule".into(), serde_json::json!(false))]),
                &profile,
            )
            .unwrap();
        let batch = edits.begin_save().unwrap();
        assert_eq!(batch["/showCapsule"], false);
        let second = edits
            .stage(
                &first,
                BTreeMap::from([
                    (
                        "/vocabularyLearningSettings/observationSeconds".into(),
                        serde_json::json!(19),
                    ),
                    (
                        "/vocabularyLearningEnabled".into(),
                        serde_json::json!(false),
                    ),
                ]),
                &profile,
            )
            .unwrap();
        assert!(edits.begin_save().is_none());
        let next = edits
            .stage(
                &second,
                BTreeMap::from([(
                    "/vocabularyLearningSettings".into(),
                    serde_json::json!({"observationSeconds":15}),
                )]),
                &profile,
            )
            .unwrap();
        assert_eq!(next.vocabulary_learning_settings.observation_seconds, 15);
        let preview = edits.preview(prefs.clone(), &profile);
        assert_eq!(preview.vocabulary_learning_settings.observation_seconds, 15);
        assert!(!preview.show_capsule && !preview.vocabulary_learning_enabled);
        edits.finish_save();
        let remaining = edits.begin_save().unwrap();
        assert_eq!(remaining.len(), 2);
        assert!(!remaining.contains_key("/vocabularyLearningSettings/observationSeconds"));
        edits.finish_save();
        assert!(!edits.has_changes());
        assert!(edits
            .stage(
                &prefs,
                BTreeMap::from([("/unknownKey".into(), serde_json::json!(true))]),
                &profile
            )
            .is_err());
        assert!(!edits.has_changes());
    }
}
