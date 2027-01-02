use super::*;

#[tokio::test]
async fn permission_gate_failover_route_learning_history_and_reprocessing() {
    let lab = Lab::new();
    lab.granted.store(false, SeqCst);
    let app = lab.client().await;
    assert!(
        matches!(app.view(SnapshotRequest::Lifecycle).await,Projection::Lifecycle(LifecycleState::AwaitingPermissions(missing)) if missing.contains(&Permission::Microphone))
    );
    app.done(Lifecycle(LifecycleCommand::DismissGuide)).await;
    assert!(matches!(
        app.view(SnapshotRequest::Guide).await,
        Projection::Guide(GuideState {
            step: None,
            dismissed: true,
            ..
        })
    ));
    assert!(matches!(
        app.accept(start()).await,
        Err(CommandError::PermissionDenied)
    ));
    app.done(Lifecycle(LifecycleCommand::RequestPermission(
        Permission::Microphone,
    )))
    .await;
    let Projection::Permissions(access) = app.view(SnapshotRequest::Permissions).await else {
        panic!()
    };
    assert!(access.contains(&(Permission::Microphone, PermissionStatus::Granted)));
    let cursor = app.cursor().await;
    lab.answers
        .lock()
        .unwrap()
        .extend([Err(ProviderError::Offline), Ok("Ferris arrived".into())]);
    let session = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Ferris arrived"]);
    assert_eq!(&*lab.local_terms.lock().unwrap(), &["Ferris"]);
    assert!(
        lab.requests
            .lock()
            .unwrap()
            .iter()
            .any(|(role, p)| *role == ProviderRole::LanguageModel
                && p.join(" ").contains("Write formally"))
    );
    let mut replay = app.0.subscribe(cursor).await.unwrap();
    let mut level = false;
    loop {
        let event = next(&mut replay).await.unwrap().unwrap();
        match event.payload {
            EventPayload::AudioLevel {
                session: id,
                per_mille,
            } if id == session => level |= per_mille > 0,
            EventPayload::Transcript(t) if t.is_final && t.text == "Ferris arrived" => break,
            _ => {}
        }
    }
    assert!(level);
    lab.edits
        .send(Ok(EditObservation {
            edit: EditReceipt(15),
            current_text: "Felix arrived".into(),
            observed_at: MonotonicTick(120),
        }))
        .await;
    settle(|| !lab.knowledge.lock().unwrap().suggestions.is_empty()).await;
    let Projection::Knowledge(k) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    let mut revision = k.revision;
    assert!(k.suggestions.iter().any(|item|matches!(&item.change,SuggestedChange::Correction{original,replacement,..} if original=="Ferris"&&replacement=="Felix")));
    for item in k.suggestions {
        app.done(Knowledge(KnowledgeCommand::ReviewSuggestion {
            expected_revision: revision,
            suggestion: item.id,
            accept: true,
        }))
        .await;
        revision = lab.knowledge.lock().unwrap().revision;
    }
    assert!(lab.knowledge.lock().unwrap().suggestions.is_empty());
    assert!(
        lab.knowledge
            .lock()
            .unwrap()
            .corrections
            .iter()
            .any(|c| c.learned && c.replacement == "Felix")
    );
    let Projection::Records(rows) = app
        .view(SnapshotRequest::Records(HistoryQuery {
            source: None,
            text: Some("Ferris".into()),
            time: None,
            channel: None,
            page: page(),
        }))
        .await
    else {
        panic!()
    };
    let r = &rows.items[0];
    assert_eq!(r.application.as_deref(), Some("editor"));
    assert_eq!(r.style, Some(StyleId(2)));
    assert_eq!(r.recognition_channel, Some(ChannelId(3)));
    assert_eq!(r.pipeline.recognition.provider.as_deref(), Some("Backup"));
    assert_eq!(r.pipeline.recognition.model.as_deref(), Some("backup"));
    assert_eq!(r.pipeline.recognition.service.as_deref(), Some("local"));
    assert_eq!(r.polish_channel, Some(ChannelId(2)));
    assert!(matches!(
        app.view(SnapshotRequest::Overview).await,
        Projection::Overview {
            total: 1,
            recognition_ready: true,
            polish_ready: true
        }
    ));
    let Projection::Activity(buckets) = app
        .view(SnapshotRequest::Activity(vec![TimeRange {
            start_inclusive: WallTimestamp(0),
            end_exclusive: WallTimestamp(6000),
        }]))
        .await
    else {
        panic!()
    };
    assert_eq!(
        (
            buckets[0].dictation_count,
            buckets[0].word_count,
            buckets[0].duration
        ),
        (1, 2, Duration::from_millis(100))
    );
    let Projection::Usage(ledger) = app
        .view(SnapshotRequest::Usage(UsageQuery {
            time: None,
            channel: Some(ChannelId(2)),
            page: page(),
        }))
        .await
    else {
        panic!()
    };
    assert_eq!(
        (ledger.items[0].record, ledger.items[0].output_tokens),
        (Some(r.id), Some(2))
    );
    app.done(History(HistoryCommand::Play(r.recording.unwrap())))
        .await;
    assert_eq!(lab.played.lock().unwrap()[0].0.len(), 1600);
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("New transcript".into()));
    let usage_before = lab.usage.lock().unwrap().len();
    let proposal = app
        .accept(History(HistoryCommand::Reprocess {
            record: r.id,
            expected_revision: r.revision,
            mode: ReprocessMode::Retranscribe {
                channel: ChannelId(1),
            },
        }))
        .await
        .unwrap();
    assert!(matches!(
        proposal.result.await,
        Ok(OperationOutput::Reprocessed(_))
    ));
    let fresh = lab.records.lock().unwrap()[0].clone();
    assert_eq!(fresh.revision, Revision(r.revision.0 + 1));
    assert_eq!(lab.usage.lock().unwrap().len(), usage_before + 1);
    assert!(
        lab.requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .iter()
            .any(|term| term == "Ferris")
    );
    assert!(matches!(
        app.run(History(HistoryCommand::ApplyPreview(proposal.id)))
            .await,
        Err(OperationError::InvalidInput)
    ));
    assert_eq!(fresh.original_text, "New transcript");
    assert_eq!(
        fresh.pipeline.recognition.provider.as_deref(),
        Some("Cloud 1")
    );
    assert_eq!(fresh.pipeline.polish, PipelineStage::default());
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("Fresh polish".into()));
    let proposal = app
        .accept(History(HistoryCommand::Reprocess {
            record: r.id,
            expected_revision: fresh.revision,
            mode: ReprocessMode::Repolish {
                channel: ChannelId(2),
            },
        }))
        .await
        .unwrap();
    assert!(matches!(
        proposal.result.await,
        Ok(OperationOutput::Reprocessed(_))
    ));
    let polished = lab.records.lock().unwrap()[0].clone();
    assert_eq!(polished.revision, Revision(fresh.revision.0 + 1));
    assert_eq!(polished.final_text, "Fresh polish");
    assert_eq!(polished.style, Some(StyleId(1)));
    assert_eq!(lab.usage.lock().unwrap().len(), usage_before + 2);
    app.done(History(HistoryCommand::SetRetention {
        expected_revision: Revision(1),
        retention: RecordingRetention::Disabled,
    }))
    .await;
    assert!(lab.audio.lock().unwrap().is_empty());
    let latest = lab.records.lock().unwrap()[0].revision;
    app.done(History(HistoryCommand::Delete {
        record: r.id,
        expected_revision: latest,
    }))
    .await;
    assert!(lab.records.lock().unwrap().is_empty());
}

#[tokio::test]
async fn fallback_requires_certain_non_delivery_and_never_retries_a_write() {
    let lab = Lab::new();
    let app = lab.client().await;
    for outcome in [
        DeliveryOutcome::DefinitelyUnapplied,
        DeliveryOutcome::TargetChanged,
        DeliveryOutcome::OutcomeUnknown,
    ] {
        *lab.outcome.lock().unwrap() = outcome;
        let id = app.start().await;
        lab.capture.send(Ok(frame(0))).await;
        let outcome_result = app.run(Dictation(DictationCommand::Stop(id))).await;
        if outcome == DeliveryOutcome::OutcomeUnknown {
            assert!(matches!(
                outcome_result,
                Err(OperationError::DeliveryUnknown)
            ))
        } else {
            outcome_result.unwrap();
        }
        let state = app.view(SnapshotRequest::Dictation).await;
        if outcome == DeliveryOutcome::OutcomeUnknown {
            assert!(matches!(
                state,
                Projection::Dictation(DictationState::DeliveryFinished {
                    result: DeliveryOutcome::OutcomeUnknown,
                    ..
                })
            ));
        } else {
            assert!(
                matches!(state,Projection::Dictation(DictationState::CopiedToClipboard(s)) if s==id)
            );
        }
    }
    assert_eq!(lab.delivered.lock().unwrap().len(), 3);
    assert_eq!(
        &*lab.clipboard.lock().unwrap(),
        &["Ferris arrived", "Ferris arrived"]
    );
    assert_eq!(
        lab.notices
            .lock()
            .unwrap()
            .iter()
            .filter(|n| **n == Notification::CopiedToClipboard)
            .count(),
        2
    );
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    lab.target.store(100, SeqCst);
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert_eq!(lab.delivered.lock().unwrap().len(), 3);
    assert_eq!(lab.clipboard.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn pending_inference_can_be_cancelled_and_a_stale_provider_failure_cannot_retry() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.paused.store(true, SeqCst);
    let session = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    let stop = app
        .accept(Dictation(DictationCommand::Stop(session)))
        .await
        .unwrap();
    lab.blocked
        .send(Ok(ProviderEvent::Text(TextUpdate {
            segment: 0,
            status: TextStatus::Provisional,
            text: "Unfinished".into(),
        })))
        .await;
    app.done(Cancel(stop.id)).await;
    assert!(matches!(stop.result.await, Err(OperationError::Cancelled)));
    assert!(matches!(
        app.view(SnapshotRequest::Dictation).await,
        Projection::Dictation(DictationState::Idle)
    ));
    let fresh = app.start().await;
    assert_ne!(session, fresh);
    assert!(matches!(
        app.run(Dictation(DictationCommand::Stop(session))).await,
        Err(OperationError::InvalidInput)
    ));
    lab.capture.send(Ok(frame(0))).await;
    let pending = app
        .accept(Dictation(DictationCommand::Stop(fresh)))
        .await
        .unwrap();
    settle(|| lab.requests.lock().unwrap().len() == 2).await;
    let next = lab.channels.lock().unwrap().clone();
    app.done(Providers(ProviderCommand::SaveConfiguration(next)))
        .await;
    lab.blocked.send(Err(ProviderError::Timeout)).await;
    assert!(matches!(
        pending.result.await,
        Err(OperationError::Provider(ProviderError::Timeout))
    ));
    assert!(lab.delivered.lock().unwrap().is_empty());
    assert!(lab.local_terms.lock().unwrap().is_empty());
    assert!(lab.audio.lock().unwrap().is_empty());
}

#[tokio::test]
async fn auto_activation_and_retargeted_translation_use_the_selected_pipeline_without_leaking_audio()
 {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.capture.silence_ms = Some(100);
    lab.retention.lock().unwrap().retention = RecordingRetention::Disabled;
    let app = lab.client().await;
    for (pipeline, role) in [
        (Pipeline::Multimodal, ProviderRole::Omni),
        (Pipeline::DeepSeekUnified, ProviderRole::DeepSeekUnified),
    ] {
        let mut cfg = lab.channels.lock().unwrap().clone();
        cfg.pipeline = pipeline;
        cfg.channels = vec![cloud(if role == ProviderRole::Omni { 9 } else { 10 }, role)];
        app.done(Providers(ProviderCommand::SaveConfiguration(cfg)))
            .await;
        lab.requests.lock().unwrap().clear();
        let omni = pipeline == Pipeline::Multimodal;
        {
            let mut answers = lab.answers.lock().unwrap();
            if !omni {
                answers.push_back(Ok("hello".into()));
            }
            answers.push_back(Ok("bonjour".into()));
        }
        app.done(Dictation(DictationCommand::SetVoiceActivation(true)))
            .await;
        lab.wake_answers
            .lock()
            .unwrap()
            .push_back(Ok(Some("开始语音录入".into())));
        lab.capture.send(Ok(frame(0))).await;
        settle(|| lab.key_capture.load(SeqCst)).await;
        lab.capture.send(Ok(frame(0))).await;
        let Projection::Dictation(DictationState::Listening { session, .. }) =
            app.view(SnapshotRequest::Dictation).await
        else {
            panic!()
        };
        app.done(Dictation(DictationCommand::Retarget {
            session,
            target: DictationTarget {
                style: StyleTarget::SkipAutomatic,
                translate_to: Some(LanguageTag("fr".into())),
            },
        }))
        .await;
        let mut silence = frame(1);
        silence.samples.fill(0.);
        let count = lab.delivered.lock().unwrap().len();
        lab.capture.send(Ok(silence)).await;
        settle(|| lab.delivered.lock().unwrap().len() > count).await;
        app.done(Dictation(DictationCommand::SetVoiceActivation(false)))
            .await;
        assert_eq!(lab.delivered.lock().unwrap().last().unwrap(), "bonjour");
        let requests = lab.requests.lock().unwrap();
        assert_eq!(requests.len(), if omni { 1 } else { 2 });
        assert!(requests.iter().all(|(r, _)| *r == role));
        let prompt = requests.last().unwrap().1.join(" ");
        assert!(prompt.contains("Write casually") && prompt.contains("Translate into fr"));
    }
    assert!(lab.audio.lock().unwrap().is_empty());
}

#[tokio::test]
async fn local_asr_usage_and_failed_polishing_are_reflected_in_history() {
    let lab = Lab::new();
    lab.answers.lock().unwrap().extend([
        Err(ProviderError::Offline),
        Err(ProviderError::QuotaExceeded),
    ]);
    let app = lab.client().await;
    let id = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Ferris arrived"]);
    let row = lab.records.lock().unwrap()[0].clone();
    assert_eq!(row.original_text, "ferris arrived");
    assert_eq!(row.polish_channel, None);
    assert_eq!(row.pipeline.error_code.as_deref(), Some("polishFailed"));
    let Projection::Usage(ledger) = app
        .view(SnapshotRequest::Usage(UsageQuery {
            time: None,
            channel: Some(ChannelId(3)),
            page: page(),
        }))
        .await
    else {
        panic!()
    };
    assert_eq!(ledger.items.len(), 1);
    assert_eq!(ledger.items[0].record, Some(row.id));
    assert_eq!(
        ledger.items[0].input_audio,
        Some(Duration::from_millis(100))
    );
    assert_eq!(ledger.items[0].model.as_deref(), Some("backup"));
}

#[tokio::test]
async fn streaming_requires_attestation_and_never_copies_an_already_inserted_prefix() {
    for (attestation, streaming, expected, clipboard) in [
        (Some(true), true, vec!["First", " Second"], vec![]),
        (Some(false), true, vec!["First"], vec![" Second"]),
        (Some(true), false, vec!["First Second"], vec![]),
        (None, true, vec!["First Second"], vec![]),
    ] {
        let lab = Lab::new();
        *lab.attest.lock().unwrap() = attestation;
        {
            let mut s = lab.settings.lock().unwrap();
            s.settings.capture.segment_seconds = Some(1);
            s.settings.capture.streaming_insert = streaming;
            s.settings.capture.vocabulary_learning = false;
            s.settings.capture.expression_learning_enabled = false;
            s.settings.desktop.show_capsule = false;
        }
        lab.answers.lock().unwrap().extend([
            Ok("one".into()),
            Ok("First".into()),
            Ok("two".into()),
            Ok("Second".into()),
        ]);
        let app = lab.client().await;
        let id = app.start().await;
        let mut audio = frame(0);
        audio.samples = audio.samples.repeat(12);
        lab.capture.send(Ok(audio)).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
        assert_eq!(&*lab.delivered.lock().unwrap(), &expected);
        assert_eq!(&*lab.clipboard.lock().unwrap(), &clipboard);
        assert_eq!(lab.observations.load(SeqCst), 0);
        assert!(
            lab.windows
                .lock()
                .unwrap()
                .iter()
                .all(|(_, a)| *a == openless_lifecycle_contract::WindowAction::Hide)
        );
        app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::ShowMain)))
            .await;
        assert!(lab.windows.lock().unwrap().contains(&(
            openless_lifecycle_contract::Window::Main,
            openless_lifecycle_contract::WindowAction::Focus
        )));
    }
}

#[tokio::test]
async fn capture_loss_releases_the_input_until_an_explicit_retry_even_with_voice_activation() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.voice_activation = true;
    lab.wake_answers
        .lock()
        .unwrap()
        .push_back(Ok(Some("开始语音录入".into())));
    let app = lab.client().await;
    lab.capture.send(Ok(frame(0))).await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    let mut events = app.0.subscribe(app.cursor().await).await.unwrap();
    lab.capture.send(Err(AudioError::DeviceLost)).await;
    loop {
        if matches!(
            next(&mut events).await.unwrap().unwrap().payload,
            EventPayload::OperationFailed {
                error: OperationError::Audio(AudioError::DeviceLost),
                ..
            }
        ) {
            break;
        }
    }
    assert!(!lab.capture.active());
    assert!(!lab.key_capture.load(SeqCst));
    let id = app.start().await;
    assert!(lab.capture.active());
    app.done(Dictation(DictationCommand::Cancel(id))).await;
    assert!(lab.delivered.lock().unwrap().is_empty());
}
#[tokio::test]
async fn disabling_learning_stops_an_existing_post_edit_observer() {
    let lab = Lab::new();
    let app = lab.client().await;
    let session = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert!(lab.edits.active());
    let mut saved = lab.settings.lock().unwrap().clone();
    saved.settings.capture.vocabulary_learning = false;
    let proposal = app
        .accept(Lifecycle(LifecycleCommand::ProposeSettings {
            settings: saved.settings,
            expected_revision: saved.revision,
        }))
        .await
        .unwrap();
    proposal.result.await.unwrap();
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(proposal.id)))
        .await;
    tokio::task::yield_now().await;
    assert!(!lab.edits.active());
}
