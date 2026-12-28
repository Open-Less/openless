use crate::{
    config::RestoreRuntimeEffects,
    credentials::{
        CredentialKey, CredentialStore, SecretValue, SyncCredentials, SyncSecretAccount,
    },
    local_store::{ExclusivePermit, SyncWriteGate},
    testing::TestDataDir,
    BackendConfig, BackendDependencies, BackendError, CredentialsStatus, OpenLessBackend,
    UserPreferences,
};
use futures_util::future::BoxFuture;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

type Reply<T> = BoxFuture<'static, Result<T, BackendError>>;
fn ok<T: Send + 'static>(value: T) -> Reply<T> {
    Box::pin(async move { Ok(value) })
}

#[derive(Default)]
pub(super) struct Protected {
    gate: OnceLock<Arc<SyncWriteGate>>,
    pub(super) fail_remove: std::sync::atomic::AtomicBool,
    pub(super) secrets: Mutex<HashMap<String, SecretValue>>,
    pub(super) providers: Mutex<Option<SyncCredentials>>,
}

impl CredentialStore for Protected {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        assert!(Arc::ptr_eq(self.gate.get_or_init(|| gate.clone()), &gate));
        Ok(())
    }
    fn status(&self, _: UserPreferences) -> Reply<CredentialsStatus> {
        ok(CredentialsStatus::default())
    }
    fn read(&self, key: CredentialKey) -> Reply<Option<SecretValue>> {
        if key.namespace == crate::credentials::CredentialNamespace::Marketplace
            && key.account == crate::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
        {
            return ok(self.secrets.lock().get(&key.account).cloned());
        }
        ok(None)
    }
    fn write(&self, _: CredentialKey, _: SecretValue) -> Reply<()> {
        panic!("use the protected port")
    }
    fn remove(&self, _: CredentialKey) -> Reply<()> {
        panic!("use the protected port")
    }
    fn read_sync_secret(&self, key: SyncSecretAccount) -> Reply<Option<SecretValue>> {
        ok(self.secrets.lock().get(key.as_str()).cloned())
    }
    fn write_sync_secret(&self, key: SyncSecretAccount, value: SecretValue) -> Reply<()> {
        self.secrets.lock().insert(key.as_str().to_owned(), value);
        ok(())
    }
    fn remove_sync_secret(&self, key: SyncSecretAccount) -> Reply<()> {
        if key.as_str() == "sync.dav_password"
            && self
                .fail_remove
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Box::pin(async {
                Err(BackendError::new(
                    crate::BackendErrorCode::Persistence,
                    "fixture failure",
                ))
            });
        }
        self.secrets.lock().remove(key.as_str());
        ok(())
    }
    fn export_sync_credentials_readonly(&self) -> Reply<SyncCredentials> {
        ok(self.providers.lock().clone().unwrap_or(SyncCredentials {
            channels: vec![],
            credentials: vec![],
        }))
    }
    fn export_sync_credentials(&self, permit: &ExclusivePermit) -> Reply<SyncCredentials> {
        assert!(permit.belongs_to(self.gate.get().unwrap()));
        self.export_sync_credentials_readonly()
    }
    fn replace_sync_credentials(
        &self,
        providers: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> Reply<()> {
        assert!(permit.belongs_to(self.gate.get().unwrap()));
        providers.validate().unwrap();
        *self.providers.lock() = Some(providers);
        ok(())
    }
}

struct Runtime;
impl RestoreRuntimeEffects for Runtime {
    fn apply_target(&self, _: UserPreferences) -> Reply<()> {
        ok(())
    }
}

pub(super) struct Device {
    pub(super) backend: OpenLessBackend,
    pub(super) credentials: Arc<Protected>,
    pub(super) dir: TestDataDir,
}

impl Device {
    pub(super) async fn new() -> Self {
        let dir = TestDataDir::new("dav-device");
        let credentials = Arc::new(Protected::default());
        let backend = Self::open(&dir, &credentials).await;
        Self {
            backend,
            credentials,
            dir,
        }
    }

    pub(super) async fn reopen(&self) -> OpenLessBackend {
        Self::open(&self.dir, &self.credentials).await
    }

    async fn open(dir: &TestDataDir, credentials: &Arc<Protected>) -> OpenLessBackend {
        let mut deps = BackendDependencies::unsupported();
        deps.credential_store = credentials.clone();
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.path().into(),
                ..Default::default()
            },
            deps,
        )
        .unwrap();
        backend
            .bind_restore_runtime_effects(Arc::new(Runtime))
            .unwrap();
        backend.start().await.unwrap();
        backend
    }
}
