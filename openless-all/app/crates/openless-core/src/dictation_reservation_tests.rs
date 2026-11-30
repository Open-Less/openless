// Included by api::tests: real Core reservations, no native microphone.
struct ReservationObservedEngine {
    bound: Arc<Mutex<Option<SessionId>>>,
    starts: Arc<std::sync::atomic::AtomicUsize>,
}
impl DictationEngine for ReservationObservedEngine {
    fn start(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        assert_eq!(
            *self.bound.lock().unwrap(),
            Some(id),
            "host must bind before even synchronous engine.start"
        );
        self.starts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        FakeEngine.start(id, context, progress)
    }
    fn finish(
        &self,
        id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        FakeEngine.finish(id, progress)
    }
    fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        FakeEngine.cancel(id)
    }
}
fn reservation_observer_backend() -> (
    TestBackend,
    Arc<Mutex<Option<SessionId>>>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let dir = TestDataDir::new("reservation-observer");
    let bound = Arc::new(Mutex::new(None));
    let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().to_path_buf(),
            ..Default::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            task_spawner: Arc::new(TokioTaskSpawner),
            dictation_engine: Arc::new(ReservationObservedEngine {
                bound: bound.clone(),
                starts: starts.clone(),
            }),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    (
        TestBackend {
            backend,
            _data_dir: dir,
        },
        bound,
        starts,
    )
}
#[tokio::test]
async fn reservation_observer_precedes_immediately_ready_engine_start() {
    let (b, bound, starts) = reservation_observer_backend();
    b.start().await.unwrap();
    let id = b
        .start_dictation_with_reservation_observer(
            DictationStartOptions {
                insert_text: false,
                ..Default::default()
            },
            |id| {
                assert_eq!(b.snapshot().dictation.session_id, Some(id));
                assert_eq!(b.snapshot().dictation.phase, DictationPhase::Starting);
                assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 0);
                *bound.lock().unwrap() = Some(id);
                Ok(())
            },
        )
        .await
        .unwrap();
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(b.snapshot().dictation.session_id, Some(id));
    b.cancel_dictation(Some(id)).await.unwrap();
}
#[tokio::test]
async fn reservation_observer_rejection_never_starts_engine_and_releases_busy() {
    let (b, bound, starts) = reservation_observer_backend();
    b.start().await.unwrap();
    let error = b
        .start_dictation_with_reservation_observer(DictationStartOptions::default(), |_| {
            Err(BackendError::new(
                BackendErrorCode::PermissionDenied,
                "fixture admission revoked",
            ))
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::PermissionDenied);
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(b.snapshot().dictation.session_id, None);
    assert!(b.list_history().unwrap().is_empty());
    let id = b
        .start_dictation_with_reservation_observer(DictationStartOptions::default(), |id| {
            *bound.lock().unwrap() = Some(id);
            Ok(())
        })
        .await
        .unwrap();
    b.cancel_dictation(Some(id)).await.unwrap();
}
#[tokio::test]
async fn reservation_observer_busy_does_not_bind_or_cancel_another_session() {
    let (b, bound, _) = reservation_observer_backend();
    b.start().await.unwrap();
    let id = b
        .start_dictation_with_reservation_observer(DictationStartOptions::default(), |id| {
            *bound.lock().unwrap() = Some(id);
            Ok(())
        })
        .await
        .unwrap();
    let error = b
        .start_dictation_with_reservation_observer(DictationStartOptions::default(), |_| {
            panic!("busy start must not invoke observer")
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert_eq!(b.snapshot().dictation.session_id, Some(id));
    b.cancel_dictation(Some(id)).await.unwrap();
}
#[tokio::test]
async fn reservation_observer_panic_is_contained_and_reservation_is_retired() {
    let (b, _, starts) = reservation_observer_backend();
    b.start().await.unwrap();
    let error = b
        .start_dictation_with_reservation_observer(DictationStartOptions::default(), |_| {
            panic!("fixture observer panic")
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Platform);
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(b.snapshot().dictation.session_id, None);
    assert!(b.list_history().unwrap().is_empty());
}
