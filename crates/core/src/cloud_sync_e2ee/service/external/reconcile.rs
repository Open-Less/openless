//! Three-way merge against the last acknowledged image. Only an exact, authenticated
//! read-back can become a restore source or advance the local merge baseline.
use super::transfer::{Head, Proposal};
use super::*;

struct Capture {
    generation: Revision,
    documents: ValidatedSyncDocuments,
    edits: LocalEdits,
}

fn slot(alternate: bool) -> &'static str {
    if alternate {
        "baseline-b"
    } else {
        "baseline-a"
    }
}

impl EncryptedSyncService {
    #[cfg(test)]
    pub(crate) fn pause_download_for_test(&self) -> &(tokio::sync::Notify, tokio::sync::Notify) {
        self.0.before_download.get_or_init(Default::default)
    }

    async fn baseline_image(&self, target: &Target) -> SyncResult<Option<Image>> {
        let Some(revision) = target.binding.revision else {
            return Ok(None);
        };
        let image = self
            .0
            .local
            .read::<Image>(&target.owner(), slot(target.binding.alternate))
            .await?
            .ok_or_else(|| error("recovery_required"))?;
        if image.revision != revision
            || image.vault_id != target.binding.vault
            || image.key_id != target.binding.key
        {
            return Err(error("recovery_required"));
        }
        Ok(Some(image))
    }

    fn scoped_image(&self, image: &Image) -> SyncResult<Image> {
        if !self.0.config.mobile_product_whitelist {
            return Ok(image.clone());
        }
        let scope = self.sync_documents_at(image.documents.clone(), image.revision)?;
        image.project(scope.documents().clone())
    }

    async fn capture_external(
        &self,
        target: &Target,
        baseline: Option<&Image>,
    ) -> SyncResult<Capture> {
        let local = self
            .export_local(target.scope(self.0.data.device().id.clone()))
            .await?;
        let scoped = self.sync_documents_at(
            local.documents.documents().clone(),
            local.documents.observed_revision(),
        )?;
        let owner = target.owner();
        let mut edits = self
            .0
            .local
            .read::<LocalEdits>(&owner, "observed")
            .await?
            .unwrap_or_default();
        let modified = if edits.contiguous(target.binding.generation, local.generation) {
            self.0.data.user_commit_ms(local.generation)
        } else {
            None
        };
        if self.0.data.generation()? != local.generation {
            return Err(error("stale_review"));
        }
        let generation = local.generation;
        let ancestor = baseline.cloned();
        let capture = tokio::task::spawn_blocking(move || {
            edits.observe(ancestor.as_ref(), &scoped, generation, modified);
            Capture {
                generation,
                documents: scoped,
                edits,
            }
        })
        .await
        .map_err(|_| error("crypto_worker_failed"))?;
        if target.binding.generation != Some(generation) {
            self.0
                .local
                .write(&owner, "observed", capture.edits.clone())
                .await?;
        }
        Ok(capture)
    }

    pub(super) async fn observe_while_paused(&self, target: &Target) -> SyncResult<()> {
        if target.binding.generation == Some(self.0.data.generation()?) {
            return Ok(());
        }
        let baseline = self.baseline_image(target).await?;
        let scoped = baseline
            .as_ref()
            .map(|b| self.scoped_image(b))
            .transpose()?;
        self.capture_external(target, scoped.as_ref()).await?;
        Ok(())
    }

    pub(super) async fn save_head(
        &self,
        target: &mut Target,
        head: &Head,
        generation: Revision,
    ) -> SyncResult<()> {
        let id = target.owner();
        let scope = target.scope(self.0.data.device().id.clone());
        let image = &head.image;
        let scoped = self.sync_documents_at(image.documents.clone(), image.revision)?;
        // Publish into the inactive slot first. The atomic binding replacement is the
        // only commit point, so a restart always sees a matching revision and image.
        let mut next = target.binding.clone();
        next.alternate = !next.alternate;
        self.0
            .local
            .write(&id, slot(next.alternate), image.clone())
            .await?;
        self.0
            .data
            .baseline(scope, scoped.documents().clone(), image.revision)
            .await?;
        next.revision = Some(image.revision);
        next.version = Some(head.version.clone());
        next.generation = Some(generation);
        next.last_success = Some(crate::timestamps::now_utc_text());
        self.save_binding(&next).await?;
        target.binding = next;
        target.review = None;
        target.retry_at = None;
        self.0.local.remove(&id, "observed").await?;
        Ok(())
    }

    pub(super) async fn install_head(
        &self,
        target: &mut Target,
        head: &Head,
        generation: Revision,
        verified_put: bool,
    ) -> SyncResult<()> {
        let scope = target.scope(self.0.data.device().id.clone());
        let captured = self.export_local(scope.clone()).await?;
        if captured.generation != generation {
            return Err(error("stale_review"));
        }
        let local = self.sync_documents_at(
            captured.documents.documents().clone(),
            captured.documents.observed_revision(),
        )?;
        let desired = self.sync_documents_at(head.image.documents.clone(), head.image.revision)?;
        let applied = if same_documents(local.documents(), desired.documents()) {
            if !verified_put {
                self.check_external_running()?;
            }
            generation
        } else {
            let desired = self.prepare_local_restore(
                &desired,
                captured.documents.documents(),
                head.image.revision,
            )?;
            let context = RestoreContext {
                scope: scope.clone(),
                operation_id: uuid::Uuid::new_v4().to_string(),
                observed_revision: head.image.revision,
                local_generation: generation,
                target_device: self.0.data.device(),
            };
            if !verified_put {
                #[cfg(test)]
                if let Some((arrived, release)) = self.0.before_download.get() {
                    arrived.notify_one();
                    release.notified().await;
                }
                self.check_external_running()?;
            }
            let restored = self.0.data.restore(desired, context).await?;
            self.emit_restored(&scope, &restored);
            restored.generation
        };
        self.save_head(target, head, applied).await
    }

    pub(super) async fn replicate(
        &self,
        target: &mut Target,
        approval: Option<(String, portable::Decision)>,
    ) -> SyncResult<()> {
        let id = target.owner();
        if target.key.is_none() && target.binding.remember {
            target.key = self
                .0
                .local
                .remembered(&id, &target.binding.vault, &target.binding.key)
                .await?
                .map(Arc::new);
        }
        target.key()?;
        let pending = self.0.local.read::<Proposal>(&id, "pending").await?;
        let clean = target.binding.generation == Some(self.0.data.generation()?);
        let conditional =
            clean && pending.is_none() && approval.is_none() && target.review.is_none();
        let mut captured = None;
        let mut baseline = None;
        // Take the local observation even when the network is offline. Later edits must not
        // refresh an unrelated conflict's timestamp on the next successful request.
        if !clean && pending.is_none() {
            baseline = self
                .baseline_image(target)
                .await?
                .as_ref()
                .map(|image| self.scoped_image(image))
                .transpose()?;
            captured = Some(self.capture_external(target, baseline.as_ref()).await?);
        }
        let known = if conditional {
            target.binding.version.as_deref()
        } else {
            None
        };
        if pending.is_none() {
            self.check_external_running()?;
        }
        let current = self
            .until_shutdown(target.store.read(known))
            .await?
            .map_err(transport_error)?;
        let mut head = if let Some(proposal) = pending {
            if approval.is_some() {
                return Err(error("stale_review"));
            }
            let Some(head) = self.submit(target, &proposal, Some(current)).await? else {
                return Ok(());
            };
            head
        } else {
            match current {
                Read::Unchanged if known.is_some() => {
                    target.binding.last_success = Some(crate::timestamps::now_utc_text());
                    return Ok(());
                }
                Read::Unchanged => return Err(error("invalid_response")),
                Read::Missing => return Err(error("cloud_deleted")),
                Read::Found { version, bytes } => self.authenticate(target, version, bytes).await?,
            }
        };
        if baseline.is_none() && target.binding.revision.is_some() {
            baseline = self
                .baseline_image(target)
                .await?
                .as_ref()
                .map(|image| self.scoped_image(image))
                .transpose()?;
        }
        let mut approval = approval;
        // A contention retry must re-authenticate and recompute the merge. Never reuse a choice.
        for _ in 0..3 {
            self.check_external_running()?;
            let local = match captured.take() {
                Some(local) => local,
                None => self.capture_external(target, baseline.as_ref()).await?,
            };
            let choice = match approval.take() {
                None => None,
                Some((token, side)) => {
                    let review = target.review.take().ok_or_else(|| error("stale_review"))?;
                    if review.token != token
                        || review.generation != local.generation
                        || review.version != head.version
                        || review.digest != head.digest
                    {
                        return Err(error("stale_review"));
                    }
                    if let portable::Decision::Items(items) = &side {
                        if items.len() != review.conflicts.len()
                            || !review.conflicts.iter().all(|c| items.contains_key(&c.id))
                        {
                            target.review = Some(review);
                            return Err(error("stale_review"));
                        }
                    }
                    Some(side)
                }
            };
            let reviewed = choice.is_some();
            let remote = self.scoped_image(&head.image)?;
            let base = baseline.clone();
            let generation = local.generation;
            let original = local.documents.documents().clone();
            let merged = tokio::task::spawn_blocking(move || {
                portable::plan(
                    base.as_ref(),
                    &local.documents,
                    &local.edits,
                    &remote,
                    now_ms(),
                    choice.as_ref(),
                )
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))?;
            let (merged, stamps, resolved) = match merged? {
                portable::Plan::Review(conflicts) => {
                    target.review = Some(Review {
                        token: uuid::Uuid::new_v4().to_string(),
                        generation,
                        version: head.version.clone(),
                        digest: head.digest.clone(),
                        conflicts,
                    });
                    return Ok(());
                }
                portable::Plan::Ready(result) => *result,
            };
            if self.0.data.generation()? != generation {
                return Err(error("stale_review"));
            }
            if resolved || reviewed {
                self.0.local.write(&id, "backup-local", original).await?;
                self.0
                    .local
                    .write(&id, "backup-remote", head.image.clone())
                    .await?;
            }
            let remote = head.image.checked()?;
            let scoped = self.reconcile_upload_style_references(&merged, &remote)?;
            let upload = self.prepare_upload(&scoped, remote.documents())?;
            // Identical content may have been edited independently at different
            // times. Preserve the newer stamp for the next offline peer.
            let stamps = stamps.for_upload(upload.documents(), &head.image);
            if same_documents(upload.documents(), remote.documents()) && stamps == head.image.stamps
            {
                return self.install_head(target, &head, generation, false).await;
            }
            self.check_external_running()?;
            let identity = target.store.identity().to_owned();
            let key = target.key()?;
            let expected = head.version;
            let bytes = tokio::task::spawn_blocking(move || {
                let next = portable::next(&head.image, upload.documents().clone(), stamps)?;
                portable::seal(&identity, &next, &key)
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            let proposal = Proposal::new(Some(expected), generation, bytes);
            self.0.local.write(&id, "pending", proposal.clone()).await?;
            let Some(newer) = self.submit(target, &proposal, None).await? else {
                return Ok(());
            };
            if reviewed {
                target.review = None;
                return Err(error("stale_review"));
            }
            head = newer;
        }
        Err(error("revision_conflict"))
    }
}
