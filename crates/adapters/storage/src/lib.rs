//! Local storage for a single profile. Run Migration before exposing any read or write ports.
//! Host wiring supplies the legacy bundle identity and the same SecureItems as the vault.
//! Pass `Arc::new(move |purpose, input| vault.clone().adopt_input(purpose, input))`
//! to adopt fields from legacy multi-account keychain documents without staging plaintext.
//! Supply the same vault's read_provider callback to restrict channel exports to their own credentials.
mod directories;
pub use directories::ApprovedDirectories;
mod documents;
mod expression;
mod history;
mod languages;
mod migration;
mod portable;
mod recording;
mod replica;
mod sync_settings;

use chacha20poly1305::XChaCha20Poly1305;
use openless_credentials_contract::*;
use openless_lifecycle_contract::MigrationError;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

pub type Adopt =
    dyn Fn(SecretPurpose, ProtectedInput) -> VaultResult<'static, AdoptionOutcome> + Send + Sync;
pub type ReadProvider = dyn Fn(openless_values::ChannelId, CredentialRef) -> VaultResult<'static, ProtectedValue>
    + Send
    + Sync;
/// Optional host codec. Reject oversized or malformed images before allocating
/// pixels. Return one still frame as PNG at most 1024px per side and 4 MiB.
pub type HeicDecoder = dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync;
pub struct Storage {
    heic: Option<Arc<HeicDecoder>>,
    vault: Arc<dyn CredentialVault>,
    read_provider: Arc<ReadProvider>,
    channel_writer: futures::lock::Mutex<()>,
    db: Arc<Mutex<Connection>>,
    legacy: PathBuf,
    legacy_credentials: Option<PathBuf>,
    identity: String,
    items: Arc<dyn SecureItems>,
    adopt: Arc<Adopt>,
    migration: futures::lock::Mutex<()>,
    cipher: OnceLock<XChaCha20Poly1305>,
}

#[derive(Debug)]
enum Failure {
    Unavailable,
    Invalid,
    Missing,
    Conflict(u64),
    Sync(openless_sync_contract::SyncError),
}
type Db<T> = Result<T, Failure>;
impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}
impl From<serde_json::Error> for Failure {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid
    }
}

impl Storage {
    /// Older releases on some platforms kept credentials outside the profile.
    pub fn with_legacy_credentials(mut self, path: PathBuf) -> Self {
        self.legacy_credentials = Some(path);
        self
    }

    /// Register before the first migration. No filesystem paths are shared.
    pub fn with_heic_decoder(mut self, decoder: Arc<HeicDecoder>) -> Self {
        self.heic = Some(decoder);
        self
    }

    /// Directories are resolved by the platform host. They may be the same directory.
    pub fn open(
        data: &Path,
        legacy: &Path,
        identity: &str,
        items: Arc<dyn SecureItems>,
        vault: Arc<dyn CredentialVault>,
        adopt: Arc<Adopt>,
        read_provider: Arc<ReadProvider>,
    ) -> Result<Self, MigrationError> {
        let err = MigrationError::CommitFailed;
        std::fs::create_dir_all(data).map_err(|_| err)?;
        let db = Connection::open(data.join("profile.sqlite3")).map_err(|_| err)?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|_| err)?;
        if version > 1 {
            return Err(MigrationError::UnsupportedVersion);
        }
        db.execute_batch(include_str!("schema.sql"))
            .map_err(|_| err)?;
        Ok(Self {
            heic: None,
            db: Arc::new(Mutex::new(db)),
            legacy: legacy.into(),
            legacy_credentials: None,
            identity: identity.into(),
            items,
            vault,
            adopt,
            read_provider,
            channel_writer: Default::default(),
            migration: Default::default(),
            cipher: OnceLock::new(),
        })
    }
    fn transaction<T>(
        &self,
        mode: TransactionBehavior,
        run: impl FnOnce(&Connection) -> Db<T>,
    ) -> Db<T> {
        let mut db = self.db.lock().map_err(|_| Failure::Unavailable)?;
        let tx = db.transaction_with_behavior(mode)?;
        let result = run(&tx)?;
        tx.commit()?;
        Ok(result)
    }
    fn read_db<T>(&self, run: impl FnOnce(&Connection) -> Db<T>) -> Db<T> {
        self.cipher.get().ok_or(Failure::Unavailable)?;
        self.transaction(TransactionBehavior::Deferred, run)
    }
    fn write_db<T>(&self, run: impl FnOnce(&Connection) -> Db<T>) -> Db<T> {
        self.cipher.get().ok_or(Failure::Unavailable)?;
        self.transaction(TransactionBehavior::Immediate, run)
    }
}

fn fetch(db: &Connection, id: &str) -> Db<Option<Value>> {
    let raw: Option<Vec<u8>> = db
        .query_row("SELECT payload FROM document WHERE id=?", [id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(raw.map(|b| serde_json::from_slice(&b)).transpose()?)
}
fn save(db: &Connection, id: &str, value: Option<Value>) -> Db<()> {
    let bytes = value.as_ref().map(serde_json::to_vec).transpose()?;
    project(db, id, bytes.as_deref())?;
    if id == "retention" {
        return Ok(());
    }
    let wire = value
        .map(|v| portable::outgoing(id, v))
        .transpose()?
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()?;
    replica::local(db, id, wire.as_deref())
}
fn project(db: &Connection, id: &str, bytes: Option<&[u8]>) -> Db<()> {
    if let Some(b) = bytes {
        let stamp =
            if id.starts_with("record/") || id.starts_with("usage/") || id.starts_with("activity/")
            {
                serde_json::from_slice::<Value>(b)?["time"]
                    .as_i64()
                    .ok_or(Failure::Invalid)?
            } else {
                0
            };
        if id.starts_with("record/") {
            history::remember_activity(db, id, b)?;
        }
        db.execute(
            "INSERT INTO document(id,payload,stamp) VALUES(?,?,?)
            ON CONFLICT(id) DO UPDATE SET payload=excluded.payload,stamp=excluded.stamp",
            params![id, b, stamp],
        )?;
    } else {
        db.execute("DELETE FROM document WHERE id=?", [id])?;
    }
    Ok(())
}
fn valid_endpoint(raw: &str, webdav: bool) -> bool {
    !raw.contains(['?', '#', '\\'])
        && !raw.chars().any(char::is_whitespace)
        && url::Url::parse(raw).is_ok_and(|u| {
            u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
                && (u.scheme() == "https" || !webdav && matches!(u.scheme(), "http" | "wss" | "ws"))
        })
}
fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Db<T> {
    Ok(serde_json::from_value(v.clone())?)
}
fn check_revision(expected: u64, current: u64) -> Db<u64> {
    if current != expected {
        return Err(Failure::Conflict(current));
    }
    current.checked_add(1).ok_or(Failure::Invalid)
}
