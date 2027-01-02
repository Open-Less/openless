//! Native repository fixed points, not a fake SyncServiceData implementation.
use super::*;

#[tokio::test]
async fn legacy_sparse_records_have_a_lossless_native_fixed_point_in_every_domain() {
    for profile in [
        crate::PlatformProfile::linux(),
        crate::PlatformProfile::harmony(),
    ] {
        let fixture = Fixture::with_profile(profile, "receiver", "ohos");
        let before = fixture.export().await;
        let mut desired = before.documents.documents().clone();
        let device = desired
            .documents
            .iter_mut()
            .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "receiver")
            .unwrap();
        device.value["windowPositions"] =
            json!([{"windowId":"main","x":-17,"y":21,"width":640,"height":480}]);
        device.value["channels"] = json!([{"id":"local-model","namespace":"asr","providerType":"local-whisper","name":"Local","enabled":false,"order":12,"active":false}]);
        device.value["providerCredentials"] =
            json!([{"channelId":"local-model","namespace":"asr","accounts":{"asr.model":"tiny"}}]);
        set_doc(
            &mut desired,
            DocumentKind::Dictionary,
            "word",
            json!({"id":"word","phrase":" Unicode 词条 ","hits":17,"note":"注释","enabled":false,"createdAt":"2026-01-01"}),
        );
        set_doc(
            &mut desired,
            DocumentKind::Corrections,
            "rule",
            json!({"id":"rule","pattern":"old","replacement":"new","enabled":false,"source":"learned"}),
        );
        set_doc(
            &mut desired,
            DocumentKind::History,
            "history",
            json!({"id":"history","createdAt":"2026-01-01T00:00:00Z","source":"quick_note","rawTranscript":"输入","finalText":"输出","mode":"raw","insertStatus":"notRequested","hasAudioRecording":false}),
        );
        set_doc(
            &mut desired,
            DocumentKind::Channels,
            "llm:provider",
            json!({"id":"provider","namespace":"llm","providerType":"openai","name":"Fixture","enabled":true,"order":0,"active":true}),
        );
        set_doc(
            &mut desired,
            DocumentKind::ProviderCredentials,
            "llm:provider",
            json!({"channelId":"provider","namespace":"llm","accounts":{}}),
        );
        set_doc(&mut desired, DocumentKind::Channels, "llm:public-only", json!({"id":"public-only","namespace":"llm","providerType":"openai","name":"Public config","enabled":true,"order":7,"active":false,"configuration":{"ark.model_id":"fixture"}}));
        set_doc(&mut desired, DocumentKind::ProviderCredentials, "llm:public-only", json!({"channelId":"public-only","namespace":"llm","accounts":{}}));
        set_doc(
            &mut desired,
            DocumentKind::VocabularyPresets,
            "custom:preset",
            json!({"id":"preset","origin":"custom","name":"Fixture","phrases":["A","B","A"],"enabled":true}),
        );
        set_doc(
            &mut desired,
            DocumentKind::Activity,
            "sender:2026-01-01",
            json!({"sourceDeviceId":"sender","date":"2026-01-01","count":3,"chars":12,"durationMs":456}),
        );
        set_doc(
            &mut desired,
            DocumentKind::UiPreferences,
            "futureUi",
            json!({"snippets":[{"trigger":"aa","template":"verbatim\n内容","pinned":true}]}),
        );
        set_doc(
            &mut desired,
            DocumentKind::Preferences,
            "futurePreference",
            json!({"nested":[true,null,3,"verbatim"]}),
        );
        set_doc(
            &mut desired,
            DocumentKind::StylePacks,
            "fixture-style",
            json!({"pack":{
                "id":"fixture-style","name":"Fixture","description":"Description","version":"1.0.0","kind":"imported","baseMode":"raw","selectionPrompt":"Select","voiceEditPrompt":"Edit","prompt":"Prompt","tags":["one","two"],"examples":[{"input":"In","output":"Out"}],"enabled":false
            }}),
        );
        assert_eq!(desired.documents.iter().map(|doc| doc.kind).collect::<std::collections::BTreeSet<_>>().len(), 11);
        let original = validate(desired);
        let expected = fixture
            .store
            .normalize_receiver_documents(original.clone())
            .unwrap();
        for doc in &original.documents().documents {
            let projected = expected
                .documents()
                .documents
                .iter()
                .find(|v| v.kind == doc.kind && v.id == doc.id)
                .unwrap();
            crate::persistence::ensure_lossless_value(&doc.value, &projected.value, &[]).unwrap();
        }
        let restored = fixture
            .store
            .restore_scope(expected.clone(), fixture.context(&before))
            .await
            .unwrap();
        assert_eq!(
            restored.documents.documents().documents,
            expected.documents().documents
        );
        let again = fixture.export().await;
        assert_eq!(
            again.documents.documents().documents,
            restored.documents.documents().documents
        );
        assert!(!fixture.store.is_recovering());
    }
}

#[tokio::test]
async fn every_exported_portable_preference_and_boolean_change_round_trips() {
    let fixture = Fixture::with_profile(crate::PlatformProfile::harmony(), "receiver", "ohos");
    let before = fixture.export().await;
    let mut desired = before.documents.documents().clone();
    let mut visited = std::collections::BTreeSet::new();
    for doc in &mut desired.documents {
        if doc.kind != DocumentKind::Preferences {
            continue;
        }
        let Some(spec) = registry::preference_field(&doc.id) else {
            continue;
        };
        assert_eq!(spec.class, registry::PreferenceClass::Portable);
        visited.insert(doc.id.clone());
        if let Some(value) = doc.value.as_bool() {
            doc.value = json!(!value);
        }
    }
    for spec in registry::PREFERENCE_FIELDS
        .iter()
        .filter(|spec| spec.class == registry::PreferenceClass::Portable)
    {
        if !crate::cloud_sync_e2ee_documents::is_optional_portable_preference(spec.key) {
            assert!(
                visited.contains(spec.key),
                "uncovered portable field: {}",
                spec.key
            );
        }
    }
    let expected = fixture
        .store
        .normalize_receiver_documents(validate(desired))
        .unwrap();
    let restored = fixture
        .store
        .restore_scope(expected.clone(), fixture.context(&before))
        .await
        .unwrap();
    assert!(restored.documents.documents().documents == expected.documents().documents);
}

#[tokio::test]
async fn conflicting_public_and_secret_channel_projections_are_rejected_before_writes() {
    let fixture = Fixture::new();
    let before = fixture.export().await;
    let mut desired = before.documents.documents().clone();
    set_doc(&mut desired, DocumentKind::Channels, "llm:inconsistent", json!({"id":"inconsistent","namespace":"llm","providerType":"openai","name":"Fixture","enabled":true,"order":0,"active":true,"configuration":{"ark.model_id":"one"}}));
    set_doc(&mut desired, DocumentKind::ProviderCredentials, "llm:inconsistent", json!({"channelId":"inconsistent","namespace":"llm","accounts":{"ark.model_id":"other"}}));
    assert_eq!(fixture.store.restore_scope(validate(desired), fixture.context(&before)).await.unwrap_err(), DocumentError::InvalidDocument);
    let after = fixture.export().await;
    assert_eq!(after.generation, before.generation);
    assert!(after.documents.documents().documents == before.documents.documents().documents);
    assert!(fixture.store.inner.gate.registered_recovery_scopes().unwrap().is_empty());
}

#[tokio::test]
async fn value_changing_preference_conversion_is_rejected_before_any_restore_write() {
    let fixture = Fixture::new();
    let before = fixture.export().await;
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "capsuleTranscriptFontSize",
        json!(100),
    );
    assert_eq!(
        fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .unwrap_err(),
        DocumentError::Unsupported
    );
    let after = fixture.export().await;
    assert_eq!(after.generation, before.generation);
    assert!(after.documents.documents().documents == before.documents.documents().documents);
    assert!(!fixture.store.is_recovering());
    assert!(fixture
        .store
        .inner
        .gate
        .registered_recovery_scopes()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn sparse_nested_portable_preferences_do_not_gain_fields_after_the_journal_is_written() {
    let fixture = Fixture::with_profile(crate::PlatformProfile::harmony(), "receiver", "ohos");
    let before = fixture.export().await;
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "styleSystemPrompts",
        json!({}),
    );
    let restored = fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    assert!(restored
        .documents
        .documents()
        .documents
        .iter()
        .any(|doc| doc.id == "styleSystemPrompts"));
}
