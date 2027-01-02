use openless_credentials_contract::*;
use openless_lifecycle_contract::Clock;
use openless_values::{BoxFuture, LocationId, MonotonicTick, WallTimestamp};
use std::{
    path::Path,
    sync::{Arc, OnceLock, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn now() -> MonotonicTick {
    static START: OnceLock<Instant> = OnceLock::new();
    MonotonicTick(START.get_or_init(Instant::now).elapsed().as_nanos() as u64)
}
pub struct SystemClock;
impl Clock for SystemClock {
    fn monotonic(&self) -> MonotonicTick {
        now()
    }
    fn wall_time(&self) -> WallTimestamp {
        WallTimestamp(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|time| time.as_millis() as i64)
                .unwrap_or_else(|e| -(e.duration().as_millis() as i64)),
        )
    }
    fn sleep_until(&self, deadline: MonotonicTick) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            futures_timer::Delay::new(Duration::from_nanos(deadline.0.saturating_sub(now().0)))
                .await
        })
    }
}

pub struct Keychain;

fn item_lock(key: &ItemKey) -> Arc<tokio::sync::Mutex<()>> {
    type Lock = tokio::sync::Mutex<()>;
    static ACTIVE: std::sync::Mutex<Vec<(ItemKey, Weak<Lock>)>> = std::sync::Mutex::new(Vec::new());
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    active.retain(|(_, lock)| lock.strong_count() > 0);
    if let Some(lock) = active
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, lock)| lock.upgrade())
    {
        return lock;
    }
    let lock = Arc::new(Lock::new(()));
    active.push((key.clone(), Arc::downgrade(&lock)));
    lock
}

fn fault(error: keyring::Error) -> CredentialError {
    match error {
        keyring::Error::NoEntry => CredentialError::Missing,
        keyring::Error::NoStorageAccess(_) => CredentialError::Locked,
        keyring::Error::Ambiguous(_) => CredentialError::Conflict,
        _ => CredentialError::Unavailable,
    }
}
fn keychain<T: Send + 'static>(
    key: ItemKey,
    operation: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> VaultResult<'static, T> {
    static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let limit = if cfg!(test) {
        Duration::from_millis(250)
    } else {
        Duration::from_secs(30)
    };
    Box::pin(async move {
        if [&key.namespace, &key.account]
            .iter()
            .any(|s| s.is_empty() || s.contains('\0'))
        {
            return Err(CredentialError::PermissionDenied);
        }
        let runtime =
            tokio::runtime::Handle::try_current().map_err(|_| CredentialError::Unavailable)?;
        tokio::time::timeout(limit, async move {
            let guard = item_lock(&key).lock_owned().await;
            let permit = WORKERS
                .acquire()
                .await
                .map_err(|_| CredentialError::Unavailable)?;
            let (reply, result) = tokio::sync::oneshot::channel();
            runtime.spawn_blocking(move || {
                // Started native calls cannot be cancelled. Keep subsequent writes
                // ordered until completion and skip requests abandoned in the queue.
                let _access = (guard, permit);
                if !reply.is_closed() {
                    let entry = keyring::Entry::new(&key.namespace, &key.account);
                    let _ = reply.send(entry.and_then(operation).map_err(fault));
                }
            });
            result.await.map_err(|_| CredentialError::Unavailable)?
        })
        .await
        .map_err(|_| CredentialError::Unavailable)?
    })
}
impl SecureItems for Keychain {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        keychain(key, |entry| {
            entry
                .get_secret()
                .map(|bytes| ProtectedValue(bytes.into_boxed_slice()))
        })
    }
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        keychain(key, move |entry| entry.set_secret(&value.0))
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        keychain(key, |entry| entry.delete_credential())
    }
}

use openless_lifecycle_contract::{Directory, DirectoryLayout, PlatformError};
use std::path::PathBuf;

pub struct Locations {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    pub preferences: PathBuf,
}
impl Locations {
    pub fn resolve(&self, id: LocationId) -> Option<&Path> {
        Some(match id.0 {
            1 => &self.data,
            2 => &self.cache,
            3 => &self.logs,
            4 => &self.preferences,
            _ => return None,
        })
    }
}
impl DirectoryLayout for Locations {
    fn locate(&self, directory: Directory) -> BoxFuture<'_, Result<LocationId, PlatformError>> {
        Box::pin(async move {
            let id = LocationId(match directory {
                Directory::ApplicationData => 1,
                Directory::Cache => 2,
                Directory::Logs => 3,
                Directory::Preferences => 4,
            });
            std::fs::create_dir_all(self.resolve(id).unwrap())
                .map_err(|_| PlatformError::Unavailable)?;
            Ok(id)
        })
    }
}

#[test]
fn busy_keychain_times_out_without_reporting_absent_credentials() {
    keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let key = ItemKey {
            namespace: "synthetic".into(),
            account: "empty".into(),
        };
        let (release, hold) = std::sync::mpsc::channel();
        let busy = tokio::task::spawn_blocking(move || hold.recv_timeout(Duration::from_secs(3)));
        let result = Keychain.read(key.clone()).await;
        release.send(()).unwrap();
        busy.await.unwrap().unwrap();
        assert!(matches!(result, Err(CredentialError::Unavailable)));
        assert!(matches!(
            Keychain.read(key).await,
            Err(CredentialError::Missing)
        ));
    });
}
