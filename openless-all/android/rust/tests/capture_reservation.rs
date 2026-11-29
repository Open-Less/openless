//! Cross-module ordering: real Core reservations + the native admission registry.
//! Only the recording engine is a test double; no Android/JNI/microphone is used.
use futures_util::future::BoxFuture;
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, DictationContext,
    DictationEngine, DictationStartOptions, EngineFailure, EngineProgressSink, EngineResult,
    HostAction, HostActions, OpenLessBackend, SessionId,
};
use openless_lib::capture_lease::*;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

struct NoPlatformEffects;
impl HostActions for NoPlatformEffects {
    fn request(&self, _: HostAction) -> Result<(), BackendError> {
        Ok(())
    }
}
struct CheckingEngine {
    registry: Arc<CaptureLeaseRegistry>,
    evidence: LiveEvidence,
    starts: Arc<AtomicUsize>,
}
impl DictationEngine for CheckingEngine {
    fn start(
        &self,
        id: SessionId,
        _: Arc<DictationContext>,
        _: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.registry.authorize(id, Instant::now(), self.evidence);
        if result.is_ok() {
            self.starts.fetch_add(1, Ordering::SeqCst);
        }
        Box::pin(async move { result })
    }
    fn finish(
        &self,
        _: SessionId,
        _: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        panic!("fixture must not transcribe or finalize audio")
    }
    fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}
struct Fixture {
    backend: OpenLessBackend,
    registry: Arc<CaptureLeaseRegistry>,
    starts: Arc<AtomicUsize>,
    admission: AdmissionId,
    root: PathBuf,
}
impl Fixture {
    async fn new(origin: CaptureOrigin, promoted: bool) -> Self {
        let root =
            std::env::temp_dir().join(format!("native-admission-fixture-{}", SessionId::new()));
        let registry = Arc::new(CaptureLeaseRegistry::new());
        let owner = OwnerEvidence {
            origin,
            owner_generation: 1,
            target_epoch: 0,
            active: true,
            visible_resumed: origin == CaptureOrigin::Main,
            window_attached: origin == CaptureOrigin::Overlay,
        };
        registry.set_permission(1, true).unwrap();
        registry.set_owner(owner).unwrap();
        let admission = registry
            .begin(
                UserAction {
                    origin,
                    request_id: 1,
                    owner_generation: 1,
                    target_epoch: 0,
                    permission_epoch: 1,
                    action_id: 1,
                },
                Instant::now(),
                Duration::from_secs(10),
            )
            .unwrap();
        if promoted {
            registry
                .promoted(
                    PromotionReceipt {
                        admission_id: admission,
                        origin,
                        request_id: 1,
                        owner_generation: 1,
                        target_epoch: 0,
                        permission_epoch: 1,
                        service_generation: 1,
                    },
                    Instant::now(),
                )
                .unwrap();
        }
        let starts = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(CheckingEngine {
            registry: registry.clone(),
            evidence: LiveEvidence {
                owner,
                permission_epoch: 1,
                permission_granted: true,
                promoted_service_generation: promoted.then_some(1),
            },
            starts: starts.clone(),
        });
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: root.clone(),
                cache_dir: root.join("cache"),
                platform_profile: openless_core::PlatformProfile::android(cfg!(target_arch = "aarch64"))
                    .with_capabilities(Default::default()),
                ..Default::default()
            },
            BackendDependencies {
                host_actions: Arc::new(NoPlatformEffects),
                dictation_engine: engine,
                credential_store: Arc::new(
                    openless_core::credentials::InMemoryCredentialStore::default(),
                ),
                task_spawner: Arc::new(openless_core::TokioTaskSpawner),
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap();
        backend.start().await.unwrap();
        Self {
            backend,
            registry,
            starts,
            admission,
            root,
        }
    }
    fn options() -> DictationStartOptions {
        DictationStartOptions {
            insert_text: false,
            ..Default::default()
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Only a unique fixture-owned directory, never the application's data root.
        if self
            .root
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("native-admission-fixture-"))
        {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}
#[tokio::test]
async fn actual_core_session_is_bound_before_synchronous_engine_authorization() {
    for (origin, promoted) in [
        (CaptureOrigin::Main, false),
        (CaptureOrigin::Ime, true),
        (CaptureOrigin::Overlay, true),
    ] {
        let f = Fixture::new(origin, promoted).await;
        let id = f
            .backend
            .start_dictation_with_reservation_observer(Fixture::options(), |id| {
                f.registry.bind(f.admission, id, Instant::now())
            })
            .await
            .unwrap();
        assert_eq!(f.registry.identity(id).unwrap().admission_id, f.admission);
        assert_eq!(f.starts.load(Ordering::SeqCst), 1);
        f.backend.cancel_dictation(Some(id)).await.unwrap();
        // Test engine owns no native resources; do not infer this from a real Core terminal event.
        f.registry
            .settle_start_without_native_capture(f.admission, id)
            .unwrap();
    }
}
#[tokio::test]
async fn unpromoted_overlay_never_reaches_engine_and_unbound_fgs_can_retire() {
    let f = Fixture::new(CaptureOrigin::Overlay, false).await;
    let error = f
        .backend
        .start_dictation_with_reservation_observer(Fixture::options(), |id| {
            f.registry.bind(f.admission, id, Instant::now())
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::PermissionDenied);
    assert_eq!(f.starts.load(Ordering::SeqCst), 0);
    assert!(f.backend.snapshot().dictation.session_id.is_none());
    assert!(f
        .registry
        .abandon_unbound(f.admission)
        .unwrap()
        .identity
        .session_id
        .is_none());
}
#[tokio::test]
async fn revocation_after_binding_is_rechecked_by_the_actual_engine_boundary() {
    let f = Fixture::new(CaptureOrigin::Main, false).await;
    let mut bound = None;
    let error = f
        .backend
        .start_dictation_with_reservation_observer(Fixture::options(), |id| {
            f.registry.bind(f.admission, id, Instant::now())?;
            bound = Some(id);
            let revoked = f.registry.set_permission(2, false)?;
            assert_eq!(revoked[0].session_to_cancel, Some(id));
            Ok(())
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::PermissionDenied);
    assert_eq!(f.starts.load(Ordering::SeqCst), 0);
    f.registry
        .settle_start_without_native_capture(f.admission, bound.unwrap())
        .unwrap();
}
