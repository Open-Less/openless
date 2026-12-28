//! Conditional publication and read-back of one authenticated portable image.
//! The local journal retains the exact bytes for a retry, including the nonce.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    expected: Option<String>,
    generation: Revision,
    wire: String,
    // Old journals have no dispatch marker. Treat them as possibly committed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    uncommitted: bool,
}

impl Proposal {
    pub(super) fn new(expected: Option<String>, generation: Revision, bytes: Vec<u8>) -> Self {
        Self {
            // Initial exports are journalled before the preflight read. Updates
            // are journalled at dispatch and need no second copy in the usual case.
            uncommitted: expected.is_none(),
            expected,
            generation,
            wire: STANDARD.encode(bytes),
        }
    }

    pub(super) fn can_discard(&self) -> bool {
        self.uncommitted
    }

    fn bytes(&self) -> SyncResult<Vec<u8>> {
        STANDARD
            .decode(&self.wire)
            .map_err(|_| error("recovery_required"))
    }
}

#[derive(Serialize, Deserialize)]
struct Pin {
    vault: String,
    key: String,
    revision: Revision,
    digest: String,
}

pub(super) struct Head {
    pub(super) image: Image,
    pub(super) version: String,
    pub(super) digest: String,
}

impl Head {
    fn new(image: Image, version: String, bytes: &[u8]) -> Self {
        Self {
            image,
            version,
            digest: hex::encode(Sha256::digest(bytes)),
        }
    }
}

async fn unlock(
    identity: String,
    input: SecretInput,
    bytes: Vec<u8>,
) -> SyncResult<(Image, DerivedKey)> {
    tokio::task::spawn_blocking(move || {
        let password = NormalizedPassword::new(input).map_err(protocol_error)?;
        portable::unlock(&identity, &bytes, &password)
    })
    .await
    .map_err(|_| error("crypto_worker_failed"))?
}

impl EncryptedSyncService {
    async fn check_pin(&self, identity: &str, head: &Head) -> SyncResult<()> {
        let id = owner(identity);
        let remote = &head.image;
        if let Some(pin) = self.0.local.read::<Pin>(&id, "pin").await? {
            if pin.vault != remote.vault_id
                || pin.key != remote.key_id
                || pin.revision > remote.revision
                || (pin.revision == remote.revision && pin.digest != head.digest)
            {
                return Err(error("revision_conflict"));
            }
            if pin.revision == remote.revision {
                return Ok(());
            }
        }
        self.0
            .local
            .write(
                &id,
                "pin",
                Pin {
                    vault: remote.vault_id.clone(),
                    key: remote.key_id.clone(),
                    revision: remote.revision,
                    digest: head.digest.clone(),
                },
            )
            .await
    }

    async fn set_key(
        &self,
        target: &mut Target,
        key: DerivedKey,
        remember: bool,
    ) -> SyncResult<()> {
        let mut next = target.binding.clone();
        next.remember = remember;
        let id = target.owner();
        self.0
            .local
            .remember(&id, &next.vault, &next.key, &key, remember)
            .await?;
        if let Err(failure) = self.save_binding(&next).await {
            if remember && !target.binding.remember {
                self.0.local.forget(&id, &next.vault, &next.key).await?;
            }
            return Err(failure);
        }
        target.binding = next;
        target.key = Some(Arc::new(key));
        target.retry_at = None;
        Ok(())
    }

    pub(super) async fn unlock_target(
        &self,
        target: &mut Target,
        input: SecretInput,
        remember: bool,
    ) -> SyncResult<()> {
        let (bytes, remote) = match self
            .until_shutdown(target.store.read(None))
            .await?
            .map_err(transport_error)?
        {
            Read::Found { bytes, version } => {
                let digest = hex::encode(Sha256::digest(&bytes));
                (bytes, Some((version, digest)))
            }
            Read::Missing => (
                self.0
                    .local
                    .read::<Proposal>(&target.owner(), "pending")
                    .await?
                    .filter(|p| p.expected.is_none())
                    .ok_or_else(|| error("cloud_deleted"))?
                    .bytes()?,
                None,
            ),
            _ => return Err(error("invalid_response")),
        };
        let (image, key) = unlock(target.store.identity().into(), input, bytes).await?;
        if image.vault_id != target.binding.vault || image.key_id != target.binding.key {
            return Err(error("revision_conflict"));
        }
        if let Some((version, digest)) = remote {
            if target
                .binding
                .revision
                .is_some_and(|revision| image.revision < revision)
            {
                return Err(error("revision_conflict"));
            }
            self.check_pin(
                target.store.identity(),
                &Head {
                    image,
                    version,
                    digest,
                },
            )
            .await?;
        }
        self.set_key(target, key, remember).await
    }

    pub(super) async fn replace_external_credentials(
        &self,
        current: &mut Target,
        config: ExternalSyncConfig,
        input: SecretInput,
        remember: bool,
    ) -> SyncResult<()> {
        let store = (self.0.objects)(&config).map_err(transport_error)?;
        // Check identity before transmitting any replacement secret. Keep the
        // current binding, receipt journal and baseline intact on failure.
        if store.identity() != current.store.identity() {
            return Err(error("external_target_mismatch"));
        }
        let mut binding = current.binding.clone();
        binding.config = config;
        let mut replacement = Target::new(binding, store);
        self.unlock_target(&mut replacement, input, remember)
            .await?;
        *current = replacement;
        Ok(())
    }

    pub(super) async fn configure_target(
        &self,
        runtime: &mut Runtime,
        config: ExternalSyncConfig,
        input: SecretInput,
        remember: bool,
    ) -> SyncResult<()> {
        let store = (self.0.objects)(&config).map_err(transport_error)?;
        let id = owner(store.identity());
        let mut initial = None;
        let (image, key) = match self
            .until_shutdown(store.read(None))
            .await?
            .map_err(transport_error)?
        {
            Read::Found { version, bytes } => {
                let digest = hex::encode(Sha256::digest(&bytes));
                let (image, key) = unlock(store.identity().into(), input, bytes).await?;
                let head = Head {
                    image,
                    version,
                    digest,
                };
                self.check_pin(store.identity(), &head).await?;
                (head.image, key)
            }
            Read::Missing => {
                if self.0.local.read::<Pin>(&id, "pin").await?.is_some() {
                    return Err(error("cloud_deleted"));
                }
                // This is a first export only. No new device can silently resurrect a removed head.
                let scope = SyncScope {
                    service_origin: documents::OBJECT_ORIGIN.into(),
                    owner_github_id: id.clone(),
                    vault_id: uuid::Uuid::new_v4().to_string(),
                    key_id: uuid::Uuid::new_v4().to_string(),
                    device_id: self.0.data.device().id.clone(),
                };
                let captured = self.export_local(scope).await?;
                let generation = captured.generation;
                let scoped = self
                    .sync_documents_at(captured.documents.documents().clone(), Revision::new(1))?;
                let identity = store.identity().to_owned();
                let (image, key, bytes) = tokio::task::spawn_blocking(move || {
                    let password = NormalizedPassword::new(input).map_err(protocol_error)?;
                    let (image, key) =
                        portable::create(&password, scoped.documents().clone(), now_ms())?;
                    let bytes = portable::seal(&identity, &image, &key)?;
                    Ok::<_, BackendError>((image, key, bytes))
                })
                .await
                .map_err(|_| error("crypto_worker_failed"))??;
                initial = Some(Proposal::new(None, generation, bytes));
                (image, key)
            }
            Read::Unchanged => return Err(error("invalid_response")),
        };
        let binding = Binding {
            config,
            vault: image.vault_id,
            key: image.key_id,
            enabled: true,
            remember: false,
            epoch: runtime.settings.local_image_epoch,
            alternate: false,
            last_success: None,
            revision: None,
            generation: None,
            version: None,
        };
        let mut target = Target::new(binding, store);
        // A newly selected connection always starts with an explicit review of an existing object.
        // Pins and encrypted conflict backups survive a disconnect, writable journals do not.
        self.0.local.remove(&id, "observed").await?;
        if let Some(proposal) = initial {
            self.0.local.write(&id, "pending", proposal).await?;
        } else {
            self.0.local.remove(&id, "pending").await?;
        }
        self.set_key(&mut target, key, remember).await?;
        runtime.external = Some(target);
        let target = runtime
            .external
            .as_mut()
            .ok_or_else(|| error("recovery_required"))?;
        self.replicate(target, None).await
    }

    pub(super) async fn authenticate(
        &self,
        target: &Target,
        version: String,
        bytes: Vec<u8>,
    ) -> SyncResult<Head> {
        let identity = target.store.identity().to_owned();
        let key = target.key()?;
        let head = tokio::task::spawn_blocking(move || {
            let image = portable::open(&identity, &bytes, &key)?;
            Ok::<_, BackendError>(Head::new(image, version, &bytes))
        })
        .await
        .map_err(|_| error("crypto_worker_failed"))??;
        if head.image.vault_id != target.binding.vault
            || head.image.key_id != target.binding.key
            || target
                .binding
                .revision
                .is_some_and(|rev| head.image.revision < rev)
        {
            return Err(error("revision_conflict"));
        }
        self.check_pin(target.store.identity(), &head).await?;
        Ok(head)
    }

    // A failed or interrupted PUT is reconciled by exact read-back. An older proposal is
    // never replayed after a competing writer has changed its conditional version.
    pub(super) async fn submit(
        &self,
        target: &mut Target,
        proposal: &Proposal,
        current: Option<Read>,
    ) -> SyncResult<Option<Head>> {
        let id = target.owner();
        let bytes = proposal.bytes()?;
        let recovering = current.is_some();
        if let Some(current) = current {
            match current {
                Read::Found {
                    version,
                    bytes: found,
                } if found == bytes => {
                    let head = self.authenticate(target, version, found).await?;
                    self.finish_proposal(target, proposal, &head).await?;
                    return Ok(None);
                }
                Read::Found {
                    version,
                    bytes: found,
                } if proposal.expected.as_ref() != Some(&version) => {
                    let head = self.authenticate(target, version, found).await?;
                    self.0.local.remove(&id, "pending").await?;
                    return Ok(Some(head));
                }
                Read::Missing if proposal.expected.is_some() => return Err(error("cloud_deleted")),
                Read::Unchanged => return Err(error("invalid_response")),
                _ => {}
            }
        }
        // Only an initial create can commit the original snapshot after another edit.
        // That edit remains local and is merged against the created baseline afterwards.
        if proposal.expected.is_some() && self.0.data.generation()? != proposal.generation {
            self.0.local.remove(&id, "pending").await?;
            return Err(error("stale_review"));
        }
        // Once dispatched, always finish the exact read-back before releasing the runtime.
        if let Err(cancelled) = self.check_external_running() {
            // A fresh update has never left this process. Keep initial creates and
            // previously dispatched journals available for exact recovery.
            if !recovering {
                self.0.local.remove(&id, "pending").await?;
            }
            return Err(cancelled);
        }
        if proposal.uncommitted {
            let mut dispatched = proposal.clone();
            dispatched.uncommitted = false;
            self.0.local.write(&id, "pending", dispatched).await?;
            if let Err(cancelled) = self.check_external_running() {
                self.0.local.write(&id, "pending", proposal.clone()).await?;
                return Err(cancelled);
            }
        }
        // Interruption after dispatch is not a refusal. Leave pending intact.
        match self
            .until_shutdown(
                target
                    .store
                    .write(proposal.expected.as_deref(), &bytes, &|| {
                        self.check_external_running().is_ok()
                    }),
            )
            .await?
        {
            Ok(()) | Err(StoreError::OutcomeUnknown) => {}
            Err(failure) => {
                // A proven refusal of this dispatch says nothing about an
                // earlier uncertain attempt. Never clear such a receipt.
                if !recovering || proposal.uncommitted {
                    let mut rejected = proposal.clone();
                    rejected.uncommitted = true;
                    self.0.local.write(&id, "pending", rejected).await?;
                }
                if failure != StoreError::Conflict {
                    return Err(transport_error(failure));
                }
            }
        }
        let Read::Found {
            version,
            bytes: found,
        } = self
            .until_shutdown(target.store.read(None))
            .await?
            .map_err(|_| error("outcome_unknown"))?
        else {
            return Err(error("outcome_unknown"));
        };
        let accepted = found == bytes;
        let head = self.authenticate(target, version, found).await?;
        if accepted {
            self.finish_proposal(target, proposal, &head).await?;
            return Ok(None);
        }
        if proposal.expected.as_ref() == Some(&head.version) {
            return Err(error("outcome_unknown"));
        }
        self.0.local.remove(&id, "pending").await?;
        Ok(Some(head))
    }

    async fn finish_proposal(
        &self,
        target: &mut Target,
        proposal: &Proposal,
        head: &Head,
    ) -> SyncResult<()> {
        if proposal.expected.is_none() {
            self.save_head(target, head, proposal.generation).await?;
        } else if self.0.data.generation()? == proposal.generation {
            self.install_head(target, head, proposal.generation, true)
                .await?;
        } else {
            // Never replay an accepted restore over an edit made while its response was in flight.
            self.0.local.remove(&target.owner(), "pending").await?;
            self.0.wake.notify_one();
            return Err(error("stale_review"));
        }
        self.0.local.remove(&target.owner(), "pending").await?;
        if self.0.data.generation()? != proposal.generation {
            self.0.wake.notify_one();
        }
        Ok(())
    }
}
