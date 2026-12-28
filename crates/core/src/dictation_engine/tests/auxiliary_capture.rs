use super::*;

#[tokio::test]
async fn auxiliary_capture_propagates_cancel_into_blocked_recorder_start() {
    struct HandshakeRecorder {
        starts: Arc<AtomicUsize>,
        stops: Arc<AtomicUsize>,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        observed_before_cancel: Arc<AtomicBool>,
        observed_after_release: Arc<AtomicBool>,
        return_ok_after_cancel: bool,
    }

    impl AudioRecorder for HandshakeRecorder {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _consumer: Arc<dyn AudioConsumer>,
            progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            self.starts.fetch_add(1, Ordering::AcqRel);
            let stops = Arc::clone(&self.stops);
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            let observed_before_cancel = Arc::clone(&self.observed_before_cancel);
            let observed_after_release = Arc::clone(&self.observed_after_release);
            let return_ok_after_cancel = self.return_ok_after_cancel;
            Box::pin(async move {
                observed_before_cancel.store(progress.startup_cancelled(), Ordering::Release);
                entered.notify_one();
                release.notified().await;
                let cancelled = progress.startup_cancelled();
                observed_after_release.store(cancelled, Ordering::Release);
                if cancelled && !return_ok_after_cancel {
                    return Err(cancelled_error("recorder observed startup cancel"));
                }
                Ok(Box::new(FixtureRecording {
                    stops,
                    archive: Arc::new(FixtureArchive {
                        available: AtomicBool::new(false),
                        discards: Arc::new(AtomicUsize::new(0)),
                        pcm: Vec::new(),
                    }),
                }) as Box<dyn ActiveRecording>)
            })
        }
    }

    struct ToggleCancelProgress {
        cancelled: Arc<AtomicBool>,
    }

    impl RecordingProgressSink for ToggleCancelProgress {
        fn startup_cancelled(&self) -> bool {
            self.cancelled.load(Ordering::Acquire)
        }

        fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
            Ok(())
        }
    }

    for voice_mode in [true, false] {
        for cancel_via_token in [true, false] {
            for return_ok_after_cancel in [false, true] {
                let starts = Arc::new(AtomicUsize::new(0));
                let stops = Arc::new(AtomicUsize::new(0));
                let entered = Arc::new(tokio::sync::Notify::new());
                let release = Arc::new(tokio::sync::Notify::new());
                let observed_before_cancel = Arc::new(AtomicBool::new(true));
                let observed_after_release = Arc::new(AtomicBool::new(false));
                let inner_cancelled = Arc::new(AtomicBool::new(false));
                let transcription_starts = Arc::new(AtomicUsize::new(0));
                let engine = PipelineDictationEngine::new(
                    Arc::new(HandshakeRecorder {
                        starts: Arc::clone(&starts),
                        stops: Arc::clone(&stops),
                        entered: Arc::clone(&entered),
                        release: Arc::clone(&release),
                        observed_before_cancel: Arc::clone(&observed_before_cancel),
                        observed_after_release: Arc::clone(&observed_after_release),
                        return_ok_after_cancel,
                    }),
                    Arc::new(FixtureTranscriber {
                        session: Arc::new(FixtureTranscriptionSession {
                            pcm: Arc::new(Mutex::new(Vec::new())),
                            cancels: Arc::new(AtomicUsize::new(0)),
                            finish_entered: None,
                            finish_release: None,
                        }),
                        starts: Arc::clone(&transcription_starts),
                    }),
                    noop_polisher(),
                );
                let cancel = crate::CancellationToken::new();
                let progress: Arc<dyn RecordingProgressSink> =
                    Arc::new(ToggleCancelProgress {
                        cancelled: Arc::clone(&inner_cancelled),
                    });
                let mut context = (*raw_dictation_context()).clone();
                context.recording.transcribe_after_stop = false;
                let context = Arc::new(context);
                let entered_wait = entered.notified();
                tokio::pin!(entered_wait);
                let start: BoxFuture<'static, Result<(), BackendError>> = if voice_mode {
                    let fut = engine.start_voice_capture(
                        SessionId::new(),
                        context,
                        Arc::new(DiscardTextStream),
                        progress,
                        cancel.clone(),
                    );
                    Box::pin(async move { fut.await.map(|_| ()) })
                } else {
                    let fut = engine.start_audio_capture(
                        SessionId::new(),
                        context,
                        progress,
                        cancel.clone(),
                    );
                    Box::pin(async move { fut.await.map(|_| ()) })
                };
                tokio::pin!(start);

                tokio::select! {
                    _ = &mut entered_wait => {}
                    result = &mut start => panic!(
                        "capture finished before entering recorder.start: voice={voice_mode} token={cancel_via_token} ok={return_ok_after_cancel} result={result:?}"
                    ),
                }
                assert!(
                    !observed_before_cancel.load(Ordering::Acquire),
                    "startup_cancelled must start false: voice={voice_mode} token={cancel_via_token}"
                );
                if cancel_via_token {
                    cancel.cancel();
                } else {
                    inner_cancelled.store(true, Ordering::Release);
                }
                release.notify_one();

                let error = start.await.expect_err(
                    "cancelled startup must fail with Cancelled",
                );
                assert_eq!(error.code, BackendErrorCode::Cancelled);
                assert_eq!(starts.load(Ordering::Acquire), 1);
                assert!(
                    observed_after_release.load(Ordering::Acquire),
                    "recorder.start must observe merged startup_cancelled: voice={voice_mode} token={cancel_via_token} ok={return_ok_after_cancel}"
                );
                assert_eq!(
                    stops.load(Ordering::Acquire),
                    usize::from(return_ok_after_cancel),
                    "post-start release must run iff recorder returned Ok: voice={voice_mode} token={cancel_via_token} ok={return_ok_after_cancel}"
                );
                assert_eq!(transcription_starts.load(Ordering::Acquire), 0);
            }
        }
    }
}

#[tokio::test]
async fn auxiliary_capture_aborts_before_recorder_when_inner_progress_already_cancelled() {
    struct CountingRecorder(Arc<AtomicUsize>);
    impl AudioRecorder for CountingRecorder {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _consumer: Arc<dyn AudioConsumer>,
            _progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            self.0.fetch_add(1, Ordering::AcqRel);
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Internal,
                    "recorder.start must not be called when already cancelled",
                ))
            })
        }
    }
    struct AlreadyCancelledProgress;
    impl RecordingProgressSink for AlreadyCancelledProgress {
        fn startup_cancelled(&self) -> bool {
            true
        }
        fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
            Ok(())
        }
    }

    for voice_mode in [true, false] {
        let starts = Arc::new(AtomicUsize::new(0));
        let engine = PipelineDictationEngine::new(
            Arc::new(CountingRecorder(Arc::clone(&starts))),
            Arc::new(FixtureTranscriber {
                session: Arc::new(FixtureTranscriptionSession {
                    pcm: Arc::new(Mutex::new(Vec::new())),
                    cancels: Arc::new(AtomicUsize::new(0)),
                    finish_entered: None,
                    finish_release: None,
                }),
                starts: Arc::new(AtomicUsize::new(0)),
            }),
            noop_polisher(),
        );
        let error = if voice_mode {
            engine
                .start_voice_capture(
                    SessionId::new(),
                    raw_dictation_context(),
                    Arc::new(DiscardTextStream),
                    Arc::new(AlreadyCancelledProgress),
                    crate::CancellationToken::new(),
                )
                .await
                .err()
        } else {
            engine
                .start_audio_capture(
                    SessionId::new(),
                    raw_dictation_context(),
                    Arc::new(AlreadyCancelledProgress),
                    crate::CancellationToken::new(),
                )
                .await
                .err()
        }
        .expect("already-cancelled progress must abort startup");
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert_eq!(starts.load(Ordering::Acquire), 0);
    }
}

#[tokio::test]
async fn auxiliary_capture_forwards_recording_progress_events_and_errors() {
    #[derive(Default)]
    struct CapturingProgress {
        calls: Mutex<Vec<String>>,
    }
    impl RecordingProgressSink for CapturingProgress {
        fn publish_level(&self, elapsed_ms: u64, level: f32) -> Result<(), BackendError> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("publish_level:{elapsed_ms}:{level}"));
            Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "level error",
            ))
        }
        fn publish(&self, event: crate::ports::RecordingEvent) -> Result<(), BackendError> {
            match event {
                crate::ports::RecordingEvent::Level { elapsed_ms, level } => {
                    self.calls
                        .lock()
                        .unwrap()
                        .push(format!("level:{elapsed_ms}:{level}"));
                    Ok(())
                }
                crate::ports::RecordingEvent::SmartMic(_) => Ok(()),
                crate::ports::RecordingEvent::LimitReached => {
                    self.calls.lock().unwrap().push("limit".into());
                    Err(BackendError::new(BackendErrorCode::Platform, "limit error"))
                }
                crate::ports::RecordingEvent::Fatal(error) => {
                    self.calls
                        .lock()
                        .unwrap()
                        .push(format!("fatal:{:?}:{}", error.code, error.message));
                    Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "fatal ack error",
                    ))
                }
            }
        }
    }
    struct ProbingRecorder;
    impl AudioRecorder for ProbingRecorder {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _consumer: Arc<dyn AudioConsumer>,
            progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            Box::pin(async move {
                let level_err = progress.publish_level(25, 0.75).unwrap_err();
                assert_eq!(level_err.code, BackendErrorCode::InvalidState);
                assert_eq!(level_err.message, "level error");

                progress
                    .publish(crate::ports::RecordingEvent::Level {
                        elapsed_ms: 50,
                        level: 0.5,
                    })
                    .unwrap();

                let limit_err = progress
                    .publish(crate::ports::RecordingEvent::LimitReached)
                    .unwrap_err();
                assert_eq!(limit_err.code, BackendErrorCode::Platform);
                assert_eq!(limit_err.message, "limit error");

                let fatal_err = progress
                    .publish(crate::ports::RecordingEvent::Fatal(BackendError::new(
                        BackendErrorCode::Provider,
                        "fatal detail",
                    )))
                    .unwrap_err();
                assert_eq!(fatal_err.code, BackendErrorCode::Busy);
                assert_eq!(fatal_err.message, "fatal ack error");

                Ok(Box::new(FixtureRecording {
                    stops: Arc::new(AtomicUsize::new(0)),
                    archive: Arc::new(FixtureArchive {
                        available: AtomicBool::new(false),
                        discards: Arc::new(AtomicUsize::new(0)),
                        pcm: Vec::new(),
                    }),
                }) as Box<dyn ActiveRecording>)
            })
        }
    }

    for voice_mode in [true, false] {
        let progress = Arc::new(CapturingProgress::default());
        let engine = PipelineDictationEngine::new(
            Arc::new(ProbingRecorder),
            Arc::new(FixtureTranscriber {
                session: Arc::new(FixtureTranscriptionSession {
                    pcm: Arc::new(Mutex::new(Vec::new())),
                    cancels: Arc::new(AtomicUsize::new(0)),
                    finish_entered: None,
                    finish_release: None,
                }),
                starts: Arc::new(AtomicUsize::new(0)),
            }),
            noop_polisher(),
        );
        let mut context = (*raw_dictation_context()).clone();
        context.recording.transcribe_after_stop = true;
        let context = Arc::new(context);
        if voice_mode {
            let capture = engine
                .start_voice_capture(
                    SessionId::new(),
                    context,
                    Arc::new(DiscardTextStream),
                    Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
                    crate::CancellationToken::new(),
                )
                .await
                .unwrap();
            capture.recording.stop().await.unwrap();
            let _ = capture.transcription.cancel().await;
        } else {
            let capture = engine
                .start_audio_capture(
                    SessionId::new(),
                    context,
                    Arc::clone(&progress) as Arc<dyn RecordingProgressSink>,
                    crate::CancellationToken::new(),
                )
                .await
                .unwrap();
            capture.recording.stop().await.unwrap();
        }
        assert_eq!(
            *progress.calls.lock().unwrap(),
            vec![
                "publish_level:25:0.75",
                "level:50:0.5",
                "limit",
                "fatal:Provider:fatal detail",
            ]
        );
    }
}
