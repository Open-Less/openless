use super::projection::Projection;
use crate::local_documents::{
    export_snapshot, ui_preferences, DocumentError, DocumentKind, ExportSnapshot, Revision,
    SecretJson, SourceDevice, ValidatedSyncDocuments,
};
use crate::PlatformProfile;
use openless_sync_client::{LocalRecord, Scopes, SyncScope};
use serde_json::json;

fn snapshot() -> ExportSnapshot {
    ExportSnapshot {
        source_device: SourceDevice {
            id: "fixture".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            app_version: "test".into(),
        },
        generation: Revision::new(1),
        base_revision: Revision::new(0),
        exported_at: "2026-12-01T00:00:00Z".into(),
        preferences: SecretJson::new(
            json!({"showCapsule":true, "unknownLocalSetting":"private", "useSystemProxy":false}),
        ),
        ui_preferences: ui_preferences("system", "medium"),
        channels: vec![],
        provider_credentials: vec![],
        dictionary: vec![SecretJson::new(
            json!({"id":"existing","phrase":"OpenLess"}),
        )],
        vocabulary_presets: vec![],
        corrections: vec![],
        style_packs: vec![],
        history: vec![],
        activity: vec![],
        window_positions: vec![],
        retained_documents: vec![],
        tombstones: vec![],
    }
}

fn export(data: ExportSnapshot) -> ValidatedSyncDocuments {
    export_snapshot(data).unwrap().documents
}

#[test]
fn scopes_exclude_device_data_audio_and_unselected_secrets() {
    let mut input = snapshot();
    input.history.push(SecretJson::new(json!({
        "id": "session", "createdAt": "2026-12-01T00:00:00Z", "mode": "raw",
        "insertStatus": "inserted", "rawTranscript":"spoken", "finalText":"spoken",
        "hasAudioRecording":true,
        "references":[{"sequence":0,"kind":"file","storedFile":"private.wav"}]
    })));
    input.channels.push(
        serde_json::from_value(json!({
            "id":"channel","providerType":"requesty","name":"Chat","namespace":"llm",
            "enabled":true,"order":0,"active":true
        }))
        .unwrap(),
    );
    input.provider_credentials.push(
        serde_json::from_value(json!({
            "channelId":"channel","namespace":"llm","accounts":{"ark.api_key":"fixture-key"}
        }))
        .unwrap(),
    );
    let image = export(input);
    let profile = PlatformProfile::portable();
    let core = [SyncScope::Core].into();
    let core_projection = Projection::new(&profile, &core, false);
    let rows = core_projection.records(image.documents(), false).unwrap();
    let text = serde_json::to_string(&rows).unwrap();
    assert!(text.contains("preference:showCapsule"));
    assert!(!text.contains("useSystemProxy"));
    assert!(!text.contains("unknownLocalSetting"));
    assert!(!text.contains("fixture-key"));
    assert!(!text.contains("channel"));
    assert!(!text.contains("spoken"));

    let all: Scopes = SyncScope::ALL.into();
    let projection = Projection::new(&profile, &all, false);
    let rows = projection.records(image.documents(), false).unwrap();
    let text = serde_json::to_string(&rows).unwrap();
    assert!(!text.contains("private.wav"));
    assert!(!text.contains("storedFile"));
    assert!(text.contains("spoken"));
    assert!(text.contains("fixture-key"));
    assert_eq!(
        rows.iter()
            .filter(|row| row.scope == SyncScope::Credentials)
            .count(),
        1
    );
    let empty = export(snapshot());
    let before = projection.records(empty.documents(), false).unwrap();
    let restored = projection.overlay(&empty, &before, rows).unwrap().unwrap();
    let credential = restored
        .documents()
        .documents
        .iter()
        .find(|doc| doc.kind == DocumentKind::ProviderCredentials)
        .unwrap();
    assert_eq!(credential.value["accounts"]["ark.api_key"], "fixture-key");
    let history = restored
        .documents()
        .documents
        .iter()
        .find(|doc| doc.kind == DocumentKind::History)
        .unwrap();
    assert_eq!(history.value["hasAudioRecording"], false);
}

#[test]
fn mobile_ignores_desktop_preferences_in_both_directions() {
    let input = export(snapshot());
    let profile = PlatformProfile::portable();
    let core = [SyncScope::Core].into();
    let projection = Projection::new(&profile, &core, true);
    let before = projection.records(input.documents(), false).unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].id, "dictionary:existing");
    let incoming = vec![
        LocalRecord::new(
            SyncScope::Core,
            "preference:showCapsule",
            Some("false".into()),
        ),
        LocalRecord::new(SyncScope::Core, "dictionary:existing", None),
    ];
    let restored = projection
        .overlay(&input, &before, incoming)
        .unwrap()
        .unwrap();
    let docs = &restored.documents().documents;
    assert!(!docs.iter().any(|doc| doc.kind == DocumentKind::Dictionary));
    assert!(docs
        .iter()
        .any(|doc| doc.id == "showCapsule" && doc.value == true));
    assert!(docs
        .iter()
        .any(|doc| doc.kind == DocumentKind::DeviceProfile));
}

#[test]
fn joining_skips_factory_settings_but_not_edits_or_existing_data() {
    let profile = PlatformProfile::portable();
    let core = [SyncScope::Core].into();
    let projection = Projection::new(&profile, &core, false);
    let input = export(snapshot());
    let initial = projection.records(input.documents(), true).unwrap();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].id, "dictionary:existing");
    let mut edited = snapshot();
    edited.preferences = SecretJson::new(json!({"showCapsule":false}));
    edited
        .dictionary
        .insert(0, SecretJson::new(json!({"id":"second","phrase":"stable"})));
    let after = projection
        .records(export(edited).documents(), true)
        .unwrap();
    assert!(after.iter().any(|row| row.id == "preference:showCapsule"));
    assert!(after.contains(&initial[0]));
}

#[test]
fn invalid_scope_and_unresolved_versions_cannot_change_native_state() {
    let profile = PlatformProfile::portable();
    let all = SyncScope::ALL.into();
    let projection = Projection::new(&profile, &all, false);
    let input = export(snapshot());
    let before = projection.records(input.documents(), false).unwrap();
    let misplaced = LocalRecord::new(SyncScope::Core, "credentials:llm:x", None);
    assert_eq!(
        projection
            .overlay(&input, &before, vec![misplaced])
            .unwrap_err(),
        DocumentError::ExcludedField
    );
    let mut conflict = LocalRecord::new(SyncScope::Core, "dictionary:existing", None);
    conflict.versions.insert(Some("invalid".into()));
    assert_eq!(
        projection
            .overlay(&input, &before, vec![conflict])
            .unwrap_err(),
        DocumentError::ConflictChoiceRequired
    );
    assert!(projection
        .overlay(&input, &before, vec![])
        .unwrap()
        .is_none());
}

#[test]
fn installed_builtin_timestamps_do_not_compete_with_a_remote_style_edit() {
    let profile = PlatformProfile::portable();
    let core = [SyncScope::Core].into();
    let projection = Projection::new(&profile, &core, false);
    let mut input = snapshot();
    let mut packs = Vec::new();
    crate::style_pack_store::migrate_style_packs_from_preferences(
        &mut packs,
        &crate::UserPreferences::default_for_profile(&profile),
    );
    assert_eq!(packs.len(), 4);
    input.style_packs = packs
        .into_iter()
        .map(|pack| crate::local_documents::StylePackRecord {
            pack: SecretJson::from_serializable(&pack).unwrap(),
            icon: None,
        })
        .collect();
    let initial = projection
        .records(export(input.clone()).documents(), true)
        .unwrap();
    assert!(!initial.iter().any(|row| row.id.starts_with("style:")));
    input.style_packs[0].pack.expose_mut()["name"] = "Custom name".into();
    let initial = projection.records(export(input).documents(), true).unwrap();
    assert_eq!(
        initial
            .iter()
            .filter(|row| row.id.starts_with("style:"))
            .count(),
        1
    );
}

#[test]
fn selection_uses_one_core_key_and_never_carries_provider_credentials() {
    let profile = PlatformProfile::portable();
    let scopes = [SyncScope::Core, SyncScope::Credentials].into();
    let projection = Projection::new(&profile, &scopes, true);
    let input = |active: &str| {
        let mut data = snapshot();
        for id in ["one", "two"] {
            data.channels.push(
                serde_json::from_value(json!({
                    "id":id,"providerType":"requesty","name":id,"namespace":"llm",
                    "enabled":true,"order":0,"active":id == active
                }))
                .unwrap(),
            );
            data.provider_credentials.push(
                serde_json::from_value(json!({
                    "channelId":id,"namespace":"llm","accounts":{"ark.api_key":"never-in-core"}
                }))
                .unwrap(),
            );
        }
        export(data)
    };
    let first = input("one");
    let second = input("two");
    let before = projection.records(first.documents(), false).unwrap();
    let changed = projection.records(second.documents(), false).unwrap();
    let delta: Vec<_> = changed
        .iter()
        .filter(|row| !before.contains(row))
        .cloned()
        .collect();
    assert_eq!(delta.len(), 1);
    assert_eq!(delta[0].scope, SyncScope::Core);
    assert_eq!(delta[0].id, "activeChannel:llm");
    assert!(delta[0].versions.contains(&Some(r#""llm:two""#.into())));
    let off = [SyncScope::Core].into();
    let core = Projection::new(&profile, &off, true);
    let local = core.records(first.documents(), false).unwrap();
    assert!(core
        .overlay(&first, &local, delta.clone())
        .unwrap()
        .is_none());
    let applied = projection.overlay(&first, &before, delta).unwrap().unwrap();
    let projected = projection.records(applied.documents(), false).unwrap();
    assert_eq!(projected.len(), changed.len());
    assert!(projected.iter().all(|r| changed.contains(r)));
    let missing = LocalRecord::new(
        SyncScope::Core,
        "activeChannel:llm",
        Some(r#""llm:pending""#.into()),
    );
    assert!(projection
        .overlay(&applied, &projected, vec![missing])
        .unwrap()
        .is_none());
    let clear = LocalRecord::new(SyncScope::Core, "activeChannel:llm", None);
    let cleared = projection
        .overlay(&applied, &projected, vec![clear])
        .unwrap()
        .unwrap();
    assert!(cleared
        .documents()
        .documents
        .iter()
        .filter(|doc| doc.kind == DocumentKind::Channels)
        .all(|doc| doc.value["active"] == false));
    let invalid = LocalRecord::new(
        SyncScope::Core,
        "activeChannel:asr",
        Some(r#""llm:two""#.into()),
    );
    assert_eq!(
        projection
            .overlay(&first, &before, vec![invalid])
            .unwrap_err(),
        DocumentError::InvalidReference
    );
}
