use super::*;
use crate::api::tests::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeInsertionEnd {
    Complete,
    Cancel,
    DropStopAndCancel,
    DropStopReply,
    LoseAcknowledgement,
    LoseClipboardAcknowledgement,
}

async fn assert_native_insertion_lifecycle(
    streaming: bool,
    ending: NativeInsertionEnd,
    translation: bool,
) {
    crate::testing::logging::start();
    struct BlockingInsertion {
        actions: Arc<Mutex<Vec<&'static str>>>,
        started: Arc<tokio::sync::Semaphore>,
        release: Arc<tokio::sync::Semaphore>,
        lose_ack: bool,
        lose_clipboard_ack: bool,
        cancelled: Arc<AtomicBool>,
    }
    impl TextInsertionSession for BlockingInsertion {
        fn request_cancel(&self) {
            self.cancelled.store(true, Ordering::Release);
        }
        fn write(
            &self,
            text: String,
        ) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            let actions = Arc::clone(&self.actions);
            let started = Arc::clone(&self.started);
            let release = Arc::clone(&self.release);
            boxed(async move {
                actions.lock().unwrap().push("write started");
                started.add_permits(1);
                release.acquire().await.unwrap().forget();
                actions.lock().unwrap().push("write finished");
                Ok(InsertWriteResult {
                    written_chars: text.chars().count(),
                })
            })
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            if self.lose_clipboard_ack {
                self.actions.lock().unwrap().push("clipboard unconfirmed");
                return boxed(async {
                    Err(BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "lost clipboard ack",
                    ))
                });
            }
            boxed(async { Ok(()) })
        }
        fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            let writing = (!text.is_empty()).then(|| self.write(text));
            let lose_ack = self.lose_ack;
            let actions = Arc::clone(&self.actions);
            boxed(async move {
                if let Some(writing) = writing {
                    writing.await?;
                }
                actions.lock().unwrap().push("input source restored");
                if lose_ack {
                    return Err(BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "lost ack",
                    ));
                }
                Ok(InsertOutcome::Inserted)
            })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.actions.lock().unwrap().push("input source restored");
            boxed(async { Ok(()) })
        }
    }
    struct BlockingInserter(Arc<BlockingInsertion>);
    impl TextInserter for BlockingInserter {
        fn begin(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
            let insertion: Arc<dyn TextInsertionSession> = self.0.clone();
            boxed(async move { Ok(insertion) })
        }
    }

    let actions = Arc::new(Mutex::new(Vec::new()));
    let started = Arc::new(tokio::sync::Semaphore::new(0));
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let data_dir = TestDataDir::new("native-insertion-lifecycle");
    let prefix = "长文字🙂\r\n".repeat(256);
    let output = format!("{prefix}{}", "等待最后一段🌍\n".repeat(256));
    let host = Arc::new(FakeHost::default());
    let mut deps = BackendDependencies::unsupported();
    deps.host_actions = host.clone();
    deps.credential_store = llm_configured_credentials();
    let cancelled = Arc::new(AtomicBool::new(false));
    deps.text_inserter = Arc::new(BlockingInserter(Arc::new(BlockingInsertion {
        cancelled: Arc::clone(&cancelled),
        actions: Arc::clone(&actions),
        started: Arc::clone(&started),
        release: Arc::clone(&release),
        lose_ack: ending == NativeInsertionEnd::LoseAcknowledgement,
        lose_clipboard_ack: ending == NativeInsertionEnd::LoseClipboardAcknowledgement,
    })));
    deps.dictation_engine = Arc::new(
        crate::testing::FixtureDictationEngine::successful("raw", &output).with_polish_deltas(
            if streaming {
                vec![crate::types::PolishDelta {
                    text: prefix,
                    offset: 0,
                    is_final: false,
                }]
            } else {
                Vec::new()
            },
        ),
    );
    deps.task_spawner = Arc::new(TokioTaskSpawner);
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            deps,
        )
        .unwrap(),
    );
    let mut preferences = backend.get_preferences();
    preferences.streaming_insert = streaming;
    preferences.streaming_insert_save_clipboard =
        ending == NativeInsertionEnd::LoseClipboardAcknowledgement;
    preferences.windows_insertion_mode = crate::shared_types::WindowsInsertionMode::SendInput;
    preferences.translation_target_language = "English".into();
    preferences.working_languages = vec!["简体中文".into()];
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    let mut events = backend.subscribe();
    let session_id = backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: translation,
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    let stopping_backend = Arc::clone(&backend);
    let stop = tokio::spawn(async move { stopping_backend.stop_dictation().await });
    tokio::time::timeout(std::time::Duration::from_secs(2), started.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    if matches!(
        ending,
        NativeInsertionEnd::DropStopReply | NativeInsertionEnd::LoseAcknowledgement
    ) {
        let preparation = backend.text_insertions.lock().unwrap()[&session_id].clone();
        let insertion = preparation.await.unwrap();
        assert!(insertion._resources.lock().unwrap().is_some());
        if ending == NativeInsertionEnd::DropStopReply {
            stop.abort();
            assert!(stop.await.unwrap_err().is_cancelled());
            release.add_permits(1);
        } else {
            let mut joined = std::pin::pin!(insertion.cancel());
            assert!(futures_util::poll!(joined.as_mut()).is_pending());
            release.add_permits(1);
            assert_eq!(
                joined.await.unwrap_err().code,
                BackendErrorCode::OutcomeUnknown
            );
            assert_eq!(
                stop.await.unwrap().unwrap_err().code,
                BackendErrorCode::OutcomeUnknown
            );
        }
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while backend
                .text_insertions
                .lock()
                .unwrap()
                .contains_key(&session_id)
                || insertion._resources.lock().unwrap().is_some()
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("native owner must retire without a waiting stop or cancel caller");
        assert_eq!(
            *actions.lock().unwrap(),
            ["write started", "write finished", "input source restored"]
        );
        if ending == NativeInsertionEnd::DropStopReply {
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while backend.snapshot().dictation.session_id.is_some() {
                    tokio::task::yield_now().await;
                }
            }).await.unwrap();
            assert!(backend.read_history_entry(&session_id.to_string()).unwrap().is_some());
        }
        let next = backend.start_dictation().await.unwrap();
        backend.cancel_dictation(Some(next)).await.unwrap();
        return;
    }
    if matches!(
        ending,
        NativeInsertionEnd::Complete | NativeInsertionEnd::LoseClipboardAcknowledgement
    ) {
        // Hold both the streamed prefix and the final reconciliation tail.
        // An LLM final delta must not end feedback before either native write.
        for write_index in 0..if streaming { 2 } else { 1 } {
            if write_index > 0 {
                tokio::time::timeout(std::time::Duration::from_secs(2), started.acquire())
                    .await
                    .unwrap()
                    .unwrap()
                    .forget();
            }
            assert!(!stop.is_finished());
            assert_eq!(
                backend.snapshot().dictation.phase,
                DictationPhase::Inserting
            );
            assert!(!host
                .0
                .lock()
                .unwrap()
                .contains(&HostAction::HideDictationFeedback));
            while let Ok(event) = events.try_recv() {
                assert!(!matches!(
                    event.kind,
                    BackendEventKind::DictationCompleted(_)
                        | BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                            phase: DictationPhase::Completed | DictationPhase::Idle,
                            ..
                        })
                ));
            }
            release.add_permits(1);
        }
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), stop)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(result.polished_text, output);
        if ending == NativeInsertionEnd::LoseClipboardAcknowledgement {
            assert_eq!(
                *actions.lock().unwrap(),
                [
                    "write started",
                    "write finished",
                    "write started",
                    "write finished",
                    "input source restored",
                    "clipboard unconfirmed"
                ]
            );
            let entry = backend
                .read_history_entry(&session_id.to_string())
                .unwrap()
                .unwrap();
            assert_eq!(
                entry.insert_status,
                crate::types::HistoryInsertStatus::Inserted
            );
            assert_ne!(entry.error_code.as_deref(), Some("insertOutcomeUnknown"));
        } else {
            assert_eq!(
                actions.lock().unwrap().last(),
                Some(&"input source restored")
            );
        }
        assert_eq!(
            std::iter::from_fn(|| events.try_recv().ok())
                .filter(|event| matches!(event.kind, BackendEventKind::DictationCompleted(_)))
                .count(),
            1
        );
        assert!(host
            .0
            .lock()
            .unwrap()
            .contains(&HostAction::HideDictationFeedback));
        return;
    }
    let drop_stop = ending == NativeInsertionEnd::DropStopAndCancel;
    if drop_stop {
        stop.abort();
        tokio::task::yield_now().await;
    }

    // The write represents a native, non-interruptible CGEvent/SendInput
    // chunk. Cancelling may discard queued text but must not restore TIS or
    // admit another voice session before this in-flight effect has drained.
    let mut cancel = std::pin::pin!(backend.cancel_dictation(Some(session_id)));
    assert!(futures_util::poll!(cancel.as_mut()).is_pending());
    assert!(cancelled.load(Ordering::Acquire), "native cancellation must precede the write acknowledgement");
    assert_eq!(*actions.lock().unwrap(), vec!["write started"]);
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    release.add_permits(1);
    tokio::time::timeout(std::time::Duration::from_secs(2), cancel)
        .await
        .expect("native cleanup must outlive a dropped stop caller")
        .unwrap();
    if drop_stop {
        assert!(stop.await.unwrap_err().is_cancelled());
    } else {
        assert_eq!(
            stop.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
    }
    assert_eq!(
        *actions.lock().unwrap(),
        vec!["write started", "write finished", "input source restored"]
    );
    if streaming {
        let logs = crate::testing::logging::matching(&format!(
            "[insert-diagnostics] session_id={session_id} "
        ));
        assert!(logs
            .iter()
            .any(|line| line.contains("attempt=1 operation=stream result=Ok(")));
        assert!(logs
            .iter()
            .any(|line| line.contains("operation=cancel attempts=1 result=Ok(())")));
    }
    let next = backend.start_dictation().await.unwrap();
    backend.cancel_dictation(Some(next)).await.unwrap();
}

#[tokio::test]
async fn streaming_cancel_drains_native_write_before_restoring_and_releasing_voice() {
    assert_native_insertion_lifecycle(true, NativeInsertionEnd::Cancel, false).await;
}

#[tokio::test]
async fn final_insert_cancel_waits_for_the_committed_native_effect() {
    assert_native_insertion_lifecycle(false, NativeInsertionEnd::Cancel, false).await;
}

#[tokio::test]
async fn final_insert_is_retired_even_when_the_stop_reply_is_dropped() {
    assert_native_insertion_lifecycle(false, NativeInsertionEnd::DropStopReply, false).await;
}

#[tokio::test]
async fn final_insert_lost_ack_is_visible_to_a_joining_cancellation() {
    assert_native_insertion_lifecycle(false, NativeInsertionEnd::LoseAcknowledgement, false).await;
}

#[tokio::test]
async fn final_insert_cancellation_survives_a_dropped_stop_caller() {
    assert_native_insertion_lifecycle(false, NativeInsertionEnd::DropStopAndCancel, false).await;
}

#[tokio::test]
async fn streaming_translation_cancel_drains_native_write() {
    assert_native_insertion_lifecycle(true, NativeInsertionEnd::Cancel, true).await;
}

#[tokio::test]
async fn long_text_feedback_waits_for_stream_and_final_tail() {
    assert_native_insertion_lifecycle(true, NativeInsertionEnd::Complete, false).await;
}

#[tokio::test]
async fn translation_feedback_waits_for_stream_and_final_tail() {
    assert_native_insertion_lifecycle(true, NativeInsertionEnd::Complete, true).await;
}

#[tokio::test]
async fn non_streaming_feedback_waits_for_native_completion() {
    assert_native_insertion_lifecycle(false, NativeInsertionEnd::Complete, false).await;
}

#[tokio::test]
async fn streaming_final_writes_only_the_missing_tail() {
    crate::testing::logging::start();
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};

    let data_dir = TestDataDir::new("streaming-final-tail");
    let engine = FixtureDictationEngine::successful("raw", "你好").with_polish_deltas(vec![
        crate::types::PolishDelta {
            text: "你".into(),
            offset: 0,
            is_final: false,
        },
    ]);
    let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(inserter.clone()),
            dictation_engine: Arc::new(engine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: llm_configured_credentials(),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.streaming_insert = true;
    preferences.streaming_insert_save_clipboard = false;
    preferences.windows_insertion_mode = crate::shared_types::WindowsInsertionMode::SendInput;
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    assert_eq!(
        inserter.actions(),
        vec![
            FixtureInsertionAction::Prepare(session_id),
            FixtureInsertionAction::Write {
                session_id,
                text: "你".into(),
            },
            FixtureInsertionAction::Write {
                session_id,
                text: "好".into(),
            },
            FixtureInsertionAction::Insert {
                session_id,
                text: String::new(),
            },
        ]
    );
    let logs = crate::testing::logging::matching(&format!(
        "[insert-diagnostics] session_id={session_id} "
    ));
    for operation in [
        "attempt=1 operation=stream bytes=3",
        "attempt=2 operation=tail bytes=3",
        "attempt=3 operation=finalize bytes=0",
    ] {
        assert!(
            logs.iter().any(|line| line.contains(operation)),
            "missing {operation}: {logs:?}"
        );
    }
    assert_eq!(
        logs.iter().filter(|line| line.contains(" result=")).count(),
        3
    );
    assert!(!logs
        .iter()
        .any(|line| line.contains('你') || line.contains('好')));
}

#[tokio::test]
async fn native_streaming_unavailable_keeps_one_final_delivery() {
    crate::testing::logging::start();
    struct FinalOnlySession(Arc<Mutex<Vec<String>>>);
    impl TextInsertionSession for FinalOnlySession {
        fn supports_streaming(&self) -> bool {
            false
        }
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            panic!("an unavailable native stream must never receive a chunk");
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            panic!("native preparation failure still allows final insertion");
        }
        fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            self.0.lock().unwrap().push(text);
            boxed(async { Ok(InsertOutcome::Inserted) })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
    }
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let mut context = DictationContext::default();
    context.insertion.streaming = true;
    context.insertion.windows_insertion_mode = crate::shared_types::WindowsInsertionMode::SendInput;
    let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
    let session_id = SessionId::new();
    gate.acquire(
        session_id,
        crate::voice_session::VoiceSessionKind::Dictation,
    )
    .unwrap();
    let insertion = ActiveTextInsertion::new(
        session_id,
        Arc::new(FinalOnlySession(delivered.clone())),
        &context,
        Arc::new(TokioTaskSpawner),
        gate.hold_resources(session_id).unwrap(),
    );
    insertion.push(&crate::types::PolishDelta {
        offset: 0,
        text: "partial".into(),
        is_final: false,
    });
    assert_eq!(
        insertion.finish("final text".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    assert_eq!(*delivered.lock().unwrap(), ["final text"]);
    let logs = crate::testing::logging::matching(&format!(
        "[insert-diagnostics] session_id={session_id} "
    ));
    assert_eq!(logs.len(), 2);
    assert!(logs[0].contains("attempt=1 operation=insert_final bytes=10"));
    assert!(logs[1].contains("attempt=1 operation=insert_final result=Ok(Inserted)"));
}

#[tokio::test]
async fn native_terminal_errors_follow_session_cleanup_ownership() {
    struct FailedTerminalSession {
        retains_cleanup: bool,
        failure_code: BackendErrorCode,
        cancel_fails: AtomicBool,
        cancels: AtomicU64,
    }
    impl TextInsertionSession for FailedTerminalSession {
        fn retains_cleanup_on_terminal_error(&self) -> bool {
            self.retains_cleanup
        }
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            panic!("a final-only session must not stream text");
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            boxed(async {
                Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "native delivery failed",
                ))
            })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.cancels.fetch_add(1, Ordering::AcqRel);
            let fails = self.cancel_fails.load(Ordering::Acquire);
            let code = self.failure_code;
            boxed(async move {
                if fails {
                    Err(BackendError::new(code, "cached terminal error"))
                } else {
                    Ok(())
                }
            })
        }
    }
    struct FailedTerminalInserter(Arc<FailedTerminalSession>);
    impl TextInserter for FailedTerminalInserter {
        fn begin(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
            let session: Arc<dyn TextInsertionSession> = self.0.clone();
            boxed(async { Ok(session) })
        }
    }

    for (retains_cleanup, finish, unknown, permanent) in [
        (true, true, false, false),
        (true, false, false, false),
        (false, true, false, false),
        (false, false, false, false),
        (true, false, true, true),
        (true, true, true, true),
        (true, false, false, true),
    ] {
        let failure_code = if unknown {
            BackendErrorCode::OutcomeUnknown
        } else {
            BackendErrorCode::Platform
        };
        let expect_retry = retains_cleanup && !unknown;
        let data_dir = TestDataDir::new("native-terminal-error");
        let native = Arc::new(FailedTerminalSession {
            retains_cleanup,
            failure_code,
            cancel_fails: AtomicBool::new(true),
            cancels: AtomicU64::new(0),
        });
        let mut deps = BackendDependencies::unsupported();
        deps.host_actions = Arc::new(FakeHost::default());
        deps.credential_store = llm_configured_credentials();
        deps.text_inserter = Arc::new(FailedTerminalInserter(Arc::clone(&native)));
        deps.dictation_engine = Arc::new(crate::testing::FixtureDictationEngine::successful(
            "raw", "final",
        ));
        deps.task_spawner = Arc::new(TokioTaskSpawner);
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            deps,
        )
        .unwrap();
        backend.start().await.unwrap();
        let session_id = backend.start_dictation().await.unwrap();
        let preparation = backend.text_insertions.lock().unwrap()[&session_id].clone();
        let insertion = preparation.await.unwrap();
        if finish {
            let error = backend
                .finish_text_insertion(session_id, "final".into())
                .await
                .unwrap_err();
            assert_eq!(error.code, BackendErrorCode::Platform);
            assert_eq!(
                insertion.terminal.load(Ordering::Acquire),
                if retains_cleanup { 4 } else { 3 }
            );
            assert_eq!(
                backend
                    .text_insertions
                    .lock()
                    .unwrap()
                    .contains_key(&session_id),
                expect_retry
            );
        }
        let cancelled = backend.cancel_dictation(Some(session_id)).await;
        if expect_retry || !finish {
            assert_eq!(cancelled.unwrap_err().code, failure_code);
        } else {
            cancelled.unwrap();
        }
        if unknown {
            // A second caller observes the original lost acknowledgement.
            assert_eq!(insertion.cancel().await.unwrap_err().code, failure_code);
            assert_eq!(native.cancels.load(Ordering::Acquire), 1);
        } else if !retains_cleanup {
            assert_eq!(native.cancels.load(Ordering::Acquire), u64::from(!finish));
        }
        assert_eq!(
            insertion.cleanup_retry_started.load(Ordering::Acquire),
            expect_retry
        );
        assert_eq!(
            backend
                .text_insertions
                .lock()
                .unwrap()
                .contains_key(&session_id),
            expect_retry,
        );
        drop(insertion);
        if expect_retry {
            assert_eq!(
                backend.start_dictation().await.unwrap_err().code,
                BackendErrorCode::Busy
            );
        }
        if !permanent {
            native.cancel_fails.store(false, Ordering::Release);
        }
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while backend
                .text_insertions
                .lock()
                .unwrap()
                .contains_key(&session_id)
            {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("native cleanup must release the prior voice session");
        if permanent {
            assert_eq!(
                native.cancels.load(Ordering::Acquire),
                if unknown { 1 } else { 6 }
            );
        }
        native.cancel_fails.store(false, Ordering::Release);
        let next = backend.start_dictation().await.unwrap();
        backend.cancel_dictation(Some(next)).await.unwrap();
    }
}

#[tokio::test]
async fn identical_clipboard_text_does_not_turn_a_failed_stream_into_a_commit() {
    use crate::testing::{FixtureInsertionAction as Action, FixtureTextInserter};
    for failed in [true, false] {
        let id = SessionId::new();
        let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
        gate.acquire(id, crate::voice_session::VoiceSessionKind::Dictation)
            .unwrap();
        let mut context = DictationContext::default();
        context.insertion.save_streamed_text_to_clipboard = true;
        let target = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
        let native = crate::ports::TextInserter::begin(&target, id, Arc::new(context.clone()))
            .await
            .unwrap();
        let insertion = ActiveTextInsertion::new(
            id,
            native,
            &context,
            Arc::new(TokioTaskSpawner),
            gate.hold_resources(id).unwrap(),
        );
        let text = "fn main() { /* 示例 */ }".to_owned();
        {
            let mut state = insertion.state.lock().unwrap();
            state.stream.typed_text.clone_from(&text);
            if failed {
                state.stream.failed = Some("missing delta".into());
            }
        }
        let outcome = insertion.finish(text.clone()).await;
        if failed {
            assert_eq!(outcome.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
            assert_eq!(target.actions(), [Action::Prepare(id), Action::Cancel(id)]);
        } else {
            assert_eq!(outcome.unwrap(), InsertOutcome::Inserted);
            assert_eq!(
                target.actions(),
                [
                    Action::Prepare(id),
                    Action::Insert {
                        session_id: id,
                        text: String::new()
                    },
                    Action::Copy {
                        session_id: id,
                        text
                    },
                ]
            );
        }
    }
}

#[tokio::test]
async fn cancellation_interrupts_a_native_write_and_unconfirmed_rollback_never_copies() {
    use std::time::Duration;
    #[derive(Default)]
    struct PendingEdit {
        writing: tokio::sync::Notify,
        stop: Arc<tokio::sync::Notify>,
        drained: Arc<AtomicBool>,
    }
    impl TextInsertionSession for PendingEdit {
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            self.writing.notify_one();
            let stop = Arc::clone(&self.stop);
            let drained = Arc::clone(&self.drained);
            boxed(async move {
                stop.notified().await;
                drained.store(true, Ordering::Release);
                Ok(InsertWriteResult { written_chars: 1 })
            })
        }
        fn request_cancel(&self) {
            self.stop.notify_one();
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            assert!(self.drained.load(Ordering::Acquire));
            boxed(async {
                Err(BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    "focus moved",
                ))
            })
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            panic!("unconfirmed rollback must not overwrite a user copy")
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            panic!("unconfirmed rollback must not commit a prefix")
        }
    }
    for cancel in [true, false] {
        let id = SessionId::new();
        let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
        gate.acquire(id, crate::voice_session::VoiceSessionKind::Dictation)
            .unwrap();
        let edit = Arc::new(PendingEdit::default());
        let insertion = ActiveTextInsertion::new(
            id,
            edit.clone(),
            &DictationContext::default(),
            Arc::new(TokioTaskSpawner),
            gate.hold_resources(id).unwrap(),
        );
        let result = if cancel {
            {
                let mut state = insertion.state.lock().unwrap();
                state.stream.push_delta(0, "prefix");
                state.scheduled = true;
            }
            let worker = tokio::spawn(insertion.clone().flush_loop());
            tokio::time::timeout(Duration::from_secs(2), edit.writing.notified())
                .await
                .unwrap();
            let result = tokio::time::timeout(Duration::from_secs(2), insertion.cancel())
                .await
                .unwrap();
            worker.await.unwrap();
            result
        } else {
            edit.drained.store(true, Ordering::Release);
            insertion.state.lock().unwrap().stream.typed_text = "prefix".into();
            insertion.finish("different final".into()).await.map(drop)
        };
        assert_eq!(result.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
        assert_eq!(
            insertion.cancel().await.unwrap_err().code,
            BackendErrorCode::OutcomeUnknown
        );
    }
}

#[tokio::test]
async fn uncertain_stream_or_tail_never_copies_or_recommits() {
    struct LostReply(Arc<Mutex<Vec<&'static str>>>);
    impl TextInsertionSession for LostReply {
        fn supports_streaming(&self) -> bool {
            true
        }
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            self.0.lock().unwrap().push("write");
            boxed(async {
                Err(BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    "native reply lost",
                ))
            })
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.lock().unwrap().push("copy");
            boxed(async { Ok(()) })
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            self.0.lock().unwrap().push("finish");
            boxed(async { Ok(InsertOutcome::Inserted) })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.lock().unwrap().push("cancel");
            boxed(async { Ok(()) })
        }
    }
    for streaming_chunk in [false, true] {
        let log = Arc::new(Mutex::new(Vec::new()));
        let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
        let id = SessionId::new();
        gate.acquire(id, crate::voice_session::VoiceSessionKind::Dictation)
            .unwrap();
        let insertion = ActiveTextInsertion::new(
            id,
            Arc::new(LostReply(log.clone())),
            &DictationContext::default(),
            Arc::new(TokioTaskSpawner),
            gate.hold_resources(id).unwrap(),
        );
        if streaming_chunk {
            insertion
                .state
                .lock()
                .unwrap()
                .stream
                .push_delta(0, "first");
            insertion.clone().flush_loop().await;
        } else {
            insertion.state.lock().unwrap().stream.typed_text = "first".into();
        }
        assert_eq!(
            insertion
                .finish("first and last".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::OutcomeUnknown
        );
        assert_eq!(*log.lock().unwrap(), ["write", "cancel"]);
    }
}

struct CompositionRecorder(Arc<Mutex<Vec<String>>>);
impl TextInsertionSession for CompositionRecorder {
    fn supports_streaming(&self) -> bool {
        false
    }
    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        panic!("composition display must never stream chunks");
    }
    fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        self.0.lock().unwrap().push(format!("update:{text}"));
        boxed(async { Ok(()) })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        self.0.lock().unwrap().push(format!("finish:{text}"));
        boxed(async { Ok(InsertOutcome::Inserted) })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}

fn composition_test_insertion(
    context: &DictationContext,
    log: Arc<Mutex<Vec<String>>>,
) -> Arc<ActiveTextInsertion> {
    let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
    let session_id = SessionId::new();
    gate.acquire(
        session_id,
        crate::voice_session::VoiceSessionKind::Dictation,
    )
    .unwrap();
    ActiveTextInsertion::new(
        session_id,
        Arc::new(CompositionRecorder(log)),
        context,
        Arc::new(TokioTaskSpawner),
        gate.hold_resources(session_id).unwrap(),
    )
}

#[tokio::test]
async fn shutdown_signal_alone_stops_pending_composition_and_final_paste() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut context = DictationContext::default();
    context.insertion.composition_input = true;
    let insertion = composition_test_insertion(&context, log.clone());
    insertion.push_partial("pending".into());
    insertion.request_cancel();
    let result = insertion.finish("late".into()).await;
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn composition_partials_are_replaced_by_the_final_text() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut context = DictationContext::default();
    context.insertion.composition_input = true;
    let insertion = composition_test_insertion(&context, log.clone());
    insertion.push_partial("你".into());
    insertion.push_partial("你好".into());
    assert_eq!(
        insertion.finish("你好。".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    let entries = log.lock().unwrap().clone();
    // Partials may be coalesced or dropped at close, but the final text always comes last
    // and never before an update that was already in flight.
    assert_eq!(entries.last().map(String::as_str), Some("finish:你好。"));
    assert!(entries[..entries.len() - 1]
        .iter()
        .all(|entry| entry == "update:你" || entry == "update:你好"));
}

#[tokio::test]
async fn composition_finalization_uses_polished_text_not_raw_transcript() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut context = DictationContext::default();
    context.insertion.composition_input = true;
    let insertion = composition_test_insertion(&context, log.clone());
    insertion.push_partial("raw transcript".into());

    assert_eq!(
        insertion.finish("polished final".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    let entries = log.lock().unwrap().clone();
    assert_eq!(
        entries.last().map(String::as_str),
        Some("finish:polished final")
    );
    assert!(!entries.iter().any(|entry| entry == "finish:raw transcript"));
}

#[tokio::test]
async fn partial_transcripts_stay_local_unless_composition_is_enabled() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let context = DictationContext::default();
    let insertion = composition_test_insertion(&context, log.clone());
    insertion.push_partial("你好".into());
    assert_eq!(
        insertion.finish("你好。".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    assert_eq!(*log.lock().unwrap(), ["finish:你好。"]);
}

#[tokio::test]
async fn composition_input_disables_streaming_polish_chunks() {
    struct StreamingProbe;
    impl TextInsertionSession for StreamingProbe {
        fn supports_streaming(&self) -> bool {
            true
        }
        fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            panic!("composition sessions must not stream polish chunks");
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn update_composition(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            boxed(async { Ok(InsertOutcome::Inserted) })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
    }

    let mut context = DictationContext::default();
    context.insertion.composition_input = true;
    context.insertion.streaming = true;
    // SendInput would otherwise allow streaming; composition must still win.
    context.insertion.windows_insertion_mode = crate::shared_types::WindowsInsertionMode::SendInput;
    context.polish.mode = crate::types::PolishMode::Formal;
    let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
    let session_id = SessionId::new();
    gate.acquire(
        session_id,
        crate::voice_session::VoiceSessionKind::Dictation,
    )
    .unwrap();
    let insertion = ActiveTextInsertion::new(
        session_id,
        Arc::new(StreamingProbe),
        &context,
        Arc::new(TokioTaskSpawner),
        gate.hold_resources(session_id).unwrap(),
    );
    assert!(context.uses_llm_polisher());
    insertion.push(&crate::types::PolishDelta {
        text: "should not type".into(),
        offset: 0,
        is_final: false,
    });
    assert_eq!(
        insertion.finish("final".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
}

#[tokio::test]
async fn confirmed_stream_survives_a_lost_optional_clipboard_receipt_in_history() {
    assert_native_insertion_lifecycle(
        true,
        NativeInsertionEnd::LoseClipboardAcknowledgement,
        false,
    )
    .await;
}

#[tokio::test(start_paused = true)]
async fn finalization_wakes_the_coalescer_and_never_accepts_late_deltas() {
    use crate::testing::{FixtureInsertionAction, FixtureTextInserter};
    let id = SessionId::new();
    let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
    gate.acquire(id, crate::voice_session::VoiceSessionKind::Dictation)
        .unwrap();
    let host = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let context = DictationContext::default();
    let platform = host.begin(id, Arc::new(context.clone())).await.unwrap();
    let mut insertion = ActiveTextInsertion::new(
        id,
        platform,
        &context,
        Arc::new(TokioTaskSpawner),
        gate.hold_resources(id).unwrap(),
    );
    Arc::get_mut(&mut insertion).unwrap().streaming = true;
    let push = |offset, text: &str| {
        insertion.push(&crate::types::PolishDelta {
            offset,
            text: text.into(),
            is_final: false,
        })
    };
    push(0, "中🙂");
    tokio::task::yield_now().await;
    let start = tokio::time::Instant::now();
    assert_eq!(
        insertion.finish("中🙂尾".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    assert_eq!(
        start.elapsed(),
        std::time::Duration::ZERO,
        "stop must interrupt the pending batch timer"
    );
    push(2, "尾");
    insertion.wait_for_stream_drain().await;
    let written: String = host
        .actions()
        .into_iter()
        .filter_map(|action| match action {
            FixtureInsertionAction::Write { text, .. }
            | FixtureInsertionAction::Insert { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(written, "中🙂尾");
}

#[tokio::test(start_paused = true)]
async fn a_rejected_first_chunk_is_never_sent_again_as_a_final_edit() {
    struct FirstWrite {
        result: Option<BackendErrorCode>,
        calls: Mutex<Vec<String>>,
    }
    impl TextInsertionSession for FirstWrite {
        fn write(
            &self,
            text: String,
        ) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
            self.calls.lock().unwrap().push(format!("write {text}"));
            let result = self.result;
            boxed(async move {
                match result {
                    None => Ok(InsertWriteResult { written_chars: 0 }),
                    Some(code) => Err(BackendError::new(code, "first write stopped")),
                }
            })
        }
        fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
            self.calls.lock().unwrap().push(format!("final {text}"));
            boxed(async { Ok(InsertOutcome::Inserted) })
        }
        fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
            self.calls.lock().unwrap().push(format!("copy {text}"));
            boxed(async { Ok(()) })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.calls.lock().unwrap().push("release".into());
            boxed(async { Ok(()) })
        }
    }
    use BackendErrorCode::{Cancelled, OutcomeUnknown, PermissionDenied, Unsupported};
    for (offset, result) in [
        (0, None),
        (0, Some(Unsupported)),
        (0, Some(Cancelled)),
        (0, Some(PermissionDenied)),
        (0, Some(OutcomeUnknown)),
        (3, None),
    ] {
        let session = SessionId::new();
        let gate = Arc::new(crate::voice_session::VoiceSessionGate::default());
        gate.acquire(session, crate::voice_session::VoiceSessionKind::Dictation)
            .unwrap();
        let native = Arc::new(FirstWrite {
            result,
            calls: Default::default(),
        });
        let mut context = DictationContext::default();
        context.insertion.allow_streaming = true;
        context.insertion.streaming = true;
        context.insertion.composition_input = false;
        context.polish.mode = crate::types::PolishMode::Formal;
        let insertion = ActiveTextInsertion::new(
            session,
            native.clone(),
            &context,
            Arc::new(TokioTaskSpawner),
            gate.hold_resources(session).unwrap(),
        );
        assert!(insertion.streaming);
        insertion.push(&crate::types::PolishDelta {
            offset,
            text: "first".into(),
            is_final: false,
        });
        let outcome = insertion.finish("first and last".into()).await;
        let calls = native.calls.lock().unwrap();
        if offset != 0 {
            assert_eq!(outcome.unwrap(), InsertOutcome::Inserted);
            assert_eq!(*calls, ["final first and last"]);
        } else if let Some(code @ (Cancelled | PermissionDenied | OutcomeUnknown)) = result {
            assert_eq!(outcome.unwrap_err().code, code);
            assert_eq!(*calls, ["write first", "release"]);
        } else {
            assert_eq!(outcome.unwrap(), InsertOutcome::CopiedFallback);
            assert_eq!(*calls, ["write first", "release", "copy first and last"]);
        }
    }
}
