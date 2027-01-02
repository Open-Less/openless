use super::*;

#[test]
fn knowledge_editing_suggestions_and_routing_use_the_visible_library_revision() {
    let mut h = Harness::open();
    h.click("nav.vocab");
    h.click("vocab.newWord");
    h.edit("vocab.newWordInputPlaceholder", "OpenLess");
    h.click("common.add");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(KnowledgeCommit{expected_revision:Revision(84),changes})) if matches!(&changes[..],[KnowledgeChange::SaveVocabulary(entry)] if entry.term=="OpenLess")));
    h.edit("vocab.searchPlaceholder", "学术");
    assert!(!h.visible("Quartz"));
    h.click("vocabCard.accept");
    h.expect(|c| {
        matches!(
            c,
            Command::Knowledge(KnowledgeCommand::ReviewSuggestion {
                expected_revision: Revision(84),
                suggestion: SuggestionId(6),
                accept: true
            })
        )
    });
    h.route("nav.group.tools", "nav.corrections");
    assert!(!h.visible("vocab.corrections.regexHint"));
    h.click("vocab.corrections.regexToggle");
    h.see("vocab.corrections.regexHint");
    h.edit("vocab.corrections.patternPlaceholder", "错误");
    h.edit("vocab.corrections.replacementPlaceholder", "正确");
    h.click("common.add");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(KnowledgeCommit{changes,..})) if matches!(&changes[..],[KnowledgeChange::SaveCorrection(entry)] if entry.original=="错误" && entry.replacement=="正确" && entry.is_regex)));
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.activate");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(KnowledgeCommit{changes,..})) if matches!(&changes[..],[KnowledgeChange::SelectStyle(Some(StyleId(43)))])));
    h.click("appStyles.title");
    h.click("Editor");
    h.choose("appStyles.selectFor Editor", "Scholar");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(KnowledgeCommit{changes,..})) if matches!(&changes[..],[KnowledgeChange::SaveRoutingRule(rule)] if rule.style==StyleId(43) && rule.destination==StyleDestination::Application(ApplicationId("org.example.editor".into())))));
}

#[test]
fn vocabulary_preset_and_import_pass_terms_and_revision_to_core() {
    let mut h = Harness::open();
    h.click("nav.vocab");
    h.click("vocabGroups.create");
    h.edit("vocabGroups.name", "Team");
    h.edit("vocabGroups.lines", "Alpha\nBeta");
    h.click("vocab.editSave");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::SavePresetTerms{expected_revision:Revision(84),preset,terms})if preset.name=="Team"&&terms==&["Alpha","Beta"]));
    h.click("vocabGroups.import");
    h.edit("vocabGroups.lines", "雾\n霜");
    h.click("vocabGroups.confirmImport");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::ImportVocabulary{expected_revision:Revision(84),preset:None,terms}) if terms==&["雾","霜"]));
}

#[test]
fn categories_edit_membership_and_override_for_wide_and_narrow_views() {
    let mut h = Harness::open();
    h.route("nav.group.style", "appStyles.title");
    assert!(!h.visible("emptyStates.firstUse.appRoutingTitle"));
    h.see("appStyles.scopeAll");
    h.see("Writing");
    h.see("Editor");
    h.input(Input::Key(Key::Search));
    h.edit("appStyles.searchPlaceholder", "writ");
    h.see("Writing");
    assert!(!h.visible("Editor"));
    h.edit("appStyles.searchPlaceholder", "");
    h.click("appStyles.byCategory");
    h.click("Writing");
    h.edit("appStyles.searchApps", "none");
    h.see("appStyles.noApps");
    h.edit("appStyles.searchApps", "");
    h.click("Editor");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k))if matches!(k.changes.as_slice(),[KnowledgeChange::SetMembership{application,category:Some(id)}] if application.0=="org.example.editor"&&id=="writing")));
    h.host(openless_desktop_views::HostEvent::Viewport {
        width: 815.,
        height: 630.,
    });
    h.click("modal.back");
    h.click("appStyles.byApp");
    h.click("Editor");
    h.choose("appStyles.selectFor Editor", "Scholar");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k))if matches!(k.changes.as_slice(),[KnowledgeChange::SaveRoutingRule(v)] if v.style==StyleId(43))));
}

#[test]
fn builtins_fork_and_inherited_styles_remove_only_the_specific_override() {
    let mut h = Harness::open();
    h.core.builtin.replace(true);
    h.core.routed.replace(true);
    h.event(EventPayload::Changed(Feature::Knowledge));
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    h.edit("style.pack.dictationPromptHint", "Variation");
    h.click("style.pack.saveCopy");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k)) if matches!(&k.changes[..],[KnowledgeChange::SaveStyle(s)] if s.id!=StyleId(43)&&!s.builtin&&s.document.instruction=="Variation")));
    h.see("style.pack.editorTitle");
    assert_eq!(
        h.value("style.pack.dictationPromptHint").as_deref(),
        Some("Variation")
    );
    assert!(h.disabled("style.pack.save"));
    h.input(Input::Key(Key::Escape));
    h.click("appStyles.title");
    h.choose("appStyles.selectFor Editor", "appStyles.inherit Scholar");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k)) if matches!(k.changes.as_slice(),[KnowledgeChange::DeleteRoutingRule(StyleRuleId(73))])));
}

#[test]
fn style_metadata_and_named_examples_are_included_in_the_edited_pack() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    h.edit("style.pack.fieldTags", "Voice, Team");
    h.edit("style.pack.fieldModel", "editor-model");
    h.click("style.pack.addExample");
    h.edit("style.pack.exampleTitlePlaceholder 1", "Case one");
    h.edit("style.pack.exampleInput", "hi");
    h.edit("style.pack.exampleOutput", "Hi.");
    h.click("style.pack.save");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k))if matches!(&k.changes[..],[KnowledgeChange::SaveStyle(style)] if style.metadata.tags==["Voice","Team"] && style.metadata.recommended_model.as_deref()==Some("editor-model") && style.metadata.example_titles==[Some("Case one".into())])));
}

#[test]
fn dirty_style_can_return_from_each_dismissal_and_only_explicit_discard_closes() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    h.edit("style.pack.dictationPromptHint", "保留私有草稿");
    for target in [
        "modal.back",
        "style.pack.closeEditor",
        "common.close",
        "escape",
        "window",
    ] {
        match target {
            "escape" => h.input(Input::Key(Key::Escape)),
            "window" => h.host(openless_desktop_views::HostEvent::Close(Surface::Main)),
            key => h.click(key),
        }
        h.see("style.pack.discardCloseConfirm");
        assert!(!h.effects().iter().any(|e| matches!(e, Effect::HideMain)));
        h.click("common.cancel");
        assert_eq!(
            h.value("style.pack.dictationPromptHint").as_deref(),
            Some("保留私有草稿")
        );
    }
    h.click("style.pack.exportZip");
    h.see("style.pack.exportDirtyFirst");
    assert_eq!(
        h.value("style.pack.dictationPromptHint").as_deref(),
        Some("保留私有草稿")
    );
    let expired = h.delayed_click("desktop.saveAndExport");
    h.edit("style.pack.dictationPromptHint", "修改后的草稿");
    assert!(!h.visible("desktop.saveAndExport"));
    h.click("style.pack.exportZip");
    expired(&mut h);
    assert_eq!(
        h.value("style.pack.dictationPromptHint").as_deref(),
        Some("修改后的草稿")
    );
    h.input(Input::Key(Key::Escape));
    h.click("desktop.discard");
    assert!(!h.visible("style.pack.dictationPromptHint"));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Knowledge(KnowledgeCommand::Update(_) | KnowledgeCommand::ExportStyle(_))
    )));
}
#[test]
fn an_inflight_style_save_keeps_the_verified_prompt_and_blocks_close() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    h.edit("style.pack.dictationPromptHint", "Verified");
    let wait = h.defer();
    h.click("style.pack.save");
    h.input(Input::Key(Key::Escape));
    h.host(openless_desktop_views::HostEvent::Close(Surface::Main));
    h.see("style.pack.editorTitle");
    assert!(h.disabled("style.pack.dictationPromptHint"));
    assert!(h.disabled("style.pack.exportZip"));
    h.release(wait);
    assert_eq!(
        h.value("style.pack.dictationPromptHint").as_deref(),
        Some("Verified")
    );
    assert!(h.disabled("style.pack.save"));
    h.edit("style.pack.dictationPromptHint", "Verified again");
    h.click("style.pack.save");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k)) if k.expected_revision==Revision(85)));
    h.input(Input::Key(Key::Escape));
    assert!(
        !h.visible("style.pack.discardCloseConfirm")
            && !h.visible("style.pack.dictationPromptHint")
    );
}

#[test]
fn dirty_draft_guards_tray_and_host_quit_including_save_in_flight() {
    use openless_desktop_views::HostEvent;
    let quit = |c: &Command| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit))
        )
    };
    for window in [false, true] {
        let mut h = Harness::open();
        h.route("nav.group.style", "nav.polishMode");
        h.click("style.pack.edit");
        h.edit("style.pack.dictationPromptHint", "Keep me");
        h.tray("desktop.quit");
        assert!(!h.submitted(quit));
        h.click("common.cancel");
        assert_eq!(
            h.value("style.pack.dictationPromptHint").as_deref(),
            Some("Keep me")
        );
        if window {
            h.host(HostEvent::QuitRequested);
            h.see("style.pack.discardCloseConfirm");
            let stale = h.delayed_click("desktop.discard");
            h.click("desktop.discard");
            stale(&mut h);
            h.expect(quit);
            assert_eq!(h.command_count(quit), 1);
        } else {
            let gate = h.defer();
            h.click("style.pack.save");
            h.host(HostEvent::QuitRequested);
            h.tray("desktop.quit");
            h.host(HostEvent::Close(Surface::Main));
            assert!(!h.visible("desktop.discard") && !h.submitted(quit));
            h.see("style.pack.editorTitle");
            h.release(gate);
            assert!(!h.submitted(quit));
        }
    }
}

#[test]
fn discard_after_window_close_releases_exactly_one_deferred_hide() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    h.edit("style.pack.fieldName", "Unsaved");
    h.host(openless_desktop_views::HostEvent::Close(Surface::Main));
    assert!(!h.effects().iter().any(|e| matches!(e, Effect::HideMain)));
    h.click("desktop.discard");
    assert_eq!(
        h.effects()
            .iter()
            .filter(|e| matches!(e, Effect::HideMain))
            .count(),
        1
    );
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit))
    )));
}

#[test]
fn quit_requires_the_shutdown_receipt_and_is_not_repeated_before_or_after_it() {
    let mut h = Harness::open();
    let shutdown = h.defer();
    h.host(openless_desktop_views::HostEvent::QuitRequested);
    h.tray("desktop.quit");
    assert!(!h.effects().iter().any(|e| matches!(e, Effect::Quit)));
    h.release(shutdown);
    h.host(openless_desktop_views::HostEvent::QuitRequested);
    assert_eq!(
        h.effects()
            .iter()
            .filter(|e| matches!(e, Effect::Quit))
            .count(),
        1
    );
    assert_eq!(
        h.command_count(|c| matches!(
            c,
            Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit))
        )),
        1
    );
}

#[test]
fn revert_undo_restores_exact_fields_once_and_a_late_click_cannot_overwrite_new_edits() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    let prompt = "style.pack.dictationPromptHint";
    h.edit(prompt, "分点陈述");
    h.edit("style.pack.fieldTags", "研究, 语言, ");
    h.click("style.pack.revert");
    assert_eq!(h.value(prompt).as_deref(), Some("Formal"));
    h.click("desktop.undo");
    assert_eq!(h.value(prompt).as_deref(), Some("分点陈述"));
    assert_eq!(
        h.value("style.pack.fieldTags").as_deref(),
        Some("研究, 语言, ")
    );
    assert!(!h.visible("desktop.undo"));
    h.click("style.pack.revert");
    let old = h.delayed_click("desktop.undo");
    h.edit(prompt, "current");
    old(&mut h);
    assert_eq!(h.value(prompt).as_deref(), Some("current"));
    assert!(!h.submitted(|c| matches!(c, Command::Knowledge(KnowledgeCommand::Update(_)))));
}
#[test]
fn style_runtime_preview_uses_the_latest_unsaved_prompt_and_ignores_late_replies() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.edit");
    let tick = |ms: u64| openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(ms as i64),
        uptime: MonotonicTick(ms * 1_000_000),
    };
    h.edit("style.pack.dictationPromptHint", "older");
    let delayed = h.delay_preview();
    h.host(tick(300));
    h.edit("style.pack.dictationPromptHint", "revised");
    h.host(tick(520));
    h.release(delayed);
    for key in [
        "style.pack.runtimeTitle",
        "style.pack.runtimeContextTitle",
        "style.pack.runtimeHotwordTitle",
        "style.pack.runtimeHistoryTitle",
        "style.pack.runtimeInactive",
        "Context for revised",
        "History instruction",
    ] {
        h.see(key)
    }
    assert!(!h.visible("Context for older"));
    assert!(!h.submitted(|c| matches!(c, Command::Knowledge(KnowledgeCommand::Update(_)))));
}
