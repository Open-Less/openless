//! Mobile 8-class E2EE sync whitelist and desktop settings passthrough policy.
//!
//! Mobile clients synchronize only the 8 portable product data classes:
//! `StylePacks`, `Dictionary`, `VocabularyPresets`, `Corrections`,
//! `Channels`, `ProviderCredentials`, `History`, and `Activity`.
//!
//! Device-local settings (`Preferences`, `UiPreferences`, `DeviceProfile`) are
//! never exported from mobile and never applied to mobile, while any existing
//! desktop settings present on the encrypted remote snapshot are carried
//! through untouched on merge and upload.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::cloud_sync_e2ee_protocol::types::{
    DocumentKind, DocumentSet, LogicalDocument, Revision,
};

use super::types::{DocumentError, DocumentResult, ValidatedSyncDocuments};
use super::validate::validate_sync_documents;

pub const MOBILE_WHITELIST_VERSION: u8 = 1;

pub const MOBILE_WHITELIST_KINDS: [DocumentKind; 8] = [
    DocumentKind::StylePacks,
    DocumentKind::Dictionary,
    DocumentKind::VocabularyPresets,
    DocumentKind::Corrections,
    DocumentKind::Channels,
    DocumentKind::ProviderCredentials,
    DocumentKind::History,
    DocumentKind::Activity,
];

pub const MOBILE_EXCLUDED_KINDS: [DocumentKind; 3] = [
    DocumentKind::Preferences,
    DocumentKind::UiPreferences,
    DocumentKind::DeviceProfile,
];

/// Exhaustively classifies whether a logical document kind belongs to the
/// mobile 8-class bidirectional sync whitelist.
pub const fn is_mobile_whitelisted(kind: DocumentKind) -> bool {
    match kind {
        DocumentKind::StylePacks
        | DocumentKind::Dictionary
        | DocumentKind::VocabularyPresets
        | DocumentKind::Corrections
        | DocumentKind::Channels
        | DocumentKind::ProviderCredentials
        | DocumentKind::History
        | DocumentKind::Activity => true,
        DocumentKind::Preferences | DocumentKind::UiPreferences | DocumentKind::DeviceProfile => {
            false
        }
    }
}

/// Projects any `DocumentSet` down to the 8 mobile-whitelisted kinds and
/// validates the resulting subset.
pub fn project_mobile_whitelist(
    mut set: DocumentSet,
    revision: Revision,
) -> DocumentResult<ValidatedSyncDocuments> {
    set.documents.retain(|doc| is_mobile_whitelisted(doc.kind));
    set.tombstones
        .retain(|mark| is_mobile_whitelisted(mark.kind));
    validate_sync_documents(set, revision)
}

/// Returns true if a remote snapshot contains only mobile-whitelisted kinds
/// (for example, a vault initially created on iOS with no desktop settings).
pub fn is_mobile_only_snapshot(snapshot: &ValidatedSyncDocuments) -> bool {
    let set = snapshot.documents();
    set.documents
        .iter()
        .all(|doc| is_mobile_whitelisted(doc.kind))
        && set
            .tombstones
            .iter()
            .all(|mark| is_mobile_whitelisted(mark.kind))
}

/// Desktop clients currently strip `DocumentKind::History` before uploading.
/// If a mobile client previously uploaded `History` into its baseline and a
/// desktop peer later advances the vault without `History` docs or tombstones,
/// three-way merge would report `MissingTombstone`. Normalize the baseline so
/// mobile preserves local history cleanly while still performing full
/// tombstone-aware merge whenever the remote snapshot carries history.
pub fn normalize_baseline_for_remote(
    baseline: Option<ValidatedSyncDocuments>,
    remote: &ValidatedSyncDocuments,
) -> DocumentResult<Option<ValidatedSyncDocuments>> {
    let Some(baseline) = baseline else {
        return Ok(None);
    };
    if has_history(remote.documents()) {
        return Ok(Some(baseline));
    }
    let baseline_has_history = baseline
        .documents()
        .documents
        .iter()
        .any(|doc| doc.kind == DocumentKind::History);
    if !baseline_has_history {
        return Ok(Some(baseline));
    }
    let revision = baseline.observed_revision();
    let mut set = baseline.documents().clone();
    // A peer omitting history cannot acknowledge or supersede deletions.
    set.documents.retain(|doc| doc.kind != DocumentKind::History);
    Ok(Some(validate_sync_documents(set, revision)?))
}

fn has_history(set: &DocumentSet) -> bool {
    set.documents
        .iter()
        .any(|doc| doc.kind == DocumentKind::History)
        || set
            .tombstones
            .iter()
            .any(|mark| mark.kind == DocumentKind::History)
}

/// A desktop peer can omit the entire history class. Carry known deletions
/// through the merge without manufacturing changes to the actual cloud head.
pub(crate) fn diff_mobile_documents(
    baseline: Option<&ValidatedSyncDocuments>,
    local: &ValidatedSyncDocuments,
    remote: &ValidatedSyncDocuments,
) -> DocumentResult<super::MergePreview> {
    let history_marks = baseline
        .into_iter()
        .flat_map(|base| &base.documents().tombstones)
        .filter(|mark| mark.kind == DocumentKind::History);
    if has_history(remote.documents()) || history_marks.clone().next().is_none() {
        return super::diff_sync_documents(baseline, local, remote);
    }
    let mut projected = remote.documents().clone();
    projected.tombstones.extend(history_marks.cloned());
    let projected = validate_sync_documents(projected, remote.observed_revision())?;
    super::diff_sync_documents(baseline, local, &projected)
}

/// Builds the upload snapshot from mobile's 8-class result while carrying
/// forward remote desktop's 3 isolated setting classes (`Preferences`,
/// `UiPreferences`, `DeviceProfile` and their tombstones) verbatim.
///
/// If a passed-through desktop preference (`activeStylePackId` or
/// `selectionPolishStylePackId`) references a style pack that mobile removed,
/// the referenced style pack from `remote_full` is preserved so the uploaded
/// snapshot keeps full cross-document reference integrity for desktop clients.
pub fn overlay_desktop_passthrough_for_upload(
    mobile_scoped: &ValidatedSyncDocuments,
    remote_full: &DocumentSet,
) -> DocumentResult<ValidatedSyncDocuments> {
    let remote_tombstone_rev = remote_full
        .tombstones
        .iter()
        .filter(|mark| !is_mobile_whitelisted(mark.kind))
        .map(|mark| mark.base_revision)
        .max()
        .unwrap_or(Revision::new(0));
    let revision = mobile_scoped.observed_revision().max(remote_tombstone_rev);
    let mut set = mobile_scoped.documents().clone();
    set.documents.retain(|doc| is_mobile_whitelisted(doc.kind));
    set.tombstones
        .retain(|mark| is_mobile_whitelisted(mark.kind));

    set.documents.extend(
        remote_full
            .documents
            .iter()
            .filter(|doc| !is_mobile_whitelisted(doc.kind))
            .cloned(),
    );
    set.tombstones.extend(
        remote_full
            .tombstones
            .iter()
            .filter(|mark| !is_mobile_whitelisted(mark.kind))
            .cloned(),
    );

    preserve_passthrough_style_references(&mut set, remote_full);
    validate_sync_documents(set, revision)
}

/// Builds the local restore image for mobile (or for desktop joining a
/// mobile-only vault) by combining the synced 8-class data with the receiver's
/// own untouched `Preferences`, `UiPreferences`, and `DeviceProfile`.
pub fn overlay_local_settings_for_restore(
    synced_scoped: &ValidatedSyncDocuments,
    local_full: &DocumentSet,
) -> DocumentResult<ValidatedSyncDocuments> {
    let revision = synced_scoped.observed_revision();
    let mut set = synced_scoped.documents().clone();
    set.documents.retain(|doc| is_mobile_whitelisted(doc.kind));
    set.tombstones
        .retain(|mark| is_mobile_whitelisted(mark.kind));

    set.documents.extend(
        local_full
            .documents
            .iter()
            .filter(|doc| !is_mobile_whitelisted(doc.kind))
            .cloned(),
    );
    set.tombstones.extend(
        local_full
            .tombstones
            .iter()
            // Restore must stay at the reviewed remote revision. A newer
            // deletion from the receiver's local settings cannot join it.
            .filter(|mark| !is_mobile_whitelisted(mark.kind) && mark.base_revision <= revision)
            .cloned(),
    );

    reconcile_local_style_references(&mut set);
    validate_sync_documents(set, revision)
}

fn preserve_passthrough_style_references(target: &mut DocumentSet, remote_full: &DocumentSet) {
    let referenced_styles: BTreeSet<String> = remote_full
        .documents
        .iter()
        .filter(|doc| {
            doc.kind == DocumentKind::Preferences
                && matches!(
                    doc.id.as_str(),
                    "activeStylePackId" | "selectionPolishStylePackId"
                )
        })
        .filter_map(|doc| doc.value.as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();

    for style_id in referenced_styles {
        let already_present = target
            .documents
            .iter()
            .any(|doc| doc.kind == DocumentKind::StylePacks && doc.id == style_id);
        if already_present {
            continue;
        }
        if let Some(style) = remote_full
            .documents
            .iter()
            .find(|doc| doc.kind == DocumentKind::StylePacks && doc.id == style_id)
        {
            target
                .tombstones
                .retain(|mark| !(mark.kind == DocumentKind::StylePacks && mark.id == style_id));
            target.documents.push(style.clone());
        }
    }
}

fn reconcile_local_style_references(target: &mut DocumentSet) {
    let style_ids: BTreeSet<String> = target
        .documents
        .iter()
        .filter(|doc| doc.kind == DocumentKind::StylePacks)
        .map(|doc| doc.id.clone())
        .collect();
    let fallback_style = target
        .documents
        .iter()
        .filter(|doc| doc.kind == DocumentKind::StylePacks)
        .find(|doc| {
            doc.value
                .pointer("/pack/enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .map(|doc| doc.id.clone())
        .unwrap_or_default();

    for doc in target.documents.iter_mut().filter(|doc| {
        doc.kind == DocumentKind::Preferences
            && matches!(
                doc.id.as_str(),
                "activeStylePackId" | "selectionPolishStylePackId"
            )
    }) {
        if let Some(id) = doc.value.as_str() {
            if !id.is_empty() && !style_ids.contains(id) {
                doc.value = Value::String(fallback_style.clone());
            }
        }
    }
}

/// Validates that a `DocumentSet` has no non-whitelisted documents or tombstones.
pub fn assert_whitelisted_only(set: &DocumentSet) -> DocumentResult<()> {
    if set
        .documents
        .iter()
        .any(|doc| !is_mobile_whitelisted(doc.kind))
        || set
            .tombstones
            .iter()
            .any(|mark| !is_mobile_whitelisted(mark.kind))
    {
        return Err(DocumentError::ExcludedField);
    }
    Ok(())
}

/// Returns the list of excluded desktop-setting documents in a set (for inspection/tests).
pub fn excluded_setting_documents(set: &DocumentSet) -> Vec<&LogicalDocument> {
    set.documents
        .iter()
        .filter(|doc| !is_mobile_whitelisted(doc.kind))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud_sync_e2ee_protocol::types::{SourceDevice, Tombstone};
    use serde_json::json;

    fn device(id: &str, os: &str) -> SourceDevice {
        SourceDevice {
            id: id.into(),
            os: os.into(),
            arch: "aarch64".into(),
            app_version: "2.0.3".into(),
        }
    }

    fn style_doc(id: &str, name: &str) -> LogicalDocument {
        let mut pack = crate::style_packs::builtin_style_pack_for_mode(crate::types::PolishMode::Light);
        pack.id = id.into();
        pack.name = name.into();
        pack.kind = crate::style_packs::StylePackKind::Imported;
        let mut value = serde_json::to_value(pack).unwrap();
        value.as_object_mut().unwrap().remove("iconPath");
        value.as_object_mut().unwrap().remove("active");
        LogicalDocument {
            id: id.into(),
            kind: DocumentKind::StylePacks,
            schema_version: 1,
            value: json!({ "pack": value, "icon": null }),
        }
    }

    fn base_set(src: SourceDevice, docs: Vec<LogicalDocument>, tombstones: Vec<Tombstone>) -> DocumentSet {
        DocumentSet {
            schema_version: 1,
            exported_at: "2026-12-09T10:00:00Z".into(),
            source_device: src,
            documents: docs,
            tombstones,
        }
    }

    #[test]
    fn whitelist_partitions_all_eleven_document_kinds() {
        assert_eq!(MOBILE_WHITELIST_KINDS.len(), 8);
        assert_eq!(MOBILE_EXCLUDED_KINDS.len(), 3);
        for kind in MOBILE_WHITELIST_KINDS {
            assert!(is_mobile_whitelisted(kind));
        }
        for kind in MOBILE_EXCLUDED_KINDS {
            assert!(!is_mobile_whitelisted(kind));
        }
    }

    #[test]
    fn project_keeps_all_eight_classes_and_strips_three_setting_classes() {
        let ios = device("11111111-1111-4111-8111-111111111111", "ios");
        let rev = Revision::new(3);
        let full = base_set(
            ios.clone(),
            vec![
                style_doc("custom-style", "Custom"),
                LogicalDocument {
                    id: "dict-1".into(),
                    kind: DocumentKind::Dictionary,
                    schema_version: 1,
                    value: json!({
                        "id": "dict-1",
                        "phrase": "OpenLess",
                        "createdAt": "2026-12-09T09:00:00Z",
                        "enabled": true,
                        "hits": 2,
                        "sortIndex": 0
                    }),
                },
                LogicalDocument {
                    id: "custom:preset-1".into(),
                    kind: DocumentKind::VocabularyPresets,
                    schema_version: 1,
                    value: json!({
                        "id": "preset-1",
                        "origin": "custom",
                        "name": "Dev",
                        "phrases": ["Rust"],
                        "enabled": true,
                        "order": 0
                    }),
                },
                LogicalDocument {
                    id: "corr-1".into(),
                    kind: DocumentKind::Corrections,
                    schema_version: 1,
                    value: json!({
                        "id": "corr-1",
                        "pattern": "open less",
                        "replacement": "OpenLess",
                        "createdAt": "2026-12-09T09:00:00Z",
                        "enabled": true,
                        "source": "manual",
                        "sortIndex": 0
                    }),
                },
                LogicalDocument {
                    id: "llm:openai-1".into(),
                    kind: DocumentKind::Channels,
                    schema_version: 1,
                    value: json!({
                        "id": "openai-1",
                        "namespace": "llm",
                        "providerType": "openai",
                        "name": "OpenAI",
                        "enabled": true,
                        "order": 0,
                        "active": true,
                        "configuration": {}
                    }),
                },
                LogicalDocument {
                    id: "llm:openai-1".into(),
                    kind: DocumentKind::ProviderCredentials,
                    schema_version: 1,
                    value: json!({
                        "channelId": "openai-1",
                        "namespace": "llm",
                        "accounts": { "ark.api_key": "sk-test" }
                    }),
                },
                LogicalDocument {
                    id: "33333333-3333-4333-8333-333333333333".into(),
                    kind: DocumentKind::History,
                    schema_version: 1,
                    value: json!({
                        "id": "33333333-3333-4333-8333-333333333333",
                        "createdAt": "2026-12-09T09:30:00Z",
                        "rawTranscript": "hello",
                        "finalText": "Hello.",
                        "mode": "light",
                        "insertStatus": "inserted",
                        "hasAudioRecording": false,
                        "sortIndex": 0
                    }),
                },
                LogicalDocument {
                    id: format!("{}:2026-12-09", ios.id),
                    kind: DocumentKind::Activity,
                    schema_version: 1,
                    value: json!({
                        "sourceDeviceId": ios.id,
                        "date": "2026-12-09",
                        "count": 3,
                        "chars": 120,
                        "durationMs": 4500
                    }),
                },
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("light"),
                },
                LogicalDocument {
                    id: "locale".into(),
                    kind: DocumentKind::UiPreferences,
                    schema_version: 1,
                    value: json!("zh-CN"),
                },
                LogicalDocument {
                    id: ios.id.clone(),
                    kind: DocumentKind::DeviceProfile,
                    schema_version: 1,
                    value: json!({
                        "device": ios,
                        "preferences": {},
                        "channels": [],
                        "providerCredentials": [],
                        "windowPositions": []
                    }),
                },
            ],
            vec![],
        );

        let projected = project_mobile_whitelist(full, rev).unwrap();
        assert!(assert_whitelisted_only(projected.documents()).is_ok());
        assert_eq!(projected.documents().documents.len(), 8);
        assert!(is_mobile_only_snapshot(&projected));
        for kind in MOBILE_WHITELIST_KINDS {
            assert!(
                projected.documents().documents.iter().any(|d| d.kind == kind),
                "missing whitelisted kind {kind:?}"
            );
        }
        for kind in MOBILE_EXCLUDED_KINDS {
            assert!(
                !projected.documents().documents.iter().any(|d| d.kind == kind),
                "unexpected excluded kind {kind:?}"
            );
        }
    }

    #[test]
    fn upload_overlay_preserves_desktop_settings_and_referenced_styles() {
        let mac = device("22222222-2222-4222-8222-222222222222", "macos");
        let ios = device("11111111-1111-4111-8111-111111111111", "ios");
        let rev = Revision::new(4);

        let remote_full = base_set(
            mac.clone(),
            vec![
                style_doc("desktop-active", "Desktop Style"),
                style_doc("shared-style", "Shared"),
                LogicalDocument {
                    id: "activeStylePackId".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("desktop-active"),
                },
                LogicalDocument {
                    id: "locale".into(),
                    kind: DocumentKind::UiPreferences,
                    schema_version: 1,
                    value: json!("en"),
                },
                LogicalDocument {
                    id: mac.id.clone(),
                    kind: DocumentKind::DeviceProfile,
                    schema_version: 1,
                    value: json!({
                        "device": mac,
                        "preferences": { "useSystemProxy": false },
                        "channels": [],
                        "providerCredentials": [],
                        "windowPositions": []
                    }),
                },
            ],
            vec![],
        );

        // Mobile edits shared-style and removes desktop-active from its own scoped view.
        let mobile_scoped = project_mobile_whitelist(
            base_set(
                ios,
                vec![style_doc("shared-style", "Shared Edited")],
                vec![Tombstone {
                    id: "desktop-active".into(),
                    kind: DocumentKind::StylePacks,
                    deleted_at: "2026-12-09T10:05:00Z".into(),
                    base_revision: rev,
                }],
            ),
            rev,
        )
        .unwrap();

        let upload = overlay_desktop_passthrough_for_upload(&mobile_scoped, &remote_full).unwrap();
        let docs = &upload.documents().documents;
        assert!(docs.iter().any(|d| d.kind == DocumentKind::Preferences && d.id == "activeStylePackId" && d.value == json!("desktop-active")));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::UiPreferences && d.id == "locale" && d.value == json!("en")));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::DeviceProfile && d.id == mac.id));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::StylePacks && d.id == "desktop-active"));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::StylePacks && d.id == "shared-style" && d.value["pack"]["name"] == "Shared Edited"));
    }

    #[test]
    fn restore_overlay_keeps_local_mobile_settings_untouched() {
        let ios = device("11111111-1111-4111-8111-111111111111", "ios");
        let mac = device("22222222-2222-4222-8222-222222222222", "macos");
        let rev = Revision::new(5);

        let local_full = base_set(
            ios.clone(),
            vec![
                style_doc("local-style", "Local"),
                LogicalDocument {
                    id: "defaultMode".into(),
                    kind: DocumentKind::Preferences,
                    schema_version: 1,
                    value: json!("raw"),
                },
                LogicalDocument {
                    id: "locale".into(),
                    kind: DocumentKind::UiPreferences,
                    schema_version: 1,
                    value: json!("zh-CN"),
                },
                LogicalDocument {
                    id: ios.id.clone(),
                    kind: DocumentKind::DeviceProfile,
                    schema_version: 1,
                    value: json!({
                        "device": ios,
                        "preferences": { "useSystemProxy": false },
                        "channels": [],
                        "providerCredentials": [],
                        "windowPositions": []
                    }),
                },
            ],
            vec![],
        );

        let remote_scoped = project_mobile_whitelist(
            base_set(
                mac,
                vec![
                    style_doc("remote-style", "Remote"),
                    LogicalDocument {
                        id: "defaultMode".into(),
                        kind: DocumentKind::Preferences,
                        schema_version: 1,
                        value: json!("formal"),
                    },
                    LogicalDocument {
                        id: "locale".into(),
                        kind: DocumentKind::UiPreferences,
                        schema_version: 1,
                        value: json!("ja"),
                    },
                ],
                vec![],
            ),
            rev,
        )
        .unwrap();

        let restored = overlay_local_settings_for_restore(&remote_scoped, &local_full).unwrap();
        let docs = &restored.documents().documents;
        assert!(docs.iter().any(|d| d.kind == DocumentKind::Preferences && d.id == "defaultMode" && d.value == json!("raw")));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::UiPreferences && d.id == "locale" && d.value == json!("zh-CN")));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::DeviceProfile && d.id == ios.id));
        assert!(docs.iter().any(|d| d.kind == DocumentKind::StylePacks && d.id == "remote-style"));
    }

    #[test]
    fn stripped_peer_history_normalization_avoids_missing_tombstone() {
        let ios = device("11111111-1111-4111-8111-111111111111", "ios");
        let mac = device("22222222-2222-4222-8222-222222222222", "macos");
        let rev = Revision::new(6);
        let history_doc = LogicalDocument {
            id: "44444444-4444-4444-8444-444444444444".into(),
            kind: DocumentKind::History,
            schema_version: 1,
            value: json!({
                "id": "44444444-4444-4444-8444-444444444444",
                "createdAt": "2026-12-09T09:30:00Z",
                "rawTranscript": "ios note",
                "finalText": "iOS note.",
                "mode": "light",
                "insertStatus": "inserted",
                "hasAudioRecording": false,
                "sortIndex": 0
            }),
        };
        let deleted = Tombstone {
            id: "55555555-5555-4555-8555-555555555555".into(),
            kind: DocumentKind::History,
            deleted_at: "2026-12-09T09:31:00Z".into(),
            base_revision: Revision::new(4),
        };
        let baseline = project_mobile_whitelist(
            base_set(
                ios.clone(),
                vec![history_doc.clone()],
                vec![deleted.clone()],
            ),
            Revision::new(5),
        )
        .unwrap();
        let local = project_mobile_whitelist(
            base_set(ios, vec![history_doc], vec![deleted.clone()]),
            rev,
        )
        .unwrap();
        let remote = project_mobile_whitelist(base_set(mac, vec![], vec![]), rev).unwrap();
        let normalized = normalize_baseline_for_remote(Some(baseline), &remote).unwrap();
        assert_eq!(
            normalized.as_ref().unwrap().documents().tombstones.as_slice(),
            std::slice::from_ref(&deleted)
        );
        let merged = diff_mobile_documents(normalized.as_ref(), &local, &remote).unwrap();
        assert!(merged.conflicts().is_empty());
        let resolved = merged.resolve(&[]).unwrap();
        assert_eq!(resolved.documents().tombstones, [deleted]);
        assert_eq!(
            resolved
                .documents()
                .documents
                .iter()
                .filter(|d| d.kind == DocumentKind::History)
                .count(),
            1
        );
    }

    #[test]
    fn desktop_passthrough_accepts_remote_tombstones_newer_than_local_revision() {
        let ios = device("11111111-1111-4111-8111-111111111111", "ios");
        let mac = device("22222222-2222-4222-8222-222222222222", "macos");
        let mobile_scoped = project_mobile_whitelist(
            base_set(ios, vec![style_doc("builtin.light", "Light")], vec![]),
            Revision::new(2),
        )
        .unwrap();
        let remote_full = base_set(
            mac,
            vec![style_doc("builtin.light", "Light")],
            vec![Tombstone {
                id: "translationTargetLanguage".into(),
                kind: DocumentKind::Preferences,
                deleted_at: "2026-12-09T11:00:00Z".into(),
                base_revision: Revision::new(9),
            }],
        );

        let uploaded =
            overlay_desktop_passthrough_for_upload(&mobile_scoped, &remote_full).unwrap();
        let restored = overlay_local_settings_for_restore(&mobile_scoped, &remote_full).unwrap();
        assert_eq!(restored.observed_revision(), mobile_scoped.observed_revision());
        assert!(restored.documents().tombstones.is_empty());
        assert_eq!(uploaded.observed_revision(), Revision::new(9));
        assert!(uploaded.documents().tombstones.iter().any(|mark| {
            mark.kind == DocumentKind::Preferences && mark.id == "translationTargetLanguage"
        }));
    }
}
