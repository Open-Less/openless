use super::*;

#[tokio::test]
async fn selection_voice_preview_restoration_and_multi_turn_qa_never_type_the_question() {
    let lab = Lab::new();
    let app = lab.client().await;
    lab.answers.lock().unwrap().extend([
        Ok("Please rephrase".into()),
        Ok("<think>private</think>Replacement".into()),
    ]);
    app.done(Assist(AssistCommand::StartVoice(VoiceTask::Selection)))
        .await;
    let Projection::Assist(AssistState::Listening { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.capture.send(Ok(frame(0))).await;
    app.done(Assist(AssistCommand::StopVoice(session))).await;
    let Projection::Assist(AssistState::Reviewing { session, preview }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert!(!preview.changes.is_empty());
    assert!(lab.delivered.lock().unwrap().is_empty());
    app.done(Assist(AssistCommand::Apply {
        session,
        revision: preview.revision,
    }))
    .await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Replacement"]);
    assert_eq!(lab.records.lock().unwrap()[0].original_text, "Original");
    assert_eq!(lab.records.lock().unwrap()[0].final_text, "Replacement");
    let Projection::Assist(AssistState::Applied { edit, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    app.done(Assist(AssistCommand::Restore { session, edit }))
        .await;
    assert_eq!(&*lab.restored.lock().unwrap(), &[edit]);
    lab.answers.lock().unwrap().extend([
        Ok("What changed?".into()),
        Ok("<think>private</think>A first answer".into()),
        Ok("  <think>private</think>  [search] I do not know".into()),
        Ok("<think>private</think>Verified answer".into()),
    ]);
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::ToggleQa)))
        .await;
    lab.capture.send(Ok(frame(0))).await;
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::ToggleQa)))
        .await;
    let Projection::Assist(AssistState::Conversation { session, turns }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert_eq!(turns[0].question, "What changed?");
    assert_eq!(turns[0].answer, "A first answer");
    app.done(Assist(AssistCommand::Ask {
        conversation: Some(session),
        prompt: Prompt::Text("Find evidence".into()),
        attachments: vec![LocationId(4)],
        allow_web_fallback: true,
    }))
    .await;
    let Projection::Assist(AssistState::Conversation { turns, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert_eq!(turns[1].answer, "Verified answer");
    assert_eq!(turns[1].sources[0].title, "Title");
    assert_eq!(&*lab.searches.lock().unwrap(), &["Find evidence"]);
    assert!(
        lab.requests
            .lock()
            .unwrap()
            .iter()
            .any(|(_, data)| data.join(" ").contains("Private memo"))
    );
    assert_eq!(lab.delivered.lock().unwrap().len(), 1);
    app.done(Assist(AssistCommand::Cancel(session))).await;
    assert!(matches!(
        app.view(SnapshotRequest::Assist).await,
        Projection::Assist(AssistState::Idle)
    ));
}

#[tokio::test]
async fn authorization_is_bound_to_proposal_and_unhealthy_tools_are_never_run() {
    let lab = Lab::new();
    let app = lab.client().await;
    let action = Action::CodingAgent {
        instruction: "touch README".into(),
        workspace: LocationId(9),
    };
    app.done(Assist(AssistCommand::Propose(action.clone())))
        .await;
    let Projection::Assist(AssistState::AwaitingApproval(p)) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert!(
        app.run(Assist(AssistCommand::Confirm(OperationId(
            p.operation.0 + 1
        ))))
        .await
        .is_err()
    );
    assert!(lab.actions.lock().unwrap().is_empty());
    app.done(Assist(AssistCommand::Confirm(p.operation))).await;
    assert_eq!(&*lab.actions.lock().unwrap(), &[action]);
    lab.healthy.store(false, SeqCst);
    assert!(matches!(
        app.run(Assist(AssistCommand::Propose(Action::Computer {
            server: "editor".into(),
            tool: "open".into(),
            arguments: vec![]
        })))
        .await,
        Err(OperationError::Assist(AssistError::UnhealthyServer))
    ));
    assert_eq!(lab.actions.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn stale_selection_and_rejected_tools_never_mutate_a_document_or_the_clipboard() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(Assist(AssistCommand::Preview(SelectionTask::Polish)))
        .await;
    let Projection::Assist(AssistState::Reviewing { session, preview }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.target.store(22, SeqCst);
    assert!(matches!(
        app.run(Assist(AssistCommand::Apply {
            session,
            revision: preview.revision
        }))
        .await,
        Err(OperationError::Document(HostError::StaleReceipt))
    ));
    assert!(lab.delivered.lock().unwrap().is_empty());
    assert!(lab.clipboard.lock().unwrap().is_empty());
    let proposal = app
        .accept(Assist(AssistCommand::Propose(Action::Computer {
            server: "editor".into(),
            tool: "open".into(),
            arguments: vec![],
        })))
        .await
        .unwrap();
    proposal.result.await.unwrap();
    app.done(Assist(AssistCommand::Reject(proposal.id))).await;
    assert!(matches!(
        app.run(Assist(AssistCommand::Confirm(proposal.id))).await,
        Err(OperationError::Assist(AssistError::Unauthorized))
    ));
    assert!(lab.actions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn review_undo_and_redo_invalidate_old_apply_receipts() {
    let lab = Lab::new();
    lab.answers
        .lock()
        .unwrap()
        .extend([Ok("Draft one".into()), Ok("Draft two".into())]);
    let app = lab.client().await;
    let preview = || Assist(AssistCommand::Preview(SelectionTask::Polish));
    app.done(preview()).await;
    let Projection::Assist(AssistState::Reviewing {
        session,
        preview: first,
    }) = app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    app.done(preview()).await;
    let Projection::Assist(AssistState::Reviewing {
        preview: second, ..
    }) = app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert!(second.can_undo);
    app.done(Assist(AssistCommand::ReviewVersion {
        session,
        revision: second.revision,
        redo: false,
    }))
    .await;
    let Projection::Assist(AssistState::Reviewing { preview: undo, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert!(undo.can_redo);
    assert_eq!(undo.changes, first.changes);
    assert!(matches!(
        app.run(Assist(AssistCommand::Apply {
            session,
            revision: first.revision
        }))
        .await,
        Err(OperationError::Document(HostError::StaleReceipt))
    ));
    app.done(Assist(AssistCommand::ReviewVersion {
        session,
        revision: undo.revision,
        redo: true,
    }))
    .await;
    let Projection::Assist(AssistState::Reviewing { preview: redo, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    assert_ne!(redo.revision, second.revision);
    assert_eq!(redo.changes, second.changes);
    app.done(Assist(AssistCommand::Apply {
        session,
        revision: redo.revision,
    }))
    .await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Draft two"]);
}

#[tokio::test]
async fn local_preview_edit_requires_the_live_selection_and_preserves_author_whitespace() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(Assist(AssistCommand::Preview(SelectionTask::Polish)))
        .await;
    async fn current(app: &App) -> (SessionId, SelectionPreview) {
        let Projection::Assist(AssistState::Reviewing { session, preview }) =
            app.view(SnapshotRequest::Assist).await
        else {
            panic!()
        };
        (session, preview)
    }
    let (id, initial) = current(&app).await;
    let edit = |session, revision, text: &str| {
        Assist(AssistCommand::EditPreview {
            session,
            revision,
            text: text.into(),
        })
    };
    assert!(app.run(edit(id, initial.revision, "   ")).await.is_err());
    assert!(
        app.run(edit(SessionId(id.0 + 1), initial.revision, "wrong"))
            .await
            .is_err()
    );
    app.done(edit(id, initial.revision, "  人工修正  ")).await;
    let (_, updated) = current(&app).await;
    assert!(updated.can_undo && updated.revision != initial.revision);
    assert!(app.run(edit(id, initial.revision, "stale")).await.is_err());
    app.done(Assist(AssistCommand::ReviewVersion {
        session: id,
        revision: updated.revision,
        redo: false,
    }))
    .await;
    let (_, undo) = current(&app).await;
    assert!(undo.can_redo);
    app.done(Assist(AssistCommand::ReviewVersion {
        session: id,
        revision: undo.revision,
        redo: true,
    }))
    .await;
    assert!(lab.delivered.lock().unwrap().is_empty());
    let (_, redo) = current(&app).await;
    app.done(Assist(AssistCommand::Apply {
        session: id,
        revision: redo.revision,
    }))
    .await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["  人工修正  "]);
    assert_eq!(lab.requests.lock().unwrap().len(), 1);
    app.done(Assist(AssistCommand::Preview(SelectionTask::Polish)))
        .await;
    let (new_id, latest) = current(&app).await;
    lab.document.store(false, SeqCst);
    assert!(matches!(
        app.run(edit(new_id, latest.revision, "denied")).await,
        Err(OperationError::Document(HostError::PermissionDenied))
    ));
    lab.document.store(true, SeqCst);
    assert!(
        app.run(edit(new_id, latest.revision, "retired"))
            .await
            .is_err()
    );
}
