use super::*;
use crate::local_documents::Revision;

pub(crate) enum Action {
    Sync,
    Checkpoint,
    Garbage,
    Revoke(String),
    Rotate,
    Resolve {
        conflict_id: String,
        reviewed: Versions,
        choice: Option<String>,
    },
}
fn display(row: &LocalRecord, seed: &Secret) -> SyncConflict {
    let mask = |text: &str| {
        use hmac::{Hmac, KeyInit, Mac};
        let mut mac =
            Hmac::<sha2::Sha256>::new_from_slice(seed.as_ref()).expect("fixed length HMAC key");
        mac.update(b"openless.conflict");
        mac.update(text.as_bytes());
        vault::encode(mac.finalize().into_bytes())
    };
    let (conflict_id, reviewed_versions) = if row.scope == SyncScope::Credentials {
        (
            format!("credentials:{}", mask(&row.id)),
            row.versions
                .iter()
                .map(|v| v.as_deref().map(mask))
                .collect(),
        )
    } else {
        (row.id.clone(), row.versions.clone())
    };
    SyncConflict {
        conflict_id,
        scope: row.scope,
        reviewed_versions,
    }
}
impl SyncService {
    async fn ingest(
        &self,
        store: &CoreSyncStore,
        actor: &mut Actor,
        joining: bool,
    ) -> SyncResult<Revision> {
        let scopes = actor.scopes().clone();
        let (generation, rows) = if joining {
            bridge::capture_initial(store, &scopes, self.mobile).await?
        } else {
            bridge::capture(store, &scopes, self.mobile).await?
        };
        actor.local.ingest(&scopes, rows)?;
        actor.local.source_generation = Some(generation.get());
        let (pending_changes, conflict_count) = actor.local.counts(&scopes)?;
        {
            let mut s = self.status.lock();
            s.pending_changes = pending_changes;
            s.conflict_count = conflict_count;
        }
        Ok(generation)
    }
    pub(super) async fn finish(
        &self,
        store: &CoreSyncStore,
        actor: &mut Actor,
        generation: Revision,
    ) -> SyncResult<SyncStatus> {
        let scopes = actor.scopes().clone();
        #[cfg(test)]
        if crate::sync::INTERRUPT_PROJECTION.try_with(|_| ()).is_ok() {
            return Err(error("projection_interrupted"));
        }
        let rows = actor.local.materialize(&scopes)?;
        let actual = bridge::apply(store, &scopes, generation, rows, self.mobile).await?;
        let mut status = self.status();
        let pin = actor.pin()?;
        status.remote_pin = Some(json(&pin)?);
        (status.pending_changes, status.conflict_count) = actor.local.counts(&scopes)?;
        status.last_synced_at = Some(store::now_ms());
        status.set_idle();
        self.commit_status(status, |bytes| {
            actor
                .local
                .mark_applied(&scopes, actual, &pin.digest, bytes)?;
            Ok(())
        })
    }
    pub(crate) async fn create(
        &self,
        store: &CoreSyncStore,
        pass: Option<String>,
    ) -> SyncResult<CreatedVault> {
        let root = RecoveryRoot::generate()?;
        let prior = self.status();
        let mut actor = self.bind(root.address()?, pass).await?;
        let result = async {
            let generation = self.ingest(store, &mut actor, false).await?;
            self.network(actor.create(&root)).await?;
            self.finish(store, &mut actor, generation).await
        }
        .await;
        // A lost response may follow the remote commit. Never discard the only recovery copy.
        let status = match result {
            Ok(s) => s,
            Err(e) if actor.local.load_intent()?.is_some() || actor.local.anchor()?.is_some() => {
                let mut s = self.status();
                s.state = SyncState::Error;
                s.error_code = Some(e.message);
                *self.status.lock() = s.clone();
                s
            }
            Err(e) => {
                self.seed.lock().take();
                self.persist(prior, true)?;
                self.credentials
                    .remove_sync_secret(SyncSecretAccount::new("sync.device_seed")?)
                    .await
                    .map_err(|_| error("secure_storage_denied"))?;
                return Err(e);
            }
        };
        Ok(CreatedVault {
            recovery_phrase: root.phrase().to_string(),
            status,
        })
    }
    pub(crate) async fn pairing(&self, address: String, pin: String) -> SyncResult<PairingRequest> {
        let address: Address = parse(&address)?;
        let pin: openless_sync_client::Pin = parse(&pin)?;
        if pin.height == 0
            || vault::decode(&pin.digest)?.len() != 32
            || vault::decode(&address.root)?.len() != 32
            || vault::decode(&address.vault)?.len() != 16
            || vault::decode(&address.tip)?.len() != 16
        {
            return Err(error("invalid_input"));
        }
        let actor = if self.status().device_id.is_some() && self.address()? == address {
            self.actor().await?
        } else {
            self.bind(address, None).await?
        };
        Ok(PairingRequest {
            request_json: json(&actor.pairing_request(&pin)?)?,
            device_fingerprint: actor.identity().into(),
        })
    }
    pub(crate) async fn approve(
        &self,
        store: &CoreSyncStore,
        request: String,
        fingerprint: String,
    ) -> SyncResult<String> {
        self.resume_projection(store).await?;
        let mut actor = self.actor().await?;
        let generation = self.ingest(store, &mut actor, false).await?;
        let request = parse(&request)?;
        let receipt = self.network(actor.approve(request, &fingerprint)).await?;
        self.finish(store, &mut actor, generation).await?;
        json(&receipt)
    }
    pub(crate) async fn receipt(&self, fingerprint: String) -> SyncResult<String> {
        json(&self.actor().await?.receipt(&fingerprint)?)
    }
    pub(crate) async fn enroll(
        &self,
        store: &CoreSyncStore,
        receipt: String,
        pass: Option<String>,
    ) -> SyncResult<SyncStatus> {
        let receipt: ApprovalReceipt = parse(&receipt)?;
        let mut actor = self.actor().await?;
        if actor.local.anchor()?.is_some() {
            return Err(error("already_enrolled"));
        }
        if pass.is_some() && !self.status().passphrase_required {
            self.unlock(None, Some(pass)).await?;
        }
        let generation = self.ingest(store, &mut actor, true).await?;
        self.network(actor.enroll(&receipt)).await?;
        self.finish(store, &mut actor, generation).await
    }
    pub(crate) async fn recover(
        &self,
        store: &CoreSyncStore,
        phrase: String,
        receipt: Option<String>,
        pass: Option<String>,
    ) -> SyncResult<SyncStatus> {
        let phrase = Zeroizing::new(phrase);
        let root =
            RecoveryRoot::from_phrase(&phrase).map_err(|_| error("invalid_recovery_phrase"))?;
        let receipt: Option<ApprovalReceipt> = receipt.as_deref().map(parse).transpose()?;
        let addr = root.address()?;
        let mut actor = if self.status().device_id.is_some() && self.address()? == addr {
            let anchored: bool = Db::shared(&Scope::data_dir(&self.path))?.read(|db| {
                db.query_row("SELECT EXISTS(SELECT 1 FROM sync_anchor)", [], |row| {
                    row.get(0)
                })
                .map_err(|_| error("local_storage_unavailable"))
            })?;
            if anchored {
                return Err(error("disconnect_first"));
            }
            if self.status().passphrase_required {
                self.unlock(pass, None).await?;
            } else if pass.is_some() {
                self.unlock(None, Some(pass)).await?;
            }
            self.actor().await?
        } else {
            self.bind(addr, pass).await?
        };
        if actor.local.anchor()?.is_some() {
            return Err(error("disconnect_first"));
        }
        let generation = self.ingest(store, &mut actor, true).await?;
        let mut s = self.status();
        s.warning_code = receipt.is_none().then(|| "recovery_without_anchor".into());
        self.save(s)?;
        self.network(actor.recover(&root, receipt.as_ref())).await?;
        self.finish(store, &mut actor, generation).await
    }
    pub(crate) async fn devices(&self) -> SyncResult<Vec<String>> {
        Ok(self
            .actor()
            .await?
            .member_ids()?
            .map(str::to_owned)
            .collect())
    }
    pub(crate) async fn conflicts(&self, store: &CoreSyncStore) -> SyncResult<Vec<SyncConflict>> {
        self.resume_projection(store).await?;
        let mut actor = self.actor().await?;
        let scopes = actor.scopes().clone();
        let (_, rows) = bridge::capture(store, &scopes, self.mobile).await?;
        actor.local.ingest_for_review(&scopes, rows)?;
        let seed = self.active_seed().await?;
        Ok(actor
            .conflicts()?
            .iter()
            .map(|r| display(r, &seed))
            .collect())
    }
    async fn resolve(
        &self,
        actor: &mut Actor,
        id: String,
        reviewed: Versions,
        choice: Option<String>,
    ) -> SyncResult<()> {
        let seed = self.active_seed().await?;
        for row in actor.conflicts()? {
            let public = display(&row, &seed);
            if public.conflict_id != id {
                continue;
            }
            if public.reviewed_versions != reviewed || !reviewed.contains(&choice) {
                return Err(error("busy"));
            }
            let selected = if row.scope == SyncScope::Credentials {
                row.versions
                    .iter()
                    .find(|v| {
                        let single = LocalRecord::new(row.scope, &row.id, (*v).clone());
                        display(&single, &seed).reviewed_versions.contains(&choice)
                    })
                    .cloned()
                    .ok_or_else(|| error("busy"))?
            } else {
                choice
            };
            return Ok(actor.resolve(&row, selected)?);
        }
        Err(error("busy"))
    }
    pub(crate) async fn perform(
        &self,
        store: &CoreSyncStore,
        action: Action,
    ) -> SyncResult<SyncStatus> {
        self.resume_projection(store).await?;
        let mut actor = self.actor().await?;
        let generation = self.ingest(store, &mut actor, false).await?;
        match action {
            Action::Sync => self.network(actor.sync()).await?,
            Action::Checkpoint => self.network(actor.checkpoint()).await?,
            Action::Garbage => {
                self.network(actor.collect_garbage()).await?;
            }
            Action::Revoke(id) => self.network(actor.revoke(&id)).await?,
            Action::Rotate => self.network(actor.rotate()).await?,
            Action::Resolve {
                conflict_id,
                reviewed,
                choice,
            } => {
                self.resolve(&mut actor, conflict_id, reviewed, choice)
                    .await?;
                self.network(actor.sync()).await?;
            }
        }
        self.finish(store, &mut actor, generation).await
    }
}

impl SyncStatus {
    /// Check a recovery form against this device's vault before the user gives up
    /// its binding. The actual restore still authenticates the remote and receipt.
    pub fn check_recovery_key(
        &self,
        phrase: &str,
        receipt: Option<&str>,
    ) -> Result<(), crate::BackendError> {
        let root =
            RecoveryRoot::from_phrase(phrase).map_err(|_| error("invalid_recovery_phrase"))?;
        let expected: Address = parse(
            self.vault_address
                .as_deref()
                .ok_or_else(|| error("vault_required"))?,
        )?;
        if root.address()? != expected {
            return Err(error("invalid_recovery_phrase"));
        }
        if let Some(raw) = receipt {
            parse::<ApprovalReceipt>(raw).map_err(|_| error("invalid_receipt"))?;
        }
        Ok(())
    }
}
