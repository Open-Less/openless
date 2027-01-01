mod access;
mod operations;
mod projection;
pub(crate) use operations::Action;

use super::{bridge, error, ledger::Ledger, types::*, SyncResult};
use crate::{
    credentials::{CredentialStore, SecretValue, SyncSecretAccount},
    events::{BackendEventKind, BackendEventPublisher},
    github_identity::GithubIdentity,
    local_store::CoreSyncStore,
    store::{self, Db, Scope},
};
use openless_sync_client::{
    auth::AuthSession,
    protocol::vault::{self, Secret},
    Address, ApprovalReceipt, AuthBroker, DeviceIdentity, HttpWebDavDirectory, LocalLedger,
    LocalRecord, OfficialAuthBrokerClient, RecoveryRoot, SyncEngine,
};
use parking_lot::Mutex;
use rusqlite::OptionalExtension;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

type Actor = SyncEngine<access::SessionDirectory, Ledger>;
pub(crate) struct SyncService {
    path: PathBuf,
    mobile: bool,
    credentials: Arc<dyn CredentialStore>,
    github: Arc<GithubIdentity>,
    events: BackendEventPublisher,
    status: Mutex<SyncStatus>,
    revision: Mutex<String>,
    seed: Mutex<Option<Secret>>,
    writer: tokio::sync::Mutex<()>,
    cancel: tokio::sync::watch::Sender<u64>,
    blocked: bool,
    resume_queued: std::sync::atomic::AtomicBool,
}
fn json(value: &impl Serialize) -> SyncResult<String> {
    serde_json::to_string(value).map_err(|_| error("invalid_input"))
}
fn parse<T: DeserializeOwned>(value: &str) -> SyncResult<T> {
    if value.len() > 256 * 1024 {
        return Err(error("payload_too_large"));
    }
    serde_json::from_str(value).map_err(|_| error("invalid_input"))
}
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Settings {
    revision: String,
    status: SyncStatus,
}

fn load(dir: &Path) -> SyncResult<Settings> {
    Db::shared(&Scope::data_dir(dir))?.read(|db| {
        let value: Option<Vec<u8>> = db
            .query_row(
                "SELECT value FROM sync_settings WHERE singleton=1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| error("local_storage_unavailable"))?;
        value.map_or_else(
            || Ok(Settings::default()),
            |v| serde_json::from_slice(&v).map_err(|_| error("recovery_required")),
        )
    })
}

impl SyncStatus {
    // A not-yet-enrolled device can still receive a new approval. An established
    // binding that lost its grant must disconnect before pairing again.
    fn revoked_binding(&self) -> bool {
        self.state == SyncState::Revoked && self.remote_pin.is_some()
    }

    fn lock_on_close(&mut self) {
        if self.passphrase_required && self.device_id.is_some() && !self.revoked_binding() {
            self.state = SyncState::Locked;
        }
    }
}

impl SyncService {
    pub(crate) fn new(
        dir: &Path,
        mobile: bool,
        credentials: Arc<dyn CredentialStore>,
        github: Arc<GithubIdentity>,
        events: BackendEventPublisher,
        blocked: bool,
    ) -> Self {
        let Settings {
            revision,
            mut status,
        } = if blocked {
            Settings::default()
        } else {
            load(dir).unwrap_or_else(|_| Settings {
                status: SyncStatus {
                    state: SyncState::NeedsRecovery,
                    error_code: Some("local_storage_unavailable".into()),
                    ..Default::default()
                },
                ..Default::default()
            })
        };
        status.lock_on_close();
        Self {
            path: dir.to_owned(),
            mobile,
            credentials,
            github,
            events,
            status: Mutex::new(status),
            revision: Mutex::new(revision),
            seed: Mutex::new(None),
            writer: Default::default(),
            cancel: tokio::sync::watch::channel(0).0,
            blocked,
            resume_queued: Default::default(),
        }
    }
    pub(crate) fn status(&self) -> SyncStatus {
        self.status.lock().clone()
    }
    fn emit(&self, s: SyncStatus) {
        self.events
            .publish(None, BackendEventKind::SyncStateChanged(s));
    }
    fn save(&self, s: SyncStatus) -> SyncResult<SyncStatus> {
        self.persist(s, false)
    }
    fn persist(&self, s: SyncStatus, reset: bool) -> SyncResult<SyncStatus> {
        self.commit_status(s, |bytes| {
            if reset {
                Ledger::open(&store::database_path(&self.path), [0; 32])?.clear(bytes)?;
            } else {
                Db::shared(&Scope::data_dir(&self.path))?.write(|tx| {
                    tx.execute("INSERT OR REPLACE INTO sync_settings VALUES(1,?1)", [bytes])
                        .map_err(|_| error("local_storage_unavailable"))?;
                    Ok(())
                })?;
            }
            Ok(())
        })
    }

    fn commit_status(
        &self,
        s: SyncStatus,
        write: impl FnOnce(&[u8]) -> SyncResult<()>,
    ) -> SyncResult<SyncStatus> {
        let revision = uuid::Uuid::new_v4().to_string();
        let bytes = json(&Settings {
            revision: revision.clone(),
            status: s.clone(),
        })?;
        write(bytes.as_bytes())?;
        *self.revision.lock() = revision;
        let old = std::mem::replace(&mut *self.status.lock(), s.clone());
        if old.conflict_count != s.conflict_count {
            self.events.publish(
                None,
                BackendEventKind::SyncConflictsChanged(s.conflict_count),
            );
        }
        Ok(s)
    }
    pub(crate) fn cancel(&self) -> SyncStatus {
        self.cancel.send_modify(|n| *n = n.wrapping_add(1));
        self.visible_status()
    }
    pub(crate) async fn shutdown(&self) {
        self.cancel();
        let _writer = self.writer.lock().await;
        self.seed.lock().take();
        self.status.lock().lock_on_close();
    }
    // Box before creating the outer future. Native executors have small
    // stacks, and protocol work must leave room for signature verification.
    pub(crate) fn run<'a, T: 'a>(
        &'a self,
        task: impl Future<Output = SyncResult<T>> + 'a,
    ) -> impl Future<Output = SyncResult<T>> + 'a {
        let task = Box::pin(task);
        async move {
            if self.blocked {
                return Err(error("service_unavailable"));
            }
            let _writer = self.writer.try_lock().map_err(|_| error("busy"))?;
            if self.status.lock().revoked_binding() {
                return Err(error("device_revoked"));
            }
            self.execute(task).await
        }
    }
    pub(crate) async fn stop_and_disconnect(&self, local_only: bool) -> SyncResult<SyncStatus> {
        if !local_only {
            return Err(error("local_only_required"));
        }
        if self.blocked {
            return Err(error("service_unavailable"));
        }
        self.cancel();
        let _writer = self.writer.lock().await;
        self.execute(self.disconnect()).await
    }
    pub(crate) fn visible_status(&self) -> SyncStatus {
        let mut s = self.status();
        if self.writer.try_lock().is_err() {
            s.state = SyncState::Syncing;
            s.error_code = None;
        }
        s
    }
    async fn execute<T>(&self, task: impl Future<Output = SyncResult<T>>) -> SyncResult<T> {
        // The in-process mutex covers cancellation and shutdown. The file lease
        // also serializes credential changes across independently opened hosts.
        let lease = crate::fs_ops::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.join(".webdav-writer.lock"))
            .map_err(|_| error("local_storage_unavailable"))?;
        // A just-closed descriptor can remain briefly leased across host process
        // launches. Bound contention without blocking an executor thread.
        let mut delays = [5, 15, 35, 75, 150].into_iter();
        while let Err(cause) = lease.try_lock() {
            if cause.kind() != std::io::ErrorKind::WouldBlock {
                return Err(error("local_storage_unavailable"));
            }
            let ms = delays.next().ok_or_else(|| error("busy"))?;
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        let disk = load(&self.path)?;
        if disk.revision != *self.revision.lock() {
            return Err(error("stale_binding"));
        }
        let mut active = self.status();
        active.state = SyncState::Syncing;
        active.error_code = None;
        self.emit(active);
        let result = task.await;
        if let Err(e) = &result {
            let mut status = self.status();
            status.error_code = Some(e.message.clone());
            status.state = match e.message.as_str() {
                "device_revoked" => SyncState::Revoked,
                "unlock_required" | "wrong_passphrase" => SyncState::Locked,
                "rollback_detected" | "vault_missing" | "recovery_required"
                | "integrity_failed" => SyncState::NeedsRecovery,
                "strong_etag_required" => {
                    status.probe = ProbeState::Failed;
                    SyncState::Error
                }
                _ if status.state == SyncState::Locked => SyncState::Locked,
                _ => SyncState::Error,
            };
            if status.revoked_binding() {
                self.seed.lock().take();
            }
            if (status.revoked_binding() || status.probe == ProbeState::Failed)
                && self.save(status.clone()).is_err()
            {
                status.warning_code = Some("local_storage_unavailable".into());
            }
            *self.status.lock() = status;
        }
        self.emit(self.status());
        result
    }
    fn network<'a, T: 'a>(
        &'a self,
        f: impl Future<Output = openless_sync_client::Result<T>> + 'a,
    ) -> impl Future<Output = SyncResult<T>> + 'a {
        let mut listener = self.cancel.subscribe();
        let request = Box::pin(f);
        async move {
            tokio::select! {
                biased;
                _=listener.changed()=>Err(error("cancelled")),
                result=access::with_session_errors(request)=>result
            }
        }
    }
}
