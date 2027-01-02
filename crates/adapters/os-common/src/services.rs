use openless_assist_contract::{AssistError, Attachment, AttachmentSource};
use openless_credentials_contract::*;
use openless_lifecycle_contract::Clock;
use openless_values::{BoxFuture, LocationId, MonotonicTick, WallTimestamp};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::Path,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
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

/// Restrict reads to files the user actually picked, even if the path later changes.
#[derive(Default)]
pub struct Attachments(Mutex<HashMap<LocationId, (File, String)>>);
impl Attachments {
    pub fn grant(&self, path: &Path, media_type: String) -> Result<LocationId, AssistError> {
        static ID: AtomicU64 = AtomicU64::new(100);
        let file = File::open(path).map_err(|_| AssistError::AttachmentUnavailable)?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(AssistError::AttachmentUnavailable);
        }
        let id = LocationId(ID.fetch_add(1, Ordering::Relaxed));
        self.0.lock().unwrap().insert(id, (file, media_type));
        Ok(id)
    }
    pub fn revoke(&self, id: LocationId) {
        self.0.lock().unwrap().remove(&id);
    }
}
impl AttachmentSource for Attachments {
    fn read(&self, id: LocationId, limit: u64) -> BoxFuture<'_, Result<Attachment, AssistError>> {
        Box::pin(async move {
            use std::io::Seek;
            let mut files = self.0.lock().unwrap();
            let (file, media_type) = files
                .get_mut(&id)
                .ok_or(AssistError::AttachmentUnavailable)?;
            file.rewind()
                .map_err(|_| AssistError::AttachmentUnavailable)?;
            let mut contents = Vec::new();
            file.take(limit.saturating_add(1))
                .read_to_end(&mut contents)
                .map_err(|_| AssistError::AttachmentUnavailable)?;
            if contents.len() as u64 > limit {
                return Err(AssistError::AttachmentTooLarge);
            }
            Ok(Attachment {
                media_type: media_type.clone(),
                contents,
            })
        })
    }
}

pub struct Keychain;
fn fault(error: keyring::Error) -> CredentialError {
    match error {
        keyring::Error::NoEntry => CredentialError::Missing,
        keyring::Error::NoStorageAccess(_) => CredentialError::Locked,
        keyring::Error::Ambiguous(_) => CredentialError::Conflict,
        _ => CredentialError::Unavailable,
    }
}
fn entry(key: ItemKey) -> Result<keyring::Entry, CredentialError> {
    if [&key.namespace, &key.account]
        .iter()
        .any(|s| s.is_empty() || s.contains('\0'))
    {
        return Err(CredentialError::PermissionDenied);
    }
    keyring::Entry::new(&key.namespace, &key.account).map_err(fault)
}
impl SecureItems for Keychain {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            entry(key)?
                .get_secret()
                .map(|bytes| ProtectedValue(bytes.into_boxed_slice()))
                .map_err(fault)
        })
    }
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move { entry(key)?.set_secret(&value.0).map_err(fault) })
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move { entry(key)?.delete_credential().map_err(fault) })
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
