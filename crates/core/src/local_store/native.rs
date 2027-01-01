//! Materialization is preflighted completely before the first repository write.
use super::{
    state::ScopeState, CoreSyncStore, DeviceExtensionKey, ExclusivePermit, NativeSelection,
};
use crate::credentials::SyncCredentials;
use crate::local_documents::registry::{preference_field, PreferenceClass};
use crate::local_documents::*;
use crate::local_documents::{DocumentKind, LogicalDocument};
use crate::types::{
    CorrectionRule, DictationSession, DictionaryEntry, VocabPreset, VocabPresetStore,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

struct NativeRestore {
    preferences: Value,
    ui: SecretJson,
    windows: SecretJson,
    credentials: Option<SyncCredentials>,
    dictionary: Vec<DictionaryEntry>,
    corrections: Vec<CorrectionRule>,
    history: Option<Vec<DictationSession>>,
    presets: VocabPresetStore,
    styles: Vec<StylePackRecord>,
    activity: Vec<ActivityRecord>,
    state: ScopeState,
}

fn typed<T: DeserializeOwned>(value: &Value) -> DocumentResult<T> {
    serde_json::from_value(value.clone()).map_err(|_| DocumentError::Unsupported)
}
fn ordered<T: DeserializeOwned>(
    documents: &[LogicalDocument],
    kind: DocumentKind,
) -> DocumentResult<Vec<T>> {
    let mut values: Vec<_> = documents.iter().filter(|doc| doc.kind == kind).collect();
    values.sort_by_key(|doc| {
        doc.value
            .get("sortIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    });
    values.into_iter().map(|doc| typed(&doc.value)).collect()
}

pub(super) fn canonicalize_native_documents(
    desired: ValidatedSyncDocuments,
) -> DocumentResult<ValidatedSyncDocuments> {
    let mut set = desired.documents().clone();
    for doc in &mut set.documents {
        let original = doc.value.clone();
        let mut canonical = match doc.kind {
            DocumentKind::Dictionary => serde_json::to_value(typed::<DictionaryEntry>(&original)?),
            DocumentKind::Corrections => serde_json::to_value(typed::<CorrectionRule>(&original)?),
            DocumentKind::History => serde_json::to_value(typed::<DictationSession>(&original)?),
            DocumentKind::StylePacks => {
                let mut record: StylePackRecord = typed(&original)?;
                let pack: crate::style_packs::StylePack = typed(record.pack.expose())?;
                let mut canonical =
                    serde_json::to_value(pack).map_err(|_| DocumentError::InvalidDocument)?;
                crate::persistence::ensure_lossless_value(record.pack.expose(), &canonical, &[])
                    .map_err(|_| DocumentError::Unsupported)?;
                canonical
                    .as_object_mut()
                    .ok_or(DocumentError::InvalidDocument)?
                    .remove("iconPath");
                canonical
                    .as_object_mut()
                    .ok_or(DocumentError::InvalidDocument)?
                    .remove("active");
                record.pack = SecretJson::new(canonical);
                serde_json::to_value(record)
            }
            _ => continue,
        }
        .map_err(|_| DocumentError::InvalidDocument)?;
        crate::persistence::ensure_lossless_value(&original, &canonical, &["sortIndex"])
            .map_err(|_| DocumentError::Unsupported)?;
        if let Some(index) = original.get("sortIndex") {
            canonical
                .as_object_mut()
                .ok_or(DocumentError::InvalidDocument)?
                .insert("sortIndex".into(), index.clone());
        }
        doc.value = canonical;
    }
    // Older sync snapshots kept public provider settings only in the
    // credential record. Normalize those records into the channel projection
    // before restore verification so legacy snapshots remain round-trippable.
    let public_accounts: Vec<(String, std::collections::BTreeMap<String, String>)> = set
        .documents
        .iter()
        .filter(|doc| doc.kind == DocumentKind::ProviderCredentials)
        .filter_map(|doc| {
            let record: ProviderCredentialRecord = typed(&doc.value).ok()?;
            Some((doc.id.clone(), record.accounts.clone()))
        })
        .collect();
    for channel in set
        .documents
        .iter_mut()
        .filter(|doc| doc.kind == DocumentKind::Channels)
    {
        let Some((_, accounts)) = public_accounts.iter().find(|(id, _)| id == &channel.id) else {
            continue;
        };
        let record: ChannelRecord = typed(&channel.value)?;
        let public: std::collections::BTreeMap<_, _> = accounts
            .iter()
            .filter(|(account, value)| {
                crate::local_documents::registry::public_credential_account(
                    record.namespace,
                    account,
                ) && crate::local_documents::registry::public_credential_value_safe(account, value)
            })
            .map(|(account, value)| (account.clone(), value.clone()))
            .collect();
        if public.is_empty() {
            continue;
        }
        let object = channel
            .value
            .as_object_mut()
            .ok_or(DocumentError::InvalidDocument)?;
        let configuration = object
            .entry("configuration")
            .or_insert_with(|| serde_json::json!({}));
        let configuration = configuration
            .as_object_mut()
            .ok_or(DocumentError::InvalidDocument)?;
        for (account, value) in public {
            configuration.entry(account).or_insert(Value::String(value));
        }
    }
    validate_sync_documents(set, desired.observed_revision())
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LocalRollbackState {
    schema_version: u32,
    #[serde(default)]
    testing_features_enabled: bool,
    coding_agent_enabled: bool,
    active_asr_provider: String,
    active_llm_provider: String,
    active_omni_provider: String,
    /// Receiver-only availability; no audio bytes or paths ever enter the journal.
    history_audio_markers: std::collections::BTreeMap<String, Option<bool>>,
    /// Only the receiver's encrypted local journal retains archive names. The list uses the
    /// exact order of the authenticated before-image, never positions from a peer's image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_attachments: Option<std::collections::BTreeMap<String, Vec<Option<String>>>>,
}

impl CoreSyncStore {
    #[cfg(test)]
    pub(super) fn capture_local_rollback_state(
        &self,
        permit: &ExclusivePermit,
    ) -> DocumentResult<SecretJson> {
        self.capture_selected_rollback_state(permit, NativeSelection::FULL)
    }

    pub(super) fn capture_selected_rollback_state(
        &self,
        permit: &ExclusivePermit,
        selection: NativeSelection,
    ) -> DocumentResult<SecretJson> {
        let value = self
            .inner
            .repositories
            .preferences
            .sync_snapshot(permit)
            .map_err(|_| DocumentError::CaptureFailed)?;
        let prefs = crate::UserPreferences::decode_value_with_profile(
            value,
            self.inner.repositories.preferences.platform_profile(),
        )
        .map_err(|_| DocumentError::Unsupported)?;
        let history = if selection.history {
            self.inner
                .repositories
                .history
                .sync_snapshot(permit)
                .map_err(|_| DocumentError::CaptureFailed)?
        } else {
            Vec::new()
        };
        let mut history_audio_markers = std::collections::BTreeMap::new();
        let mut attachments = std::collections::BTreeMap::new();
        for record in history {
            if record
                .references
                .iter()
                .any(|reference| reference.stored_file.is_some())
            {
                attachments.insert(
                    record.id.clone(),
                    record
                        .references
                        .into_iter()
                        .map(|reference| reference.stored_file)
                        .collect(),
                );
            }
            if history_audio_markers
                .insert(record.id, record.has_audio_recording)
                .is_some()
            {
                return Err(DocumentError::DuplicateId);
            }
        }
        SecretJson::from_serializable(&LocalRollbackState {
            schema_version: 1,
            testing_features_enabled: prefs.testing_features_enabled,
            coding_agent_enabled: prefs.coding_agent_enabled,
            active_asr_provider: prefs.active_asr_provider,
            active_llm_provider: prefs.active_llm_provider,
            active_omni_provider: prefs.active_omni_provider,
            history_audio_markers,
            history_attachments: Some(attachments),
        })
    }

    fn restore_local_preferences(
        &self,
        local: LocalRollbackState,
        permit: &ExclusivePermit,
    ) -> DocumentResult<()> {
        let mut current = self
            .inner
            .repositories
            .preferences
            .sync_snapshot(permit)
            .map_err(|_| DocumentError::CaptureFailed)?;
        let object = current
            .as_object_mut()
            .ok_or(DocumentError::InvalidDocument)?;
        object.insert(
            "testingFeaturesEnabled".into(),
            Value::Bool(local.testing_features_enabled),
        );
        object.insert(
            "codingAgentEnabled".into(),
            Value::Bool(local.coding_agent_enabled),
        );
        object.insert(
            "activeAsrProvider".into(),
            Value::String(local.active_asr_provider),
        );
        object.insert(
            "activeLlmProvider".into(),
            Value::String(local.active_llm_provider),
        );
        object.insert(
            "activeOmniProvider".into(),
            Value::String(local.active_omni_provider),
        );
        self.inner
            .repositories
            .preferences
            .sync_replace_raw(current, permit)
            .map_err(|_| DocumentError::RecoveryRequired)
    }

    pub(super) fn restore_local_rollback_state(
        &self,
        value: &SecretJson,
        permit: &ExclusivePermit,
        selection: NativeSelection,
    ) -> DocumentResult<()> {
        let local: LocalRollbackState = typed(value.expose())?;
        if local.schema_version != 1 {
            return Err(DocumentError::Unsupported);
        }
        if !selection.history {
            return self.restore_local_preferences(local, permit);
        }
        // Logical rollback restores the rows first. Require the same complete identity set,
        // then restore only this receiver's original metadata, never a cloud media flag.
        let mut history = self
            .inner
            .repositories
            .history
            .sync_snapshot(permit)
            .map_err(|_| DocumentError::CaptureFailed)?;
        let ids: std::collections::BTreeSet<_> =
            history.iter().map(|record| record.id.as_str()).collect();
        if ids.len() != history.len()
            || history.len() != local.history_audio_markers.len()
            || !ids
                .iter()
                .all(|id| local.history_audio_markers.contains_key(*id))
        {
            return Err(DocumentError::RecoveryRequired);
        }
        for record in &mut history {
            record.has_audio_recording = local.history_audio_markers[&record.id];
            if let Some(attachments) = &local.history_attachments {
                let files = attachments.get(&record.id);
                if files.is_some_and(|files| files.len() != record.references.len()) {
                    return Err(DocumentError::RecoveryRequired);
                }
                for (index, reference) in record.references.iter_mut().enumerate() {
                    reference.stored_file = files.and_then(|files| files[index].clone());
                }
            }
        }
        self.inner
            .repositories
            .history
            .sync_replace_all(&history, permit)
            .map_err(|_| DocumentError::RecoveryRequired)?;
        self.restore_local_preferences(local, permit)
    }

    async fn preflight_native(
        &self,
        scope: &SyncScope,
        desired: &ValidatedSyncDocuments,
        permit: &ExclusivePermit,
        allow_salvage: bool,
    ) -> DocumentResult<NativeRestore> {
        let selection = self.selection(scope);
        let device = self.device();
        let mut state =
            ScopeState::decode(scope, self.extensions().read_scope(scope.clone()).await?)?;
        let store = &self.inner.repositories.preferences;
        let current = if allow_salvage {
            store.sync_snapshot_for_recovery(permit)
        } else {
            store.sync_snapshot(permit)
        }
        .map_err(|_| DocumentError::CaptureFailed)?;
        let mut preferences = current.clone();
        let map = preferences
            .as_object_mut()
            .ok_or(DocumentError::InvalidDocument)?;
        // Materialization carries forward optional fields omitted by a peer. Rebuild
        // them from this complete image so a tombstone or an absent rollback value clears them.
        let profile = store.platform_profile();
        map.retain(|key, _| {
            preference_field(key).is_some() && !is_optional_portable_preference(key)
        });
        let mut retained = Vec::new();
        let mut ui = serde_json::Map::new();
        let mut channels = Vec::new();
        let mut credentials = Vec::new();
        let mut windows = Vec::<WindowPosition>::new();
        let mut styles = Vec::<StylePackRecord>::new();
        let mut activity = Vec::<ActivityRecord>::new();
        let mut preset_records = Vec::<VocabularyPresetRecord>::new();
        let docs = &desired.documents().documents;
        for doc in docs {
            if !selection.permits(doc.kind) {
                return Err(DocumentError::ExcludedField);
            }
            match doc.kind {
                DocumentKind::Preferences => match preference_field(&doc.id) {
                    Some(field) if field.class == PreferenceClass::Portable => {
                        map.insert(doc.id.clone(), doc.value.clone());
                    }
                    None if profile
                        .preference_extension(&doc.id)
                        .is_some_and(|spec| spec.permits_sync()) =>
                    {
                        map.insert(doc.id.clone(), doc.value.clone());
                    }
                    None => retained.push(doc.clone()),
                    _ => return Err(DocumentError::ExcludedField),
                },
                DocumentKind::UiPreferences
                    if matches!(doc.id.as_str(), "locale" | "fontScale") =>
                {
                    ui.insert(doc.id.clone(), doc.value.clone());
                }
                DocumentKind::UiPreferences => retained.push(doc.clone()),
                DocumentKind::Channels => channels.push(typed(&doc.value)?),
                DocumentKind::ProviderCredentials => credentials.push(typed(&doc.value)?),
                DocumentKind::DeviceProfile if doc.id == device.id => {
                    let profile: DeviceProfileRecord = typed(&doc.value)?;
                    if profile.device.os != device.os || profile.device.arch != device.arch {
                        return Err(DocumentError::Unsupported);
                    }
                    for (key, value) in profile
                        .preferences
                        .expose()
                        .as_object()
                        .ok_or(DocumentError::InvalidDocument)?
                    {
                        if preference_field(key)
                            .is_none_or(|field| field.class != PreferenceClass::DeviceProfile)
                        {
                            return Err(DocumentError::Unsupported);
                        }
                        map.insert(key.clone(), value.clone());
                    }
                    channels.extend(profile.channels);
                    credentials.extend(profile.provider_credentials);
                    windows = profile.window_positions;
                }
                DocumentKind::DeviceProfile => retained.push(doc.clone()),
                DocumentKind::StylePacks => {
                    let mut record: StylePackRecord = typed(&doc.value)?;
                    let mut pack: crate::style_packs::StylePack = typed(record.pack.expose())?;
                    let was_imported = pack.kind == crate::style_packs::StylePackKind::Imported;
                    crate::style_packs::normalize_synced_builtin_pack(&mut pack);
                    let recognized_projection =
                        was_imported && pack.kind == crate::style_packs::StylePackKind::Builtin;
                    let known_builtin = crate::style_packs::builtin_style_packs()
                        .iter()
                        .any(|builtin| builtin.id == pack.id);
                    let legacy = legacy_builtin_style_id(&pack.id);
                    if legacy && pack.kind != crate::style_packs::StylePackKind::Builtin
                        || !legacy
                            && pack.kind == crate::style_packs::StylePackKind::Builtin
                            && !known_builtin
                            && !recognized_projection
                            && !crate::style_packs::releases::is_known_intent_release(&pack)
                    {
                        return Err(DocumentError::Unsupported);
                    }
                    // Keep an edited projection imported, even at the official ID.
                    // Only the style module can prove an unedited release/alias.
                    record.pack = SecretJson::from_serializable(&pack)?;
                    if let Some(icon) = &record.icon {
                        validate_icon(icon)?;
                    }
                    styles.push(record);
                }
                DocumentKind::Activity => {
                    let record: ActivityRecord = typed(&doc.value)?;
                    u32::try_from(record.count).map_err(|_| DocumentError::Unsupported)?;
                    activity.push(record);
                }
                DocumentKind::VocabularyPresets => {
                    let record: VocabularyPresetRecord = typed(&doc.value)?;
                    if record.origin == PresetOrigin::BuiltinState && record.id == "ai-research" {
                        // This preset was merged into programmer. Keep the old state for clients
                        // that still expose it, without changing the receiver's programmer setting.
                        retained.push(doc.clone());
                    } else {
                        preset_records.push(record);
                    }
                }
                DocumentKind::Dictionary | DocumentKind::Corrections | DocumentKind::History => {}
            }
        }
        if let Some(mode) = map.get("capsuleDisplayModeV2").cloned() {
            map.insert("capsuleDisplayMode".into(), mode);
        }
        if styles.is_empty()
            || !styles.iter().any(|style| {
                style.pack.expose().get("enabled").and_then(Value::as_bool) == Some(true)
            })
        {
            return Err(DocumentError::InvalidReference);
        }
        // Restored executable/workspace data never silently activates an existing permission.
        if [
            "codingAgentProvider",
            "codingAgentModel",
            "codingAgentPermissionMode",
            "codingAgentExe",
            "codingAgentWorkdir",
        ]
        .iter()
        .any(|key| current.get(key) != map.get(*key))
        {
            map.insert("codingAgentEnabled".into(), Value::Bool(false));
        }
        let credentials = if selection.credentials {
            for channel in &channels {
                let Some(record) = credentials.iter_mut().find(|record| {
                    record.channel_id == channel.id && record.namespace == channel.namespace
                }) else {
                    return Err(DocumentError::InvalidReference);
                };
                for (account, value) in &channel.configuration {
                    record.accounts.insert(account.clone(), value.clone());
                }
            }
            validate_credential_set(&channels, &credentials)?;
            for (namespace, key) in [
                (SyncNamespace::Asr, "activeAsrProvider"),
                (SyncNamespace::Llm, "activeLlmProvider"),
                (SyncNamespace::Omni, "activeOmniProvider"),
            ] {
                let active = channels
                    .iter()
                    .find(|channel| channel.namespace == namespace && channel.active)
                    .map(|channel| channel.id.clone())
                    .unwrap_or_default();
                map.insert(key.into(), Value::String(active));
            }
            Some(SyncCredentials {
                channels,
                credentials,
            })
        } else {
            if !channels.is_empty() || !credentials.is_empty() {
                return Err(DocumentError::ExcludedField);
            }
            None
        };
        for record in &mut styles {
            crate::style_packs::RawRepresentation::Local
                .apply(record.pack.expose_mut(), &mut preferences);
        }
        crate::UserPreferences::decode_value_with_profile(preferences.clone(), profile)
            .map_err(|_| DocumentError::Unsupported)?;
        if !ui.contains_key("locale") || !ui.contains_key("fontScale") {
            return Err(DocumentError::Unsupported);
        }
        preset_records.sort_by_key(|record| (record.order, record.id.clone()));
        let builtin_ids: Vec<_> = crate::vocabulary::builtin_vocab_presets()
            .into_iter()
            .map(|item| item.id)
            .collect();
        let mut presets = VocabPresetStore::default();
        for record in preset_records {
            match record.origin {
                PresetOrigin::BuiltinState => {
                    if !builtin_ids.contains(&record.id) {
                        return Err(DocumentError::Unsupported);
                    }
                    if !record.enabled {
                        presets.disabled_builtin_preset_ids.push(record.id);
                    }
                }
                origin => {
                    if !record.enabled {
                        return Err(DocumentError::Unsupported);
                    }
                    let preset = VocabPreset {
                        id: record.id,
                        name: record.name.ok_or(DocumentError::InvalidDocument)?,
                        phrases: record.phrases,
                    };
                    if origin == PresetOrigin::Custom {
                        presets.custom.push(preset);
                    } else {
                        presets.overrides.push(preset);
                    }
                }
            }
        }
        let history = if selection.history {
            // Availability is local metadata, never imported from the cloud. Existing records
            // keep the receiver's own marker; newly restored records never claim remote media.
            let local_history = self
                .inner
                .repositories
                .history
                .sync_snapshot(permit)
                .map_err(|_| DocumentError::CaptureFailed)?;
            let mut local_media: std::collections::BTreeMap<_, _> = local_history
                .into_iter()
                .map(|record| (record.id, (record.has_audio_recording, record.references)))
                .collect();
            let mut history: Vec<DictationSession> = ordered(docs, DocumentKind::History)?;
            for record in &mut history {
                let Some((audio, references)) = local_media.remove(&record.id) else {
                    record.has_audio_recording = Some(false);
                    continue;
                };
                record.has_audio_recording = audio;
                // Only reattach a receiver-owned file to the same logical reference. Neither
                // list position nor a matching sequence alone identifies an attachment.
                let mut attachments = std::collections::BTreeMap::new();
                for mut reference in references {
                    if let Some(file) = reference.stored_file.take() {
                        attachments.insert(reference.sequence, (reference, file));
                    }
                }
                for reference in &mut record.references {
                    if let Some((original, file)) = attachments.remove(&reference.sequence) {
                        if *reference == original {
                            reference.stored_file = Some(file);
                        }
                    }
                }
            }
            Some(history)
        } else {
            None
        };
        state.retained_documents = retained;
        state.tombstones = desired.documents().tombstones.clone();
        state.observed_revision = desired.observed_revision();
        Ok(NativeRestore {
            preferences,
            ui: SecretJson::new(Value::Object(ui)),
            windows: SecretJson::from_serializable(&windows)?,
            credentials,
            dictionary: ordered(docs, DocumentKind::Dictionary)?,
            corrections: ordered(docs, DocumentKind::Corrections)?,
            history,
            presets,
            styles,
            activity,
            state,
        })
    }

    pub(super) async fn validate_native(
        &self,
        scope: &SyncScope,
        desired: &ValidatedSyncDocuments,
        permit: &ExclusivePermit,
    ) -> DocumentResult<()> {
        self.preflight_native(scope, desired, permit, false)
            .await
            .map(|_| ())
    }

    pub(super) async fn replace_native(
        &self,
        scope: &SyncScope,
        desired: &ValidatedSyncDocuments,
        permit: &ExclusivePermit,
        allow_salvage: bool,
    ) -> DocumentResult<()> {
        let prepared = self
            .preflight_native(scope, desired, permit, allow_salvage)
            .await?;
        let repositories = &self.inner.repositories;
        let replace_stage_err = |stage: &'static str, error: crate::BackendError| {
            log::warn!(
                "[e2ee-restore] stage=replace_native_{stage} code={:?}",
                error.code
            );
            DocumentError::CaptureFailed
        };
        // The durable before/after journal and recovery marker already exist here.
        repositories
            .vocabulary
            .sync_replace_all(&prepared.dictionary, permit)
            .map_err(|error| replace_stage_err("vocabulary", error))?;
        repositories
            .correction_rules
            .sync_replace_all(&prepared.corrections, permit)
            .map_err(|error| replace_stage_err("corrections", error))?;
        if let Some(history) = prepared.history {
            repositories
                .history
                .sync_replace_all(&history, permit)
                .map_err(|error| replace_stage_err("history", error))?;
            repositories
                .activity
                .sync_replace_records(&prepared.activity, permit)
                .map_err(|error| replace_stage_err("activity", error))?;
        }
        crate::vocabulary::save_vocab_presets_for_sync(
            &self.inner.data_dir,
            &prepared.presets,
            permit,
        )
        .map_err(|error| replace_stage_err("vocab_presets", error))?;
        repositories
            .style_packs
            .sync_replace_all(&prepared.styles, permit)
            .map_err(|error| replace_stage_err("style_packs", error))?;
        repositories
            .preferences
            .sync_replace_raw(prepared.preferences, permit)
            .map_err(|error| replace_stage_err("preferences", error))?;
        if let Some(credentials) = prepared.credentials {
            self.inner
                .credentials
                .replace_sync_credentials(credentials, permit)
                .await
                .map_err(|error| replace_stage_err("credentials", error))?;
        }
        self.extensions()
            .write_device(DeviceExtensionKey::UiPreferences, prepared.ui)
            .await?;
        self.extensions()
            .write_device(DeviceExtensionKey::WindowPositions, prepared.windows)
            .await?;
        self.extensions()
            .write_scope(scope.clone(), prepared.state.secret_json()?)
            .await
    }
}
