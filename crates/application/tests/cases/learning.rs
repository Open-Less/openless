use super::*;
use openless_knowledge_contract::ExpressionSample;
async fn say(lab: &Lab, app: &App) {
    let session = app.start().await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
}
async fn edit(lab: &Lab, text: &str) {
    lab.edits
        .send(Ok(EditObservation {
            edit: EditReceipt(15),
            current_text: text.to_owned(),
            observed_at: MonotonicTick(*lab.time.borrow() + 1),
        }))
        .await;
}
async fn directions(app: &App) -> Vec<ExpressionDirection> {
    let Projection::Expression(rows) = app.view(SnapshotRequest::Expression).await else {
        panic!()
    };
    rows
}
#[tokio::test]
async fn stable_expression_is_local_independent_and_clear_retires_pending_observation() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .vocabulary_learning = false;
    lab.expression.lock().unwrap().samples = (0..9)
        .map(|i| ExpressionSample {
            record: RecordId(500 + i),
            day: 719159 + i as i32 / 3,
            signals: [0, 1, 1, 0, 0, 0],
        })
        .collect();
    let app = lab.client().await;
    assert!(directions(&app).await.is_empty());
    say(&lab, &app).await;
    edit(&lab, "Ferris arrived!").await;
    settle(|| lab.expression.lock().unwrap().samples.len() == 10).await;
    let rows = directions(&app).await;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|d| d.feature == ExpressionFeature::Exclamations && d.more)
    );
    assert!(lab.knowledge.lock().unwrap().suggestions.is_empty());
    say(&lab, &app).await;
    assert!(
        lab.requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .join(" ")
            .contains("感叹号")
    );
    app.done(Knowledge(KnowledgeCommand::ClearExpression)).await;
    settle(|| !lab.edits.active()).await;
    assert!(directions(&app).await.is_empty());
    drop(app);
    let app = lab.client().await;
    say(&lab, &app).await;
    assert!(
        !lab.requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .join(" ")
            .contains("感叹号")
    );
}
#[tokio::test]
async fn passive_offers_honor_phrase_and_time_bounds_and_revoke_without_removing_manual_reviews() {
    for reason in ["deadline", "permission", "observe", "limit", "disable"] {
        let lab = Lab::new();
        {
            let mut p = lab.settings.lock().unwrap();
            p.settings.capture.expression_learning_enabled = false;
            p.settings.capture.vocabulary_learning_settings = VocabularyLearningSettings {
                max_phrase_chars: if reason == "limit" { 5 } else { 6 },
                observation_seconds: 10,
                suggestion_seconds: 5,
                ..Default::default()
            };
        }
        let app = lab.client().await;
        say(&lab, &app).await;
        if reason == "observe" {
            lab.time.send_modify(|v| *v += 10_000_000_000);
            settle(|| !lab.edits.active()).await;
            continue;
        }
        edit(&lab, "Felix arrived").await;
        if reason == "limit" {
            let row = lab.records.lock().unwrap()[0].clone();
            app.done(Knowledge(KnowledgeCommand::LearnEdit {
                record: row.id,
                expected_revision: row.revision,
                corrected: "Felix arrived".into(),
            }))
            .await;
            assert!(lab.knowledge.lock().unwrap().suggestions.is_empty());
            continue;
        }
        settle(|| !lab.knowledge.lock().unwrap().suggestions.is_empty()).await;
        let row = lab.records.lock().unwrap()[0].clone();
        app.done(Knowledge(KnowledgeCommand::LearnEdit {
            record: row.id,
            expected_revision: row.revision,
            corrected: "Felix arrived".into(),
        }))
        .await;
        assert!(
            lab.knowledge
                .lock()
                .unwrap()
                .suggestions
                .iter()
                .any(|s| s.record.is_none())
        );
        if reason == "deadline" {
            lab.time.send_modify(|t| *t += 5_000_000_000);
        } else if reason == "disable" {
            for enabled in [false, true] {
                let mut saved = lab.settings.lock().unwrap().clone();
                saved.settings.capture.vocabulary_learning = enabled;
                let proposal = app
                    .accept(Lifecycle(LifecycleCommand::ProposeSettings {
                        expected_revision: saved.revision,
                        settings: saved.settings,
                    }))
                    .await
                    .unwrap();
                proposal.result.await.unwrap();
                app.done(Lifecycle(LifecycleCommand::ConfirmSettings(proposal.id)))
                    .await;
            }
        } else {
            lab.document.store(false, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
            lab.document.store(true, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
        }
        settle(|| {
            lab.knowledge
                .lock()
                .unwrap()
                .suggestions
                .iter()
                .all(|s| s.record.is_some())
        })
        .await;
        assert!(
            lab.knowledge
                .lock()
                .unwrap()
                .suggestions
                .iter()
                .any(|s| s.record == Some(row.id))
        );
        assert!(lab.expression.lock().unwrap().samples.is_empty());
    }
}
#[tokio::test]
async fn strategy_controls_only_current_polish_and_uses_corrected_speech() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.capture.polish_strategy_enabled = true;
        p.settings.capture.polish_strategy_script=r#"fn strategy(input) { if input.text == "skip this" { return #{action:"skip"}; } if input.text == "shorten" { return #{action:"request",maxTokens:33,temperature:0.5}; } #{action:"polish"} }"#.into();
    }
    lab.answers
        .lock()
        .unwrap()
        .extend(["skip this", "shorten", "Short.", "other", "Regular."].map(|v| Ok(v.into())));
    let app = lab.client().await;
    for _ in 0..3 {
        say(&lab, &app).await;
    }
    assert_eq!(
        &*lab.delivered.lock().unwrap(),
        &["skip this", "Short.", "Regular."]
    );
    let opts = lab.applied_options.lock().unwrap();
    assert_eq!(opts.len(), 2);
    assert_eq!(opts[0].max_tokens, Some(33));
    assert_eq!(opts[0].temperature.as_deref(), Some("0.5"));
    assert_eq!(opts[1].max_tokens, None);
    assert_eq!(opts[1].temperature, None);
}

#[tokio::test]
async fn passive_receipt_cannot_be_accepted_after_silent_target_loss_or_regrant() {
    let lab = Lab::new();
    let app = lab.client().await;
    say(&lab, &app).await;
    edit(&lab, "Felix arrived").await;
    settle(|| !lab.knowledge.lock().unwrap().suggestions.is_empty()).await;
    let Projection::Knowledge(loaded) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    let accept = || {
        Knowledge(KnowledgeCommand::ReviewSuggestion {
            expected_revision: loaded.revision,
            suggestion: loaded.suggestions[0].id,
            accept: true,
        })
    };
    lab.denied_app.store(lab.target.load(SeqCst), SeqCst);
    assert!(app.run(accept()).await.is_err());
    lab.denied_app.store(0, SeqCst);
    assert!(app.run(accept()).await.is_err());
    let Projection::Knowledge(now) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    assert!(now.suggestions.is_empty());
    assert_eq!(now.vocabulary, loaded.vocabulary);
    assert_eq!(now.corrections, loaded.corrections);
}

#[tokio::test]
async fn script_changes_require_confirmation_and_translation_still_runs_with_skip() {
    let lab = Lab::new();
    let app = lab.client().await;
    let mut prefs = lab.settings.lock().unwrap().clone();
    let propose = |p: &SavedPreferences| {
        Lifecycle(LifecycleCommand::ProposeSettings {
            expected_revision: p.revision,
            settings: p.settings.clone(),
        })
    };
    prefs.settings.capture.polish_strategy_enabled = true;
    prefs.settings.capture.polish_strategy_script = "词".repeat(MAX_STRATEGY_BYTES / 3 + 1);
    assert!(matches!(
        app.run(propose(&prefs)).await,
        Err(OperationError::InvalidInput)
    ));
    prefs.settings.capture.polish_strategy_script =
        r#"fn strategy(input){ #{action:"skip"} }"#.into();
    prefs
        .settings
        .capture
        .vocabulary_learning_settings
        .observation_seconds = 61;
    assert!(matches!(
        app.run(propose(&prefs)).await,
        Err(OperationError::InvalidInput)
    ));
    prefs
        .settings
        .capture
        .vocabulary_learning_settings
        .observation_seconds = 12;
    let op = app.accept(propose(&prefs)).await.unwrap();
    op.result.await.unwrap();
    assert!(
        !lab.settings
            .lock()
            .unwrap()
            .settings
            .capture
            .polish_strategy_enabled
    );
    app.done(Lifecycle(LifecycleCommand::ConfirmSettings(op.id)))
        .await;
    drop(app);
    let app = lab.client().await;
    lab.answers
        .lock()
        .unwrap()
        .extend(["Hello", "Bonjour", "Unchanged"].map(|s| Ok(s.into())));
    app.done(Dictation(DictationCommand::Start {
        activation: Activation::Manual,
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: Some(LanguageTag("fr".into())),
        },
    }))
    .await;
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    say(&lab, &app).await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Bonjour", "Unchanged"]);
}

#[tokio::test]
async fn strategy_translation_keeps_compatible_request_overrides_and_shortcuts_ignore_spacing() {
    for translation in [true, false] {
        let lab = Lab::new();
        {
            let mut saved = lab.settings.lock().unwrap();
            saved.settings.capture.polish_skip_chars = 2;
            saved.settings.capture.polish_strategy_enabled = translation;
            saved.settings.capture.polish_strategy_script =
                r#"fn strategy(input) { #{ action: "request", maxTokens: 45 } }"#.into();
        }
        lab.answers
            .lock()
            .unwrap()
            .extend(["a  b", "translated"].map(|text| Ok(text.into())));
        let app = lab.client().await;
        app.done(Dictation(DictationCommand::Start {
            activation: Activation::Manual,
            target: DictationTarget {
                style: StyleTarget::Automatic,
                translate_to: translation.then(|| LanguageTag("fr".into())),
            },
        }))
        .await;
        let Projection::Dictation(DictationState::Listening { session, .. }) =
            app.view(SnapshotRequest::Dictation).await
        else {
            panic!()
        };
        lab.capture.send(Ok(frame(0))).await;
        app.done(Dictation(DictationCommand::Stop(session))).await;
        let opts = lab.applied_options.lock().unwrap();
        if translation {
            assert_eq!(opts[0].max_tokens, Some(45));
            assert_eq!(&*lab.delivered.lock().unwrap(), &["translated"]);
        } else {
            assert!(opts.is_empty());
            assert_eq!(
                lab.delivered.lock().unwrap()[0]
                    .split_whitespace()
                    .collect::<Vec<_>>(),
                ["a", "b"]
            );
        }
    }
}
#[tokio::test]
async fn strategy_uses_actual_backup_and_duration_and_no_invented_confidence() {
    let lab = Lab::new();
    {
        let mut saved = lab.settings.lock().unwrap();
        saved.settings.capture.polish_strategy_enabled = true;
        saved.settings.capture.polish_strategy_script = r#"fn strategy(input) {
            if input.asrProvider == "Backup" && input.asrModel == "backup" &&
                input.audioDurationMs == 100 && input.confidence == () {
                return #{ action: "request", maxTokens: 42 };
            }
            #{ action: "polish" }
        }"#
        .into();
    }
    lab.answers
        .lock()
        .unwrap()
        .extend([Err(ProviderError::Offline), Ok("Backup call".into())]);
    let app = lab.client().await;
    say(&lab, &app).await;
    assert_eq!(lab.applied_options.lock().unwrap()[0].max_tokens, Some(42));
}

#[tokio::test]
async fn earlier_offer_timer_cannot_retire_a_later_identical_correction() {
    let lab = Lab::new();
    lab.knowledge
        .lock()
        .unwrap()
        .suggestions
        .push(KnowledgeSuggestion {
            id: SuggestionId(90000),
            record: Some(RecordId(77)),
            change: SuggestedChange::Vocabulary {
                term: "Imported".into(),
                language: None,
            },
        });
    let app = lab.client().await;
    let mut previous = vec![];
    for cycle in 0..2 {
        say(&lab, &app).await;
        edit(&lab, "Felix arrived").await;
        settle(|| {
            lab.knowledge
                .lock()
                .unwrap()
                .suggestions
                .iter()
                .any(|s| s.record.is_none())
        })
        .await;
        if cycle == 1 {
            lab.time.send_modify(|v| *v += 6_000_000_000);
            for _ in 0..6 {
                tokio::task::yield_now().await;
            }
        }
        let Projection::Knowledge(state) = app.view(SnapshotRequest::Knowledge).await else {
            panic!()
        };
        let mut revision = state.revision;
        let automatic: Vec<_> = state
            .suggestions
            .iter()
            .filter(|s| s.record.is_none())
            .collect();
        assert_eq!(automatic.len(), 2);
        for row in automatic {
            assert!(!previous.contains(&row.id));
            previous.push(row.id);
            app.done(Knowledge(KnowledgeCommand::ReviewSuggestion {
                expected_revision: revision,
                suggestion: row.id,
                accept: cycle == 1,
            }))
            .await;
            revision = lab.knowledge.lock().unwrap().revision;
        }
        lab.time.send_modify(|v| *v += 4_000_000_000);
    }
    let Projection::Knowledge(state) = app.view(SnapshotRequest::Knowledge).await else {
        panic!()
    };
    assert_eq!(state.suggestions.len(), 1);
    assert!(state.vocabulary.iter().any(|v| v.term == "Felix"));
}
