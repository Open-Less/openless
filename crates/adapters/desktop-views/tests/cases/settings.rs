use super::*;

#[test]
fn local_install_mirror_removal_confirmation_and_update_controls() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advanced.localAsrTitle");
    h.see("Offline model");
    h.choose("localAsr.mirrorLabel", "Mirror A");
    h.click("localAsr.setActive");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::ActivateLocal{model,expected_revision:Revision(14)})if model.0=="local-b"));
    h.click("localAsr.delete");
    h.click("common.confirmAction");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::ChangeLocalModel(LocalModelChange::Remove(installed)))if installed.id.0=="local-b"&&installed.generation==Generation(5)));
    h.click("localAsr.download");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::ChangeLocalModel(LocalModelChange::Install{model,mirror:Some(mirror)})) if model.0=="offline-a" && mirror.0=="first"));
    h.click("modal.sections.about");
    h.click("settings.about.checkUpdate");
    h.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::CheckUpdates)));
    h.click("modal.sections.privacy");
    h.choose("settings.audioRetention", "settings.channels.disabled");
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::SetRetention {
                expected_revision: Revision(11),
                retention: RecordingRetention::Disabled
            })
        )
    });
}

#[test]
fn canceled_diagnostic_and_opposite_order_channel_fetches_cannot_reappear() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.debug.title");
    let first = h.defer();
    h.click("uiRefinement.startup");
    let operation = h.last_id();
    h.click("common.cancel");
    h.expect(|c| matches!(c,Command::Cancel(id)if *id==operation));
    h.release(first);
    assert!(!h.visible("common.durationMillis 72"));
    h.click("modal.sections.services");
    h.click("settings.channels.edit");
    let old = h.defer();
    h.click("settings.providers.fetchModels");
    h.edit("settings.providers.baseUrlLabel", "https://new.invalid/v1");
    h.edit("settings.providers.apiKeyLabel", "replacement");
    h.click("settings.providers.fetchModels");
    h.choose("settings.providers.modelLabel", "New ASR");
    h.release(old);
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,channel,..}if matches!(&channel.target,ChannelTarget::Cloud(cfg)if cfg.endpoint.as_deref()==Some("https://new.invalid/v1")&&cfg.model.as_ref().is_some_and(|m|m.0=="new"))));
}

#[test]
fn rapid_settings_edits_wait_for_confirmation_before_using_the_next_revision() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.textInputTitle");
    let first = h.defer();
    h.click("settings.recording.insertAtCurrentCursorLabel");
    let operation = h.last_id();
    h.click("settings.recording.autoEnterAfterInsertLabel");
    assert!(!h.submitted(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.insertion.auto_enter)));
    let mut first_saved = h.core.saved.get();
    first_saved.revision = Revision(9);
    first_saved.settings.capture.insertion.at_cursor = true;
    h.core.saved.replace(first_saved);
    h.release(first);
    h.expect(
        |c| matches!(c,Command::Lifecycle(LifecycleCommand::ConfirmSettings(id)) if *id==operation),
    );
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{expected_revision:Revision(9),settings}) if settings.capture.insertion.auto_enter&&settings.capture.insertion.at_cursor));
}

#[test]
fn pending_settings_change_is_rebased_without_clobbering_external_language() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.textInputTitle");
    let gate = h.defer();
    h.click("settings.recording.insertAtCurrentCursorLabel");
    h.click("settings.recording.autoEnterAfterInsertLabel");
    let mut external = h.core.saved.get();
    external.revision = Revision(17);
    external.settings.language = LanguageTag("de".into());
    h.core.saved.replace(external);
    h.release(gate);
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{expected_revision:Revision(17),settings}) if settings.language==LanguageTag("de".into())&&settings.capture.insertion.auto_enter&&!settings.capture.insertion.at_cursor));
}

#[test]
fn hotword_capture_shows_only_submitted_terms_and_clears_when_leaving_or_closing() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.debug.title");
    h.click("settings.debug.hotwordStart");
    h.see("settings.debug.hotwordWait");
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(7000),
        uptime: MonotonicTick(8_000_000_000),
    });
    h.see("Confirmed term");
    h.click("modal.back");
    h.expect(|c| {
        matches!(
            c,
            Command::Providers(ProviderCommand::HotwordTrace(TraceControl::Stop(
                Generation(5)
            )))
        )
    });
    h.click("settings.debug.title");
    assert!(!h.visible("Confirmed term"));
    h.click("settings.debug.hotwordStart");
    h.host(openless_desktop_views::HostEvent::MainHidden);
    h.see("settings.debug.hotwordStart");
}

#[test]
fn migrated_translation_selection_survives_search_and_unknown_values_remain_visible() {
    let mut h = Harness::open();
    let mut saved = h.core.saved.get();
    saved.settings.capture.working_languages = vec![
        LanguageTag("zh".into()),
        LanguageTag("custom-language".into()),
    ];
    saved.settings.translation_language = Some(LanguageTag("ja".into()));
    saved.settings.capture.quick_translate_taps = Some(2);
    h.core.saved.replace(saved.clone());
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.route("nav.group.tools", "nav.translation");
    assert_eq!(
        h.value("translation.target.title").as_deref(),
        Some("日本語")
    );
    h.see("custom-language");
    h.edit("translation.searchLanguages", "English");
    assert_eq!(
        h.value("translation.target.title").as_deref(),
        Some("日本語")
    );
    h.click("English");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.quick_translate_taps==Some(2)&&settings.translation_language==Some(LanguageTag("ja".into()))&&settings.capture.working_languages==[LanguageTag("zh".into()),LanguageTag("custom-language".into()),LanguageTag("en".into())]));
    h.click("emptyStates.clearSearch");
    saved.settings.translation_language = Some(LanguageTag("regional-name".into()));
    h.core.saved.replace(saved);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    assert_eq!(
        h.value("translation.target.title").as_deref(),
        Some("regional-name")
    );
}

#[test]
fn invalid_limits_do_not_publish_and_blank_restores_defaults() {
    let mut h = Harness::open();
    let mut saved = h.core.saved.get();
    saved.settings.desktop.history_limit = Some(80);
    saved.settings.desktop.audio_limit = Some(90);
    h.core.saved.replace(saved);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("shell.footer.settings");
    h.click("modal.sections.privacy");
    let key = "settings.recording.historyMaxEntriesLabel";
    for v in ["0", "4", "201", "-1"] {
        h.edit(key, v);
        h.click("channelEditor.save");
        assert!(!h.submitted(|c| matches!(
            c,
            Command::Lifecycle(LifecycleCommand::ProposeSettings { .. })
        )));
        assert_eq!(h.value(key).as_deref(), Some(v));
    }
    for v in ["5", "200", ""] {
        h.edit(key, v);
        h.click("channelEditor.save");
        h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.desktop.history_limit==v.parse().ok()&&settings.desktop.audio_limit==Some(90)));
    }
    h.click("modal.sections.advanced");
    h.click("settings.debug.title");
    let key = "settings.recording.audioRecordingMaxEntriesLabel";
    h.edit(key, "0");
    h.click("channelEditor.save");
    assert!(!h.submitted(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.desktop.audio_limit==Some(0))));
    for v in ["1", ""] {
        h.edit(key, v);
        h.click("channelEditor.save");
        h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.desktop.audio_limit==v.parse().ok()&&settings.desktop.history_limit==Some(80)));
    }
}

#[test]
fn obscuring_settings_stops_monitor_and_private_trace_and_closes_secret_editor() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.recordingTitle");
    h.click("settings.recording.monitor");
    let id = h.last_id();
    h.core.gate.replace(Some(Permission::Microphone));
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.expect(|c| matches!(c,Command::Cancel(i) if *i==id));
    h.core.gate.replace(None);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("settings.recording.monitor");
    h.click("modal.sections.advanced");
    h.click("settings.debug.title");
    h.click("settings.debug.hotwordStart");
    let gate = h.defer();
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(1200),
        uptime: MonotonicTick(6_000_000_000),
    });
    h.edit("modal.searchPlaceholder", "test");
    h.expect(|c| {
        matches!(
            c,
            Command::Providers(ProviderCommand::HotwordTrace(TraceControl::Stop(
                Generation(5)
            )))
        )
    });
    h.release(gate);
    h.edit("modal.searchPlaceholder", "");
    assert!(!h.visible("Confirmed term"));
    h.click("modal.sections.services");
    h.click("Cloud ASR");
    h.edit("settings.providers.apiKeyLabel", "synthetic");
    h.host(openless_desktop_views::HostEvent::MainHidden);
    assert!(!h.visible("settings.providers.apiKeyLabel"));
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.click("Cloud ASR");
    h.click("settings.channels.testConnection");
    h.expect(|c| {
        matches!(
            c,
            Command::ChannelDraft {
                action: DraftAction::Probe,
                secret: None,
                ..
            }
        )
    });
}

#[test]
fn beta_check_and_automatic_update_channel_are_independent() {
    let mut beta = Harness::with_version(
        None,
        false,
        openless_desktop_views::Platform::MacOS,
        "2.0.5-Beta.5",
    );
    beta.click("shell.footer.settings");
    beta.click("modal.sections.about");
    beta.click("settings.about.checkUpdate");
    beta.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::CheckUpdates)));
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.about");
    h.click("settings.about.checkBetaUpdateBtn");
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::CheckChannel(UpdateChannel::Beta))
        )
    });
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Lifecycle(LifecycleCommand::ProposeSettings { .. })
    )));
    h.click("settings.about.betaChannelToggleLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.desktop.update_channel==Some(UpdateChannel::Beta)));
}

#[test]
fn installed_model_details_and_folder_open_use_installed_generation() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advanced.localAsrTitle");
    h.see("localAsr.downloadedBadge");
    h.see("localAsr.notDownloadedBadge");
    h.click("localAsr.detailsTitle");
    h.see("offline-a");
    h.see("example/offline");
    h.see("model.onnx");
    h.click("localAsr.detailsTitle");
    assert!(!h.visible("offline-a"));
    h.click("localAsr.test");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::TestLocal(model)) if model.generation==Generation(5) && model.id.0=="local-b"));
    h.see("Expected fixture sentence");
    h.see("Actual fixture sentence");
    h.click("localAsr.storageReset");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Providers(ProviderCommand::ChangeLocalModel(
            LocalModelChange::Relocate { .. }
        ))
    )));
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::Providers(ProviderCommand::ChangeLocalModel(
                LocalModelChange::Relocate {
                    destination: LocationId(11)
                }
            ))
        )
    });
    h.click("localAsr.revealDir");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e, Effect::Reveal(LocationId(10))))
    );
}

#[test]
fn strategy_editor_copies_the_live_draft_and_only_saves_valid_utf8_bytes() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.polishStrategyTitle");
    assert!(!h.visible("settings.recording.polishStrategyEdit"));
    h.click("settings.recording.polishStrategyEnabledLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.polish_strategy_enabled));
    let mut settings = h.core.saved.get();
    settings.settings.capture.polish_strategy_enabled = true;
    settings.settings.capture.polish_strategy_script = "prior".into();
    h.core.saved.replace(settings);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("settings.recording.polishStrategyEdit");
    let key = "settings.recording.polishStrategyScriptLabel";
    h.edit(key, "只有需要时才润色。");
    h.click("settings.recording.polishStrategySkillCopy");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::Copy(t) if t.contains("只有需要时才润色。")&&t.len()>40))
    );
    h.edit(key, &"中".repeat(MAX_STRATEGY_BYTES / 3 + 1));
    h.click("channelEditor.save");
    h.see("desktop.scriptTooLarge 32768");
    assert!(!h.submitted(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.polish_strategy_script.len()>MAX_STRATEGY_BYTES)));
    h.edit(key, "# 规则\n保留原文");
    h.click("channelEditor.save");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.polish_strategy_script=="# 规则\n保留原文"));
}

#[test]
fn observed_vocabulary_and_expression_preferences_are_independent_and_clear_is_confirmed() {
    let mut h = Harness::open();
    h.core.expressions.replace(vec![
        ExpressionDirection {
            feature: ExpressionFeature::TerminalPunctuation,
            more: false,
        },
        ExpressionDirection {
            feature: ExpressionFeature::LineBreaks,
            more: true,
        },
    ]);
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.cursorContextTitle");
    h.see("settings.expressionLearning.terminalPunctuationLess");
    h.see("settings.expressionLearning.lineBreaksMore");
    h.click("settings.expressionLearning.clear");
    h.click("common.cancel");
    assert!(!h.submitted(|c| matches!(c, Command::Knowledge(KnowledgeCommand::ClearExpression))));
    h.click("settings.expressionLearning.clear");
    h.click("common.clear");
    h.expect(|c| matches!(c, Command::Knowledge(KnowledgeCommand::ClearExpression)));
    h.core.expressions.replace(vec![]);
    h.event(EventPayload::Changed(Feature::Knowledge));
    h.see("settings.expressionLearning.status 0");
    h.click("settings.expressionLearning.clear");
    h.click("common.clear");
    assert_eq!(
        h.command_count(|c| matches!(c, Command::Knowledge(KnowledgeCommand::ClearExpression))),
        2
    );
    h.click("settings.dataStorage.cursorContextLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if !settings.capture.insertion.cursor_context));
    h.choose(
        "settings.vocabularyLearning.observationSeconds",
        "settings.vocabularyLearning.seconds 17",
    );
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.vocabulary_learning_settings.observation_seconds==17));
    h.choose(
        "settings.vocabularyLearning.suggestionSeconds",
        "settings.vocabularyLearning.seconds 6",
    );
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.vocabulary_learning_settings.suggestion_seconds==6));
    h.choose(
        "settings.vocabularyLearning.maxPhraseChars",
        "settings.vocabularyLearning.characters 24",
    );
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.capture.vocabulary_learning_settings.max_phrase_chars==24));
    h.click("settings.expressionLearning.enabled");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if !settings.capture.expression_learning_enabled));
}

#[test]
fn strategy_prompt_stays_open_until_dismissal_is_confirmed() {
    use openless_desktop_views::HostEvent;
    let mut h = Harness::open();
    let mut saved = h.core.saved.get();
    saved.settings.capture.polish_strategy_enabled = true;
    saved.settings.capture.polish_strategy_script = "preserve".into();
    h.core.saved.replace(saved);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.polishStrategyTitle");
    h.click("settings.recording.polishStrategyEdit");
    let label = "settings.recording.polishStrategyScriptLabel";
    h.edit(label, "新的策略");
    for action in ["common.cancel", "common.close", "escape", "window", "quit"] {
        match action {
            "escape" => h.input(Input::Key(Key::Escape)),
            "window" => h.host(HostEvent::Close(Surface::Main)),
            "common.close" => h.native_dismiss(),
            "quit" => h.tray("desktop.quit"),
            button => h.click(button),
        }
        h.see("desktop.discardHint");
        assert!(!h.effects().iter().any(|e| matches!(e, Effect::HideMain)));
        h.click("common.cancel");
        assert_eq!(h.value(label).as_deref(), Some("新的策略"));
    }
    h.input(Input::Key(Key::Escape));
    h.click("desktop.discard");
    assert!(!h.visible("settings.recording.polishStrategyEditorTitle"));
    h.click("settings.recording.polishStrategyEdit");
    assert_eq!(h.value(label).as_deref(), Some("preserve"));
    h.input(Input::Key(Key::Escape));
    assert!(!h.visible("desktop.discardHint"));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Lifecycle(
            LifecycleCommand::ProposeSettings { .. } | LifecycleCommand::Dispatch(CliIntent::Quit)
        )
    )));
}

#[test]
fn windows_offer_position_uses_the_saved_choice_and_reset_can_be_undone() {
    let mut h = Harness::on_platform(None, false, openless_desktop_views::Platform::Windows);
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.cursorContextTitle");
    h.choose(
        "settings.vocabularyLearning.suggestionPosition",
        "settings.vocabularyLearning.positionBottomRight",
    );
    let chosen = VocabularyLearningSettings {
        suggestion_position: SuggestionPosition::BottomRight,
        ..Default::default()
    };
    h.expect(|cmd|matches!(cmd,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.vocabulary_learning_settings==chosen));
    let mut saved = h.core.saved.get();
    saved.settings.capture.vocabulary_learning_settings = chosen;
    h.core.saved.replace(saved);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    assert_eq!(h.suggestion_position(), SuggestionPosition::BottomRight);
    h.click("settings.vocabularyLearning.reset");
    h.expect(|cmd|matches!(cmd,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.vocabulary_learning_settings==VocabularyLearningSettings::default()));
    h.click("desktop.undo");
    assert_eq!(h.command_count(|cmd|matches!(cmd,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.vocabulary_learning_settings==chosen)),2);
}
