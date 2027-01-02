use super::*;

#[test]
fn capsule_meter_retarget_preview_confirm_and_tray_share_one_session() {
    let mut h = Harness::open();
    assert!(!h.has(Surface::Capsule));
    assert!(h.has(Surface::Suggestions));
    h.core.dictation.replace(DictationState::Listening {
        session: SessionId(61),
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: None,
        },
        level_per_mille: 42,
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    assert!(!h.has(Surface::Suggestions));
    h.event(EventPayload::AudioLevel {
        session: SessionId(61),
        per_mille: 701,
    });
    h.event(EventPayload::Transcript(TranscriptUpdate {
        session: SessionId(61),
        segment: SequenceNo(1),
        text: "正在听写".into(),
        is_final: false,
    }));
    h.surface(Surface::Capsule);
    h.see("正在听写");
    h.meter(701);
    h.click("capsule.styleStatus");
    h.click("Scholar");
    h.expect(|c| {
        matches!(
            c,
            Command::Dictation(DictationCommand::Retarget {
                session: SessionId(61),
                target: DictationTarget {
                    style: StyleTarget::Selected(StyleId(43)),
                    ..
                }
            })
        )
    });
    h.core.dictation.replace(DictationState::Processing {
        session: SessionId(61),
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: None,
        },
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("capsule.transcribing");
    h.core.assist.replace(AssistState::Reviewing {
        session: SessionId(88),
        preview: SelectionPreview {
            can_undo: true,
            can_redo: false,
            target: TargetReceipt(90),
            revision: Revision(44),
            changes: vec![
                Change::Unchanged("A".into()),
                Change::Removed("cat".into()),
                Change::Inserted("dog".into()),
            ],
        },
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Preview);
    h.see("selectionPolishPreview.title");
    h.click("selectionPolishPreview.confirmReplace");
    h.expect(|c| {
        matches!(
            c,
            Command::Assist(AssistCommand::Apply {
                session: SessionId(88),
                revision: Revision(44)
            })
        )
    });
    h.tray("desktop.showMain");
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::ShowMain))
        )
    });
    h.tray("desktop.quit");
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit))
        )
    });
}

#[test]
fn processing_is_passive_and_the_picker_cannot_swallow_background_clicks() {
    let mut h = Harness::open();
    let target = DictationTarget {
        style: StyleTarget::Selected(StyleId(43)),
        translate_to: None,
    };
    let session = SessionId(442);
    h.core.dictation.replace(DictationState::Listening {
        session,
        target: target.clone(),
        level_per_mille: 421,
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    h.surface(Surface::Capsule);
    h.click("capsule.styleStatus");
    h.see("Scholar");
    assert!(h.capsule_claims([230., 18.]));
    assert!(!h.capsule_claims([13., 18.]));
    h.core
        .dictation
        .replace(DictationState::Processing { session, target });
    h.event(EventPayload::Changed(Feature::Dictation));
    h.see("capsule.transcribing");
    assert!(!h.capsule_claims([230., 141.]));
    assert!(!h.submitted(|c| matches!(c, Command::Dictation(DictationCommand::Cancel(_)))));
}

#[test]
fn dictation_materials_are_visible_only_for_the_owning_session_and_keep_disclosure() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.dictationReferencesTitle");
    h.see("settings.dictationReferences.enabledDesc");
    h.click("settings.dictationReferences.enabledLabel");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if !settings.capture.dictation_references_enabled));
    let session = SessionId(99);
    h.core.activity.replace(DictationActivity {
        session: Some(session),
        pending: vec![SessionId(98)],
        references: vec![MaterialKind::File],
        notice: None,
        translating: true,
    });
    let target = DictationTarget {
        style: StyleTarget::Automatic,
        translate_to: None,
    };
    h.core.dictation.replace(DictationState::Listening {
        session,
        target: target.clone(),
        level_per_mille: 83,
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    h.surface(Surface::Capsule);
    h.see("capsule.references");
    h.see("capsule.translating");
    h.core.dictation.replace(DictationState::Listening {
        session: SessionId(100),
        target,
        level_per_mille: 80,
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    assert!(!h.visible("capsule.references"));
    assert!(!h.visible("capsule.translating"));
}

#[test]
fn tray_distinguishes_system_default_hardware_from_the_follow_system_choice() {
    let h = Harness::open();
    let devices = h.menu("desktop.trayMic");
    assert!(
        devices
            .iter()
            .any(|m| m.checked && m.label == "settings.recording.microphoneDefault")
    );
    assert!(devices.iter().any(|m| m.enabled
        && !m.checked
        && m.label == "Studio (settings.recording.microphoneSystemDefault)"));
}

#[test]
fn suggestion_card_only_reviews_the_current_passive_entry() {
    let mut h = Harness::open();
    h.surface(Surface::Suggestions);
    h.see("学术");
    assert!(!h.visible("Ingress") && !h.visible("Quartz"));
    let duplicate = h.delayed_click("vocabCard.accept");
    let gate = h.defer();
    h.click("vocabCard.accept");
    duplicate(&mut h);
    h.release(gate);
    assert!(!h.has(Surface::Suggestions));
    assert_eq!(
        h.command_count(|c| matches!(
            c,
            Command::Knowledge(KnowledgeCommand::ReviewSuggestion { .. })
        )),
        1
    );
    h.expect(|c| {
        matches!(
            c,
            Command::Knowledge(KnowledgeCommand::ReviewSuggestion {
                suggestion: SuggestionId(6),
                accept: true,
                expected_revision: Revision(84)
            })
        )
    });
}
