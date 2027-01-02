use super::*;

fn question(conversation: Option<SessionId>) -> Command {
    Assist(AssistCommand::Ask {
        conversation,
        prompt: Prompt::Text("Next question".into()),
        attachments: vec![LocationId(3)],
        allow_web_fallback: true,
    })
}
async fn send(app: &App, request: u64, command: Command) -> AcceptedOperation {
    app.0
        .submit(CommandEnvelope {
            version: ContractVersion::V1,
            request: RequestId(request),
            command,
        })
        .await
        .unwrap()
}
async fn state(app: &App) -> AssistState {
    let Projection::Assist(s) = app.view(SnapshotRequest::Assist).await else {
        panic!()
    };
    s
}
async fn prior(app: &App) -> SessionId {
    app.done(question(None)).await;
    let AssistState::Conversation { session, .. } = state(app).await else {
        panic!()
    };
    session
}
fn start_voice(conversation: Option<SessionId>) -> Command {
    Assist(AssistCommand::StartVoice(VoiceTask::Ask {
        conversation,
        attachments: vec![LocationId(3)],
        allow_web_fallback: true,
    }))
}

#[tokio::test]
async fn voice_close_retires_both_identities_while_preparing_a_turn() {
    for existing in [false, true] {
        for stage in ["files", "handshake", "search"] {
            for close in ["open", "capture", "visible", "stop", "start"] {
                let lab = Lab::new();
                let app = lab.client().await;
                let conversation = if existing {
                    Some(prior(&app).await)
                } else {
                    None
                };
                let before = lab.records.lock().unwrap().len();
                send(&app, 800001, start_voice(conversation))
                    .await
                    .result
                    .await
                    .unwrap();
                let AssistState::Listening {
                    session: capture, ..
                } = state(&app).await
                else {
                    panic!()
                };
                lab.answers.lock().unwrap().extend(
                    [
                        "What happened?",
                        if stage == "search" {
                            "[search] proposal"
                        } else {
                            "answer"
                        },
                        "evidence",
                    ]
                    .map(|v| Ok(v.into())),
                );
                lab.file_delay.arm();
                lab.capture.send(Ok(frame(0))).await;
                let stop = send(&app, 800002, Assist(AssistCommand::StopVoice(capture))).await;
                settle(|| lab.file_delay.entered.load(SeqCst)).await;
                let wait = match stage {
                    "search" => &lab.search_delay,
                    "handshake" => &lab.prepare_delay,
                    _ => &lab.file_delay,
                };
                if stage != "files" {
                    wait.arm();
                    lab.file_delay.resume.notify_one();
                    settle(|| wait.entered.load(SeqCst)).await;
                }
                let visible = match state(&app).await {
                    AssistState::Listening { session, .. }
                    | AssistState::Conversation { session, .. }
                    | AssistState::Working(session) => session,
                    _ => panic!(),
                };
                let sent = lab.requests.lock().unwrap().len();
                if close != "open" {
                    let cancel = match close {
                        "capture" => Assist(AssistCommand::Cancel(capture)),
                        "visible" => Assist(AssistCommand::Cancel(visible)),
                        "stop" => CancelAsk(RequestId(800002)),
                        _ => CancelAsk(RequestId(800001)),
                    };
                    app.done(cancel).await;
                }
                wait.resume.notify_one();
                let result = tokio::time::timeout(Duration::from_secs(1), stop.result)
                    .await
                    .unwrap();
                if close == "open" {
                    result.unwrap();
                    assert!(
                        matches!(state(&app).await,AssistState::Conversation{turns,..} if turns.len()==before+1)
                    );
                    assert_eq!(lab.records.lock().unwrap().len(), before + 1);
                } else {
                    assert!(matches!(result, Err(OperationError::Cancelled)));
                    assert_eq!(lab.requests.lock().unwrap().len(), sent);
                    assert!(lab.searches.lock().unwrap().is_empty());
                    assert_eq!(lab.records.lock().unwrap().len(), before);
                    assert!(matches!(state(&app).await, AssistState::Idle));
                    if let Some(thread) = conversation {
                        assert!(app.run(question(Some(thread))).await.is_err());
                    }
                }
            }
        }
    }
}
#[tokio::test]
async fn closing_an_unacknowledged_ask_covers_admission_and_pending_context() {
    for voice in [false, true] {
        for phase in ["admission", "entry", "selection", "accepted"] {
            let lab = Lab::new();
            let app = lab.client().await;
            let request = RequestId(900010);
            let gate = if phase == "entry" {
                &lab.entry_delay
            } else {
                &lab.selection_delay
            };
            let waiting = matches!(phase, "entry" | "selection");
            if waiting {
                gate.arm()
            }
            let start = send(
                &app,
                request.0,
                if voice {
                    start_voice(None)
                } else {
                    question(None)
                },
            )
            .await;
            if waiting {
                settle(|| gate.entered.load(SeqCst)).await;
            }
            if phase == "accepted" {
                settle(|| {
                    if voice {
                        lab.capture.active()
                    } else {
                        !lab.records.lock().unwrap().is_empty()
                    }
                })
                .await;
            }
            app.done(CancelAsk(request)).await;
            gate.resume.notify_one();
            let result = start.result.await;
            if phase != "accepted" {
                assert!(matches!(result, Err(OperationError::Cancelled)));
                assert!(lab.requests.lock().unwrap().is_empty())
            }
            assert!(matches!(state(&app).await, AssistState::Idle));
            assert!(!lab.capture.active());
            let next = prior(&app).await;
            let _ = app.run(CancelAsk(request)).await;
            assert!(
                matches!(state(&app).await,AssistState::Conversation{session,..} if session==next)
            );
        }
    }
}
#[tokio::test]
async fn stale_ask_ids_and_unrelated_request_ids_cannot_stop_a_new_session() {
    let lab = Lab::new();
    let app = lab.client().await;
    app.done(start_voice(None)).await;
    let AssistState::Listening { session: old, .. } = state(&app).await else {
        panic!()
    };
    app.done(Assist(AssistCommand::Cancel(old))).await;
    let other = send(&app, 700004, start()).await;
    other.result.await.unwrap();
    let _ = app.run(CancelAsk(RequestId(700004))).await;
    assert!(lab.capture.active());
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    app.done(Dictation(DictationCommand::Cancel(session))).await;
    let current = prior(&app).await;
    let _ = app.run(Assist(AssistCommand::Cancel(old))).await;
    assert!(matches!(state(&app).await,AssistState::Conversation{session,..} if session==current));
}

#[tokio::test]
async fn close_during_capture_and_transcription_never_reopens_the_prior_thread() {
    for stage in ["recording", "pending effect", "recognition", "permission"] {
        let lab = Lab::new();
        let app = lab.client().await;
        let thread = prior(&app).await;
        if stage == "pending effect" {
            lab.tray_delay.arm()
        }
        let start = send(&app, 850001, start_voice(Some(thread))).await;
        if stage == "pending effect" {
            settle(|| lab.tray_delay.entered.load(SeqCst)).await
        } else {
            start.result.await.unwrap();
        }
        let AssistState::Listening {
            session: capture, ..
        } = state(&app).await
        else {
            panic!()
        };
        let mut stop = None;
        if matches!(stage, "recognition" | "permission") {
            if stage == "recognition" {
                lab.prepare_delay.arm()
            } else {
                lab.authorization_delay.arm()
            }
            lab.capture.send(Ok(frame(0))).await;
            stop = Some(send(&app, 850002, Assist(AssistCommand::StopVoice(capture))).await);
            settle(|| {
                lab.prepare_delay.entered.load(SeqCst)
                    || lab.authorization_delay.entered.load(SeqCst)
            })
            .await;
        }
        let close = app
            .accept(Assist(AssistCommand::Cancel(thread)))
            .await
            .unwrap();
        lab.tray_delay.resume.notify_one();
        tokio::time::timeout(Duration::from_secs(1), close.result)
            .await
            .unwrap()
            .unwrap();
        if stage == "pending effect" {
            use openless_lifecycle_contract::{Window, WindowAction};
            assert!(
                !lab.windows
                    .lock()
                    .unwrap()
                    .contains(&(Window::Capsule, WindowAction::Show))
            );
        }
        if let Some(op) = stop {
            assert!(matches!(op.result.await, Err(OperationError::Cancelled)))
        }
        assert!(!lab.capture.active());
        assert!(matches!(state(&app).await, AssistState::Idle));
        assert_eq!(lab.records.lock().unwrap().len(), 1);
        assert_eq!(
            lab.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|(role, _)| *role == ProviderRole::LanguageModel)
                .count(),
            1
        );
    }
}
#[tokio::test]
async fn delayed_dismissal_cannot_reject_unrelated_pending_approval() {
    let lab = Lab::new();
    let app = lab.client().await;
    send(&app, 700009, question(None))
        .await
        .result
        .await
        .unwrap();
    let op = app
        .accept(Assist(AssistCommand::Propose(Action::Computer {
            server: "editor".into(),
            tool: "open".into(),
            arguments: vec![],
        })))
        .await
        .unwrap();
    op.result.await.unwrap();
    app.done(CancelAsk(RequestId(700009))).await;
    assert!(
        matches!(state(&app).await,AssistState::AwaitingApproval(proposal) if proposal.operation==op.id)
    );
    app.done(Assist(AssistCommand::Reject(op.id))).await;
    assert!(lab.actions.lock().unwrap().is_empty());
    assert!(matches!(state(&app).await, AssistState::Idle));
}
#[tokio::test]
async fn stale_request_cannot_interrupt_a_newer_followup_in_the_same_conversation() {
    let lab = Lab::new();
    let app = lab.client().await;
    send(&app, 700008, question(None))
        .await
        .result
        .await
        .unwrap();
    let AssistState::Conversation { session, .. } = state(&app).await else {
        panic!()
    };
    lab.file_delay.arm();
    let follow = app.accept(question(Some(session))).await.unwrap();
    settle(|| lab.file_delay.entered.load(SeqCst)).await;
    app.done(CancelAsk(RequestId(700008))).await;
    lab.file_delay.resume.notify_one();
    follow.result.await.unwrap();
    assert!(matches!(state(&app).await,AssistState::Conversation{turns,..} if turns.len()==2));
}
