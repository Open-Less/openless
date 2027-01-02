use super::*;

#[test]
fn transcript_copy_selection_and_channel_specific_reprocessing_follow_snapshot_revisions() {
    let mut h = Harness::open();
    h.click("nav.history");
    h.edit("history.searchPlaceholder ⌘K", "语音");
    assert!(
        h.core.queries.lock().unwrap().iter().any(
            |q| matches!(q,SnapshotRequest::Records(HistoryQuery{text:Some(s),..}) if s=="语音")
        )
    );
    h.click("语音记录");
    h.see("语音记录");
    h.click("history.rawLabel");
    h.see(&long_text());
    h.click("history.copyOriginal");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::Copy(text) if text==&long_text()))
    );
    h.click("history.playRecording");
    h.expect(|c| matches!(c, Command::History(HistoryCommand::Play(RecordingId(18)))));
    assert!(!h.visible("history.retranscribe"));
    h.click("history.actionMenu");
    h.see("history.exportRecording");
    h.click("history.retranscribe");
    h.choose("history.stepAsr", "Cloud ASR");
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::Preview {
                record: RecordId(7),
                expected_revision: Revision(9),
                mode: ReprocessMode::Retranscribe {
                    channel: ChannelId(32)
                },
                ..
            })
        )
    });
    h.see("New raw words");
    h.click("history.repolish.clear");
    assert!(!h.submitted(|c| matches!(c, Command::History(HistoryCommand::ApplyPreview(_)))));
    h.click("history.actionMenu");
    h.click("history.repolish.title");
    h.choose("history.stepPolish", "Cloud LLM");
    h.choose("history.repolish.pickStyle", "Scholar");
    h.click("common.confirmAction");
    let preview = h.last_id();
    h.see("Reviewed result");
    h.click("history.repolish.apply");
    h.expect(|c| matches!(c,Command::History(HistoryCommand::ApplyPreview(id))if *id==preview));
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::Preview {
                record: RecordId(7),
                expected_revision: Revision(9),
                style: Some(StyleId(43)),
                mode: ReprocessMode::Repolish {
                    channel: ChannelId(33)
                },
                ..
            })
        )
    });
    h.click("nav.more");
    h.click("history.selectOriginals");
    h.click("history.selectAllOriginals");
    h.click("history.copyOriginals");
    assert!(h.effects().iter().any(|e|matches!(e,Effect::CopyOriginals{text,..} if text.contains(&long_text()) && text.contains("原始文本二"))));
}

#[test]
fn search_shortcut_focus_and_translated_feedback_use_dynamic_context() {
    let mut h = Harness::open();
    h.click("nav.history");
    h.input(Input::Key(Key::Search));
    assert!(h.focused("history.searchPlaceholder ⌘K"));
    h.click("history.playRecording");
    let operation = h.last_id();
    h.event(EventPayload::PlaybackProgress {
        operation,
        recording: RecordingId(18),
        position_ms: 11_700,
    });
    h.input(Input::Key(Key::Right));
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::PlayFrom {
                recording: RecordingId(18),
                position_ms: 13_700
            })
        )
    });
    h.expect(|c| matches!(c,Command::History(HistoryCommand::StopPlayback(id)) if *id==operation));
    h.click("shell.footer.settings");
    h.edit("modal.searchPlaceholder", "unavailable query");
    h.see("emptyStates.noResults.settingsTitle unavailable query");
}

#[test]
fn narrow_history_selection_copies_text_without_recording_actions() {
    let mut h = Harness::open();
    h.host(openless_desktop_views::HostEvent::Viewport {
        width: 840.,
        height: 660.,
    });
    h.click("nav.history");
    h.click("语音记录");
    h.click("history.backToList");
    h.click("nav.more");
    h.click("history.selectOriginals");
    h.click("history.selectAllOriginals");
    assert!(!h.visible("common.delete"));
    assert!(!h.visible("common.clear"));
    h.click("history.copyOriginals");
    assert!(h.effects().iter().any(|e|matches!(e,Effect::CopyOriginals{text,..} if text.starts_with(&long_text())&&text.contains("原始文本二"))));
    h.click("common.cancel");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::History(
            HistoryCommand::DeleteBatch(_)
                | HistoryCommand::DeleteAll { .. }
                | HistoryCommand::Delete { .. }
        )
    )));
}

#[test]
fn quick_notes_apply_only_the_preview_the_user_reviewed_and_persist_export_choice() {
    let mut h = Harness::open();
    h.route("nav.group.tools", "nav.quickNote");
    h.see("Quick note");
    assert!(!h.visible("history.inserted"));
    assert!(!h.visible("语音记录"));
    h.click("history.actionMenu");
    h.click("history.repolish.title");
    h.choose("history.stepPolish", "Cloud LLM");
    h.choose("history.repolish.pickStyle", "Scholar");
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::Preview {
                record: RecordId(12),
                expected_revision: Revision(9),
                style: Some(StyleId(43)),
                mode: ReprocessMode::Repolish {
                    channel: ChannelId(33)
                },
                ..
            })
        )
    });
    let preview = h.last_id();
    h.see("Reviewed note");
    assert!(!h.submitted(|c| matches!(c, Command::History(HistoryCommand::ApplyPreview(_)))));
    h.click("quickNote.applyResult");
    h.expect(|c| matches!(c,Command::History(HistoryCommand::ApplyPreview(id)) if *id==preview));
    h.click("history.actionMenu");
    h.click("history.saveDirectory");
    h.host(openless_desktop_views::HostEvent::Picked {
        purpose: openless_desktop_views::Picker::NoteDirectory,
        location: LocationId(73),
        label: "Notes".into(),
    });
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e, Effect::SetNoteDirectory(Some(LocationId(73)))))
    );
    h.host(openless_desktop_views::HostEvent::NoteDirectory(Some((
        LocationId(73),
        "Notes".into(),
    ))));
    h.see("Notes");
    h.see("history.changeSaveDirectory");
    h.click("history.exportRecording");
    assert!(h.effects().iter().any(|e|matches!(e,Effect::Save(openless_desktop_views::Export::NoteRecording{directory:Some(LocationId(73))},data) if data==&[9,1,4])));
    h.click("history.actionMenu");
    h.click("history.resetSaveDirectory");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e, Effect::SetNoteDirectory(None)))
    );
}

#[test]
fn corrections_remain_scoped_to_the_edited_record() {
    let mut h = Harness::open();
    h.click("nav.history");
    h.click("history.actionMenu");
    h.click("historyLearning.title");
    h.see("Ingress");
    assert!(!h.visible("Quartz"));
    h.edit("historyLearning.corrected", "fixed text");
    h.click("historyLearning.review");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::LearnEdit{record:RecordId(7),expected_revision:Revision(9),corrected}) if corrected=="fixed text"));
    h.click("common.close");
    h.click("记录二");
    h.click("history.actionMenu");
    h.click("historyLearning.title");
    h.see("Quartz");
    assert!(!h.visible("Ingress"));
    h.click("common.close");
    h.click("nav.vocab");
    assert!(!h.visible("Ingress"));
    h.route("nav.group.tools", "nav.corrections");
    assert!(!h.visible("Quartz"));
}

#[test]
fn historical_pipeline_describes_the_saved_model_and_style_even_after_channel_changes() {
    let mut h = Harness::open();
    h.click("nav.history");
    h.see("Saved style");
    h.see("asr-2025");
    h.see("common.durationMillis 318");
    h.event(EventPayload::Changed(Feature::Providers));
    h.see("Saved recognizer");
}

#[test]
fn failed_archive_warns_once_requires_explicit_copy_and_expires() {
    let mut h = Harness::open();
    let record = UnsavedDictation {
        session: SessionId(908),
        remaining: std::time::Duration::from_secs(3),
        reason: OperationError::History(HistoryError::Unavailable),
        has_original: true,
        can_copy: true,
    };
    h.core.unsaved.replace(vec![record.clone()]);
    h.event(EventPayload::Changed(Feature::History));
    h.event(EventPayload::Changed(Feature::History));
    assert!(!h.has(Surface::Capsule));
    assert!(!h.submitted(|c| matches!(c, Command::CopyUnsaved { .. })));
    h.click("desktop.notifications");
    h.see("desktop.archiveWarning");
    h.click("desktop.copyOutput");
    h.expect(|c| {
        matches!(
            c,
            Command::CopyUnsaved {
                session: SessionId(908),
                original: false
            }
        )
    });
    h.see("desktop.temporaryCopy");
    h.click("desktop.copyOriginal");
    h.expect(|c| {
        matches!(
            c,
            Command::CopyUnsaved {
                session: SessionId(908),
                original: true
            }
        )
    });
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(9999),
        uptime: MonotonicTick(4_000_000_000),
    });
    assert!(!h.visible("desktop.copyOriginal"));
    assert!(!h.visible("desktop.archiveWarning"));
    h.core.unsaved.replace(vec![UnsavedDictation {
        session: SessionId(909),
        can_copy: false,
        ..record
    }]);
    h.event(EventPayload::Changed(Feature::History));
    h.see("desktop.archiveWarning");
    assert!(!h.visible("desktop.copyOutput"));
    assert!(!h.visible("desktop.copyOriginal"));
    h.click("desktop.notificationsClearAll");
    h.event(EventPayload::Changed(Feature::History));
    assert!(!h.visible("desktop.archiveWarning"));
}

#[test]
fn history_material_actions_are_explicit_revision_bound_and_discard_late_images() {
    let mut h = Harness::open();
    h.core.materials.replace(vec![HistoryMaterial {
        sequence: 31,
        kind: MaterialKind::Image,
        available: true,
    }]);
    h.click("nav.history");
    h.see("history.copiedContent");
    assert!(
        !h.submitted(|c| matches!(c, Command::History(HistoryCommand::PreviewMaterial { .. })))
    );
    let delayed = h.defer();
    h.click("history.previewCopiedImage history.copiedImageLabel 1");
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::PreviewMaterial {
                record: RecordId(7),
                expected_revision: Revision(9),
                sequence: 31
            })
        )
    });
    h.host(openless_desktop_views::HostEvent::MainHidden);
    h.release(delayed);
    assert!(!h.visible("common.loading"));
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.click("history.deleteCopiedImage");
    assert!(!h.submitted(|c| matches!(c, Command::History(HistoryCommand::RemoveMaterial { .. }))));
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::RemoveMaterial {
                record: RecordId(7),
                expected_revision: Revision(9),
                sequence: 31
            })
        )
    });
    h.core.materials.replace(vec![HistoryMaterial {
        sequence: 31,
        kind: MaterialKind::Image,
        available: false,
    }]);
    h.event(EventPayload::Changed(Feature::History));
    assert!(!h.visible("history.deleteCopiedImage"));
}

#[test]
fn stale_history_clear_is_never_rebound_to_notes_or_to_its_record_menu() {
    let mut h = Harness::open();
    h.click("nav.history");
    let more = h.delayed_click("nav.more");
    h.click("nav.more");
    let clear = h.delayed_click("common.clear");
    let repeated_clear = h.delayed_click("common.clear");
    h.click("common.clear");
    h.see("history.confirmClearLocal");
    let confirm = h.delayed_click("common.confirmAction");
    h.click("common.cancel");
    h.route("nav.group.tools", "nav.quickNote");
    assert!(!h.visible("nav.more"));
    more(&mut h);
    clear(&mut h);
    confirm(&mut h);
    assert!(!h.visible("history.confirmClearLocal"));
    h.click("history.actionMenu");
    assert!(!h.visible("common.clear"));
    h.see("history.saveDirectory");
    repeated_clear(&mut h);
    assert!(!h.submitted(|c| matches!(
        c,
        Command::History(HistoryCommand::DeleteAll { .. } | HistoryCommand::DeleteBatch(_))
    )));
    h.input(Input::Key(Key::Escape));
    h.click("common.delete");
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::Delete {
                record: RecordId(12),
                expected_revision: Revision(9)
            })
        )
    });
}

#[test]
fn history_search_arrows_move_selection_enter_exits_search_and_space_plays_it() {
    let mut h = Harness::open();
    h.click("nav.history");
    h.input(Input::Key(Key::Search));
    assert!(h.focused("history.searchPlaceholder ⌘K"));
    h.input(Input::Key(Key::Down));
    assert!(h.focused("history.searchPlaceholder ⌘K"));
    assert!(h.revealed("记录二"));
    h.input(Input::Key(Key::Enter));
    h.input(Input::Key(Key::Space));
    h.expect(|c| matches!(c, Command::History(HistoryCommand::Play(RecordingId(18)))));
    h.click("history.rawLabel");
    h.click("history.copyOriginal");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::Copy(t) if t=="原始文本二"))
    );
}

#[test]
fn playback_arrows_seek_two_seconds_each_and_escape_cancels_the_active_clip() {
    let mut h = Harness::open();
    h.click("nav.history");
    h.click("history.playRecording");
    h.event(EventPayload::PlaybackProgress {
        operation: h.last_id(),
        recording: RecordingId(18),
        position_ms: 11_700,
    });
    h.input(Input::Key(Key::Right));
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::PlayFrom {
                recording: RecordingId(18),
                position_ms: 13_700
            })
        )
    });
    h.input(Input::Key(Key::Left));
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::PlayFrom {
                recording: RecordingId(18),
                position_ms: 11_700
            })
        )
    });
    let current = h.last_id();
    h.input(Input::Key(Key::Escape));
    h.expect(|c| matches!(c,Command::History(HistoryCommand::StopPlayback(id)) if *id==current));
}

#[test]
fn narrow_quick_note_search_and_modal_take_priority_over_playback_shortcuts() {
    let mut h = Harness::open();
    h.host(openless_desktop_views::HostEvent::Viewport {
        width: 820.,
        height: 640.,
    });
    h.route("nav.group.tools", "nav.quickNote");
    let search = "quickNote.searchPlaceholder ⌘K";
    h.input(Input::Key(Key::Search));
    h.edit(search, "项目 复盘");
    h.input(Input::Key(Key::Space));
    h.input(Input::Key(Key::Right));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::History(HistoryCommand::Play(_) | HistoryCommand::PlayFrom { .. })
    )));
    h.input(Input::Key(Key::Escape));
    assert_eq!(h.value(search).as_deref(), Some(""));
    h.click("Quick note");
    h.input(Input::Key(Key::Search));
    assert!(h.focused(search));
    h.input(Input::Key(Key::Enter));
    h.see("history.backToList");
    h.click("history.actionMenu");
    h.input(Input::Key(Key::Escape));
    h.see("history.backToList");
    h.input(Input::Key(Key::Escape));
    h.see(search);
}

#[test]
fn copy_completion_exits_only_its_unchanged_selection() {
    use openless_desktop_views::HostEvent;
    let mut h = Harness::open();
    h.click("nav.history");
    let select = |h: &mut Harness| {
        h.click("nav.more");
        h.click("history.selectOriginals");
        h.click("history.selectAllOriginals")
    };
    let copy = |h: &mut Harness| {
        h.click("history.copyOriginals");
        h.effects()
            .into_iter()
            .find_map(|e| {
                if let Effect::CopyOriginals { request, .. } = e {
                    Some(request)
                } else {
                    None
                }
            })
            .unwrap()
    };
    select(&mut h);
    let first = copy(&mut h);
    h.host(HostEvent::CopiedOriginals {
        request: first,
        success: false,
    });
    h.see("history.copyOriginals");
    let stale = copy(&mut h);
    h.click("common.cancel");
    select(&mut h);
    let current = copy(&mut h);
    h.host(HostEvent::CopyResult(true));
    h.host(HostEvent::CopiedOriginals {
        request: stale,
        success: true,
    });
    h.see("history.copyOriginals");
    h.host(HostEvent::CopiedOriginals {
        request: current,
        success: true,
    });
    assert!(!h.visible("history.copyOriginals"));
    h.see("nav.more");
}
