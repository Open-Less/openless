use super::*;

fn doc_value<'a>(set: &'a DocumentSet, kind: DocumentKind, id: &str) -> &'a Value {
    &set.documents
        .iter()
        .find(|d| d.kind == kind && d.id == id)
        .unwrap()
        .value
}

#[tokio::test]
async fn windows_to_macos_keeps_local_runtime_and_preserves_the_windows_profile() {
    let source = Fixture::with_profile(HostProfiles::windows(), "pc", "windows");
    let target = Fixture::with_profile(HostProfiles::macos(false), "mac", "macos");
    source
        .repo
        .preferences
        .update(|prefs| {
            prefs.theme_mode = crate::shared_types::ThemeMode::Dark;
            prefs.microphone_device_name = "Windows microphone".into();
            prefs.coding_agent_exe = Some(r"C:\fixture\agent.exe".into());
        })
        .unwrap();
    target
        .repo
        .preferences
        .update(|prefs| prefs.microphone_device_name = "Mac microphone".into())
        .unwrap();

    let exported = source
        .store
        .export_scope(source.scope.clone())
        .await
        .unwrap();
    let mut incoming = exported.documents.documents().clone();
    let pc = incoming
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "pc")
        .unwrap();
    assert_eq!(
        pc.value["preferences"]["codingAgentExe"],
        r"C:\fixture\agent.exe"
    );
    pc.value["channels"] = json!([{
        "id": "pc-asr", "namespace": "asr", "providerType": "foundry-local-whisper",
        "name": "PC model", "enabled": true, "active": true, "order": 0
    }]);
    pc.value["providerCredentials"] = json!([{
        "channelId": "pc-asr", "namespace": "asr", "accounts": {"asr.model": "pc-model"}
    }]);
    let pc = pc.value.clone();
    let before = target
        .store
        .export_scope(target.scope.clone())
        .await
        .unwrap();
    let mac = doc_value(
        before.documents.documents(),
        DocumentKind::DeviceProfile,
        "mac",
    )
    .clone();
    target
        .store
        .restore_scope(validate(incoming), target.context(&before))
        .await
        .unwrap();
    let target = target.reopened();
    let live = target.repo.preferences.get();
    assert_eq!(live.theme_mode, crate::shared_types::ThemeMode::Dark);
    assert_eq!(live.microphone_device_name, "Mac microphone");
    assert!(live.coding_agent_exe.is_none());
    {
        let credentials = target.credentials.value.lock().unwrap();
        assert!(credentials.channels.is_empty());
        assert!(credentials.credentials.is_empty());
    }
    let fresh = target
        .store
        .export_scope(target.scope.clone())
        .await
        .unwrap();
    let restored = fresh.documents.documents();
    assert_eq!(doc_value(restored, DocumentKind::DeviceProfile, "pc"), &pc);
    assert_eq!(
        doc_value(restored, DocumentKind::DeviceProfile, "mac"),
        &mac
    );
}

#[tokio::test]
async fn retained_preference_is_materialized_once_and_explicit_default_syncs() {
    for explicit in [None, std::num::NonZeroU8::new(1)] {
        let fixture = Fixture::new();
        let mut state = state::ScopeState::empty(&fixture.scope).unwrap();
        state.retained_documents.push(LogicalDocument {
            id: "translationShiftTapCount".into(),
            kind: DocumentKind::Preferences,
            schema_version: 1,
            value: json!(2),
        });
        fixture
            .extensions
            .write_scope(fixture.scope.clone(), state.secret_json().unwrap())
            .await
            .unwrap();
        if let Some(value) = explicit {
            fixture
                .repo
                .preferences
                .update(|p| p.translation_shift_tap_count = Some(value))
                .unwrap();
        }
        let captured = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert_eq!(
            fixture.repo.preferences.get().translation_shift_tap_count(),
            if explicit.is_some() { 1 } else { 2 }
        );
        assert!(state::ScopeState::decode(
            &fixture.scope,
            fixture
                .extensions
                .read_scope(fixture.scope.clone())
                .await
                .unwrap()
        )
        .unwrap()
        .retained_documents
        .is_empty());
        let fixture = fixture.reopened();
        fixture
            .repo
            .preferences
            .update(|p| p.translation_shift_tap_count = std::num::NonZeroU8::new(1))
            .unwrap();
        let reset = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert_eq!(
            doc_value(
                reset.documents.documents(),
                DocumentKind::Preferences,
                "translationShiftTapCount"
            ),
            &json!(1)
        );
        assert!(reset.generation >= captured.generation);
        let receiver = Fixture::new();
        let before = receiver
            .store
            .export_scope(receiver.scope.clone())
            .await
            .unwrap();
        let mut context = receiver.context(&before);
        context.observed_revision = reset.documents.observed_revision();
        receiver
            .store
            .restore_scope(reset.documents, context)
            .await
            .unwrap();
        assert_eq!(
            receiver
                .repo
                .preferences
                .get()
                .translation_shift_tap_count(),
            1
        );
        assert_eq!(
            receiver.repo.preferences.get().translation_shift_tap_count,
            std::num::NonZeroU8::new(1)
        );
    }
}

#[tokio::test]
async fn projected_builtin_and_edited_alias_restore_without_losing_selection() {
    for alias in [false, true] {
        for edited in [false, true] {
            let fixture = Fixture::new();
            let before = fixture
                .store
                .export_scope(fixture.scope.clone())
                .await
                .unwrap();
            let mut set = before.documents.documents().clone();
            let mut record: Value = serde_json::from_str(include_str!(
                "../../../tests/fixtures/intent-reconstruction-v1-projection.json"
            ))
            .unwrap();
            let id = if alias {
                "imported.saved-selection"
            } else {
                "openless.intent-reconstruction"
            };
            record["pack"]["id"] = json!(id);
            if edited {
                record["pack"]["prompt"] = json!("User edited on the released client");
            }
            set_doc(&mut set, DocumentKind::StylePacks, id, record);
            set_doc(
                &mut set,
                DocumentKind::Preferences,
                "activeStylePackId",
                json!(id),
            );
            let restored = fixture
                .store
                .restore_scope(validate(set), fixture.context(&before))
                .await
                .unwrap();

            // Use the restored selection immediately, before any writable reopen.
            use crate::dictation_context::{
                DictationProviderInvocations, DictationStartOptions, ProviderInvocation,
            };
            use crate::style_packs::{builtin_intent_pack, style_pack_prompt, StylePromptKind};
            let prefs = fixture.repo.preferences.get();
            let saved = fixture
                .repo
                .style_packs
                .get_or_default_active(&prefs.active_style_pack_id)
                .unwrap();
            assert_eq!(saved.id, id);
            assert_eq!(saved.version, "1.1.0");
            let capture = crate::DictationContext::capture(
                &prefs,
                &saved,
                DictationProviderInvocations::new(
                    ProviderInvocation::for_provider("fixture-asr"),
                    ProviderInvocation::for_provider("fixture-llm"),
                    ProviderInvocation::for_provider("fixture-omni"),
                ),
                Vec::new(),
                Vec::new(),
                &DictationStartOptions::default(),
                &crate::PlatformProfile::portable(),
            );
            let (system, user) = capture.effective_polish_prompts("这次只做演示。");
            let current = builtin_intent_pack();
            let expected = if edited { &saved } else { &current };
            assert_eq!(capture.polish.style_pack_id, id);
            assert_eq!(capture.polish.style_system_prompt, expected.prompt);
            assert_eq!(system.matches(&expected.prompt).count(), 1);
            assert!(user.contains("这次只做演示。"));
            assert_eq!(
                style_pack_prompt(&saved, StylePromptKind::Selection),
                expected.selection_prompt
            );
            let preview =
                crate::style_packs::build_style_pack_runtime_diagnostics(&saved, &prefs, vec![]);
            assert_eq!(preview.pack_prompt, expected.prompt);
            let after_read = fixture
                .store
                .export_scope(fixture.scope.clone())
                .await
                .unwrap();
            assert_eq!(restored.generation, after_read.generation);
            assert_eq!(
                restored.documents.documents().documents,
                after_read.documents.documents().documents
            );
            assert_eq!(fixture.repo.style_packs.get(id).unwrap(), saved);
            let fixture = fixture.reopened();
            let pack = fixture
                .repo
                .style_packs
                .list()
                .unwrap()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap();
            assert_eq!(fixture.repo.preferences.get().active_style_pack_id, id);
            assert_eq!(
                pack.kind,
                if edited {
                    crate::style_packs::StylePackKind::Imported
                } else {
                    crate::style_packs::StylePackKind::Builtin
                }
            );
            if edited {
                assert_eq!(pack.prompt, "User edited on the released client");
            }
            let exported = fixture
                .store
                .export_scope(fixture.scope.clone())
                .await
                .unwrap();
            assert_eq!(
                doc_value(exported.documents.documents(), DocumentKind::StylePacks, id)["pack"]
                    ["kind"],
                "imported"
            );
            let resolved = fixture
                .repo
                .style_packs
                .get_or_default_active(&fixture.repo.preferences.get().active_style_pack_id)
                .unwrap();
            assert_eq!(resolved.id, id);
        }
    }
}

#[tokio::test]
async fn raw_passthrough_wire_round_trips_legacy_identifiers_without_rewriting_edits() {
    use crate::style_packs::{builtin_style_pack_for_mode, releases, BUILTIN_STYLE_PACK_RAW_ID};
    let id = BUILTIN_STYLE_PACK_RAW_ID;
    let old = releases::PREVIOUS_MODES
        .iter()
        .find(|p| p.id == id)
        .unwrap();
    let current = builtin_style_pack_for_mode(crate::PolishMode::Raw);
    for edit in [
        "none",
        "prompt",
        "selectionPrompt",
        "both",
        "unknown",
        "newer",
    ] {
        let fixture = Fixture::new();
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let get_style = |docs: &DocumentSet| doc_value(docs, DocumentKind::StylePacks, id).clone();
        let get_prefs = |docs: &DocumentSet| {
            doc_value(docs, DocumentKind::Preferences, "styleSystemPrompts").clone()
        };
        let mut incoming = before.documents.documents().clone();
        let mut style = get_style(&incoming);
        let mut prefs = get_prefs(&incoming);
        // Both released clients compare the corresponding slot by exact bytes.
        assert_eq!(style["pack"]["version"], current.version);
        assert_eq!(style["pack"]["prompt"], old.prompt);
        assert_eq!(style["pack"]["selectionPrompt"], old.selection_prompt);
        assert_eq!(prefs["raw"], old.prompt);
        let mut expected_prompt = current.prompt.clone();
        let mut expected_selection = current.selection_prompt.clone();
        if edit == "prompt" || edit == "both" {
            expected_prompt = format!("{}\n我的正文 ", old.prompt);
            style["pack"]["prompt"] = json!(expected_prompt);
            prefs["raw"] = json!(expected_prompt);
        }
        if edit == "selectionPrompt" || edit == "both" {
            expected_selection = format!("{}\n只改选区 ", old.selection_prompt);
            style["pack"]["selectionPrompt"] = json!(expected_selection);
        }
        if edit == "unknown" || edit == "newer" {
            style["pack"]["version"] = json!(if edit == "unknown" { "0.8.0" } else { "9.0.0" });
            expected_prompt = old.prompt.clone();
            expected_selection = old.selection_prompt.clone();
        }
        set_doc(&mut incoming, DocumentKind::StylePacks, id, style.clone());
        set_doc(
            &mut incoming,
            DocumentKind::Preferences,
            "styleSystemPrompts",
            prefs.clone(),
        );
        let restored = fixture
            .store
            .restore_scope(validate(incoming), fixture.context(&before))
            .await
            .unwrap();
        let reopened = fixture.reopened();
        for _ in 0..2 {
            let local = reopened.repo.style_packs.get(id).unwrap();
            assert_eq!(local.prompt, expected_prompt, "{edit}");
            assert_eq!(local.selection_prompt, expected_selection, "{edit}");
            assert_eq!(
                reopened.repo.preferences.get().style_system_prompts.raw,
                expected_prompt
            );
            let export = reopened
                .store
                .export_scope(reopened.scope.clone())
                .await
                .unwrap();
            assert_eq!(get_style(export.documents.documents()), style, "{edit}");
            assert_eq!(get_prefs(export.documents.documents()), prefs, "{edit}");
            assert_eq!(restored.generation, export.generation, "{edit}");
        }
    }
}
