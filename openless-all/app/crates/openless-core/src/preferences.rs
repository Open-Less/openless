//! Framework-independent user preferences persistence.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::atomic_write;
use crate::shared_types::UserPreferences;

fn persistence_error(operation: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, operation)
}

fn read_preferences(
    path: &Path,
    profile: &crate::PlatformProfile,
) -> Result<UserPreferences, BackendError> {
    let read_only = crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(path);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(UserPreferences::default_for_profile(profile));
        }
        Err(_) => return Err(persistence_error("read preferences")),
    };
    if bytes.is_empty() {
        return Ok(UserPreferences::default());
    }

    let preferences = match serde_json::from_slice::<UserPreferences>(&bytes) {
        Ok(preferences) => preferences,
        Err(_error) => {
            if read_only {
                // Recovery owns the authoritative before/after images. Do not back up,
                // migrate, or overwrite a partially restored file during construction.
                return Ok(UserPreferences::salvage_from_json_bytes(&bytes));
            }
            log::error!(
                "[prefs] strict decode of {} failed; backing up and salvaging",
                path.display()
            );
            let backup = backup_unparseable_preferences(path, &bytes)?;
            log::info!(
                "[prefs] original unparseable preferences backed up to {}",
                backup.display()
            );
            let salvaged = UserPreferences::salvage_from_json_bytes(&bytes);
            match preferences_json_preserving_unknown(path, &salvaged)
                .and_then(|value| {
                    serde_json::to_vec_pretty(&value)
                        .map_err(|_| persistence_error("encode salvaged preferences"))
                })
                .and_then(|json| atomic_write(path, &json))
            {
                Ok(()) => log::info!(
                    "[prefs] salvaged preferences written back to {}",
                    path.display()
                ),
                Err(error) => log::warn!(
                    "[prefs] failed to persist salvaged preferences to {}: {error}",
                    path.display()
                ),
            }
            return Ok(salvaged);
        }
    };

    let streaming_default_migrated = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| {
            value
                .get("streamingInsertDefaultMigrated")
                .and_then(|flag| flag.as_bool())
        })
        .unwrap_or(false);
    if !streaming_default_migrated && !read_only {
        match preferences_json_preserving_unknown(path, &preferences)
            .and_then(|value| {
                serde_json::to_vec_pretty(&value)
                    .map_err(|_| persistence_error("encode migrated preferences"))
            })
            .and_then(|json| atomic_write(path, &json))
        {
            Ok(()) => log::info!("[prefs] migrated streamingInsert default marker"),
            Err(error) => log::warn!(
                "[prefs] failed to persist streamingInsert migration marker for {}: {error}",
                path.display()
            ),
        }
    }

    Ok(preferences)
}

fn preferences_json_preserving_unknown(
    path: &Path,
    preferences: &UserPreferences,
) -> Result<serde_json::Value, BackendError> {
    let mut value =
        serde_json::to_value(preferences).map_err(|_| persistence_error("encode preferences"))?;
    let existing = match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(persistence_error("read unknown preference fields")),
    };
    if let Some(bytes) = existing {
        if let Ok(serde_json::Value::Object(old)) = serde_json::from_slice(&bytes) {
            let object = value
                .as_object_mut()
                .ok_or_else(|| persistence_error("preferences object"))?;
            let mut old = serde_json::Value::Object(old);
            if let Some(map) = old.as_object_mut() {
                map.remove("windowsSendinputInsertionOnly");
                map.remove("windowsSendinputNewlineMode");
            }
            let mut canonical = serde_json::to_value(preferences)
                .map_err(|_| persistence_error("encode preferences"))?;
            preserve_unknown_fields(&mut canonical, &old)?;
            *object = canonical
                .as_object_mut()
                .ok_or_else(|| persistence_error("preferences object"))?
                .clone();
        }
    }
    Ok(value)
}

fn strip_local_only_preferences(value: &mut serde_json::Value) {
    if let serde_json::Value::Object(object) = value {
        object.remove("lowLatencyDictationEnabled");
        object.remove("echoCancellationEnabled");
        object.remove("audioDsp");
        // Retire the removed low-memory mode from legacy sync payloads.
        object.remove("lowMemoryBackgroundEnabled");
    }
}

fn preserve_unknown_fields(
    canonical: &mut serde_json::Value,
    old: &serde_json::Value,
) -> Result<(), BackendError> {
    use serde_json::Value;
    match (canonical, old) {
        (Value::Object(current), Value::Object(old)) => {
            for (key, value) in old {
                if let Some(known) = current.get_mut(key) {
                    preserve_unknown_fields(known, value)?;
                } else {
                    current.insert(key.clone(), value.clone());
                }
            }
        }
        (Value::Array(current), Value::Array(old)) => {
            // Existing object arrays have stable identities. Preserve extensions across
            // reordering/editing, and let explicit entity deletion remove its extensions.
            for item in current.iter_mut().filter(|item| item.is_object()) {
                let key = ["packId", "code", "id"]
                    .into_iter()
                    .find(|key| item.get(*key).is_some());
                let Some(key) = key else {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "unsupported preference array extension",
                    ));
                };
                let matches: Vec<_> = old
                    .iter()
                    .filter(|candidate| candidate.get(key) == item.get(key))
                    .collect();
                if matches.len() > 1 {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "ambiguous preference array identity",
                    ));
                }
                if let Some(previous) = matches.first() {
                    preserve_unknown_fields(item, previous)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn backup_unparseable_preferences(path: &Path, bytes: &[u8]) -> Result<PathBuf, BackendError> {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let backup = path.with_file_name(format!(
        "preferences.corrupt-{timestamp}-{}.json",
        uuid::Uuid::new_v4().simple()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
        .map_err(|_| persistence_error("create corrupt preferences backup"))?;
    file.write_all(bytes)
        .map_err(|_| persistence_error("write corrupt preferences backup"))?;
    file.sync_all()
        .map_err(|_| persistence_error("flush corrupt preferences backup"))?;
    Ok(backup)
}

pub struct PreferencesStore {
    path: PathBuf,
    state: Mutex<UserPreferences>,
    document_authority: std::sync::Arc<crate::host_document::permission::DocumentAuthority>,
}

pub(crate) struct PreferencesAccess<'a> {
    state: std::sync::MutexGuard<'a, UserPreferences>,
    authority: &'a crate::host_document::permission::DocumentAuthority,
    enabled: bool,
}
impl std::ops::Deref for PreferencesAccess<'_> {
    type Target = UserPreferences;
    fn deref(&self) -> &Self::Target { &self.state }
}
impl std::ops::DerefMut for PreferencesAccess<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.state }
}
impl Drop for PreferencesAccess<'_> {
    fn drop(&mut self) {
        if self.enabled != self.state.cursor_context_enabled {
            self.authority.invalidate();
        }
    }
}

impl PreferencesStore {
    /// Opens a preferences document at a host-selected path.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, BackendError> {
        Self::open_with_profile_defaults(path, &crate::PlatformProfile::current_host_transitional())
    }

    pub fn open_with_profile_defaults(
        path: impl Into<PathBuf>,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        let path = path.into();
        if path.as_os_str().is_empty() {
            return Err(persistence_error("preferences path is empty"));
        }
        let preferences = if crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(&path) {
            read_preferences(&path, profile)?
        } else {
            crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
                &path,
                crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
                || read_preferences(&path, profile),
            )?
        };
        Ok(Self {
            path,
            state: Mutex::new(preferences),
            document_authority: Default::default(),
        })
    }

    /// Creates an in-memory fallback. Mutating calls deliberately fail instead
    /// of writing to an implicit temporary or platform directory.
    pub fn in_memory() -> Self {
        Self {
            path: PathBuf::new(),
            state: Mutex::new(UserPreferences::default()),
            document_authority: Default::default(),
        }
    }

    /// Creates a default-valued fallback at a path selected by the host.
    /// An empty path retains the memory-only, fail-on-write behavior.
    pub fn fallback(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            state: Mutex::new(UserPreferences::default()),
            document_authority: Default::default(),
        }
    }

    pub fn get(&self) -> UserPreferences {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn capture_document_permission(&self) -> (
        UserPreferences, Option<crate::host_document::permission::DocumentPermit>,
    ) {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let permit = state.cursor_context_enabled.then(|| self.document_authority.permit());
        (state.clone(), permit)
    }

    fn document_transition(&self, previous: &UserPreferences, next: &UserPreferences) {
        if previous.cursor_context_enabled != next.cursor_context_enabled {
            self.document_authority.invalidate();
        }
    }

    /// Immutable Host-selected path, used to check a write barrier before taking store locks.
    pub(crate) fn persistence_path(&self) -> &Path {
        &self.path
    }

    /// Keep the live value locked until a coordinated restore has committed all of its files.
    pub(crate) fn cloud_sync_access(&self) -> (PreferencesAccess<'_>, &Path) {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let enabled = state.cursor_context_enabled;
        (PreferencesAccess { state, enabled, authority: &self.document_authority }, &self.path)
    }

    pub fn set(&self, mut preferences: UserPreferences) -> Result<(), BackendError> {
        self.update(|current| {
            // The sync transaction owns this field; stale whole-document saves cannot reroute its token.
            preferences.sync_custom_server_origin = current.sync_custom_server_origin.clone();
            *current = preferences;
        })
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<serde_json::Value, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        self.sync_snapshot_readonly()
    }

    pub(crate) fn sync_snapshot_readonly(&self) -> Result<serde_json::Value, BackendError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.path.exists() {
            let bytes =
                fs::read(&self.path).map_err(|_| persistence_error("read sync preferences"))?;
            let next = serde_json::from_slice(&bytes)
                .map_err(|_| persistence_error("decode sync preferences"))?;
            self.document_transition(&state, &next);
            *state = next;
        }
        let mut value = preferences_json_preserving_unknown(&self.path, &state)?;
        strip_local_only_preferences(&mut value);
        Ok(value)
    }

    pub(crate) fn sync_replace_raw(
        &self,
        mut value: serde_json::Value,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let serde_json::Value::Object(object) = &mut value {
            object.insert(
                "lowLatencyDictationEnabled".to_string(),
                serde_json::Value::Bool(state.low_latency_dictation_enabled),
            );
            object.insert(
                "echoCancellationEnabled".to_string(),
                serde_json::Value::Bool(state.echo_cancellation_enabled),
            );
        }
        let parsed: UserPreferences = serde_json::from_value(value.clone())
            .map_err(|_| persistence_error("validate restored preferences"))?;
        let bytes = serde_json::to_vec_pretty(&value)
            .map_err(|_| persistence_error("encode restored preferences"))?;
        crate::persistence::atomic_write_for_sync(&self.path, &bytes, permit)?;
        self.document_transition(&state, &parsed);
        *state = parsed;
        Ok(())
    }

    /// Change only a domain's owned fields while holding the persistence lock.
    /// Long-running model preparation must not write back the whole snapshot
    /// taken before an await: another settings request may have committed since.
    /// Work on a clone so a failed disk write leaves the live state unchanged.
    pub(crate) fn update<R>(
        &self,
        update: impl FnOnce(&mut UserPreferences) -> R,
    ) -> Result<R, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation_deciding(&self.path, || {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next = match fs::read(&self.path) {
                Ok(bytes) if !bytes.is_empty() => serde_json::from_slice::<UserPreferences>(&bytes)
                    .map_err(|_| persistence_error("decode preferences before save"))?,
                Ok(_) => state.clone(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => state.clone(),
                Err(_) => return Err(persistence_error("read preferences before save")),
            };
            let previous =
                serde_json::to_value(&next).map_err(|_| persistence_error("encode preferences"))?;
            let result = update(&mut next);
            let value = preferences_json_preserving_unknown(&self.path, &next)?;
            let changed = crate::cloud_sync_e2ee_documents::registry::PREFERENCE_FIELDS
                .iter()
                .any(|field| {
                    field.class
                        != crate::cloud_sync_e2ee_documents::registry::PreferenceClass::Excluded
                        && previous.get(field.key) != value.get(field.key)
                });
            let origin = if changed {
                crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User
            } else {
                crate::cloud_sync_e2ee_store::gate::ChangeOrigin::LocalOnly
            };
            let json = serde_json::to_vec_pretty(&value)
                .map_err(|_| persistence_error("encode preferences"))?;
            atomic_write(&self.path, &json)?;
            self.document_transition(&state, &next);
            *state = next;
            Ok((result, origin))
        })
    }

    pub fn set_preserving_current_style_preferences(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        self.update(|current| {
            preferences.preserve_style_preferences_from(current);
            preferences.sync_custom_server_origin = current.sync_custom_server_origin.clone();
            *current = preferences;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared_types::{builtin_style_pack_id, PolishMode};

    fn temporary_preferences_path() -> (PathBuf, PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("openless-core-prefs-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create temp dir");
        let path = directory.join("preferences.json");
        (directory, path)
    }

    #[test]
    fn legacy_streaming_insert_false_is_migrated_and_marker_is_persisted() {
        let (directory, path) = temporary_preferences_path();
        fs::write(
            &path,
            r#"{
                "streamingInsert": false,
                "streamingInsertSaveClipboard": true
            }"#,
        )
        .expect("write legacy preferences");

        let preferences = read_preferences(&path, &crate::PlatformProfile::windows()).expect("read preferences");
        assert!(preferences.streaming_insert);
        assert!(preferences.streaming_insert_default_migrated);

        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read saved preferences"))
                .expect("decode saved preferences");
        assert_eq!(saved["streamingInsert"], true);
        assert_eq!(saved["streamingInsertDefaultMigrated"], true);

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn corrupt_preferences_are_backed_up_before_salvage() {
        let (directory, path) = temporary_preferences_path();
        let original = br#"{
            "defaultMode": "totally-removed-mode",
            "activeAsrProvider": "preserved-provider"
        }"#;
        fs::write(&path, original).expect("write corrupt preferences");

        let preferences = read_preferences(&path, &crate::PlatformProfile::windows()).expect("salvage preferences");
        assert_eq!(preferences.active_asr_provider, "preserved-provider");

        let backups = fs::read_dir(&directory)
            .expect("read temp dir")
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("preferences.corrupt-"))
            })
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0]).expect("read backup"), original);
        assert!(serde_json::from_slice::<UserPreferences>(
            &fs::read(&path).expect("read salvaged preferences")
        )
        .is_ok());

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn store_preserves_style_fields_during_settings_updates() {
        let (directory, path) = temporary_preferences_path();
        let store = PreferencesStore::open(&path).expect("open preferences");
        store
            .set(UserPreferences {
                default_mode: PolishMode::Light,
                active_style_pack_id: "local.light-cleanup".to_string(),
                ..UserPreferences::default()
            })
            .expect("seed preferences");

        store
            .set_preserving_current_style_preferences(UserPreferences {
                default_mode: PolishMode::Formal,
                active_style_pack_id: builtin_style_pack_id(PolishMode::Formal).to_string(),
                microphone_device_name: "External Mic".to_string(),
                ..UserPreferences::default()
            })
            .expect("update preferences");

        let saved = store.get();
        assert_eq!(saved.default_mode, PolishMode::Light);
        assert_eq!(saved.active_style_pack_id, "local.light-cleanup");
        assert_eq!(saved.microphone_device_name, "External Mic");

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn cloud_snapshot_omits_local_microphone_warm_capture_preference() {
        let mut value = serde_json::json!({
            "lowLatencyDictationEnabled": true,
            "echoCancellationEnabled": true,
            "audioDsp": {"noiseReduction": "purevox"},
            "microphoneDeviceName": "Built-in Mic",
        });
        strip_local_only_preferences(&mut value);
        assert!(value.get("lowLatencyDictationEnabled").is_none());
        assert!(value.get("echoCancellationEnabled").is_none());
        assert!(value.get("audioDsp").is_none());
        assert_eq!(value["microphoneDeviceName"], "Built-in Mic");
    }

    #[test]
    fn missing_low_latency_preference_defaults_off() {
        let preferences: UserPreferences = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(!preferences.low_latency_dictation_enabled);
    }

    #[test]
    fn in_memory_store_refuses_implicit_persistence() {
        let store = PreferencesStore::in_memory();
        let error = store.set(UserPreferences::default()).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Persistence);
    }
}

#[cfg(test)]
mod sync_origin_tests {
    use super::*;

    #[test]
    fn stale_preference_documents_cannot_reroute_a_saved_sync_token() {
        let dir =
            std::env::temp_dir().join(format!("openless-sync-origin-{}", uuid::Uuid::new_v4()));
        let store = PreferencesStore::open(dir.join("preferences.json")).unwrap();
        let stale = store.get();
        store
            .update(|prefs| prefs.sync_custom_server_origin = Some("https://sync.example".into()))
            .unwrap();
        store.set(stale.clone()).unwrap();
        assert_eq!(
            store.get().sync_custom_server_origin.as_deref(),
            Some("https://sync.example")
        );
        store
            .set_preserving_current_style_preferences(stale)
            .unwrap();
        assert_eq!(
            store.get().sync_custom_server_origin.as_deref(),
            Some("https://sync.example")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
