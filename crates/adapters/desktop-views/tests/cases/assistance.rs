use super::*;

#[test]
fn assistant_conversation_keeps_context_and_web_opt_in() {
    let mut h = Harness::open();
    h.core.assist.replace(AssistState::Conversation {
        session: SessionId(26),
        turns: vec![Turn {
            question: "Question".into(),
            answer: "Answer".into(),
            sources: vec![],
        }],
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Assistant);
    h.see("Question");
    h.see("Answer");
    h.edit("qa.composerPlaceholder", "再说一次");
    h.click("qa.webSearch");
    h.click("qa.composerSend");
    h.expect(|c|matches!(c,Command::Assist(AssistCommand::Ask{conversation:Some(SessionId(26)),prompt:Prompt::Text(s),allow_web_fallback:true,..}) if s=="再说一次"));
}

#[test]
fn capsule_ignores_unrelated_events_and_undo_uses_current_preview_version() {
    let mut h = Harness::open();
    h.core.dictation.replace(DictationState::Listening {
        session: SessionId(3),
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: None,
        },
        level_per_mille: 200,
    });
    h.event(EventPayload::Changed(Feature::Dictation));
    h.event(EventPayload::Transcript(TranscriptUpdate {
        session: SessionId(3),
        segment: SequenceNo(9),
        text: "Active".into(),
        is_final: false,
    }));
    h.event(EventPayload::Transcript(TranscriptUpdate {
        session: SessionId(2),
        segment: SequenceNo(1),
        text: "Obsolete".into(),
        is_final: true,
    }));
    h.event(EventPayload::AudioLevel {
        session: SessionId(2),
        per_mille: 930,
    });
    h.surface(Surface::Capsule);
    h.see("Active");
    h.meter(200);
    assert!(!h.visible("Obsolete"));
    h.core.assist.replace(AssistState::Reviewing {
        session: SessionId(12),
        preview: SelectionPreview {
            can_undo: true,
            can_redo: false,
            target: TargetReceipt(23),
            revision: Revision(12),
            changes: vec![
                Change::Removed("plain".into()),
                Change::Inserted("better".into()),
            ],
        },
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Preview);
    h.click("selectionPolishPreview.undoVersion");
    h.expect(|c| {
        matches!(
            c,
            Command::Assist(AssistCommand::ReviewVersion {
                session: SessionId(12),
                revision: Revision(12),
                redo: false
            })
        )
    });
    h.core.assist.replace(AssistState::Applied {
        session: SessionId(12),
        edit: EditReceipt(29),
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.click("desktop.undo");
    h.expect(|c| {
        matches!(
            c,
            Command::Assist(AssistCommand::Restore {
                session: SessionId(12),
                edit: EditReceipt(29)
            })
        )
    });
}

#[test]
fn working_ask_queues_second_turn_and_never_mixes_with_coding() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.codingAgent");
    h.host(openless_desktop_views::HostEvent::Picked {
        purpose: openless_desktop_views::Picker::Workspace,
        location: LocationId(45),
        label: "Folder".into(),
    });
    h.edit("settings.codingInstruction", "private change");
    h.core.assist.replace(AssistState::Conversation {
        session: SessionId(42),
        turns: vec![],
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Assistant);
    assert_eq!(h.value("qa.composerPlaceholder").as_deref(), Some(""));
    h.edit("qa.composerPlaceholder", "question 1");
    h.click("qa.composerSend");
    h.core.assist.replace(AssistState::Working(SessionId(42)));
    h.event(EventPayload::Changed(Feature::Assist));
    h.edit("qa.composerPlaceholder", "question 2");
    h.click("qa.composerSend");
    assert!(!h.submitted(|c|matches!(c,Command::Assist(AssistCommand::Ask{prompt:Prompt::Text(s),..})if s=="question 2")));
    h.core.assist.replace(AssistState::Conversation {
        session: SessionId(42),
        turns: vec![Turn {
            question: "question 1".into(),
            answer: "1".into(),
            sources: vec![],
        }],
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.expect(|c|matches!(c,Command::Assist(AssistCommand::Ask{conversation:Some(SessionId(42)),prompt:Prompt::Text(s),..}) if s=="question 2"));
    h.surface(Surface::Main);
    assert_eq!(
        h.value("settings.codingInstruction").as_deref(),
        Some("private change")
    );
}

#[test]
fn voice_actions_are_routed_by_purpose_and_do_not_auto_confirm() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.textInputTitle");
    h.click("history.selectionVoiceEdit");
    h.expect(|c| {
        matches!(
            c,
            Command::Assist(AssistCommand::StartVoice(VoiceTask::Selection))
        )
    });
    h.click("modal.sections.advanced");
    h.click("settings.codingAgent");
    h.edit("settings.mcpServer", "synthetic");
    h.edit("settings.mcpTool", "read");
    h.click("settings.shortcuts.computerVoice");
    h.expect(|c|matches!(c,Command::Assist(AssistCommand::StartVoice(VoiceTask::Computer{server,tool})) if server=="synthetic"&&tool=="read"));
    assert!(!h.submitted(|c| matches!(c, Command::Assist(AssistCommand::Confirm(_)))));
}

#[test]
fn chinese_manual_preview_edits_confirm_only_the_verified_revision_without_inference() {
    let mut h = Harness::open();
    let session = SessionId(243);
    let review = AssistState::Reviewing {
        session,
        preview: SelectionPreview {
            can_undo: true,
            can_redo: false,
            target: TargetReceipt(31),
            revision: Revision(14),
            changes: vec![
                Change::Unchanged("时间改到".into()),
                Change::Removed("两点".into()),
                Change::Inserted("三点".into()),
            ],
        },
    };
    h.core.assist.replace(review.clone());
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Preview);
    let name = "selectionPolishPreview.resultLabel";
    h.focus_editor(name);
    assert_eq!(h.value(name).as_deref(), Some("时间改到三点"));
    h.edit(name, "时间改到下午四点。");
    assert!(!h.submitted(|c| matches!(c, Command::Assist(_))));
    let late = h.defer();
    h.click("selectionPolishPreview.confirmReplace");
    h.expect(|c|matches!(c,Command::Assist(AssistCommand::EditPreview{session:SessionId(243),revision:Revision(14),text})if text=="时间改到下午四点。"));
    assert!(!h.submitted(|c| matches!(c, Command::Assist(AssistCommand::Apply { .. }))));
    h.release(late);
    h.expect(|c| {
        matches!(
            c,
            Command::Assist(AssistCommand::Apply {
                session: SessionId(243),
                revision: Revision(904)
            })
        )
    });
    assert!(!h.submitted(|c| matches!(c, Command::Assist(AssistCommand::Preview(_)))));
    let mut dismissed = Harness::open();
    dismissed.core.assist.replace(review);
    dismissed.event(EventPayload::Changed(Feature::Assist));
    dismissed.surface(Surface::Preview);
    dismissed.edit(name, "这段文字不再提交。");
    let late = dismissed.defer();
    dismissed.click("selectionPolishPreview.confirmReplace");
    dismissed.host(openless_desktop_views::HostEvent::Close(Surface::Preview));
    dismissed.core.assist.replace(AssistState::Idle);
    dismissed.release(late);
    assert!(!dismissed.submitted(|c| matches!(c, Command::Assist(AssistCommand::Apply { .. }))));
}

#[test]
fn closing_ask_retires_attachment_work_before_or_after_operation_registration() {
    for (register_late, retired) in [
        (false, None),
        (true, Some(OperationError::InvalidInput)),
        (true, Some(OperationError::Unavailable)),
    ] {
        let mut h = Harness::open();
        h.core.retired_ask.replace(retired);
        let session = SessionId(717);
        h.core.assist.replace(AssistState::Conversation {
            session,
            turns: vec![],
        });
        h.event(EventPayload::Changed(Feature::Assist));
        h.surface(Surface::Assistant);
        let purpose = pick(&mut h);
        h.host(openless_desktop_views::HostEvent::Picked {
            purpose,
            location: LocationId(681),
            label: "Sample".into(),
        });
        h.edit("qa.composerPlaceholder", "第一问");
        let registration = register_late.then(|| h.defer_registration());
        let answer = h.defer();
        h.click("qa.composerSend");
        let ask = h.last_id();
        h.expect(|cmd|matches!(cmd,Command::Assist(AssistCommand::Ask{conversation:Some(id),attachments,..}) if *id==session && attachments==&[LocationId(681)]));
        h.edit("qa.composerPlaceholder", "下一问");
        h.click("qa.composerSend");
        h.click("qa.closeTooltip");
        h.expect(|cmd| matches!(cmd,Command::Assist(AssistCommand::Cancel(id)) if *id==session));
        if let Some(wait) = registration {
            h.release(wait)
        }
        h.expect(|cmd| matches!(cmd,Command::Cancel(id) if *id==ask));
        if let Some(error) = retired {
            h.event(EventPayload::OperationFailed {
                operation: h.last_id(),
                error,
            });
            assert_eq!(
                h.effects()
                    .iter()
                    .filter(|v| matches!(v, Effect::Notify { .. }))
                    .count(),
                usize::from(error == OperationError::Unavailable)
            );
            h.surface(Surface::Main);
            assert_eq!(
                h.visible("common.operationFailed"),
                error == OperationError::Unavailable
            );
        }
        h.core.assist.replace(AssistState::Working(session));
        h.event(EventPayload::Changed(Feature::Assist));
        assert!(!h.has(Surface::Preview));
        h.release(answer);
        h.core.assist.replace(AssistState::Conversation {
            session,
            turns: vec![],
        });
        h.event(EventPayload::Changed(Feature::Assist));
        assert!(!h.has(Surface::Assistant));
        assert!(!h.submitted(|cmd|matches!(cmd,Command::Assist(AssistCommand::Ask{prompt:Prompt::Text(q),..}) if q=="下一问")));
        h.core.assist.replace(AssistState::Conversation {
            session: SessionId(718),
            turns: vec![],
        });
        h.event(EventPayload::Changed(Feature::Assist));
        assert!(h.has(Surface::Assistant));
    }
}

fn pick(h: &mut Harness) -> openless_desktop_views::Picker {
    h.click("qa.addAttachment");
    h.effects()
        .into_iter()
        .find_map(|e| {
            if let Effect::Pick(p) = e {
                Some(p)
            } else {
                None
            }
        })
        .unwrap()
}
fn thread(h: &mut Harness, id: u64) {
    h.core.assist.replace(AssistState::Conversation {
        session: SessionId(id),
        turns: vec![],
    });
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Assistant);
}
#[test]
fn picked_files_only_reach_the_original_visible_unsubmitted_turn() {
    use openless_desktop_views::HostEvent;
    let mut h = Harness::open();
    thread(&mut h, 70);
    let late = pick(&mut h);
    h.click("qa.closeTooltip");
    thread(&mut h, 71);
    let replaced = pick(&mut h);
    let valid = pick(&mut h);
    for (purpose, id) in [(late, 41), (replaced, 42), (valid, 43), (valid, 44)] {
        h.host(HostEvent::Picked {
            purpose,
            location: LocationId(id),
            label: format!("file{id}"),
        })
    }
    assert!(!h.visible("file41") && !h.visible("file42") && !h.visible("file44"));
    h.see("file43");
    let submitted = pick(&mut h);
    h.edit("qa.composerPlaceholder", "review");
    h.click("qa.composerSend");
    h.expect(|c|matches!(c,Command::Assist(AssistCommand::Ask{attachments,..}) if attachments==&[LocationId(43)]));
    h.host(HostEvent::Picked {
        purpose: submitted,
        location: LocationId(47),
        label: "late".into(),
    });
    assert!(!h.visible("late"));
    let switched = pick(&mut h);
    thread(&mut h, 72);
    h.host(HostEvent::Picked {
        purpose: switched,
        location: LocationId(48),
        label: "stale".into(),
    });
    assert!(!h.visible("stale"));
}
#[test]
fn unpolled_voice_and_typed_requests_are_revoked_at_dismissal() {
    for button in ["qa.voice", "qa.composerSend"] {
        let mut h = Harness::open();
        thread(&mut h, 82);
        h.edit("qa.composerPlaceholder", "early");
        h.trigger_before_poll(button);
        h.click("qa.closeTooltip");
        assert!(!h.submitted(|c| matches!(
            c,
            Command::Assist(AssistCommand::Ask { .. } | AssistCommand::StartVoice(_))
        )));
        h.expect(|c| matches!(c, Command::Assist(AssistCommand::Cancel(SessionId(82)))));
    }
}
#[test]
fn voice_stop_close_retires_the_capture_and_its_thread_even_with_late_acceptance() {
    for prior in [None, Some(SessionId(86))] {
        for pending in [false, true] {
            let mut h = Harness::open();
            let listening = AssistState::Listening {
                session: SessionId(91),
                task: VoiceTask::Ask {
                    conversation: prior,
                    attachments: vec![LocationId(57)],
                    allow_web_fallback: false,
                },
            };
            h.core.assist.replace(listening.clone());
            h.event(EventPayload::Changed(Feature::Assist));
            h.surface(Surface::Assistant);
            let gate = pending.then(|| h.defer_registration());
            let done = h.defer();
            h.click("qa.voice");
            let operation = h.last_id();
            let request = h.last_request();
            h.expect(|c| matches!(c, Command::Assist(AssistCommand::StopVoice(SessionId(91)))));
            h.click("qa.closeTooltip");
            h.expect(|c| matches!(c, Command::Assist(AssistCommand::Cancel(SessionId(91)))));
            if let Some(gate) = gate {
                h.expect(|c| matches!(c,Command::CancelAsk(r) if *r==request));
                h.release(gate)
            }
            h.expect(|c| matches!(c,Command::Cancel(id) if *id==operation));
            h.release(done);
            let thread_id = prior.unwrap_or(SessionId(91));
            for state in [
                listening,
                AssistState::Working(thread_id),
                AssistState::Conversation {
                    session: thread_id,
                    turns: vec![],
                },
            ] {
                h.core.assist.replace(state);
                h.event(EventPayload::Changed(Feature::Assist));
                assert!(!h.has(Surface::Assistant) && !h.has(Surface::Preview))
            }
            thread(&mut h, 92);
            h.edit("qa.composerPlaceholder", "new question");
            h.click("qa.composerSend");
            h.expect(|c|matches!(c,Command::Assist(AssistCommand::Ask{conversation:Some(SessionId(92)),attachments,..}) if attachments.is_empty()));
        }
    }
}

#[test]
fn closing_voice_start_before_the_listening_snapshot_uses_the_admitted_request() {
    for delayed in [false, true] {
        let mut h = Harness::open();
        thread(&mut h, 101);
        let gate = delayed.then(|| h.defer_registration());
        h.click("qa.voice");
        let request = h.last_request();
        let op = h.last_id();
        h.click("qa.closeTooltip");
        h.expect(|c| matches!(c,Command::CancelAsk(id) if *id==request));
        thread(&mut h, 102);
        h.edit("qa.composerPlaceholder", "keep");
        if let Some(gate) = gate {
            h.release(gate);
            h.expect(|c| matches!(c,Command::Cancel(id) if *id==op));
        }
        h.core.assist.replace(AssistState::Listening {
            session: SessionId(110),
            task: VoiceTask::Ask {
                conversation: Some(SessionId(101)),
                attachments: vec![],
                allow_web_fallback: false,
            },
        });
        h.event(EventPayload::Changed(Feature::Assist));
        assert_eq!(h.value("qa.composerPlaceholder").as_deref(), Some("keep"));
        h.click("qa.composerSend");
        h.expect(|c| {
            matches!(
                c,
                Command::Assist(AssistCommand::Ask {
                    conversation: Some(SessionId(102)),
                    ..
                })
            )
        });
    }
}
