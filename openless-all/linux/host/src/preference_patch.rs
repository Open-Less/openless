use openless_core::preference_patch::update_fields_with_profile;
use openless_core::{BackendError, SettingsUpdateOutcome, UserPreferences};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn patch_preferences(
    current: &UserPreferences,
    edits: &BTreeMap<String, Value>,
) -> Result<UserPreferences, BackendError> {
    openless_core::preference_patch::patch_preferences_with_profile(
        current,
        edits,
        &crate::default_linux_platform_profile(),
    )
}

impl crate::LinuxHost {
    pub fn update_preference_fields(
        &self,
        edits: &BTreeMap<String, Value>,
    ) -> Result<SettingsUpdateOutcome, BackendError> {
        update_fields_with_profile(
            edits,
            || {
                let (preferences, revision) = self.backend().settings_snapshot();
                (revision, preferences)
            },
            |draft, revision| self.update_settings_strict(draft, revision),
            self.backend().platform_profile(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::preference_patch::revision_conflict;
    use openless_core::BackendErrorCode;
    use std::sync::Arc;

    #[test]
    fn patches_preserve_other_fields_and_reject_unknown_or_invalid_values() {
        let current = UserPreferences {
            active_style_pack_id: "external-style".into(),
            ..UserPreferences::default_for_profile(&crate::default_linux_platform_profile())
        };
        let next = patch_preferences(
            &current,
            &BTreeMap::from([
                ("/showCapsule".into(), Value::Bool(false)),
                ("/hotkey/mode".into(), Value::String("hold".into())),
            ]),
        )
        .unwrap();
        assert_eq!(next.active_style_pack_id, current.active_style_pack_id);
        assert!(!next.show_capsule);
        for (key, value) in [
            ("/typo", Value::Bool(false)),
            ("/remoteInputPort", Value::from(100_000)),
        ] {
            assert!(patch_preferences(&current, &BTreeMap::from([(key.into(), value)])).is_err());
        }
    }

    #[test]
    fn consistent_settings_snapshot_blocks_old_draft_from_overwriting_concurrent_fields() {
        let directory = tempfile::tempdir().unwrap();
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: directory.path().to_owned(),
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let (mut stale, revision) = backend.settings_snapshot();
        let worker = backend.clone();
        std::thread::spawn(move || {
            let (mut draft, revision) = worker.settings_snapshot();
            draft.show_capsule = !draft.show_capsule;
            worker
                .update_settings(
                    draft,
                    openless_core::SettingsUpdateOptions {
                        expected_preferences_revision: Some(revision),
                        ..openless_core::SettingsUpdateOptions::STRICT
                    },
                    &crate::LinuxSettingsRuntime::hotkeys_only(),
                )
                .unwrap();
        })
        .join()
        .unwrap();
        stale.launch_at_login = !stale.launch_at_login;
        let result = backend.update_settings(
            stale,
            openless_core::SettingsUpdateOptions {
                expected_preferences_revision: Some(revision),
                ..openless_core::SettingsUpdateOptions::STRICT
            },
            &crate::LinuxSettingsRuntime::hotkeys_only(),
        );
        assert!(result.is_err());
        let (_, next) = backend.settings_snapshot();
        assert!(next > revision);
    }
    #[test]
    fn only_revision_conflicts_are_retried() {
        let mut error = BackendError::new(BackendErrorCode::Busy, "native resource busy");
        assert!(!revision_conflict(&error));
        error.details = Some(
            serde_json::json!({"expectedPreferencesRevision": 1, "actualPreferencesRevision": 2}),
        );
        assert!(revision_conflict(&error));
        error.code = BackendErrorCode::Platform;
        assert!(!revision_conflict(&error));
    }
    #[test]
    fn omitted_fields_persist_after_a_real_core_revision_conflict() {
        use std::sync::Arc;
        let dir =
            std::env::temp_dir().join(format!("openless-field-patch-{}", uuid::Uuid::new_v4()));
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: dir.clone(),
                    platform_profile: crate::default_linux_platform_profile(),
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let host = crate::LinuxHost::with_settings_runtime(
            backend.clone(),
            Arc::new(openless_core::NoopSettingsRuntime),
        );
        let selection = backend
            .create_style_pack(openless_core::StylePack {
                name: "Selection patch".into(),
                prompt: "Polish".into(),
                ..Default::default()
            })
            .unwrap();
        let initial = backend.get_preferences();
        let mut changed = initial.clone();
        changed.streaming_insert_save_clipboard = !initial.streaming_insert_save_clipboard;
        changed.show_capsule = !initial.show_capsule;
        changed.capsule_style = openless_core::shared_types::CapsuleStyle::Classic;
        changed.polish_context_window_minutes = 17;
        changed.polish_skip_max_chars = 8;
        changed.audio_recording_max_entries = Some(19);
        changed.coding_agent_enabled = true;
        changed.coding_agent_provider = "codex-cli".into();
        changed.coding_agent_permission_mode = "plan".into();
        changed.coding_agent_model = Some("fixture".into());
        changed.coding_agent_workdir = Some("/tmp/work".into());
        changed.coding_agent_exe = Some("/bin/codex".into());
        changed.remote_input_default_mode = "hold".into();
        changed.working_languages = vec!["ja".into()];
        changed.translation_target_language = "ko".into();
        changed.selection_polish_style_pack_id = selection.id.clone();
        changed.style_pack_hotkeys = vec![openless_core::shared_types::StylePackHotkey {
            pack_id: selection.id,
            binding: openless_core::shared_types::ShortcutBinding {
                primary: "F10".into(),
                modifiers: vec!["alt".into()],
            },
        }];
        let initial = serde_json::to_value(initial).unwrap();
        let changed = serde_json::to_value(changed).unwrap();
        let expected = |key: &str, value: &Value| {
            if key == "selectionPolishOutputMode" {
                Value::String("directReplace".into())
            } else {
                value.clone()
            }
        };
        for (key, value) in changed.as_object().unwrap() {
            if initial[key] == *value {
                continue;
            }
            let patch = BTreeMap::from([(format!("/{key}"), value.clone())]);
            let mut attempts = 0;
            update_fields_with_profile(
                &patch,
                || {
                    let (preferences, revision) = backend.settings_snapshot();
                    (revision, preferences)
                },
                |draft, revision| {
                    attempts += 1;
                    if attempts == 1 {
                        host.update_preference_fields(&BTreeMap::from([(
                            "/microphoneDeviceName".into(),
                            Value::String(key.clone()),
                        )]))?;
                    }
                    host.update_settings_strict(draft, revision)
                },
                backend.platform_profile(),
            )
            .unwrap();
            assert_eq!(
                attempts, 2,
                "{key} must retry exactly the revision conflict"
            );
            let saved = serde_json::to_value(backend.get_preferences()).unwrap();
            assert_eq!(saved[key], expected(key, value), "{key}");
            assert_eq!(saved["microphoneDeviceName"], key.as_str());
        }
        drop(host);
        drop(backend);
        let reopened = openless_core::OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: dir.clone(),
                platform_profile: crate::default_linux_platform_profile(),
                ..Default::default()
            },
            openless_core::BackendDependencies::unsupported(),
        )
        .unwrap();
        let saved = serde_json::to_value(reopened.get_preferences()).unwrap();
        for (key, value) in changed.as_object().unwrap() {
            if initial[key] != *value {
                assert_eq!(saved[key], expected(key, value), "persisted {key}");
            }
        }
        drop(reopened);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
