use super::*;

#[tokio::test]
async fn processing_details_survive_provider_changes_and_do_not_follow_mutable_configuration() {
    let lab = Lab::new();
    if let ChannelTarget::Cloud(c) = &mut lab.channels.lock().unwrap().channels[0].target {
        c.model = Some(ProviderModelId("archived-asr".into()));
    }
    let app = lab.client().await;
    let id = app.start().await;
    lab.paused.store(true, SeqCst);
    lab.capture.send(Ok(frame(0))).await;
    let stop = app
        .accept(Dictation(DictationCommand::Stop(id)))
        .await
        .unwrap();
    settle(|| lab.blocked.active()).await;
    lab.time.send_modify(|n| *n += 75_000_000);
    lab.paused.store(false, SeqCst);
    lab.blocked
        .send(Ok(ProviderEvent::Text(TextUpdate {
            segment: 0,
            status: TextStatus::Final,
            text: "original".into(),
        })))
        .await;
    lab.blocked.close();
    stop.result.await.unwrap();
    let mut cfg = lab.channels.lock().unwrap().clone();
    if let ChannelTarget::Cloud(c) = &mut cfg.channels[0].target {
        c.model = Some(ProviderModelId("changed".into()));
    }
    app.done(Providers(ProviderCommand::SaveConfiguration(cfg)))
        .await;
    app.done(History(HistoryCommand::ClearUsage)).await;
    let Projection::Records(rows) = app
        .view(SnapshotRequest::Records(HistoryQuery {
            source: None,
            time: None,
            channel: None,
            text: None,
            page: page(),
        }))
        .await
    else {
        panic!()
    };
    let pipeline = &rows.items[0].pipeline;
    assert_eq!(pipeline.mode.as_deref(), Some("traditional"));
    assert_eq!(pipeline.recognition.model.as_deref(), Some("archived-asr"));
    assert_eq!(pipeline.recognition.latency_ms, Some(75));
    assert_eq!(pipeline.recognition.service.as_deref(), Some("openai"));
    assert_eq!(pipeline.polish.provider.as_deref(), Some("Cloud 2"));
    assert_eq!(pipeline.style_name.as_deref(), Some("formally"));
}

#[tokio::test]
async fn imported_pack_retains_editable_fields_on_export_and_reimport() {
    let lab = Lab::new();
    let app = lab.client().await;
    let mut pack = lab.knowledge.lock().unwrap().styles[0].clone();
    pack.metadata.author = Some("Ada".into());
    pack.metadata.version = Some("2.1".into());
    pack.metadata.voice_edit_prompt = Some("Refine only named phrases".into());
    pack.metadata.base_mode = Some(StyleMode::Formal);
    pack.metadata.tags = vec!["Reports".into(), "Operations".into()];
    pack.document.examples = vec![StyleExample {
        input: "ship".into(),
        output: "Ship.".into(),
    }];
    pack.metadata.example_titles = vec![Some("Dispatch".into())];
    app.done(Knowledge(KnowledgeCommand::Update(KnowledgeCommit {
        expected_revision: Revision(2),
        changes: vec![KnowledgeChange::SaveStyle(pack.clone())],
    })))
    .await;
    let OperationOutput::ExportedStyle(bytes) = app
        .run(Knowledge(KnowledgeCommand::ExportStyle(pack.id)))
        .await
        .unwrap()
    else {
        panic!()
    };
    app.done(Knowledge(KnowledgeCommand::ImportArchive {
        expected_revision: Revision(3),
        bytes,
    }))
    .await;
    let Projection::Knowledge(library) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    let copy = library.styles.iter().find(|s| s.id == StyleId(3)).unwrap();
    assert_eq!(copy.metadata.author.as_deref(), Some("Ada"));
    assert_eq!(copy.metadata.tags, ["Reports", "Operations"]);
    assert_eq!(copy.metadata.version.as_deref(), Some("2.1"));
    assert_eq!(
        copy.metadata.voice_edit_prompt,
        pack.metadata.voice_edit_prompt
    );
    assert_eq!(copy.metadata.example_titles, pack.metadata.example_titles);
    assert_eq!(copy.metadata.base_mode, Some(StyleMode::Formal));
}

#[tokio::test]
async fn usage_groups_actual_roles_and_only_selected_purposes_in_the_requested_interval() {
    let lab = Lab::new();
    lab.channels
        .lock()
        .unwrap()
        .channels
        .push(cloud(5, ProviderRole::Tts));
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    app.done(Providers(ProviderCommand::Speak {
        text: "你好ok".into(),
        voice: None,
        language: None,
    }))
    .await;
    let report = |purpose| SnapshotRequest::UsageReport {
        time: TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(6000),
        },
        purpose,
    };
    let Projection::Report(full) = app.view(report(None)).await else {
        panic!()
    };
    assert_eq!(full.by_role[&UsageRole::Tts].speech_chars, Some(4));
    assert_eq!(full.by_purpose[&UsagePurpose::Speech].requests, 1);
    assert_eq!(full.service_roles["openai"][&UsageRole::Asr].requests, 1);
    assert_eq!(
        full.service_roles["openai"][&UsageRole::LanguageModel].requests,
        1
    );
    assert_eq!(full.providers["openai"].input_tokens, 24);
    let Projection::Report(part) = app.view(report(Some(UsagePurpose::Polish))).await else {
        panic!()
    };
    assert_eq!(part.providers.len(), 1);
    assert_eq!(part.providers["openai"].input_tokens, 12);
    assert_eq!(part.by_role.len(), 1);
    assert_eq!(part.by_role[&UsageRole::LanguageModel].requests, 1);
    assert_eq!(part.activity, full.activity);
}

#[tokio::test]
async fn distinct_selection_and_voice_prompts_are_effective() {
    let lab = Lab::new();
    {
        let mut library = lab.knowledge.lock().unwrap();
        library.selection_style = Some(StyleId(1));
        library.styles[0].metadata.voice_edit_prompt = Some("Obey the spoken correction".into());
        library.styles[0].document.selection_prompt = Some("Formal selection".into());
    }
    let app = lab.client().await;
    app.done(Assist(AssistCommand::Preview(SelectionTask::Polish)))
        .await;
    app.done(Assist(AssistCommand::Preview(SelectionTask::Rewrite(
        Prompt::Text("shorten".into()),
    ))))
    .await;
    let calls = lab.requests.lock().unwrap();
    assert!(calls[0].1.join(" ").contains("Formal selection"));
    assert!(calls[1].1.join(" ").contains("Obey the spoken correction"));
    assert!(!calls[1].1.join(" ").contains("Formal selection"));
}

#[tokio::test]
async fn usage_cache_panel_and_model_rows_do_not_relabel_previous_calls() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let query = || SnapshotRequest::UsageReport {
        time: TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(6_000),
        },
        purpose: None,
    };
    let Projection::Report(initial) = app.view(query()).await else {
        panic!()
    };
    let cache = initial.cache_total();
    assert_eq!(
        (cache.cache_eligible_calls, cache.cache_sample_calls),
        (1, 1)
    );
    assert_eq!(cache.cache_hit_percent(), Some(25.0));
    assert_eq!(cache.cache_status(), [CacheStatus::WithWrites]);
    let mut extra = lab
        .usage
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.role == Some(UsageRole::LanguageModel))
        .unwrap()
        .clone();
    let model = extra.model.clone().unwrap();
    extra.service = "different".into();
    extra.provenance.channel = Some("other".into());
    extra.cached_input_tokens = None;
    lab.usage.lock().unwrap().push(extra);
    lab.channels.lock().unwrap().channels[1].name = "renamed".into();
    let Projection::Report(updated) = app.view(query()).await else {
        panic!()
    };
    assert_eq!(updated.by_model.len(), 3);
    assert!(
        updated
            .by_model
            .keys()
            .any(|name| name.contains(&model) && name.starts_with("different"))
    );
    assert!(
        updated
            .by_model
            .keys()
            .all(|name| !name.contains("renamed"))
    );
    assert_eq!(
        updated.cache_total().cache_status(),
        [CacheStatus::WithWrites, CacheStatus::Partial]
    );
    assert_eq!(updated.cache_total().cache_hit_percent(), Some(25.0));
}

#[tokio::test]
async fn confirmed_polish_without_provider_usage_counts_once_without_fabricating_tokens() {
    let lab = Lab::new();
    lab.block_after.store(1, SeqCst);
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    let mut operation = Some(
        app.accept(Dictation(DictationCommand::Stop(id)))
            .await
            .unwrap(),
    );
    for expected in 1..=2 {
        let call = operation.take().unwrap();
        settle(|| lab.blocked.active()).await;
        lab.blocked
            .send(Ok(ProviderEvent::Text(TextUpdate {
                segment: 0,
                status: TextStatus::Final,
                text: "Polished".into(),
            })))
            .await;
        lab.blocked.close();
        call.result.await.unwrap();
        let Projection::Report(report) = app
            .view(SnapshotRequest::UsageReport {
                time: TimeRange {
                    start_inclusive: WallTimestamp(0),
                    end_exclusive: WallTimestamp(6000),
                },
                purpose: Some(UsagePurpose::Polish),
            })
            .await
        else {
            panic!()
        };
        let total = report.cache_total();
        assert_eq!(total.requests, expected);
        assert_eq!(total.cache_eligible_calls, expected);
        assert_eq!(total.cache_status(), [CacheStatus::Unreported]);
        assert_eq!(
            (total.input_reported_calls, total.output_reported_calls),
            (0, 0)
        );
        assert_eq!(total.cache_hit_percent(), None);
        assert_eq!(
            (total.cached_input_tokens, total.cache_write_tokens),
            (None, None)
        );
        let row = lab.records.lock().unwrap()[0].clone();
        operation = Some(
            app.accept(History(HistoryCommand::Preview {
                record: row.id,
                expected_revision: row.revision,
                style: None,
                mode: ReprocessMode::Repolish {
                    channel: ChannelId(2),
                },
            }))
            .await
            .unwrap(),
        );
    }
    let cancelled = operation.unwrap();
    settle(|| lab.blocked.active()).await;
    app.done(Cancel(cancelled.id)).await;
    assert!(matches!(
        cancelled.result.await,
        Err(OperationError::Cancelled)
    ));
    assert_eq!(
        lab.usage
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.purpose == UsagePurpose::Polish)
            .count(),
        2
    );
}
