//! Framework-independent user preferences persistence.

use crate::fs_ops::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use crate::cloud_sync_e2ee_documents::registry::preference_field;
use crate::errors::{BackendError, BackendErrorCode};
use crate::shared_types::UserPreferences;
use crate::store::{DocHandle, Scope};
use crate::PlatformProfile;

fn persistence_error(operation: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, operation)
}

fn read_preferences(
    doc: &DocHandle,
    profile: &PlatformProfile,
) -> Result<UserPreferences, BackendError> {
    let path = doc.path();
    let read_only = doc.is_readonly_json()
        || crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(path);
    let bytes = match doc.document_bytes()? {
        Some(bytes) => bytes,
        None => return Ok(UserPreferences::default_for_profile(profile)),
    };
    if bytes.is_empty() {
        return Ok(UserPreferences::default_for_profile(profile));
    }

    let preferences = match UserPreferences::decode_with_profile(&bytes, profile) {
        Ok(preferences) => preferences,
        Err(_error) => {
            if read_only {
                // Recovery owns the authoritative before/after images. Do not back up,
                // migrate, or overwrite a partially restored file during construction.
                return Ok(UserPreferences::salvage_from_json_bytes_with_profile(
                    &bytes, profile,
                ));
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
            let salvaged = UserPreferences::salvage_from_json_bytes_with_profile(&bytes, profile);
            match preferences_json_preserving_unknown(doc, &salvaged, profile)
                .and_then(|value| {
                    serde_json::to_string_pretty(&value)
                        .map_err(|_| persistence_error("encode salvaged preferences"))
                })
                .and_then(|json| {
                    crate::store::automatic_mutation(|| doc.write_document_text(&json))
                }) {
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
        match preferences_json_preserving_unknown(doc, &preferences, profile)
            .and_then(|value| {
                serde_json::to_string_pretty(&value)
                    .map_err(|_| persistence_error("encode migrated preferences"))
            })
            .and_then(|json| crate::store::automatic_mutation(|| doc.write_document_text(&json)))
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
    doc: &DocHandle,
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<serde_json::Value, BackendError> {
    let mut value =
        serde_json::to_value(preferences).map_err(|_| persistence_error("encode preferences"))?;
    merge_unknown_disk_fields(doc, &mut value, profile)?;
    Ok(value)
}

fn preferences_json_preserving_bytes(
    bytes: Option<&[u8]>,
    preferences: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<Value, BackendError> {
    let mut value =
        serde_json::to_value(preferences).map_err(|_| persistence_error("encode preferences"))?;
    let mut old = bytes.map(disk_fields).unwrap_or_default();
    old.retain(|key, _| {
        !crate::compat_v1_wire::is_preference_alias(key)
            && !crate::compat_v1_wire::is_retired_preference_key(key)
            && !profile.deprecated_preference_keys.contains(key)
            && profile.preference_extension(key).is_none()
    });
    merge_unknown_nested_builtin_fields(&mut value, &old)?;
    merge_unknown_top_level_disk_fields(&mut value, old)?;
    Ok(value)
}

fn read_preference_bytes(doc: &DocHandle) -> Result<Option<Vec<u8>>, BackendError> {
    doc.document_bytes()
}

fn disk_fields(bytes: &[u8]) -> Map<String, Value> {
    serde_json::from_slice(bytes).unwrap_or_default()
}

fn preserved_disk_fields(
    doc: &DocHandle,
    profile: &PlatformProfile,
) -> Result<Map<String, Value>, BackendError> {
    let mut old = read_preference_bytes(doc)?
        .as_deref()
        .map(disk_fields)
        .unwrap_or_default();
    old.retain(|key, _| {
        !crate::compat_v1_wire::is_preference_alias(key)
            && !crate::compat_v1_wire::is_retired_preference_key(key)
            && !profile.deprecated_preference_keys.contains(key)
            && profile.preference_extension(key).is_none()
    });
    Ok(old)
}

fn merge_unknown_disk_fields(
    doc: &DocHandle,
    value: &mut Value,
    profile: &PlatformProfile,
) -> Result<(), BackendError> {
    let old = preserved_disk_fields(doc, profile)?;
    merge_unknown_nested_builtin_fields(value, &old)?;
    merge_unknown_top_level_disk_fields(value, old)
}

/// The native sync target must include the same serde defaults as a subsequent
/// repository read. Preserve extension members and reject any value-changing or
/// dropping conversion before the restore journal/mutation begins.
pub(crate) fn canonicalize_sync_preferences(
    raw: Value,
    profile: &PlatformProfile,
) -> Result<Value, BackendError> {
    // This is a validated logical snapshot, not an unmigrated legacy disk file.
    // Seed current codec/migration defaults so absent receiver-only flags (for
    // example streamingInsertDefaultMigrated) cannot rewrite portable values.
    let mut input = serde_json::to_value(UserPreferences::default_for_profile(profile))
        .map_err(|_| persistence_error("encode sync preference defaults"))?;
    input.as_object_mut().ok_or_else(|| persistence_error("sync preference defaults required"))?
        .extend(raw.as_object().ok_or_else(|| persistence_error("sync preference object required"))?.clone());
    let parsed = UserPreferences::decode_value_with_profile(input, profile)
        .map_err(|_| persistence_error("decode sync target preferences"))?;
    let mut canonical = serde_json::to_value(parsed)
        .map_err(|_| persistence_error("encode sync target preferences"))?;
    let old = raw.as_object().ok_or_else(|| persistence_error("sync preference object required"))?;
    merge_unknown_nested_builtin_fields(&mut canonical, old)?;
    // The logical document validator owns the legacy capsule shadow. The
    // native codec resolves it to V2 for live use; that is not the wire value.
    if old.contains_key("capsuleDisplayModeV2") {
        if let Some(shadow) = old.get("capsuleDisplayMode") {
            canonical["capsuleDisplayMode"] = shadow.clone();
        }
    }
    crate::persistence::ensure_lossless_value(&raw, &canonical, &[])?;
    Ok(canonical)
}

fn merge_unknown_nested_builtin_fields(
    value: &mut Value,
    old: &Map<String, Value>,
) -> Result<(), BackendError> {
    for (key, previous) in old {
        if preference_field(key).is_none() {
            continue;
        }
        if let Some(current) = value.get_mut(key) {
            preserve_unknown_fields(current, previous)?;
        }
    }
    Ok(())
}

fn merge_unknown_top_level_disk_fields(
    value: &mut Value,
    mut old: Map<String, Value>,
) -> Result<(), BackendError> {
    old.retain(|key, _| preference_field(key).is_none());
    value
        .as_object_mut()
        .ok_or_else(|| persistence_error("merge preference fields"))?
        .extend(old);
    Ok(())
}

pub(crate) fn validate_whole_document_host_extensions(
    previous: &UserPreferences,
    incoming: &UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), BackendError> {
    for (key, value) in &incoming.host_extensions {
        if !profile
            .preference_extension(key)
            .is_some_and(|spec| spec.editable || previous.host_extensions.get(key) == Some(value))
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                format!("unknown or read-only preference: {key}"),
            ));
        }
    }
    Ok(())
}

fn reconcile_whole_document_host_extensions(
    previous: &UserPreferences,
    incoming: &mut UserPreferences,
    profile: &PlatformProfile,
) -> Result<(), BackendError> {
    validate_whole_document_host_extensions(previous, incoming, profile)?;
    // Legacy whole-document clients omit keys added by the host.
    for (key, value) in &previous.host_extensions {
        incoming
            .host_extensions
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }
    Ok(())
}

fn strip_local_only_preferences(value: &mut serde_json::Value, profile: &PlatformProfile) {
    if let serde_json::Value::Object(object) = value {
        object.remove("lowLatencyDictationEnabled");
        object.remove("echoCancellationEnabled");
        object.remove("audioDsp");
        object.remove("smartMicrophoneEnabled");
        object.remove("smartMicrophoneExcludedDevices");
        // Retire the removed low-memory mode from legacy sync payloads.
        object.remove("lowMemoryBackgroundEnabled");
        for spec in profile
            .declared_extensions()
            .filter(|spec| !spec.permits_sync())
        {
            object.remove(&spec.key);
        }
    }
}

fn preserve_unknown_fields(
    canonical: &mut serde_json::Value,
    old: &serde_json::Value,
) -> Result<(), BackendError> {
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
    doc: Option<DocHandle>,
    profile: PlatformProfile,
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
    fn deref(&self) -> &Self::Target {
        &self.state
    }
}
impl std::ops::DerefMut for PreferencesAccess<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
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
    pub fn open(path: impl Into<PathBuf>, profile: &PlatformProfile) -> Result<Self, BackendError> {
        Self::open_with_profile(path, profile)
    }

    pub fn open_with_profile_defaults(
        path: impl Into<PathBuf>,
        profile: &PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_with_profile(path, profile)
    }

    pub fn open_with_profile(
        path: impl Into<PathBuf>,
        profile: &PlatformProfile,
    ) -> Result<Self, BackendError> {
        let path = path.into();
        Self::open_declared(Scope::file(path), profile)
    }

    /// Opens the preferences document owned by a data directory.
    pub fn at_data_dir_with_profile(
        data_dir: impl AsRef<Path>,
        profile: &PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_declared(Scope::data_dir(data_dir.as_ref().to_path_buf()), profile)
    }

    fn open_declared(scope: Scope, profile: &PlatformProfile) -> Result<Self, BackendError> {
        let path = scope.document_path("preferences.json");
        if path.as_os_str().is_empty() {
            return Err(persistence_error("preferences path is empty"));
        }
        let doc = DocHandle::open(&scope, "preferences.json");
        let preferences = if doc.is_readonly_json()
            || crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(&path)
        {
            read_preferences(&doc, profile)?
        } else {
            crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
                &path,
                crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
                || read_preferences(&doc, profile),
            )?
        };
        Ok(Self {
            path,
            doc: Some(doc),
            profile: profile.clone(),
            state: Mutex::new(preferences),
            document_authority: Default::default(),
        })
    }

    /// Creates an in-memory fallback. Mutating calls deliberately fail instead
    /// of writing to an implicit temporary or platform directory.
    pub fn in_memory(profile: &PlatformProfile) -> Self {
        Self::in_memory_with_profile(profile)
    }

    pub fn in_memory_with_profile(profile: &PlatformProfile) -> Self {
        Self::fallback_with_profile(PathBuf::new(), profile)
    }

    /// Creates a default-valued fallback at a path selected by the host.
    /// An empty path retains the memory-only, fail-on-write behavior.
    pub fn fallback(path: impl Into<PathBuf>, profile: &PlatformProfile) -> Self {
        Self::fallback_with_profile(path, profile)
    }

    pub fn fallback_with_profile(path: impl Into<PathBuf>, profile: &PlatformProfile) -> Self {
        let path = path.into();
        let doc = (!path.as_os_str().is_empty())
            .then(|| DocHandle::open(&Scope::file(path.clone()), "preferences.json"));
        Self {
            path,
            doc,
            profile: profile.clone(),
            state: Mutex::new(UserPreferences::default_for_profile(profile)),
            document_authority: Default::default(),
        }
    }

    pub fn platform_profile(&self) -> &PlatformProfile {
        &self.profile
    }

    /// Reads the persisted payload bytes, if any.
    fn read_bytes(&self) -> Result<Option<Vec<u8>>, BackendError> {
        match &self.doc {
            Some(doc) => doc.document_bytes(),
            None => Ok(None),
        }
    }

    /// Canonical disk value that preserves fields this build does not know.
    fn preserved_document(
        &self,
        preferences: &UserPreferences,
    ) -> Result<serde_json::Value, BackendError> {
        match &self.doc {
            Some(doc) => preferences_json_preserving_unknown(doc, preferences, &self.profile),
            None => serde_json::to_value(preferences)
                .map_err(|_| persistence_error("encode preferences")),
        }
    }

    fn preserved_fields(&self) -> Result<Map<String, Value>, BackendError> {
        match &self.doc {
            Some(doc) => preserved_disk_fields(doc, &self.profile),
            None => Ok(Map::new()),
        }
    }

    fn write_text_for_sync(
        &self,
        text: &str,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        match &self.doc {
            Some(doc) => crate::persistence::guarded_write_for_sync(doc.path(), permit, || {
                doc.store_document(text).map(|_| ())
            }),
            None => Err(persistence_error("preferences store is memory only")),
        }
    }

    /// Disk representation for coordinated writes while the store is locked.
    pub(crate) fn disk_value(
        &self,
        preferences: &UserPreferences,
    ) -> Result<serde_json::Value, BackendError> {
        self.preserved_document(preferences)
    }

    pub fn get(&self) -> UserPreferences {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn dictation_references_enabled(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .dictation_references_enabled
    }

    pub(crate) fn capture_document_permission(
        &self,
    ) -> (
        UserPreferences,
        Option<crate::host_document::permission::DocumentPermit>,
    ) {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let permit = state
            .cursor_context_enabled
            .then(|| self.document_authority.permit());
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

    pub(crate) fn cloud_sync_access(&self) -> (PreferencesAccess<'_>, &Path) {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let enabled = state.cursor_context_enabled;
        (
            PreferencesAccess {
                state,
                enabled,
                authority: &self.document_authority,
            },
            &self.path,
        )
    }

    pub fn set(&self, preferences: UserPreferences) -> Result<(), BackendError> {
        self.set_and_get(preferences).map(drop)
    }

    pub(crate) fn set_and_get(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<UserPreferences, BackendError> {
        self.try_update(|current| {
            reconcile_whole_document_host_extensions(current, &mut preferences, &self.profile)?;
            // The sync transaction owns this field; stale whole-document saves cannot reroute its token.
            preferences.sync_custom_server_origin = current.sync_custom_server_origin.clone();
            *current = preferences;
            Ok(current.clone())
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
        self.read_sync_snapshot(false)
    }

    pub(crate) fn sync_snapshot_for_recovery(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Value, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        self.read_sync_snapshot(true)
    }

    fn read_sync_snapshot(&self, allow_salvage: bool) -> Result<Value, BackendError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = if let Some(bytes) = self.read_bytes()? {
            let next = match UserPreferences::decode_with_profile(&bytes, &self.profile) {
                Ok(next) => next,
                Err(_) if allow_salvage => {
                    UserPreferences::salvage_from_json_bytes_with_profile(&bytes, &self.profile)
                }
                Err(_) => return Err(persistence_error("decode sync preferences")),
            };
            self.document_transition(&state, &next);
            *state = next;
            disk_fields(&bytes)
        } else {
            Map::new()
        };
        let mut value = serde_json::to_value(&*state)
            .map_err(|_| persistence_error("encode sync preferences"))?;
        merge_unknown_nested_builtin_fields(&mut value, &old)?;
        strip_local_only_preferences(&mut value, &self.profile);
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
        let mut old = self.preserved_fields()?;
        if let serde_json::Value::Object(object) = &mut value {
            for spec in self
                .profile
                .declared_extensions()
                .filter(|spec| !spec.permits_sync())
            {
                match state.host_extensions.get(&spec.key) {
                    Some(local) => {
                        object.insert(spec.key.clone(), local.clone());
                    }
                    None => {
                        object.remove(&spec.key);
                    }
                }
            }
            object.insert(
                "lowLatencyDictationEnabled".to_string(),
                serde_json::Value::Bool(state.low_latency_dictation_enabled),
            );
            object.insert(
                "echoCancellationEnabled".to_string(),
                serde_json::Value::Bool(state.echo_cancellation_enabled),
            );
            object.insert(
                "smartMicrophoneEnabled".to_string(),
                serde_json::Value::Bool(state.smart_microphone_enabled),
            );
            object.insert(
                "smartMicrophoneExcludedDevices".to_string(),
                serde_json::to_value(&state.smart_microphone_excluded_devices)
                    .map_err(|_| persistence_error("encode local smartMicrophoneExcludedDevices"))?,
            );
            let mut audio_dsp = serde_json::to_value(&state.audio_dsp)
                .map_err(|_| persistence_error("encode local audioDsp"))?;
            if let Some(previous) = old.remove("audioDsp") {
                preserve_unknown_fields(&mut audio_dsp, &previous)?;
            }
            object.insert("audioDsp".into(), audio_dsp);
        }
        let parsed = UserPreferences::decode_value_with_profile(value.clone(), &self.profile)
            .map_err(|_| persistence_error("validate restored preferences"))?;
        merge_unknown_top_level_disk_fields(&mut value, old)?;
        let bytes = serde_json::to_string_pretty(&value)
            .map_err(|_| persistence_error("encode restored preferences"))?;
        self.write_text_for_sync(&bytes, permit)?;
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
        self.try_update(|preferences| Ok(update(preferences)))
    }

    pub(crate) fn try_update<R>(
        &self,
        update: impl FnOnce(&mut UserPreferences) -> Result<R, BackendError>,
    ) -> Result<R, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation_deciding(&self.path, || {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let doc = self
                .doc
                .as_ref()
                .ok_or_else(|| persistence_error("preferences store is memory only"))?;
            let (result, origin, next) = doc.update_document(|previous_payload| {
                let previous_bytes = previous_payload.map(str::as_bytes);
                let mut next = match previous_bytes {
                    Some(bytes) if !bytes.is_empty() => {
                        UserPreferences::decode_with_profile(bytes, &self.profile)
                            .map_err(|_| persistence_error("decode preferences before save"))?
                    }
                    _ => state.clone(),
                };
                let previous =
                    preferences_json_preserving_bytes(previous_bytes, &next, &self.profile)?;
                let result = update(&mut next)?;
                if next
                    .host_extensions
                    .keys()
                    .any(|key| self.profile.preference_extension(key).is_none())
                {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "undeclared preference extension",
                    ));
                }
                let value =
                    preferences_json_preserving_bytes(previous_bytes, &next, &self.profile)?;
                let changed = crate::cloud_sync_e2ee_documents::registry::PREFERENCE_FIELDS
                    .iter()
                    .any(|field| {
                        field.class
                            != crate::cloud_sync_e2ee_documents::registry::PreferenceClass::Excluded
                            && previous.get(field.key) != value.get(field.key)
                    })
                    || self.profile.declared_extensions().any(|spec| {
                        spec.permits_sync() && previous.get(&spec.key) != value.get(&spec.key)
                    });
                let origin = if changed {
                    crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User
                } else {
                    crate::cloud_sync_e2ee_store::gate::ChangeOrigin::LocalOnly
                };
                let json = serde_json::to_string_pretty(&value)
                    .map_err(|_| persistence_error("encode preferences"))?;
                Ok((json, (result, origin, next)))
            })?;
            self.document_transition(&state, &next);
            *state = next;
            Ok((result, origin))
        })
    }

    pub fn set_preserving_current_style_preferences(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        self.try_update(|current| {
            reconcile_whole_document_host_extensions(current, &mut preferences, &self.profile)?;
            preferences.preserve_style_preferences_from(current);
            preferences.sync_custom_server_origin = current.sync_custom_server_origin.clone();
            *current = preferences;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;
    use crate::shared_types::{builtin_style_pack_id, PolishMode};
    use crate::fs_ops as fs;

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

        let preferences = read_preferences(
            &crate::store::DocHandle::open(
                &crate::store::Scope::file(path.clone()),
                "preferences.json",
            ),
            &crate::PlatformProfile::windows(),
        )
        .expect("read preferences");
        assert!(preferences.streaming_insert);
        assert!(preferences.streaming_insert_default_migrated);

        let saved: serde_json::Value = serde_json::from_slice(
            &crate::store::debug_file_document_bytes(&path, "preferences.json")
                .expect("read saved preferences"),
        )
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

        let preferences = read_preferences(
            &crate::store::DocHandle::open(
                &crate::store::Scope::file(path.clone()),
                "preferences.json",
            ),
            &crate::PlatformProfile::windows(),
        )
        .expect("salvage preferences");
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
            &crate::store::debug_file_document_bytes(&path, "preferences.json")
                .expect("read salvaged preferences")
        )
        .is_ok());

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn store_preserves_style_fields_during_settings_updates() {
        let (directory, path) = temporary_preferences_path();
        let store = PreferencesStore::open(&path, &crate::PlatformProfile::portable())
            .expect("open preferences");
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
            "smartMicrophoneEnabled": true,
            "smartMicrophoneExcludedDevices": ["BlackHole 2ch"],
            "microphoneDeviceName": "Built-in Mic",
        });
        strip_local_only_preferences(&mut value, &PlatformProfile::linux());
        assert!(value.get("lowLatencyDictationEnabled").is_none());
        assert!(value.get("echoCancellationEnabled").is_none());
        assert!(value.get("audioDsp").is_none());
        assert!(value.get("smartMicrophoneEnabled").is_none());
        assert!(value.get("smartMicrophoneExcludedDevices").is_none());
        assert_eq!(value["microphoneDeviceName"], "Built-in Mic");
    }

    #[test]
    fn missing_low_latency_preference_defaults_off() {
        let preferences: UserPreferences = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(!preferences.low_latency_dictation_enabled);
    }

    #[test]
    fn empty_missing_memory_and_fallback_stores_use_the_injected_defaults() {
        let (directory, path) = temporary_preferences_path();
        let mut profile = PlatformProfile::windows();
        profile.default_asr_provider = "injected".into();
        let missing = PreferencesStore::open_with_profile(&path, &profile).unwrap();
        fs::write(&path, b"").unwrap();
        let empty = PreferencesStore::open_with_profile_defaults(&path, &profile).unwrap();
        for store in [
            missing,
            empty,
            PreferencesStore::in_memory_with_profile(&profile),
            PreferencesStore::fallback_with_profile(&path, &profile),
        ] {
            let prefs = store.get();
            assert_eq!(prefs.active_asr_provider, "injected");
            assert_eq!(prefs.hotkey.trigger, profile.hotkeys.default_legacy_trigger);
            assert_eq!(
                prefs.selection_polish_hotkey,
                profile.hotkeys.default_selection_polish_hotkey
            );
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn extension_edits_and_restore_obey_the_profile_on_disk_in_ipc_and_in_sync() {
        use serde_json::json;
        let (directory, path) = temporary_preferences_path();
        let gate = crate::cloud_sync_e2ee_store::gate::open_for_data_dir(&directory).unwrap();
        let profile = PlatformProfile::windows().with_preference_extensions(
            [("rules", true), ("localOnly", false), ("privateKey", true)]
                .map(|(key, syncable)| crate::PreferenceExtensionSpec {
                    key: key.into(),
                    editable: true,
                    syncable,
                })
                .into(),
        );
        fs::write(
            &path,
            br#"{"rules":[{"match":"foo"}],"diskOnly":[{"nested":1}]}"#,
        )
        .unwrap();
        let store = PreferencesStore::open_with_profile(&path, &profile).unwrap();
        let generation = gate.generation().unwrap();
        store
            .update(|prefs| {
                prefs
                    .host_extensions
                    .insert("localOnly".into(), json!("local"));
                prefs
                    .host_extensions
                    .insert("privateKey".into(), json!("local secret"));
            })
            .unwrap();
        assert_eq!(gate.generation().unwrap(), generation);
        store
            .update(|prefs| {
                prefs
                    .host_extensions
                    .insert("rules".into(), json!([{"replace":"bar"}]))
            })
            .unwrap();
        assert!(gate.generation().unwrap() > generation);
        let ipc = serde_json::to_value(store.get()).unwrap();
        assert!(ipc.get("diskOnly").is_none());
        assert_eq!(ipc["rules"], json!([{"replace":"bar"}]));
        let mut snapshot = store.sync_snapshot_readonly().unwrap();
        assert!(snapshot.get("diskOnly").is_none());
        assert!(snapshot.get("localOnly").is_none());
        assert!(snapshot.get("privateKey").is_none());
        snapshot["rules"] = json!([{"restore": true}]);
        snapshot["localOnly"] = json!("remote");
        store
            .sync_replace_raw(snapshot, &gate.try_exclusive().unwrap())
            .unwrap();
        let live = store.get();
        assert_eq!(live.host_extensions["rules"], json!([{"restore":true}]));
        assert_eq!(live.host_extensions["localOnly"], "local");
        assert_eq!(live.host_extensions["privateKey"], "local secret");
        let persisted: serde_json::Value = serde_json::from_slice(
            &crate::store::debug_file_document_bytes(&path, "preferences.json").unwrap(),
        )
        .unwrap();
        assert_eq!(persisted["localOnly"], "local");
        assert_eq!(persisted["diskOnly"], json!([{"nested":1}]));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn in_memory_store_refuses_implicit_persistence() {
        let store = PreferencesStore::in_memory(&crate::PlatformProfile::portable());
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
        let store = PreferencesStore::open(
            dir.join("preferences.json"),
            &crate::PlatformProfile::portable(),
        )
        .unwrap();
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
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }
}
