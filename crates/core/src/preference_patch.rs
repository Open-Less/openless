//! Apply field edits to the latest Core revision through its strict transaction.
use std::collections::BTreeMap;

use crate::{
    BackendError, BackendErrorCode, PlatformProfile, SettingsUpdateOutcome, UserPreferences,
};
use serde_json::Value;

pub fn patch_preferences(
    current: &UserPreferences,
    edits: &BTreeMap<String, Value>,
    profile: &PlatformProfile,
) -> Result<UserPreferences, BackendError> {
    patch_preferences_with_profile(current, edits, profile)
}

pub fn patch_preferences_with_profile(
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
            && crate::cloud_sync_e2ee_documents::registry::preference_field(key).is_none()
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

pub fn update_fields(
    edits: &BTreeMap<String, Value>,
    read: impl FnMut() -> (u64, UserPreferences),
    save: impl FnMut(UserPreferences, u64) -> Result<SettingsUpdateOutcome, BackendError>,
    profile: &PlatformProfile,
) -> Result<SettingsUpdateOutcome, BackendError> {
    update_fields_with_profile(edits, read, save, profile)
}

pub fn update_fields_with_profile(
    edits: &BTreeMap<String, Value>,
    mut read: impl FnMut() -> (u64, UserPreferences),
    mut save: impl FnMut(UserPreferences, u64) -> Result<SettingsUpdateOutcome, BackendError>,
    profile: &PlatformProfile,
) -> Result<SettingsUpdateOutcome, BackendError> {
    for attempt in 0..3 {
        let (revision, current) = read();
        let draft = patch_preferences_with_profile(&current, edits, profile)?;
        match save(draft, revision) {
            Err(error) if attempt < 2 && revision_conflict(&error) => continue,
            outcome => return outcome,
        }
    }
    unreachable!("the final attempt always returns")
}

#[cfg(test)]
mod tests {
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;

    #[test]
    fn extension_edits_require_permission_at_the_root() {
        let profile = PlatformProfile::linux().with_preference_extensions(vec![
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
                patch_preferences_with_profile(&current, &edits, &profile)
                    .unwrap_err()
                    .code,
                BackendErrorCode::InvalidArgument
            );
        }
        for (key, value) in [
            ("/rules", serde_json::json!({})),
            ("/rules/a~1b", serde_json::json!([{"match": "foo"}])),
        ] {
            current = patch_preferences_with_profile(
                &current,
                &BTreeMap::from([(key.into(), value)]),
                &profile,
            )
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
}
