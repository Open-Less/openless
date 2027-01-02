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
