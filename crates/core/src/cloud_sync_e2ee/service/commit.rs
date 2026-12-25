//! Durable proposals, conditional mutations and receipt reconciliation.

use super::*;

#[derive(Clone, Copy)]
enum ReconcilePolicy<'a> {
    Sync,
    ConfirmedDelete { vault: &'a UuidV4, base: Revision },
}

impl EncryptedSyncService {
    pub(super) async fn upload(
        &self,
        runtime: &mut Runtime,
        snapshot: SnapshotUpload,
        captured: ExportedDocuments,
        old_key_id: Option<String>,
    ) -> SyncResult<()> {
        self.current_account(runtime).await?;
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let operation = connection
            .transport
            .prepare_upload(
                &connection.session,
                self.metadata(runtime)?,
                &snapshot,
                runtime.snapshot.as_ref(),
            )
            .map_err(protocol_error)?;
        let pending = Pending {
            record: String::from_utf8(operation.to_pending_record().map_err(protocol_error)?)
                .map_err(|_| error("invalid_response"))?,
            operation_id: snapshot.operation_id.as_str().into(),
            vault_id: snapshot.vault_id.as_str().into(),
            key_id: Some(snapshot.key_id.as_str().into()),
            local_generation: captured.generation,
            deleted: false,
            remember_key: runtime.settings.remember_key,
            key_preference_epoch: runtime.settings.key_preference_epoch,
            base_revision: snapshot.base_revision,
            old_key_id,
            mobile_whitelist_version: self.mobile_whitelist_version(),
        };
        let owner = self.image_owner(runtime)?;
        self.check_cancelled()?;
        // Once we start persisting a replayable proposal, finish its submit/receipt path.
        // Cancellation here could otherwise leave an unsent operation for the next sync to replay.
        self.0
            .local
            .write(
                &owner,
                &format!("proposal:{}", pending.operation_id),
                captured.documents.documents().clone(),
            )
            .await?;
        self.0
            .local
            .write(&owner, "pending", pending.clone())
            .await?;
        self.update(|s| s.pending_operation_id = Some(pending.operation_id.clone()));
        self.verify_account(runtime).await?;
        // Once submitted, preserve the exact operation until a validated receipt.
        let receipt = connection
            .transport
            .submit(&connection.session, &operation)
            .await;
        match receipt {
            Ok(receipt) => {
                self.accept_receipt(runtime, &pending, &receipt.receipt)
                    .await?;
                runtime.snapshot = Some(snapshot);
                if receipt.replayed {
                    // A replay proves that operation committed, not that its
                    // revision is still the server's current head.
                    self.update(|s| s.has_cloud_snapshot = None);
                }
                Ok(())
            }
            Err(e) => {
                if definite_rejection(&e) {
                    self.discard_rejected(runtime, &pending).await?;
                    if snapshot.kind != UploadKind::Snapshot {
                        self.0
                            .local
                            .forget(
                                &self.storage_owner(runtime)?,
                                snapshot.vault_id.as_str(),
                                snapshot.key_id.as_str(),
                            )
                            .await?;
                    }
                    if snapshot.kind == UploadKind::Create {
                        runtime.key = None;
                        runtime.settings.remember_key = false;
                        runtime.settings.key_id = None;
                        runtime.settings.vault_id = None;
                        self.save_settings(runtime).await?;
                    }
                    return Err(protocol_error(e));
                }
                Err(error("outcome_unknown"))
            }
        }
    }

    pub(super) async fn reconcile(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.require_consent(runtime).await?;
        self.reconcile_pending(runtime, ReconcilePolicy::Sync)
            .await?;
        Ok(())
    }

    async fn reconcile_pending(
        &self,
        runtime: &mut Runtime,
        policy: ReconcilePolicy<'_>,
    ) -> SyncResult<bool> {
        let owner = self.image_owner(runtime)?;
        let Some(pending): Option<Pending> = self.0.local.read(&owner, "pending").await? else {
            return Ok(false);
        };
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let operation = connection
            .transport
            .restore_pending(&connection.session, pending.record.as_bytes())
            .map_err(protocol_error)?;
        if operation.operation_id().as_str() != pending.operation_id {
            return Err(error("recovery_required"));
        }
        let confirmed_delete = match policy {
            ReconcilePolicy::Sync => false,
            ReconcilePolicy::ConfirmedDelete { vault, base } => {
                pending.deleted && operation.matches_confirmed_delete(vault, base)
            }
        };
        self.current_account(runtime).await?;
        let receipt = match connection
            .transport
            .operation(&connection.session, &operation)
            .await
            .map_err(protocol_error)?
        {
            OperationStatus::Committed(receipt) => receipt,
            OperationStatus::Pending(pending) => {
                let mut result = error("outcome_unknown");
                result.details = Some(
                    serde_json::json!({"reason":"outcome_unknown","retryAfterSeconds":pending.retry_after_seconds}),
                );
                return Err(result);
            }
            OperationStatus::NotFound => {
                // Deletion can look up old receipts, but may retry only the exact deletion
                // the user confirmed. In particular, it cannot trigger an upload replay.
                if !matches!(policy, ReconcilePolicy::Sync) && !confirmed_delete {
                    return Err(error("outcome_unknown"));
                }
                if self.0.config.mobile_product_whitelist
                    && !pending.deleted
                    && pending.mobile_whitelist_version != self.mobile_whitelist_version()
                {
                    return Err(error("outcome_unknown"));
                }
                self.current_account(runtime).await?;
                match connection
                    .transport
                    .submit(&connection.session, &operation)
                    .await
                {
                    Ok(receipt) => receipt.receipt,
                    Err(e) if definite_rejection(&e) => {
                        // This is an older unknown operation: rejection of a
                        // retry cannot prove that the original never committed.
                        let _ = self.refresh_metadata(runtime).await;
                        return Err(error("outcome_unknown"));
                    }
                    Err(_) => return Err(error("outcome_unknown")),
                }
            }
        };
        self.accept_receipt(runtime, &pending, &receipt).await?;
        Ok(confirmed_delete)
    }

    async fn accept_receipt(
        &self,
        runtime: &mut Runtime,
        pending: &Pending,
        receipt: &OperationReceipt,
    ) -> SyncResult<()> {
        // A cancellation cannot invalidate a receipt for an operation already sent.
        self.verify_account(runtime).await?;
        let owner = self.image_owner(runtime)?;
        if receipt.operation_id.as_str() != pending.operation_id
            || receipt.vault_id.as_str() != pending.vault_id
        {
            return Err(error("invalid_response"));
        }
        if pending.deleted {
            runtime.settings.enabled = false;
            runtime.key = None;
            runtime.preview = None;
            runtime.baseline = None;
            self.0.local.remove(&owner, "baseline").await?;
            if let Some(key_id) = &runtime.settings.key_id {
                self.0
                    .local
                    .forget(&self.storage_owner(runtime)?, &pending.vault_id, key_id)
                    .await?;
            }
            runtime.settings.remember_key = false;
            runtime.settings.vault_id = None;
            runtime.settings.key_id = None;
        } else {
            if runtime.settings.vault_id.as_deref() != Some(pending.vault_id.as_str())
                || runtime.settings.key_id.as_ref() != pending.key_id.as_ref()
            {
                // Receipt reconciliation can complete a password rotation while
                // memory still holds the old key from the failed upload turn.
                runtime.key = None;
                runtime.snapshot = None;
                runtime.preview = None;
            }
            let documents: DocumentSet = self
                .0
                .local
                .read(&owner, &format!("proposal:{}", pending.operation_id))
                .await?
                .ok_or_else(|| error("recovery_required"))?;
            documents::validate_sync_documents(documents.clone(), receipt.committed_revision)
                .map_err(document_error)?;
            let baseline = Baseline {
                revision: receipt.committed_revision,
                vault_id: receipt.vault_id.clone(),
                documents,
                mobile_whitelist_version: pending.mobile_whitelist_version,
            };
            self.0
                .local
                .write(&owner, "baseline", baseline.clone())
                .await?;
            runtime.baseline = if self.accepts_baseline(&baseline) {
                let data_baseline =
                    self.sync_documents_at(baseline.documents.clone(), baseline.revision)?;
                self.0
                    .data
                    .baseline(
                        self.scope(
                            runtime,
                            &pending.vault_id,
                            pending
                                .key_id
                                .as_deref()
                                .ok_or_else(|| error("recovery_required"))?,
                        )?,
                        data_baseline.documents().clone(),
                        baseline.revision,
                    )
                    .await?;
                Some(baseline)
            } else {
                None
            };
            runtime.settings.vault_id = Some(pending.vault_id.clone());
            runtime.settings.key_id = pending.key_id.clone();
            if runtime.settings.key_preference_epoch == pending.key_preference_epoch
                && !self.0.local.locked_out().await?
            {
                runtime.settings.remember_key = pending.remember_key;
            }
            if let Some(old) = &pending.old_key_id {
                if Some(old) != pending.key_id.as_ref() {
                    self.0
                        .local
                        .forget(&self.storage_owner(runtime)?, &pending.vault_id, old)
                        .await?;
                }
            }
        }
        runtime.settings.last_generation = Some(pending.local_generation.as_str().into());
        runtime.settings.last_success = Some(receipt.committed_at.clone());
        let account = self.storage_owner(runtime)?;
        let seen: Option<Revision> = self.0.local.read(&account, "last-seen-revision").await?;
        self.0
            .local
            .write(
                &account,
                "last-seen-revision",
                seen.map_or(receipt.committed_revision, |seen| {
                    seen.max(receipt.committed_revision)
                }),
            )
            .await?;
        self.save_settings(runtime).await?;
        // Deleting the pending record is last; a crash at any earlier step replays safely.
        self.0.local.remove(&owner, "pending").await?;
        // This is an unreferenced encrypted scratch copy after pending removal.
        // Its cleanup failure cannot undo a confirmed commit or restore old keys.
        let _ = self
            .0
            .local
            .remove(&owner, &format!("proposal:{}", pending.operation_id))
            .await;
        self.update(|s| {
            s.pending_operation_id = None;
            s.remote_revision = Some(receipt.committed_revision.as_str().into());
            s.has_cloud_snapshot = Some(!pending.deleted);
            s.vault_id = (!pending.deleted).then(|| pending.vault_id.clone());
            s.key_id = if pending.deleted {
                None
            } else {
                pending.key_id.clone()
            };
        });
        Ok(())
    }

    async fn discard_rejected(&self, runtime: &Runtime, pending: &Pending) -> SyncResult<()> {
        let owner = self.image_owner(runtime)?;
        self.0.local.remove(&owner, "pending").await?;
        let _ = self
            .0
            .local
            .remove(&owner, &format!("proposal:{}", pending.operation_id))
            .await;
        self.update(|status| status.pending_operation_id = None);
        Ok(())
    }

    pub(super) async fn reconcile_for_review(&self, runtime: &mut Runtime) -> SyncResult<()> {
        match self.reconcile(runtime).await {
            Err(e) if e.message == "outcome_unknown" => Ok(()),
            result => result,
        }
    }

    pub(super) async fn reviewable_pending(
        &self,
        runtime: &Runtime,
    ) -> SyncResult<Option<Pending>> {
        let pending: Option<Pending> = self
            .0
            .local
            .read(&self.image_owner(runtime)?, "pending")
            .await?;
        if let Some(pending) = &pending {
            // Once a newer head is observed, the original If-Match can no
            // longer commit. Until then, only exact replay is safe.
            if self.metadata(runtime)?.value().revision <= pending.base_revision {
                return Err(error("outcome_unknown"));
            }
        }
        Ok(pending)
    }

    pub(super) async fn retire_reviewed_pending(
        &self,
        runtime: &mut Runtime,
        expected_id: Option<&str>,
    ) -> SyncResult<()> {
        let pending = self.reviewable_pending(runtime).await?;
        if expected_id.is_some() && pending.as_ref().map(|p| p.operation_id.as_str()) != expected_id
        {
            return Err(error("stale_preview"));
        }
        if let Some(pending) = pending {
            self.current_account(runtime).await?;
            let head = self.metadata(runtime)?.value();
            for key_id in [pending.key_id.as_ref(), pending.old_key_id.as_ref()]
                .into_iter()
                .flatten()
            {
                let active = head.vault_id.as_ref().map(UuidV4::as_str)
                    == Some(pending.vault_id.as_str())
                    && head.key_id.as_ref().map(UuidV4::as_str) == Some(key_id.as_str());
                if !active {
                    self.0
                        .local
                        .forget(&self.storage_owner(runtime)?, &pending.vault_id, key_id)
                        .await?;
                }
            }
            // Explicit restore/create/delete supersedes the old CAS only after
            // review. Preserve the uncertain operation as protected evidence;
            // never mislabel it failed or committed without its receipt.
            self.0
                .local
                .write(
                    &self.image_owner(runtime)?,
                    &format!("reviewed-uncertain:{}", pending.operation_id),
                    pending.clone(),
                )
                .await?;
            self.0
                .local
                .remove(&self.image_owner(runtime)?, "pending")
                .await?;
            self.update(|status| status.pending_operation_id = None);
        }
        Ok(())
    }

    pub(crate) async fn delete_remote(
        &self,
        expected_vault_id: String,
        observed_revision: String,
        confirmed: bool,
    ) -> SyncResult<EncryptedSyncStatus> {
        if !confirmed {
            return Err(error("delete_confirmation_required"));
        }
        let observed = Revision::parse(&observed_revision).map_err(protocol_error)?;
        let expected = UuidV4::parse(&expected_vault_id).map_err(protocol_error)?;
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.connect(&mut runtime).await?;
            match self
                .reconcile_pending(
                    &mut runtime,
                    ReconcilePolicy::ConfirmedDelete {
                        vault: &expected,
                        base: observed,
                    },
                )
                .await
            {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) if error.message == "outcome_unknown" => {}
                Err(error) => return Err(error),
            }
            self.refresh_metadata(&mut runtime).await?;
            let metadata = self.metadata(&runtime)?;
            if metadata.value().revision != observed
                || metadata.value().vault_id.as_ref() != Some(&expected)
                || metadata.value().state != VaultState::Active
            {
                return Err(error("revision_conflict"));
            }
            self.retire_reviewed_pending(&mut runtime, None)
                .await
                .map_err(|failure| {
                    if failure.message == "outcome_unknown" {
                        error("delete_pending_operation")
                    } else {
                        failure
                    }
                })?;
            let metadata = self.metadata(&runtime)?;
            let connection = runtime
                .connection
                .as_ref()
                .ok_or_else(|| error("sign_in_required"))?;
            let operation = connection
                .transport
                .prepare_delete(
                    &connection.session,
                    metadata,
                    UuidV4::random().map_err(protocol_error)?,
                )
                .map_err(protocol_error)?;
            let pending = Pending {
                record: String::from_utf8(operation.to_pending_record().map_err(protocol_error)?)
                    .map_err(|_| error("invalid_response"))?,
                operation_id: operation.operation_id().as_str().into(),
                vault_id: expected_vault_id,
                key_id: None,
                local_generation: self.0.data.generation()?,
                deleted: true,
                remember_key: false,
                key_preference_epoch: runtime.settings.key_preference_epoch,
                base_revision: observed,
                old_key_id: None,
                mobile_whitelist_version: None,
            };
            self.0
                .local
                .write(&self.image_owner(&runtime)?, "pending", pending.clone())
                .await?;
            self.update(|s| s.pending_operation_id = Some(pending.operation_id.clone()));
            self.current_account(&runtime).await?;
            let receipt = match connection
                .transport
                .submit(&connection.session, &operation)
                .await
            {
                Ok(receipt) => receipt,
                Err(e) if definite_rejection(&e) => {
                    self.discard_rejected(&runtime, &pending).await?;
                    return Err(protocol_error(e));
                }
                Err(_) => return Err(error("outcome_unknown")),
            };
            self.accept_receipt(&mut runtime, &pending, &receipt.receipt)
                .await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }
}

fn definite_rejection(error: &openless_sync_client::Error) -> bool {
    // Only for the first submit of a freshly generated operation ID. A retry of
    // an older unknown request cannot use a CAS rejection as proof of failure.
    matches!(
        error,
        openless_sync_client::Error::Api {
            status: 400..=499,
            ..
        }
    )
}
