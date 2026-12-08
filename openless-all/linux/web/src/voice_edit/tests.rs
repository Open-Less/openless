use super::*;
fn backend() -> (tempfile::TempDir, Arc<OpenLessBackend>) {
    let directory = tempfile::tempdir().unwrap();
    let backend = Arc::new(
        OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: directory.path().to_owned(),
                ..Default::default()
            },
            openless_core::BackendDependencies::unsupported(),
        )
        .unwrap(),
    );
    (directory, backend)
}
fn active(source: &str) -> Active {
    let mut session = VoiceEditSession::start(source, None).unwrap();
    session.finish_dictation("draft").unwrap();
    Active {
        session,
        source: source.into(),
        recording: None,
        committed: None,
        field: None,
        selection: None,
    }
}
#[test]
fn paused_model_work_does_not_hold_state_or_delay_lifecycle_revoke() {
    let (_directory, backend) = backend();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let edit = Arc::new(VoiceEdit::default());
        let initial = active("original");
        let id = initial.session.session_id().to_string();
        edit.state.lock().unwrap().active = Some(initial);
        let entered = Arc::new(tokio::sync::Notify::new());
        let resume = Arc::new(tokio::sync::Notify::new());
        let task_edit = edit.clone();
        let ready = entered.clone();
        let release = resume.clone();
        let task = tokio::spawn(async move {
            let (op, active, _) = task_edit.prepare(&id, "commit_voice_edit").unwrap();
            task_edit
                .run(op, async move {
                    ready.notify_one();
                    release.notified().await;
                    (active, Ok(()))
                })
                .await
        });
        entered.notified().await;
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(100), edit.snapshot())
                .await
                .unwrap()
                .unwrap()
                .phase,
            VoiceEditPhase::Committing
        );
        edit.arm();
        tokio::time::timeout(Duration::from_millis(100), edit.revoke(&backend))
            .await
            .unwrap();
        assert!(edit.snapshot().await.is_none());
        assert!(!edit.take_arm());
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(100), task)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        resume.notify_one();
        assert!(edit.snapshot().await.is_none());
    });
}
#[test]
fn pending_action_can_be_cancelled_without_waiting_for_asr() {
    let (_directory, backend) = backend();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let edit = Arc::new(VoiceEdit::default());
        let initial = active("source");
        let id = initial.session.session_id().to_string();
        edit.state.lock().unwrap().active = Some(initial);
        let entered = Arc::new(tokio::sync::Notify::new());
        let ready = entered.clone();
        let task_edit = edit.clone();
        let task_id = id.clone();
        let task = tokio::spawn(async move {
            let (op, active, _) = task_edit.prepare(&task_id, "commit_voice_edit").unwrap();
            task_edit
                .run(op, async move {
                    ready.notify_one();
                    std::future::pending::<()>().await;
                    (active, Ok(()))
                })
                .await
        });
        entered.notified().await;
        let snapshot = tokio::time::timeout(
            Duration::from_millis(100),
            edit.action(&backend, "cancel_voice_edit_session", &id),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(snapshot.phase, VoiceEditPhase::Cancelled);
        assert!(task.await.unwrap().is_err());
        edit.revoke(&backend).await;
        assert!(edit.snapshot().await.is_none());
    });
}
#[test]
fn late_completion_cannot_replace_a_new_generation_and_queued_writes_cannot_claim() {
    let (_directory, backend) = backend();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let edit = VoiceEdit::default();
        let old = active("old");
        let id = old.session.session_id().to_string();
        edit.state.lock().unwrap().active = Some(old);
        let (op, old, _) = edit.prepare(&id, "commit_voice_edit").unwrap();
        let claim = op.ticket.claim();
        edit.revoke(&backend).await;
        assert!(!claim());
        let fresh = edit.new_operation().unwrap();
        let next = active("new");
        let next_id = next.session.session_id();
        edit.finish(fresh, Some(next), None).unwrap();
        assert!(edit.finish(op, Some(old), None).is_err());
        assert_eq!(edit.snapshot().await.unwrap().session_id, next_id);
    });
}
#[test]
fn claimed_native_effect_remains_unknown_when_revoked() {
    let (_directory, backend) = backend();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let edit = VoiceEdit::default();
        let initial = active("source");
        let id = initial.session.session_id().to_string();
        edit.state.lock().unwrap().active = Some(initial);
        let (op, initial, _) = edit.prepare(&id, "commit_voice_edit").unwrap();
        assert!((op.ticket.claim())());
        edit.revoke(&backend).await;
        assert_eq!(
            edit.finish(op, Some(initial), None).unwrap_err().code,
            BackendErrorCode::OutcomeUnknown
        );
    });
}
#[test]
fn dropped_waiter_does_not_leave_a_busy_session() {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let edit = VoiceEdit::default();
        let op = edit.new_operation().unwrap();
        drop(op);
        assert!(edit.state.lock().unwrap().pending.is_none());
        assert!(edit.new_operation().is_ok());
    });
}
#[test]
fn unknown_commit_is_terminal_and_keeps_its_wire_code() {
    let mut session = VoiceEditSession::start("original", None).unwrap();
    session.finish_dictation("edited").unwrap();
    session.begin_commit().unwrap();
    let error = BackendError::new(BackendErrorCode::OutcomeUnknown, "Lost write reply");
    failed_commit(&mut session, &error);
    assert!(terminal(session.snapshot().phase));
    assert!(session.recover_commit().is_err());
    let wire = crate::control_error(error);
    assert_eq!(wire["errorCode"], "outcome_unknown");
    assert_eq!(wire["retryable"], false);
}
#[test]
fn definite_prewrite_rejection_can_return_to_draft() {
    let mut session = VoiceEditSession::start("original", None).unwrap();
    session.finish_dictation("edited").unwrap();
    session.begin_commit().unwrap();
    failed_commit(&mut session, &invalid("changed"));
    assert!(!terminal(session.snapshot().phase));
    assert!(session.begin_commit().is_ok());
}
#[test]
fn arm_is_one_shot_and_expired_arm_does_not_consume_polish() {
    let edit = VoiceEdit::default();
    assert!(!edit.take_arm());
    edit.arm();
    assert!(edit.take_arm());
    assert!(!edit.take_arm());
    *edit.armed.lock().unwrap() = Some(Instant::now() - Duration::from_secs(1));
    assert!(!edit.take_arm());
}
