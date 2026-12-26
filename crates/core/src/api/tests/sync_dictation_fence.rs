use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn submitted_dictation_restore_fence_covers_final_history() {
    use crate::cloud_sync_e2ee_documents::{
        parse_sync_documents, DocumentError, RestoreContext, SyncScope,
    };
    use openless_sync_client::types::Revision;
    use std::sync::{atomic::AtomicBool, Condvar};

    struct SubmittedEngine {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    impl DictationEngine for SubmittedEngine {
        fn start(
            &self,
            id: SessionId,
            context: Arc<DictationContext>,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.start(id, context, progress)
        }
        fn stop_recording(&self, _: SessionId) -> BoxFuture<'static, Result<bool, BackendError>> {
            boxed(async { Ok(true) })
        }
        fn finish(
            &self,
            id: SessionId,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            boxed(async move {
                entered.notify_one();
                release.notified().await;
                FakeEngine.finish(id, progress).await
            })
        }
        fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.cancel(id)
        }
    }

    struct TerminalClock {
        block_next: AtomicBool,
        entered: tokio::sync::Notify,
        release: (Mutex<bool>, Condvar),
    }
    impl Clock for TerminalClock {
        fn now_utc(&self) -> jiff::Timestamp {
            if self.block_next.swap(false, Ordering::AcqRel) {
                self.entered.notify_one();
                let (lock, wake) = &self.release;
                let ready = lock.lock().unwrap();
                let (_ready, timeout) = wake
                    .wait_timeout_while(ready, std::time::Duration::from_secs(5), |ready| !*ready)
                    .unwrap();
                assert!(
                    !timeout.timed_out(),
                    "terminal history test barrier timed out"
                );
            }
            jiff::Timestamp::now()
        }
        fn today_local(&self) -> jiff::civil::Date {
            jiff::tz::Offset::UTC
                .to_datetime(jiff::Timestamp::now())
                .date()
        }
    }

    let data = TestDataDir::new("submitted-restore-fence");
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let clock = Arc::new(TerminalClock {
        block_next: AtomicBool::new(false),
        entered: tokio::sync::Notify::new(),
        release: (Mutex::new(false), Condvar::new()),
    });
    let mut backend = backend_with_dictation_engine(
        data.path().into(),
        Arc::new(SubmittedEngine {
            entered: entered.clone(),
            release: release.clone(),
        }),
    );
    backend.clock = clock.clone();
    backend.history.attach_clock(clock.clone());
    let backend = Arc::new(backend);
    backend.start().await.unwrap();
    let id = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            ..Default::default()
        })
        .await
        .unwrap();
    let stopping = tokio::spawn({
        let backend = backend.clone();
        async move { backend.stop_dictation_session(id).await }
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), entered.notified())
        .await
        .unwrap();
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    assert_eq!(backend.snapshot().processing_dictations.len(), 1);

    let store = backend.local_migration_store.as_ref().unwrap();
    let device = store.device();
    let documents = parse_sync_documents(
        &serde_json::to_vec(&serde_json::json!({
            "schemaVersion":1, "exportedAt":"2026-11-23T00:00:00Z", "sourceDevice":device,
            "documents":[], "tombstones":[]
        }))
        .unwrap(),
        Revision::new(0),
    )
    .unwrap();
    let scope = SyncScope {
        service_origin: "https://sync.example.test".into(),
        owner_github_id: "42".into(),
        vault_id: uuid::Uuid::new_v4().to_string(),
        key_id: uuid::Uuid::new_v4().to_string(),
        device_id: store.device().id.clone(),
    };
    let context = || RestoreContext {
        scope: scope.clone(),
        operation_id: uuid::Uuid::new_v4().to_string(),
        observed_revision: Revision::new(0),
        local_generation: store.generation().unwrap(),
        target_device: store.device(),
    };
    assert_eq!(
        store
            .restore_scope(documents.clone(), context())
            .await
            .unwrap_err(),
        DocumentError::RuntimeBusy
    );

    backend.delete_history(&id.to_string()).unwrap();
    clock.block_next.store(true, Ordering::Release);
    release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(3), clock.entered.notified())
        .await
        .unwrap();
    let snapshot = backend.snapshot();
    assert_eq!(snapshot.dictation.phase, DictationPhase::Idle);
    assert!(snapshot.processing_dictations.is_empty());
    let terminal_voice_idle = backend.voice_sessions.runtime_restore_idle();
    let terminal_restore = store.restore_scope(documents, context()).await;
    *clock.release.0.lock().unwrap() = true;
    clock.release.1.notify_all();
    stopping.await.unwrap().unwrap();
    assert!(
        !terminal_voice_idle,
        "terminal history still owns the voice lease"
    );
    assert_eq!(terminal_restore.unwrap_err(), DocumentError::RuntimeBusy);
    assert!(backend.voice_sessions.runtime_restore_idle());
    assert!(backend
        .list_history()
        .unwrap()
        .iter()
        .any(|row| row.id == id.to_string() && row.final_text == "polished"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_metadata_anomaly_does_not_block_dictation_while_active_restore_still_fences() {
    use crate::cloud_sync_e2ee_documents::{
        parse_sync_documents, DocumentError, RestoreContext, SyncScope,
    };
    use openless_sync_client::types::Revision;

    struct NoopEffects;
    impl crate::config::RestoreRuntimeEffects for NoopEffects {
        fn apply_target(
            &self,
            _: crate::shared_types::UserPreferences,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
    }

    struct SyncTestCredentials {
        gate: Mutex<Option<Arc<crate::cloud_sync_e2ee_store::SyncWriteGate>>>,
        secrets: Mutex<HashMap<String, SecretValue>>,
    }
    impl CredentialStore for SyncTestCredentials {
        fn bind_sync_gate(
            &self,
            gate: Arc<crate::cloud_sync_e2ee_store::SyncWriteGate>,
        ) -> Result<(), BackendError> {
            *self.gate.lock().unwrap() = Some(gate);
            Ok(())
        }
        fn status(
            &self,
            _: UserPreferences,
        ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
            boxed(async { Ok(CredentialsStatus::default()) })
        }
        fn read(
            &self,
            _: crate::credentials::CredentialKey,
        ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
            boxed(async { Ok(None) })
        }
        fn write(
            &self,
            _: crate::credentials::CredentialKey,
            _: SecretValue,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn remove(
            &self,
            _: crate::credentials::CredentialKey,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn export_sync_credentials_readonly(
            &self,
        ) -> BoxFuture<'static, Result<crate::credentials::SyncCredentials, BackendError>> {
            boxed(async {
                Ok(crate::credentials::SyncCredentials {
                    channels: vec![],
                    credentials: vec![],
                })
            })
        }
        fn export_sync_credentials(
            &self,
            _: &crate::cloud_sync_e2ee_store::ExclusivePermit,
        ) -> BoxFuture<'static, Result<crate::credentials::SyncCredentials, BackendError>> {
            boxed(async {
                Ok(crate::credentials::SyncCredentials {
                    channels: vec![],
                    credentials: vec![],
                })
            })
        }
        fn replace_sync_credentials(
            &self,
            _: crate::credentials::SyncCredentials,
            _: &crate::cloud_sync_e2ee_store::ExclusivePermit,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn read_sync_secret(
            &self,
            account: crate::credentials::SyncSecretAccount,
        ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
            let value = self.secrets.lock().unwrap().get(account.as_str()).cloned();
            boxed(async move { Ok(value) })
        }
        fn write_sync_secret(
            &self,
            account: crate::credentials::SyncSecretAccount,
            value: SecretValue,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.secrets
                .lock()
                .unwrap()
                .insert(account.as_str().to_string(), value);
            boxed(async { Ok(()) })
        }
    }

    let data = TestDataDir::new("sync-anomaly-dictation");
    // Seed a corrupt generation.json (no live restore journal) before backend construction.
    let sync_dir = data.path().join("encrypted-sync");
    crate::fs_ops::create_dir_all(&sync_dir).unwrap();
    crate::fs_ops::write(sync_dir.join("generation.json"), b"{corrupt-json").unwrap();

    let mut deps = BackendDependencies::unsupported();
    deps.dictation_engine = Arc::new(FakeEngine);
    deps.credential_store = Arc::new(SyncTestCredentials {
        gate: Mutex::new(None),
        secrets: Mutex::new(HashMap::new()),
    });
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data.path().into(),
                ..BackendConfig::default()
            },
            deps,
        )
        .unwrap(),
    );
    backend
        .bind_restore_runtime_effects(Arc::new(NoopEffects))
        .unwrap();
    backend.start().await.unwrap();
    backend.ensure_runtime_ready().unwrap();

    let report = backend.local_sync_recovery_report().unwrap();
    assert!(report.sync_fenced);
    assert!(report.local_runtime_available);
    assert!(report.local_editing_available);

    // Full dictation + final history persistence must succeed even while sync is fenced.
    let session = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            ..Default::default()
        })
        .await
        .unwrap();
    backend.stop_dictation_session(session).await.unwrap();
    assert!(backend
        .list_history()
        .unwrap()
        .iter()
        .any(|row| row.id == session.to_string() && row.final_text == "polished"));

    // Quarantine and explicitly reconcile so normal atomic restore fencing can be verified.
    let record = backend
        .quarantine_local_sync_recovery()
        .await
        .unwrap()
        .active_quarantine
        .unwrap();
    backend
        .accept_quarantined_local_state(&record.quarantine_id)
        .await
        .unwrap();
    assert!(!backend.local_sync_recovery_report().unwrap().sync_fenced);

    // Active dictation must still reject concurrent atomic restore with RuntimeBusy.
    let active = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            ..Default::default()
        })
        .await
        .unwrap();
    let store = backend.local_migration_store.as_ref().unwrap();
    let device = store.device();
    let documents = parse_sync_documents(
        &serde_json::to_vec(&serde_json::json!({
            "schemaVersion":1, "exportedAt":"2026-12-25T00:00:00Z", "sourceDevice":device,
            "documents":[], "tombstones":[]
        }))
        .unwrap(),
        Revision::new(0),
    )
    .unwrap();
    let scope = SyncScope {
        service_origin: "https://sync.example.test".into(),
        owner_github_id: "42".into(),
        vault_id: uuid::Uuid::new_v4().to_string(),
        key_id: uuid::Uuid::new_v4().to_string(),
        device_id: store.device().id.clone(),
    };
    let context = RestoreContext {
        scope,
        operation_id: uuid::Uuid::new_v4().to_string(),
        observed_revision: Revision::new(0),
        local_generation: store.generation().unwrap(),
        target_device: store.device(),
    };
    assert_eq!(
        store.restore_scope(documents, context).await.unwrap_err(),
        DocumentError::RuntimeBusy
    );
    backend.stop_dictation_session(active).await.unwrap();
}
