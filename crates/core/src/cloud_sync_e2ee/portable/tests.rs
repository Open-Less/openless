use super::*;
use crate::cloud_sync_e2ee_documents::{
    ConflictSide, DocumentKind, LogicalDocument, SourceDevice, DOCUMENT_SCHEMA_VERSION,
};
use openless_sync_client::types::SecretInput;
use serde_json::json;

fn documents(theme: &str) -> ValidatedSyncDocuments {
    let set = DocumentSet {
        schema_version: DOCUMENT_SCHEMA_VERSION,
        source_device: SourceDevice {
            id: "device-a".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            app_version: "2.0.0".into(),
        },
        exported_at: "2026-09-26T00:00:00Z".into(),
        documents: [("themeMode", json!(theme)), ("showCapsule", json!(true))]
            .into_iter()
            .map(|(id, value)| LogicalDocument {
                id: id.into(),
                kind: DocumentKind::Preferences,
                schema_version: DOCUMENT_SCHEMA_VERSION,
                value,
            })
            .collect(),
        tombstones: vec![],
    };
    validate_sync_documents(set, Revision::new(1)).unwrap()
}

fn fixture(set: &ValidatedSyncDocuments) -> Image {
    Image {
        vault_id: random_id().unwrap(),
        key_id: random_id().unwrap(),
        operation_id: random_id().unwrap(),
        revision: Revision::new(1),
        documents: set.documents().clone(),
        stamps: Stamps(
            reconcile::entries(set.documents())
                .into_keys()
                .map(|k| (k, 10_000))
                .collect(),
        ),
        kdf: Kdf::fixed(Salt::new([1; 16])),
    }
}

fn merge_once(
    baseline: Option<&Image>,
    local: &ValidatedSyncDocuments,
    time: Option<i64>,
    remote: &Image,
    now: i64,
    review: Option<ConflictSide>,
) -> SyncResult<(ValidatedSyncDocuments, Stamps, bool)> {
    let mut edits = LocalEdits::default();
    edits.observe(baseline, local, Revision::new(2), time);
    merge(baseline, local, &edits, remote, now, review)
}

fn edit(base: &Image, local: &ValidatedSyncDocuments, time: i64) -> Image {
    let (merged, stamps, conflict) =
        merge_once(Some(base), local, Some(time), base, time, None).unwrap();
    assert!(!conflict);
    next(base, merged.documents().clone(), stamps).unwrap()
}

#[test]
fn offline_edits_keep_their_original_time_and_unrelated_stamps() {
    let base = fixture(&documents("system"));
    let remote = edit(&base, &documents("dark"), 30_000);
    let local = documents("light");
    for (time, expected, stamp) in [(20_000, "dark", 30_000), (40_000, "light", 40_000)] {
        let (merged, stamps, conflict) =
            merge_once(Some(&base), &local, Some(time), &remote, 9_000_000, None).unwrap();
        assert!(conflict);
        assert_eq!(merged.documents(), documents(expected).documents());
        assert_eq!(stamps.0[0].1, 10_000);
        assert_eq!(stamps.0[1].1, stamp);
    }
    for time in [
        None,
        Some(5_000),
        Some(30_000),
        Some(30_999),
        Some(9_001_000),
    ] {
        assert!(merge_once(Some(&base), &local, time, &remote, 9_000_000, None).is_err());
    }
    assert!(merge_once(Some(&base), &local, Some(20_000), &remote, 25_000, None).is_err());
    assert!(merge_once(None, &local, Some(40_000), &remote, 50_000, None).is_err());
    let mut other = base.documents.clone();
    other.documents[0].value = json!(false);
    let other = validate_sync_documents(other, base.revision).unwrap();
    let (merged, stamps, conflict) =
        merge_once(Some(&base), &other, Some(20_000), &remote, 9_000_000, None).unwrap();
    assert!(!conflict);
    assert_eq!(merged.documents().documents[0].value, json!(false));
    assert_eq!(merged.documents().documents[1].value, json!("dark"));
    assert_eq!((stamps.0[0].1, stamps.0[1].1), (20_000, 30_000));
}

#[test]
fn delete_modify_requires_review_and_keeps_the_selected_side() {
    let base = fixture(&documents("system"));
    let remote = edit(&base, &documents("dark"), 30_000);
    let mut removed = base.documents.clone();
    removed.documents.retain(|d| d.id != "themeMode");
    let local = validate_sync_documents(removed, base.revision).unwrap();
    assert!(merge_once(Some(&base), &local, Some(40_000), &remote, 50_000, None).is_err());
    for side in [ConflictSide::Local, ConflictSide::Remote] {
        let (result, _, conflict) = merge_once(
            Some(&base),
            &local,
            Some(40_000),
            &remote,
            50_000,
            Some(side),
        )
        .unwrap();
        assert!(conflict);
        assert_eq!(
            result.documents().tombstones.is_empty(),
            side == ConflictSide::Remote
        );
    }
}

#[test]
fn channel_and_credentials_are_reviewed_together() {
    let mut set = documents("system").documents().clone();
    for (kind, value) in [
        (
            DocumentKind::Channels,
            json!({"namespace":"llm","id":"llm-one","providerType":"requesty","name":"original","enabled":true,"active":true,"order":0,"configuration":{}}),
        ),
        (
            DocumentKind::ProviderCredentials,
            json!({"namespace":"llm","channelId":"llm-one","accounts":{"ark.api_key":"fixture-secret-original"}}),
        ),
    ] {
        set.documents.push(LogicalDocument {
            kind,
            value,
            id: "llm:llm-one".into(),
            schema_version: DOCUMENT_SCHEMA_VERSION,
        });
    }
    let base = fixture(&validate_sync_documents(set, Revision::new(1)).unwrap());
    let mut left = base.documents.clone();
    let mut right = base.documents.clone();
    left.documents
        .iter_mut()
        .find(|d| d.kind == DocumentKind::Channels)
        .unwrap()
        .value["name"] = json!("renamed");
    right
        .documents
        .iter_mut()
        .find(|d| d.kind == DocumentKind::ProviderCredentials)
        .unwrap()
        .value["accounts"]["ark.api_key"] = json!("fixture-secret-updated");
    let local = validate_sync_documents(left, base.revision).unwrap();
    let remote = edit(
        &base,
        &validate_sync_documents(right, base.revision).unwrap(),
        30_000,
    );
    assert!(merge_once(Some(&base), &local, Some(40_000), &remote, 50_000, None).is_err());
    let (result, _, conflict) = merge_once(
        Some(&base),
        &local,
        Some(40_000),
        &remote,
        50_000,
        Some(ConflictSide::Local),
    )
    .unwrap();
    assert!(conflict);
    assert_eq!(result.documents(), local.documents());
}

#[test]
fn authenticated_snapshot_rejects_wrong_context_password_and_mutations() {
    let password = |s: &str| NormalizedPassword::new(SecretInput::new(s.into())).unwrap();
    let pass = password("Amber6-River-Frost");
    let (image, key) = create(&pass, documents("dark").documents().clone(), 10).unwrap();
    let wire = seal("s3/a", &image, &key).unwrap();
    let (opened, _) = unlock("s3/a", &wire, &pass).unwrap();
    assert_eq!(opened.documents, image.documents);
    assert!(open("azure/a", &wire, &key).is_err());
    assert!(unlock("s3/a", &wire, &password("Amber7-River-Frost")).is_err());
    assert!(open("s3/a", &vec![0; HTTP_BODY_LIMIT + 1], &key).is_err());
    let mut altered = wire.clone();
    *altered.last_mut().unwrap() ^= 1;
    assert!(open("s3/a", &altered, &key).is_err());
    let mut header = image.header();
    header.operation_id = random_id().unwrap();
    let mut altered = serde_json::to_vec(&header).unwrap();
    altered.extend_from_slice(&wire[wire.iter().position(|b| *b == b'\n').unwrap()..]);
    assert!(open("s3/a", &altered, &key).is_err());
    header.kdf.iterations = 1;
    assert!(header.check().is_err());
}

#[test]
fn unrelated_edit_after_restart_does_not_redate_an_offline_change() {
    let base = fixture(&documents("system"));
    let remote = edit(&base, &documents("dark"), 30_000);
    let local = documents("light");
    let mut edits = LocalEdits::default();
    edits.observe(Some(&base), &local, Revision::new(2), Some(20_000));
    let saved = serde_json::to_string(&edits).unwrap();
    assert!(!saved.contains("light"));
    let mut edits: LocalEdits = serde_json::from_str(&saved).unwrap();
    let mut both = local.documents().clone();
    both.documents[0].value = json!(false);
    let both = validate_sync_documents(both, base.revision).unwrap();
    edits.observe(Some(&base), &both, Revision::new(3), Some(40_000));
    edits.observe(Some(&base), &local, Revision::new(2), Some(50_000));
    edits.observe(Some(&base), &both, Revision::new(4), Some(60_000));
    let (result, stamps, conflict) =
        merge(Some(&base), &both, &edits, &remote, 70_000, None).unwrap();
    assert!(conflict);
    assert_eq!(result.documents().documents[0].value, json!(false));
    assert_eq!(result.documents().documents[1].value, json!("dark"));
    assert_eq!((stamps.0[0].1, stamps.0[1].1), (40_000, 30_000));
}

#[test]
fn revert_then_clock_rollback_needs_explicit_review() {
    let base = fixture(&documents("system"));
    let remote = edit(&base, &documents("dark"), 30_000);
    let local = documents("light");
    let mut edits = LocalEdits::default();
    edits.observe(Some(&base), &local, Revision::new(2), Some(40_000));
    edits.observe(
        Some(&base),
        &documents("system"),
        Revision::new(3),
        Some(50_000),
    );
    edits.observe(Some(&base), &local, Revision::new(4), Some(20_000));
    edits.observe(Some(&base), &local, Revision::new(5), Some(60_000));
    assert!(merge(Some(&base), &local, &edits, &remote, 70_000, None).is_err());
    let (result, stamps, conflict) = merge(
        Some(&base),
        &local,
        &edits,
        &remote,
        70_000,
        Some(ConflictSide::Local),
    )
    .unwrap();
    assert!(conflict);
    assert_eq!(result.documents(), local.documents());
    assert_eq!(stamps.0[1].1, 0);
}

#[test]
fn projection_restores_only_omitted_stamps_on_full_upload() {
    let remote = fixture(&documents("system"));
    let mut subset = remote.documents.clone();
    subset.documents.retain(|d| d.id == "themeMode");
    let mut projected = remote.project(subset).unwrap();
    assert_eq!(projected.stamps.0.len(), 1);
    projected.stamps.0[0].1 = 0;
    let full = projected.stamps.for_upload(&remote.documents, &remote);
    assert_eq!((full.0[0].1, full.0[1].1), (10_000, 0));
    next(&remote, remote.documents.clone(), full).unwrap();
}

#[test]
fn persisted_edits_reject_duplicate_keys() {
    let base = fixture(&documents("system"));
    let mut edits = LocalEdits::default();
    edits.observe(
        Some(&base),
        &documents("dark"),
        Revision::new(2),
        Some(20_000),
    );
    let mut state = serde_json::to_value(edits).unwrap();
    let pending = state["pending"].as_array_mut().unwrap();
    pending.push(pending[0].clone());
    assert!(serde_json::from_value::<LocalEdits>(state).is_err());
}

#[test]
fn missed_generation_cannot_make_an_old_edit_outrank_a_newer_peer() {
    let base = fixture(&documents("system"));
    let remote = edit(&base, &documents("dark"), 20_000);
    let mut two_edits = documents("light").documents().clone();
    two_edits.documents[0].value = json!(false);
    let local = validate_sync_documents(two_edits, base.revision).unwrap();
    let mut edits = LocalEdits::default();
    let last = Some(Revision::new(1));
    let current = Revision::new(3);
    let time = edits.contiguous(last, current).then_some(30_000);
    assert_eq!(time, None);
    edits.observe(Some(&base), &local, current, time);
    assert!(merge(Some(&base), &local, &edits, &remote, 40_000, None).is_err());
    assert!(edits.contiguous(last, Revision::new(4)));
    assert!(!edits.contiguous(last, Revision::new(5)));
}
