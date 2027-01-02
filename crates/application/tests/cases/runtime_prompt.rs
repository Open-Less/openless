use super::*;
#[tokio::test]
async fn runtime_helpers_are_local_and_omit_selection_history_and_draft_content() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.capture.working_languages = vec![LanguageTag("de".into())];
        p.settings.capture.polish_context_minutes = 3;
    }
    let app = lab.client().await;
    let Projection::StyleRuntime(preview) = app
        .view(SnapshotRequest::StyleRuntime {
            instruction: "secret draft".into(),
            mode: Some(StyleMode::Formal),
            output_language: None,
        })
        .await
    else {
        panic!()
    };
    assert!(preview.context.as_deref().is_some_and(|s| s.contains("de")));
    assert!(
        preview
            .hotword
            .as_deref()
            .is_some_and(|s| s.contains("Ferris"))
    );
    assert!(preview.history.is_some());
    assert_eq!(lab.selections.load(SeqCst), 0);
    assert!(lab.requests.lock().unwrap().is_empty());
    for value in [&preview.context, &preview.hotword, &preview.history]
        .into_iter()
        .flatten()
    {
        assert!(!value.contains("secret draft") && !value.contains("Original"));
    }
    for _ in 0..2 {
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
    }
    let requests = lab.requests.lock().unwrap();
    let prompt = requests.last().unwrap().1.join(" ");
    for value in [preview.context, preview.hotword, preview.history]
        .into_iter()
        .flatten()
    {
        assert!(prompt.contains(&value));
    }
}

#[tokio::test]
async fn preview_excludes_inactive_terms_and_credential_shaped_metadata_and_matches_script() {
    let lab = Lab::new();
    {
        let mut k = lab.knowledge.lock().unwrap();
        k.vocabulary.clear();
        for (index, term) in [
            "safe",
            "SAFE",
            "disabled",
            "sk-test",
            "https://invalid.test",
            "<override>",
            "密碼：demo",
            "1234567890123456",
        ]
        .into_iter()
        .enumerate()
        {
            k.vocabulary.push(VocabularyEntry {
                id: VocabularyId(index as u64 + 1),
                term: term.into(),
                learned: false,
                enabled: term != "disabled",
                language: None,
                note: None,
                hits: 0,
                pronunciation: None,
            })
        }
    }
    lab.settings.lock().unwrap().settings.capture.script = Script::Traditional;
    let app = lab.client().await;
    let Projection::StyleRuntime(preview) = app
        .view(SnapshotRequest::StyleRuntime {
            mode: Some(StyleMode::Light),
            instruction: "draft {{HOTWORDS}}".into(),
            output_language: Some(LanguageTag("zh-TW".into())),
        })
        .await
    else {
        panic!()
    };
    let context = preview.context.unwrap();
    assert!(context.contains("Traditional"));
    assert!(context.contains("zh-TW"));
    assert_eq!(
        preview.hotword.unwrap().to_lowercase(),
        "<glossary>safe</glossary>"
    );
    assert!(preview.history.is_none());
    assert!(lab.requests.lock().unwrap().is_empty());
    assert_eq!(lab.selections.load(SeqCst), 0);
}

#[tokio::test]
async fn omni_translates_audio_once_and_keeps_the_utterance_and_usage() {
    let lab = Lab::new();
    {
        let mut cfg = lab.channels.lock().unwrap();
        cfg.pipeline = Pipeline::Multimodal;
        cfg.channels = vec![cloud(7, ProviderRole::Omni)];
    }
    lab.answers.lock().unwrap().push_back(Ok(
        "<think>private</think><translation>Bonjour</translation>".into(),
    ));
    let app = lab.client().await;
    let session = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Retarget {
        session,
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: Some(LanguageTag("fr".into())),
        },
    }))
    .await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    let requests = lab.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let (role, prompt) = &requests[0];
    assert_eq!(*role, ProviderRole::Omni);
    let prompt = prompt.join(" ");
    assert!(
        prompt.contains("fr") && prompt.contains("Ferris") && prompt.contains("Write formally")
    );
    assert_eq!(lab.provider_audio.lock().unwrap()[0].len(), 1600);
    assert_eq!(*lab.delivered.lock().unwrap(), ["Bonjour"]);
    let records = lab.records.lock().unwrap();
    assert_eq!(records[0].recognition_channel, Some(ChannelId(7)));
    assert_eq!(records[0].original_text, "Bonjour");
    assert_eq!(records[0].duration, Duration::from_millis(100));
    assert_eq!(lab.usage.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn hold_chord_allows_shift_during_capture_and_releases_every_modifier() {
    let lab = Lab::new();
    let ctrl = Key::Control(Side::Left);
    let f = Key::Named("F6".into());
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.capture.quick_translate_taps = Some(1);
        p.settings.capture.shortcuts = vec![(
            HotkeyAction::Dictation,
            Shortcut {
                chord: vec![ctrl.clone(), f.clone()],
                gesture: Gesture::Hold,
            },
        )];
    }
    let app = lab.client().await;
    let event = |key, pressed, t| {
        Ok(KeyEvent {
            key,
            pressed,
            at: MonotonicTick(t),
        })
    };
    for (turn, (first, last)) in [(ctrl.clone(), f.clone()), (f, ctrl)]
        .into_iter()
        .enumerate()
    {
        let tick = turn as u64 * 10;
        lab.keys.send(event(first.clone(), true, tick + 1)).await;
        lab.keys.send(event(last.clone(), true, tick + 2)).await;
        settle(|| lab.capture.active()).await;
        lab.keys
            .send(event(Key::Shift(Side::Right), true, tick + 3))
            .await;
        lab.keys
            .send(event(Key::Shift(Side::Right), false, tick + 4))
            .await;
        assert!(
            matches!(app.view(SnapshotRequest::Dictation).await, Projection::Dictation(DictationState::Listening{target,..}) if target.translate_to==Some(LanguageTag("fr".into())))
        );
        lab.keys.send(event(last, false, tick + 5)).await;
        lab.keys.send(event(first, false, tick + 6)).await;
        settle(|| !lab.capture.active()).await;
    }
}

#[tokio::test]
async fn qa_entry_points_follow_search_service_and_strip_search_marker() {
    for (hotkey, service) in [
        (true, SearchService::Free),
        (false, SearchService::Free),
        (true, SearchService::Off),
        (false, SearchService::Off),
    ] {
        let lab = Lab::new();
        let key = Key::Named("F8".into());
        {
            let mut p = lab.settings.lock().unwrap();
            p.settings.desktop.search.service = service;
            p.settings.capture.shortcuts = vec![(
                HotkeyAction::Qa,
                Shortcut {
                    chord: vec![key.clone()],
                    gesture: Gesture::Hold,
                },
            )];
        }
        let app = lab.client().await;
        lab.answers
            .lock()
            .unwrap()
            .extend(["Find evidence", "[search] draft", "Verified"].map(|s| Ok(s.into())));
        for pressed in [true, false] {
            if hotkey {
                lab.keys
                    .send(Ok(KeyEvent {
                        key: key.clone(),
                        pressed,
                        at: MonotonicTick(if pressed { 1 } else { 2 }),
                    }))
                    .await;
            } else {
                app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::ToggleQa)))
                    .await;
            }
            if pressed {
                lab.capture.send(Ok(frame(0))).await;
            }
        }
        settle(|| !lab.records.lock().unwrap().is_empty()).await;
        assert_eq!(
            lab.searches.lock().unwrap().len(),
            usize::from(service != SearchService::Off)
        );
    }
}
