//! Automatic change delivery and the single reconciliation path used by manual retries.

use super::*;

impl EncryptedSyncService {
    pub(crate) async fn sync_now(&self) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = self.run_once(&mut runtime).await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(super) async fn run_once(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.require_consent(runtime).await?;
        self.connect(runtime).await?;
        self.reconcile(runtime).await?;
        self.check_cancelled()?;
        if !runtime.settings.enabled {
            return Ok(());
        }
        if runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION) {
            return Err(error("consent_required"));
        }
        self.refresh_metadata(runtime).await?;
        if self.metadata(runtime)?.value().state != VaultState::Active {
            self.save_settings(runtime).await?;
            return Err(error("cloud_deleted"));
        }
        let prefetched = self.try_remembered(runtime).await?;
        let key = self.unlocked(runtime)?;
        let (snapshot, remote_full) = match prefetched {
            Some(pair) => pair,
            None => {
                let snapshot = self.download(runtime).await?;
                let remote = self.decrypt(runtime, snapshot.clone(), key.clone()).await?;
                (snapshot.into_tip(), remote)
            }
        };
        let remote = self.sync_documents_at(
            remote_full.documents().clone(),
            remote_full.observed_revision(),
        )?;
        self.check_cancelled()?;
        runtime.snapshot = Some(snapshot.clone());
        let baseline = self.baseline_documents(runtime)?;
        if baseline.is_none() {
            self.make_preview(runtime, remote_full).await?;
            return Err(error("restore_review_required"));
        }
        let scope = self.active_scope(runtime)?;
        let mut captured = self.export_local(scope.clone()).await?;
        let mut captured_sync = self.sync_documents_at(
            captured.documents.documents().clone(),
            captured.documents.observed_revision(),
        )?;
        self.check_cancelled()?;
        let merge = documents::diff_sync_documents(baseline.as_ref(), &captured_sync, &remote)
            .map_err(document_error)?;
        if !merge.conflicts().is_empty() {
            self.make_preview(runtime, remote_full).await?;
            return Err(error("conflict"));
        }
        let desired_sync = merge.resolve(&[]).map_err(document_error)?;
        let desired_sync = self.reconcile_upload_style_references(&desired_sync, &remote_full)?;
        self.current_account(runtime).await?;
        if !same_documents(captured_sync.documents(), desired_sync.documents()) {
            let desired = self.prepare_local_restore(
                &desired_sync,
                captured.documents.documents(),
                remote.observed_revision(),
            )?;
            let context = RestoreContext {
                scope: scope.clone(),
                operation_id: uuid::Uuid::new_v4().to_string(),
                observed_revision: remote.observed_revision(),
                local_generation: captured.generation,
                target_device: self.0.data.device(),
            };
            captured = self.0.data.restore(desired, context).await?;
            captured_sync = self.sync_documents_at(
                captured.documents.documents().clone(),
                captured.documents.observed_revision(),
            )?;
            self.emit_restored(&scope, &captured);
        }
        let upload_docs = self.prepare_upload(&captured_sync, remote_full.documents())?;
        if same_documents(
            upload_docs.documents(),
            if self.0.config.mobile_product_whitelist {
                remote_full.documents()
            } else {
                remote.documents()
            },
        ) {
            let baseline = Baseline {
                revision: remote.observed_revision(),
                vault_id: snapshot.vault_id.clone(),
                documents: remote_full.documents().clone(),
                mobile_whitelist_version: self.mobile_whitelist_version(),
            };
            self.0
                .local
                .write(&self.image_owner(runtime)?, "baseline", baseline.clone())
                .await?;
            self.0
                .data
                .baseline(scope, remote.documents().clone(), baseline.revision)
                .await?;
            runtime.baseline = Some(baseline);
            runtime.settings.last_generation = Some(captured.generation.as_str().into());
            runtime.settings.last_success = Some(crate::timestamps::now_utc_text());
            self.save_settings(runtime).await?;
            return Ok(());
        }
        self.current_account(runtime).await?;
        let documents = upload_docs.documents().clone();
        captured.documents = upload_docs;
        let context = EncryptContext {
            owner_github_id: snapshot.owner_github_id.clone(),
            vault_id: snapshot.vault_id.clone(),
            key_id: snapshot.key_id.clone(),
            base_revision: self.metadata(runtime)?.value().revision,
            operation_id: UuidV4::random().map_err(protocol_error)?,
            kind: UploadKind::Snapshot,
            kdf: snapshot.kdf.clone(),
        };
        let parent = remote_full.documents().clone();
        let encrypted = tokio::task::spawn_blocking(move || {
            crypto::encrypt_update(&parent, &snapshot, &documents, &context, &key)
                .map_err(protocol_error)
        })
        .await
        .map_err(|_| error("crypto_worker_failed"))??;
        self.upload(runtime, encrypted, captured, None).await
    }

    fn auto_sync_suspended(&self) -> bool {
        self.0.auto_suspended.load(Ordering::Acquire) || self.0.shutdown.load(Ordering::Acquire)
    }

    fn can_initialize_worker(&self) -> bool {
        // The official worker can remain paused after repair or sign-out.
        // A subsequently configured external target has its own consent.
        !self.0.shutdown.load(Ordering::Acquire)
            && !self.0.quarantined.load(Ordering::Acquire)
            && (!self.0.auto_suspended.load(Ordering::Acquire)
                || self.external_status().provider.is_some())
    }

    pub(crate) async fn start(&self, spawner: Arc<dyn crate::TaskSpawner>) -> SyncResult<()> {
        let mut worker = self.0.worker.lock().await;
        if let Some(exit) = worker.as_mut() {
            if self.0.shutdown.load(Ordering::Acquire) {
                let _ = exit.await;
            } else if matches!(
                exit.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ) {
                return Ok(());
            }
            *worker = None;
        }
        if self.0.shutdown.load(Ordering::Acquire) {
            // Also drains a manual operation left behind by a bounded shutdown.
            *self.0.runtime.lock().await = Runtime::default();
            self.0.shutdown.store(false, Ordering::Release);
            self.0.cancelled.store(false, Ordering::Release);
        }
        // A local transaction may have changed preferences or credentials.
        // Opening the remote cache, by contrast, may wait for a system vault.
        let recovery = self.0.data.recover().await;
        let ready = recovery.is_ok();
        if !ready {
            let mut runtime = self.0.runtime.lock().await;
            self.finish(&mut runtime, &recovery);
        }
        // A parked executor can itself be owned by a service adapter.
        // Acquire the worker's strong reference only when it actually runs.
        let service = Arc::downgrade(&self.0);
        let mut changes = self.0.data.changes();
        let (finished, exit) = tokio::sync::oneshot::channel();
        *worker = Some(exit);
        spawner.spawn(Box::pin(async move {
            // Closing the sender also acknowledges early returns and task drop.
            let _finished = finished;
            let Some(service) = service.upgrade().map(EncryptedSyncService) else { return };
            if ready && service.can_initialize_worker() {
                let initialized = {
                    let mut runtime = service.0.runtime.lock().await;
                    // A queued cold start must not reopen a quarantined client
                    // or overwrite a sign-out that completed while it waited.
                    if !service.can_initialize_worker() {
                        false
                    } else {
                        let result = service.initialize_client(&mut runtime).await;
                        service.finish(&mut runtime, &result);
                        result.is_ok()
                    }
                };
                if initialized {
                    service.auto_sync(true).await;
                }
            }
            // Keep observing after a failed cold unlock. An explicit recovery
            // or enable can resume the same worker without a process restart.
            loop {
                if service.0.shutdown.load(Ordering::Acquire) { break; }
                let mut forced = tokio::select! {
                    changed = changes.changed() => { if changed.is_err() { break; } false },
                    _ = service.0.wake.notified() => true,
                    _ = service.0.external_foreground.notified() => {
                        service.handle_external_foreground().await;
                        continue;
                    },
                    _ = service.0.external_schedule.notified() => {
                        if service.0.shutdown.load(Ordering::Acquire) { break; }
                        continue;
                    },
                    _ = service.external_poll(), if service.external_status().enabled => true,
                };
                if service.0.shutdown.load(Ordering::Acquire) { break; }
                let first = Instant::now();
                let mut deadline = tokio::time::Instant::now() + Duration::from_millis(750);
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep_until(deadline) => break,
                        changed = changes.changed() => {
                            if changed.is_err() { return; }
                            let elapsed = first.elapsed();
                            if elapsed >= Duration::from_secs(5) { break; }
                            deadline = tokio::time::Instant::now() + Duration::from_millis(750).min(Duration::from_secs(5) - elapsed);
                        },
                        _ = service.0.wake.notified() => { if service.0.shutdown.load(Ordering::Acquire) { return; } forced = true; },
                    }
                }
                let change = *changes.borrow_and_update();
                if forced || matches!(change.origin, crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User) { service.auto_sync(false).await; }
            }
        }));
        recovery
    }

    #[cfg(test)]
    pub(crate) async fn run_auto_sync_for_test(&self) {
        self.auto_sync(false).await;
    }

    async fn auto_sync(&self, startup: bool) {
        if self.external_status().provider.is_some() {
            let mut runtime = self.0.runtime.lock().await;
            self.auto_external(&mut runtime).await;
            return;
        }
        // A LocalOnly writer can overlap the debounce/capture boundary without
        // emitting another dirty generation when it finishes. Retain this
        // trigger briefly instead of losing it after SourceChanged. This budget
        // applies only to local contention, never transport/CAS/unknown results.
        let mut delays = [250, 750, 1_500, 3_000].into_iter();
        let mut retry_sequence = None;
        loop {
            if self.auto_sync_suspended() {
                return;
            }
            let mut runtime = self.0.runtime.lock().await;
            if self.auto_sync_suspended() || !runtime.settings.enabled || runtime.preview.is_some()
            {
                return;
            }
            if retry_sequence.is_some_and(|sequence| {
                self.0.cancelled.load(Ordering::Acquire)
                    || self.0.sequence.load(Ordering::Acquire) != sequence
            }) {
                return;
            }
            if runtime.key.is_none() && !(startup && runtime.settings.remember_key) {
                return;
            }
            if runtime.retry_at.is_some_and(|at| at > Instant::now()) {
                return;
            }
            self.begin();
            let result = self.run_once(&mut runtime).await;
            let local_busy = result.as_ref().err().is_some_and(|failure| {
                failure.code == crate::BackendErrorCode::Busy
                    && matches!(
                        failure.message.as_str(),
                        "sync_documents_source_changed" | "runtime_busy"
                    )
            });
            self.finish(&mut runtime, &result);
            let completed_sequence = self.0.sequence.load(Ordering::Acquire);
            // Pause/lock/manual work must be able to acquire the runtime during
            // the delay. Every retry revalidates the current service state.
            drop(runtime);
            #[cfg(test)]
            self.0.runtime_release_count.fetch_add(1, Ordering::Release);
            if !local_busy || self.0.cancelled.load(Ordering::Acquire) {
                return;
            }
            let Some(delay) = delays.next() else {
                return;
            };
            // A later manual operation owns its own outcome. In particular an
            // old local retry must never reconcile that operation's unknown PUT.
            retry_sequence = Some(completed_sequence);
            if self
                .until_shutdown(tokio::time::sleep(Duration::from_millis(delay)))
                .await
                .is_err()
            {
                return;
            }
        }
    }

    // Only interrupt transport or a backoff. Dropping a local restore or a journal write
    // would let the next worker race an unfinished local commit.
    pub(super) async fn until_shutdown<T>(
        &self,
        request: impl std::future::Future<Output = T>,
    ) -> SyncResult<T> {
        let stop = self.0.shutdown_signal.notified();
        tokio::pin!(stop);
        stop.as_mut().enable();
        if self.0.shutdown.load(Ordering::Acquire) {
            return Err(error("cancelled"));
        }
        tokio::select! {
            biased;
            _ = stop => Err(error("cancelled")),
            result = request => Ok(result),
        }
    }

    pub(crate) fn shutdown(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.0.shutdown.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        self.0.shutdown_signal.notify_waiters();
        self.0.wake.notify_one();
        self.drain_worker()
    }

    async fn drain_worker(&self) {
        let drain = async {
            let mut worker = self.0.worker.lock().await;
            if let Some(exit) = worker.as_mut() {
                let _ = exit.await;
                *worker = None;
            }
            *self.0.runtime.lock().await = Runtime::default();
        };
        // Leave time for host teardown within the iOS one-second deadline.
        // Retain the worker receipt and pending PUT journal on timeout.
        if tokio::time::timeout(Duration::from_millis(700), drain)
            .await
            .is_err()
        {
            log::warn!("Sync shutdown is still draining; restart will wait for completion");
        }
    }

    pub(crate) async fn suspend_for_quarantine(&self) {
        self.0.quarantined.store(true, Ordering::Release);
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        *runtime = Runtime::default();
        self.publish_external(&runtime, false, None);
        self.0.external_schedule.notify_one();
        self.update(|s| *s = EncryptedSyncStatus::initial(self.remote_origin()));
        self.finish(&mut runtime, &Err::<(), _>(error("recovery_required")));
    }

    /// Retire all pre-repair baselines and pending writes before the local
    /// fence can lift. The new epoch and pause are one durable settings write.
    pub(crate) async fn repair_offline(
        &self,
        repair: impl std::future::Future<Output = SyncResult<()>>,
    ) -> SyncResult<()> {
        self.0.quarantined.store(true, Ordering::Release);
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        *runtime = Runtime::default();
        self.publish_external(&runtime, false, None);
        self.0.external_schedule.notify_one();
        self.update(|s| *s = EncryptedSyncStatus::initial(self.remote_origin()));
        let result = async {
            self.load_client_state(&mut runtime).await?;
            self.pause_external_for_repair(&mut runtime).await?;
            let settings = &mut runtime.settings;
            settings.enabled = false;
            settings.last_success = None;
            settings.last_generation = None;
            settings.local_image_epoch = settings
                .local_image_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            self.save_settings(&runtime).await?;
            self.retire_repaired_external(&mut runtime).await?;
            repair.await
        }
        .await;
        if result.is_ok() {
            self.0.quarantined.store(false, Ordering::Release);
        }
        self.finish(&mut runtime, &result);
        result
    }
}
