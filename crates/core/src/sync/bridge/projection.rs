use crate::local_documents::{
    identifier,
    mobile_whitelist::{
        is_mobile_whitelisted, overlay_local_settings_for_restore, project_mobile_whitelist,
    },
    normalize_merged_collection_order,
    registry::{preference_field, PreferenceClass},
    validate_sync_documents, DocumentError, DocumentKind as Kind, DocumentResult, DocumentSet,
    LogicalDocument, Tombstone, ValidatedSyncDocuments, DOCUMENT_SCHEMA_VERSION,
};
use crate::{PlatformProfile, UserPreferences};
use openless_sync_client::{LocalRecord, Scopes, SyncScope};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// An endpoint and its secrets are one indivisible record. They never travel in Core.
const FAMILIES: &[(Kind, SyncScope, &str)] = &[
    (Kind::Dictionary, SyncScope::Core, "dictionary"),
    (Kind::Corrections, SyncScope::Core, "correction"),
    (Kind::VocabularyPresets, SyncScope::Core, "preset"),
    (Kind::StylePacks, SyncScope::Core, "style"),
    (Kind::Preferences, SyncScope::Core, "preference"),
    (Kind::UiPreferences, SyncScope::Core, "ui"),
    (Kind::Activity, SyncScope::History, "activity"),
    (Kind::History, SyncScope::History, "history"),
    (Kind::Channels, SyncScope::Credentials, "credentials"),
];

const ACTIVE: &str = "activeChannel";

pub(crate) const CHANNEL_SELECTIONS: [&str; 3] = [
    "activeChannel:asr",
    "activeChannel:llm",
    "activeChannel:omni",
];
pub(crate) fn is_channel_selection(id: &str) -> bool {
    CHANNEL_SELECTIONS.contains(&id)
}

fn selection(row: &LocalRecord) -> DocumentResult<(&str, Option<String>)> {
    if row.scope != SyncScope::Core || !is_channel_selection(&row.id) {
        return Err(DocumentError::ExcludedField);
    }
    if row.versions.len() != 1 {
        return Err(DocumentError::ConflictChoiceRequired);
    }
    let (_, namespace) = row
        .id
        .split_once(':')
        .ok_or(DocumentError::InvalidDocument)?;
    let target = row
        .versions
        .first()
        .and_then(Option::as_deref)
        .map(serde_json::from_str::<String>)
        .transpose()
        .map_err(|_| DocumentError::InvalidDocument)?;
    if let Some(id) = &target {
        let (category, channel_id) = id.split_once(':').ok_or(DocumentError::InvalidReference)?;
        if category != namespace {
            return Err(DocumentError::InvalidReference);
        }
        identifier(channel_id)?;
    }
    Ok((namespace, target))
}

pub(super) struct Projection<'a> {
    profile: &'a PlatformProfile,
    scopes: &'a Scopes,
    mobile: bool,
}

impl<'a> Projection<'a> {
    pub(super) fn new(profile: &'a PlatformProfile, scopes: &'a Scopes, mobile: bool) -> Self {
        Self {
            profile,
            scopes,
            mobile,
        }
    }

    fn permits(&self, kind: Kind, id: &str) -> bool {
        if self.mobile && !is_mobile_whitelisted(kind) {
            return false;
        }
        match kind {
            Kind::Preferences => preference_field(id).map_or_else(
                || {
                    self.profile
                        .preference_extension(id)
                        .is_some_and(|spec| spec.permits_sync())
                },
                |field| field.class == PreferenceClass::Portable,
            ),
            Kind::UiPreferences => matches!(id, "locale" | "fontScale"),
            Kind::DeviceProfile => false,
            _ => true,
        }
    }

    pub(super) fn records(
        &self,
        set: &DocumentSet,
        joining: bool,
    ) -> DocumentResult<Vec<LocalRecord>> {
        let defaults = joining.then(|| Defaults::new(self.profile)).transpose()?;
        let credentials: BTreeMap<_, _> = if self.scopes.contains(&SyncScope::Credentials) {
            set.documents
                .iter()
                .filter(|doc| doc.kind == Kind::ProviderCredentials)
                .map(|doc| (doc.id.as_str(), &doc.value))
                .collect()
        } else {
            BTreeMap::new()
        };
        let mut rows = Vec::new();
        for doc in &set.documents {
            let Some(&(_, scope, prefix)) = FAMILIES.iter().find(|&&(kind, _, _)| kind == doc.kind)
            else {
                continue;
            };
            if !self.scopes.contains(&scope)
                || !self.permits(doc.kind, &doc.id)
                || defaults.as_ref().is_some_and(|values| values.contains(doc))
            {
                continue;
            }
            let value = if doc.kind == Kind::Channels {
                let secret = credentials
                    .get(doc.id.as_str())
                    .ok_or(DocumentError::InvalidReference)?;
                // Selecting a channel changes a single per-category value. It must
                // never edit both credential records or compete with a key rotation.
                let mut channel = doc.value.clone();
                if channel["active"] == true && self.scopes.contains(&SyncScope::Core) {
                    let (namespace, _) = doc
                        .id
                        .split_once(':')
                        .ok_or(DocumentError::InvalidReference)?;
                    let target = serde_json::to_string(&doc.id)
                        .map_err(|_| DocumentError::InvalidDocument)?;
                    rows.push(LocalRecord::new(
                        SyncScope::Core,
                        format!("{ACTIVE}:{namespace}"),
                        Some(target),
                    ));
                }
                channel["active"] = false.into();
                serde_json::to_string(&(&channel, secret))
            } else if ordered(doc.kind) {
                // Adding a row shifts every dense index on this device. It does not edit those rows.
                let mut value = doc.value.clone();
                value
                    .as_object_mut()
                    .ok_or(DocumentError::InvalidDocument)?
                    .remove("sortIndex");
                serde_json::to_string(&value)
            } else {
                serde_json::to_string(&doc.value)
            }
            .map_err(|_| DocumentError::InvalidDocument)?;
            let row = LocalRecord::new(scope, format!("{prefix}:{}", doc.id), Some(value));
            row.validate().map_err(|_| DocumentError::PayloadTooLarge)?;
            rows.push(row);
        }
        Ok(rows)
    }

    pub(super) fn overlay(
        &self,
        current: &ValidatedSyncDocuments,
        before: &[LocalRecord],
        rows: Vec<LocalRecord>,
    ) -> DocumentResult<Option<ValidatedSyncDocuments>> {
        let local: BTreeMap<_, _> = before
            .iter()
            .map(|r| ((r.scope, r.id.as_str()), &r.versions))
            .collect();
        let mut selections = BTreeMap::new();
        let mut selection_changed = false;
        let mut changes = BTreeMap::new();
        let mut reordered = BTreeSet::new();
        for row in rows {
            let (prefix, id) = row
                .id
                .split_once(':')
                .ok_or(DocumentError::InvalidDocument)?;
            identifier(id)?;
            if prefix == ACTIVE {
                if row.scope != SyncScope::Core || !self.scopes.contains(&SyncScope::Core) {
                    return Err(DocumentError::ExcludedField);
                }
                if !self.scopes.contains(&SyncScope::Credentials) {
                    continue;
                }
                let (namespace, target) = selection(&row)?;
                if selections.insert(namespace.to_owned(), target).is_some() {
                    return Err(DocumentError::DuplicateId);
                }
                selection_changed |= local
                    .get(&(row.scope, row.id.as_str()))
                    .map_or(!row.versions.contains(&None), |versions| {
                        **versions != row.versions
                    });
                continue;
            }
            let &(kind, scope, _) = FAMILIES
                .iter()
                .find(|&&(_, _, family)| family == prefix)
                .ok_or(DocumentError::Unsupported)?;
            if row.scope != scope || !self.scopes.contains(&scope) {
                return Err(DocumentError::ExcludedField);
            }
            if !self.permits(kind, id) {
                continue;
            }
            if row.versions.len() != 1 {
                return Err(DocumentError::ConflictChoiceRequired);
            }
            let value = row.versions.first().ok_or(DocumentError::InvalidDocument)?;
            match local.get(&(scope, row.id.as_str())) {
                Some(versions) if **versions == row.versions => continue,
                None if value.is_none() => continue,
                _ => {}
            }
            let mut replace = |kind, value: Option<Value>| -> DocumentResult<()> {
                let doc = value.map(|value| LogicalDocument {
                    id: id.into(),
                    kind,
                    schema_version: DOCUMENT_SCHEMA_VERSION,
                    value,
                });
                if changes.insert((kind, id.to_owned()), doc).is_some() {
                    return Err(DocumentError::DuplicateId);
                }
                Ok(())
            };
            if kind == Kind::Channels {
                let (channel, secret) = match value {
                    None => (None, None),
                    Some(raw) => {
                        let (channel, secret): (Value, Value) = serde_json::from_str(raw)
                            .map_err(|_| DocumentError::InvalidDocument)?;
                        (Some(channel), Some(secret))
                    }
                };
                replace(Kind::Channels, channel)?;
                replace(Kind::ProviderCredentials, secret)?;
            } else {
                let incoming = value
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()
                    .map_err(|_| DocumentError::InvalidDocument)?;
                replace(kind, incoming)?;
                if ordered(kind) {
                    reordered.insert(kind);
                }
            }
        }
        if changes.is_empty() && !selection_changed {
            return Ok(None);
        }
        let channels_changed = changes.keys().any(|(kind, _)| *kind == Kind::Channels);
        let changed = !changes.is_empty();
        let mut set = current.documents().clone();
        set.documents
            .retain(|doc| !changes.contains_key(&(doc.kind, doc.id.clone())));
        set.tombstones
            .retain(|mark| !changes.contains_key(&(mark.kind, mark.id.clone())));
        for ((kind, id), change) in changes {
            if let Some(doc) = change {
                set.documents.push(doc);
            } else if kind == Kind::Preferences {
                // The native restore layer treats missing optional preferences as “keep mine”.
                set.tombstones.push(Tombstone {
                    kind,
                    id,
                    deleted_at: crate::timestamps::now_utc_text(),
                    base_revision: current.observed_revision(),
                });
            }
        }
        if channels_changed || selection_changed {
            // An endpoint may be missing while its own credentials are in
            // conflict. Wait for it instead of clearing a usable local default.
            selections.retain(|_, target| {
                target.as_ref().is_none_or(|id| {
                    set.documents.iter().any(|doc| {
                        doc.kind == Kind::Channels && doc.id == *id && doc.value["enabled"] == true
                    })
                })
            });
            // The ledger omits unresolved keys. Preserve the receiver's choice
            // until review, even if a channel's other fields arrived meanwhile.
            for row in before.iter().filter(|r| is_channel_selection(&r.id)) {
                let (namespace, target) = selection(row)?;
                selections.entry(namespace.to_owned()).or_insert(target);
            }
            if !apply_selections(&mut set, &selections)? && !changed {
                return Ok(None);
            }
        }
        if !reordered.is_empty() {
            let mut untouched = Vec::new();
            let docs = std::mem::take(&mut set.documents);
            for doc in docs {
                if reordered.contains(&doc.kind) {
                    set.documents.push(doc);
                } else {
                    untouched.push(doc);
                }
            }
            normalize_merged_collection_order(&mut set, &BTreeMap::new())?;
            set.documents.extend(untouched);
        }
        let revision = current.observed_revision();
        if self.mobile {
            let mobile = project_mobile_whitelist(set, revision)?;
            overlay_local_settings_for_restore(&mobile, current.documents()).map(Some)
        } else {
            validate_sync_documents(set, revision).map(Some)
        }
    }
}

fn apply_selections(
    set: &mut DocumentSet,
    selections: &BTreeMap<String, Option<String>>,
) -> DocumentResult<bool> {
    // A device-local recognizer is never exported. Keep it active here and
    // leave the portable selection intact for devices that can apply it.
    let local_asr = set
        .documents
        .iter()
        .find(|doc| doc.kind == Kind::DeviceProfile && doc.id == set.source_device.id)
        .and_then(|doc| doc.value["channels"].as_array())
        .is_some_and(|channels| {
            channels
                .iter()
                .any(|ch| ch["namespace"] == "asr" && ch["active"] == true)
        });
    let mut changed = false;
    for doc in set
        .documents
        .iter_mut()
        .filter(|doc| doc.kind == Kind::Channels)
    {
        let (namespace, _) = doc
            .id
            .split_once(':')
            .ok_or(DocumentError::InvalidReference)?;
        let active = !(local_asr && namespace == "asr")
            && doc.value["enabled"] == true
            && selections.get(namespace).and_then(Option::as_deref) == Some(doc.id.as_str());
        let flag = doc
            .value
            .get_mut("active")
            .ok_or(DocumentError::InvalidDocument)?;
        if *flag != active {
            *flag = Value::Bool(active);
            changed = true;
        }
    }
    Ok(changed)
}

fn ordered(kind: Kind) -> bool {
    matches!(kind, Kind::Dictionary | Kind::Corrections | Kind::History)
}

struct Defaults {
    preferences: Value,
    styles: BTreeMap<String, Value>,
}

impl Defaults {
    fn new(profile: &PlatformProfile) -> DocumentResult<Self> {
        let mut factory = UserPreferences::default_for_profile(profile);
        let packs = crate::style_packs::builtin_style_packs();
        crate::style_pack_store::sync_style_pack_preferences(&mut factory, &packs);
        let mut preferences =
            serde_json::to_value(factory).map_err(|_| DocumentError::InvalidDocument)?;
        let mut styles = BTreeMap::new();
        for pack in packs {
            let mut value =
                serde_json::to_value(&pack).map_err(|_| DocumentError::InvalidDocument)?;
            crate::style_packs::RawRepresentation::Wire.apply(&mut value, &mut preferences);
            let object = value
                .as_object_mut()
                .ok_or(DocumentError::InvalidDocument)?;
            object.remove("active");
            object.remove("iconPath");
            if !crate::local_documents::legacy_builtin_style_id(&pack.id) {
                object.insert("kind".into(), "imported".into());
            }
            object.remove("createdAt");
            object.remove("updatedAt");
            styles.insert(pack.id, value);
        }
        Ok(Self {
            preferences,
            styles,
        })
    }

    fn contains(&self, doc: &LogicalDocument) -> bool {
        match doc.kind {
            Kind::Preferences => self.preferences.get(&doc.id) == Some(&doc.value),
            Kind::UiPreferences => matches!(
                (doc.id.as_str(), doc.value.as_str()),
                ("locale", Some("system")) | ("fontScale", Some("medium"))
            ),
            Kind::VocabularyPresets => {
                doc.id.starts_with("builtin:") && doc.value["enabled"] == true
            }
            Kind::StylePacks => {
                // A clean install stamps builtins with this machine's installation time.
                let Some(expected) = self.styles.get(&doc.id) else {
                    return false;
                };
                let mut actual = doc.value["pack"].clone();
                if let Some(object) = actual.as_object_mut() {
                    object.remove("createdAt");
                    object.remove("updatedAt");
                }
                doc.value["icon"].is_null() && expected == &actual
            }
            _ => false,
        }
    }
}
