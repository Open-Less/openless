//! The encrypted ledger and the native restore journal have separate commits.
//! A ledger commit invalidates the projection receipt in its own transaction.
//! Only successful native materialization publishes a new receipt with the pin.
use super::*;
use crate::sync::document_error;
use openless_sync_client::Pin;
use std::sync::atomic::Ordering;

struct Pending {
    source_generation: Option<u64>,
}

impl SyncService {
    fn pending_projection(&self) -> SyncResult<Option<Pending>> {
        let status = self.status();
        if status.device_id.is_none() || self.blocked {
            return Ok(None);
        }
        let disk = load(&self.path)?;
        if disk.revision != *self.revision.lock() {
            return Err(error("stale_binding"));
        }
        let digest = status
            .remote_pin
            .as_deref()
            .and_then(|pin| parse::<Pin>(pin).ok())
            .map(|p| p.digest);
        Db::shared(&Scope::data_dir(&self.path))?.read(|db| {
            let pending: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sync_anchor)
                     AND NOT EXISTS(SELECT 1 FROM store_meta
                                    WHERE key='sync.applied_anchor_head' AND value=?1)",
                    [digest],
                    |row| row.get(0),
                )
                .map_err(|_| error("local_storage_unavailable"))?;
            Ok(pending.then(|| Pending {
                source_generation: store::store_meta_get(db, "sync.source_generation")
                    .and_then(|v| v.parse().ok()),
            }))
        })
    }

    pub(crate) fn can_resume(&self) -> SyncResult<bool> {
        let status = self.status();
        if status.state == SyncState::Locked || status.revoked_binding() {
            return Ok(false);
        }
        Ok(self.pending_projection()?.is_some())
    }

    pub(crate) fn queue_resume(&self) -> bool {
        !self.resume_queued.swap(true, Ordering::AcqRel)
    }

    pub(crate) async fn resume_local(&self, store: &CoreSyncStore) -> SyncResult<SyncStatus> {
        let result = self.run(self.resume_projection(store)).await;
        self.resume_queued.store(false, Ordering::Release);
        result
    }

    pub(crate) async fn resume_projection(&self, store: &CoreSyncStore) -> SyncResult<SyncStatus> {
        let Some(pending) = self.pending_projection()? else {
            return Ok(self.status());
        };
        let seed = self.active_seed().await?;
        let mut actor = self.attach(access::SessionDirectory::offline(), &seed)?;
        let mut generation = store.generation().map_err(document_error)?;
        if pending.source_generation != Some(generation.get()) {
            // Reconcile intervening offline edits. On a first join, local factory
            // defaults were never edits and must not compete with the remote.
            let scopes = actor.scopes().clone();
            let (current, rows) = if self.status().remote_pin.is_none() {
                bridge::capture_initial(store, &scopes, self.mobile).await?
            } else {
                bridge::capture(store, &scopes, self.mobile).await?
            };
            actor.local.ingest_for_review(&scopes, rows)?;
            generation = current;
        }
        self.finish(store, &mut actor, generation).await
    }
}
