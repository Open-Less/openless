//! One actor per local replica. Hosts persist configuration through SyncPreferences,
//! then submit only the exact accepted disclosure to SyncEnginePort.
//!
//! On a trusted device RequestPairing returns a private invitation. Pass it to
//! Enroll on the new device, compare its complete fingerprint out of band, then
//! submit the request and confirmed fingerprint to Approve. Pass that signed
//! receipt to Enroll to materialize the selected scopes. Never log these payloads.
//! If creation was interrupted, retry Create to return the original backup.
mod details;
mod device_store;
mod identity;
use device_store::DeviceStore;
mod ledger;
mod login;
mod reconnect;
mod transport;
use identity::{Device, Invitation as Invite, Request, members, parse, private, value};
use ledger::{Ledger, scopes};
use openless_credentials_contract::*;
use openless_sync_client::{
    self as engine, LocalLedger,
    protocol::{Epoch, Tip, vault},
};
use openless_sync_contract::*;
use openless_values::{BoxFuture, DeviceId, Generation, OperationId, Revision};
use std::sync::Arc;
use tokio::sync::Mutex;
pub use transport::{Directories, WebDav};
use zeroize::Zeroizing;

fn protocol_error(e: engine::protocol::Fault) -> SyncError {
    error(e.into())
}
fn error(e: engine::Fault) -> SyncError {
    use engine::Fault::*;
    match e {
        Integrity => SyncError::Integrity,
        Revoked => SyncError::Revoked,
        Rollback => SyncError::Rollback,
        Missing | Status(404) => SyncError::Missing,
        State | Precondition => SyncError::Conflict,
        Busy => SyncError::Busy,
        Weak => SyncError::Unsupported,
        Format => SyncError::InvalidData,
        Limit | Status(413 | 507) => SyncError::Limit,
        Storage => SyncError::Storage,
        Status(401 | 403) => SyncError::Authentication,
        Offline | Status(_) => SyncError::Offline,
    }
}

pub struct SyncAdapter<F> {
    data: Arc<dyn SyncData>,
    journal: Arc<dyn SyncJournal>,
    preferences: Arc<dyn SyncPreferences>,
    vault: Arc<dyn CredentialVault>,
    device: DeviceStore,
    disclosure: Revision,
    factory: F,
    writer: Mutex<()>,
    reconnect: reconnect::Reconnect,
}
impl<F: Directories> SyncAdapter<F> {
    /// Supply the stable protected reference for SecretPurpose::SyncDevice.
    /// The same store owns the working data, frozen publication and disclosure.
    pub fn new<T: SyncData + SyncJournal + SyncPreferences + 'static>(
        store: Arc<T>,
        vault: Arc<dyn CredentialVault>,
        device: CredentialRef,
        disclosure: Revision,
        factory: F,
    ) -> Self {
        Self {
            data: store.clone(),
            journal: store.clone(),
            preferences: store,
            device: DeviceStore::new(vault.clone(), device),
            vault,
            disclosure,
            factory,
            writer: Mutex::new(()),
            reconnect: Default::default(),
        }
    }
    fn ledger<'a>(&'a self, selected: &'a Scopes) -> Ledger<'a> {
        Ledger {
            data: &*self.data,
            journal: &*self.journal,
            selected,
            stage: None,
            reviewed: None,
        }
    }
    async fn accepted(&self, c: &Consent) -> Result<(), SyncError> {
        if c.0.disclosure != self.disclosure
            || !matches!(self.preferences.load().await?.1, SyncSettings::Accepted(saved) if saved == *c)
        {
            return Err(SyncError::ConsentRequired);
        }
        if c.0.config.scopes.is_empty() {
            return Err(SyncError::InvalidData);
        }
        Ok(())
    }
    async fn current(&self, c: Consent) -> Result<SyncState, SyncError> {
        let config = &c.0.config;
        let l = self.ledger(&config.scopes);
        let actor = match Device::load(&self.device, &config.destination).await {
            Err(SyncError::Authentication) => {
                return Ok(SyncState::Paused(SyncError::Authentication));
            }
            other => other?,
        };
        let recovery_pending = actor
            .as_ref()
            .is_some_and(|d| d.pending.as_ref().is_some_and(identity::Pending::issued));
        let devices = if let Some(a) = l.anchor().map_err(error)? {
            let actor = actor.ok_or(SyncError::Authentication)?;
            let file = Tip::locator(&a.head).map_err(protocol_error)?;
            let epoch =
                Epoch::read(&actor.address, &actor.keys, file, a.grants).map_err(protocol_error)?;
            Tip::open(&actor.address, &epoch, &a.head).map_err(protocol_error)?;
            members(epoch.member_ids().filter(|id| *id != actor.address.root))?
                .into_keys()
                .collect()
        } else {
            vec![]
        };
        let g = l.generation().map_err(error)?;
        let conflicts = l.conflicts(&scopes(&config.scopes)).map_err(error)?;
        if conflicts.is_empty() {
            return Ok(SyncState::Ready {
                recovery_pending,
                consent: c,
                devices,
            });
        }
        if l.generation().map_err(error)? != g {
            return Err(SyncError::Busy);
        }
        Ok(SyncState::Conflict(
            conflicts
                .iter()
                .map(|r| summary(r, Generation(g)))
                .collect(),
        ))
    }
    async fn run(&self, c: Consent, op: SyncOperation) -> Result<SyncOutcome, SyncError> {
        use SyncOperation::*;
        self.accepted(&c).await?;
        let config = &c.0.config;
        let dest = &config.destination;
        if let Destination::WebDav { endpoint, account } = dest {
            transport::validate(endpoint, account)?;
        }
        let op = match op {
            CheckRecovery {
                binding,
                phrase,
                receipt,
                passphrase,
            } => {
                return self
                    .check_recovery(&c, binding, phrase, receipt, passphrase)
                    .await;
            }
            CompleteRecovery(token) => self.complete_recovery(&c, token).await?,
            Lock => {
                self.device.lock().await?;
                return Ok(SyncOutcome::Updated(SyncState::Paused(
                    SyncError::Authentication,
                )));
            }
            Unlock(pass) => {
                self.device.unlock(pass).await?;
                return Ok(SyncOutcome::Updated(self.current(c).await?));
            }
            op => op,
        };
        let mut previous = Device::load(&self.device, dest).await?;
        let (op, pass) = match op {
            ChangePassphrase { old, new } => {
                let actor = previous.ok_or(SyncError::Missing)?;
                self.device.change(actor.address.vault, old, new).await?;
                return Ok(SyncOutcome::Updated(self.current(c).await?));
            }
            CreateWithPassphrase(pass) => (Create, Some(pass)),
            EnrollWithPassphrase {
                receipt,
                passphrase,
            } => {
                parse::<engine::ApprovalReceipt>(&receipt)?;
                (Enroll(receipt), Some(passphrase))
            }
            RecoverWithReceipt {
                phrase,
                receipt,
                passphrase,
            } => {
                if let Some(value) = receipt.as_ref() {
                    parse::<engine::ApprovalReceipt>(value)?;
                }
                (
                    RecoverWithReceipt {
                        phrase,
                        receipt,
                        passphrase: None,
                    },
                    passphrase,
                )
            }
            op => (op, None),
        };
        let issued = previous
            .as_mut()
            .and_then(|actor| actor.pending.take_if(|p| p.issued()));
        match op {
            ResumeRecovery => {
                return issued
                    .ok_or(SyncError::Missing)?
                    .issue(&c, &self.device)
                    .await;
            }
            AcknowledgeRecovery(receipt) => {
                issued
                    .ok_or(SyncError::Missing)?
                    .acknowledge(&self.device, &c, receipt)
                    .await?;
                return Ok(SyncOutcome::Updated(self.current(c).await?));
            }
            _ => drop(issued),
        }
        let root = match &op {
            Create if previous.is_none() => {
                Some(engine::RecoveryRoot::generate().map_err(protocol_error)?)
            }
            Create if previous.as_ref().is_some_and(|d| d.pending.is_none()) => {
                return Err(SyncError::Conflict);
            }
            Recover(input) | RecoverWithReceipt { phrase: input, .. } => {
                let phrase = std::str::from_utf8(&input.0).map_err(|_| SyncError::InvalidData)?;
                Some(engine::RecoveryRoot::from_phrase(phrase).map_err(protocol_error)?)
            }
            _ => None,
        };
        let invitation = match &op {
            Enroll(value) => parse::<Invite>(value).ok(),
            Pair { address, pin } => Some(Invite {
                address: parse(address)?,
                pin: parse(pin)?,
            }),
            _ => None,
        };
        if let Some(i) = &invitation {
            i.validate()?
        }
        let address = root
            .as_ref()
            .map(|r| r.address())
            .transpose()
            .map_err(protocol_error)?
            .or_else(|| invitation.as_ref().map(|i| i.address.clone()));
        let actor = match previous {
            Some(d) => {
                if address.as_ref().is_some_and(|v| *v != d.address) {
                    return Err(SyncError::Conflict);
                }
                if let Some(pass) = pass {
                    if self.device.protection().await?.0 {
                        self.device.unlock(pass).await?;
                    } else {
                        self.device
                            .change(d.address.vault.clone(), None, Some(pass))
                            .await?;
                    }
                }
                d
            }
            None => {
                Device::create(
                    &self.device,
                    dest,
                    address.ok_or(SyncError::Missing)?,
                    if matches!(op, Create) {
                        root.as_ref().map(|r| r.phrase())
                    } else {
                        None
                    },
                    pass,
                    self.factory.principal(dest).await?,
                )
                .await?
            }
        };
        let directory = transport::Authorized {
            actor: self,
            consent: &c,
            vault: actor.address.vault.clone(),
            owner: actor.owner,
            dav: Default::default(),
            failure: Default::default(),
        };
        let mut engine = engine::SyncEngine::attach(
            self.ledger(&config.scopes),
            directory,
            actor.address,
            actor.keys,
            scopes(&config.scopes),
        )
        .map_err(error)?;
        let result = self
            .apply(&mut engine, op, root, actor.pending, invitation, &c)
            .await;
        if let Some(failure) = engine.directory.failure.get() {
            return Err(*failure);
        }
        let outcome = result?;
        if engine.directory.dav.get().is_some() {
            // Never hide an irreplaceable private receipt if timestamp storage
            // is unavailable after a successful transfer.
            let saved = details::now().and_then(|at| self.data.mark_synced(&c, at));
            if outcome.is_none() {
                saved?
            }
        }
        match outcome {
            Some(private) => Ok(private),
            None => Ok(SyncOutcome::Updated(self.current(c).await?)),
        }
    }
    async fn apply<D: engine::Directory>(
        &self,
        engine: &mut engine::SyncEngine<D, Ledger<'_>>,
        op: SyncOperation,
        root: Option<engine::RecoveryRoot>,
        pending: Option<identity::Pending>,
        invitation: Option<Invite>,
        consent: &Consent,
    ) -> Result<Option<SyncOutcome>, SyncError> {
        use SyncOperation::*;
        if let Some(pending) = pending {
            if !matches!(op, Create | Synchronize) {
                return Err(SyncError::Conflict);
            }
            if engine.local.load_intent().map_err(error)?.is_some() {
                engine.sync().await.map_err(error)?;
            } else if engine.local.anchor().map_err(error)?.is_none() {
                let root = match root {
                    Some(r) => r,
                    None => pending.root()?,
                };
                engine.create(&root).await.map_err(error)?;
            }
            return pending.issue(consent, &self.device).await.map(Some);
        }
        match op {
            Create
            | CheckRecovery { .. }
            | CompleteRecovery(_)
            | ResumeRecovery
            | AcknowledgeRecovery(_)
            | Lock
            | Unlock(_)
            | ChangePassphrase { .. }
            | CreateWithPassphrase(_)
            | EnrollWithPassphrase { .. } => return Err(SyncError::Conflict),
            RecoverWithReceipt { receipt, .. } => {
                let receipt = receipt
                    .as_ref()
                    .map(parse::<engine::ApprovalReceipt>)
                    .transpose()?;
                engine
                    .recover(&root.ok_or(SyncError::InvalidData)?, receipt.as_ref())
                    .await
                    .map_err(error)?;
            }
            Invitation => {
                return Ok(Some(SyncOutcome::Invitation {
                    address: value(engine.address())?,
                    pin: value(&engine.pin().map_err(error)?)?,
                }));
            }
            Pair { .. } => {
                let invite = invitation.ok_or(SyncError::InvalidData)?;
                let req = Request {
                    fingerprint: engine.identity().to_owned(),
                    proof: engine.pairing_request(&invite.pin).map_err(error)?,
                };
                return Ok(Some(SyncOutcome::PairingRequest {
                    request: value(&req)?,
                    fingerprint: req.fingerprint,
                }));
            }
            DeviceReceipt(id) => {
                let member = members(engine.member_ids().map_err(error)?)?
                    .get(&id)
                    .ok_or(SyncError::Missing)?
                    .to_string();
                return private(&engine.receipt(&member).map_err(error)?).map(Some);
            }
            Rotate => engine.rotate().await.map_err(error)?,
            Recover(_) => engine
                .recover(&root.ok_or(SyncError::InvalidData)?, None)
                .await
                .map_err(error)?,
            Synchronize => engine.sync().await.map_err(error)?,
            RequestPairing => {
                return private(&Invite {
                    address: engine.address().clone(),
                    pin: engine.pin().map_err(error)?,
                })
                .map(Some);
            }
            Enroll(value) => {
                if let Some(i) = invitation {
                    return private(&Request {
                        fingerprint: engine.identity().into(),
                        proof: engine.pairing_request(&i.pin).map_err(error)?,
                    })
                    .map(Some);
                }
                engine
                    .enroll(&parse::<engine::ApprovalReceipt>(&value)?)
                    .await
                    .map_err(error)?;
            }
            Approve {
                request,
                fingerprint,
            } => {
                let req: Request = parse(&request)?;
                if req.fingerprint != fingerprint {
                    return Err(SyncError::Integrity);
                }
                let receipt = if engine
                    .member_ids()
                    .map_err(error)?
                    .any(|id| id == fingerprint)
                {
                    engine.receipt(&fingerprint).map_err(error)?
                } else {
                    engine
                        .approve(req.proof, &fingerprint)
                        .await
                        .map_err(error)?
                };
                return private(&receipt).map(Some);
            }
            Revoke(id) => {
                let member = members(engine.member_ids().map_err(error)?)?
                    .get(&id)
                    .ok_or(SyncError::Missing)?
                    .to_string();
                if member == engine.identity() {
                    return Err(SyncError::InvalidData);
                }
                engine.revoke(&member).await.map_err(error)?;
            }
            Resolve {
                reviewed,
                conflict,
                choice,
            } => {
                if engine.local.generation().map_err(error)? != reviewed.0 {
                    return Err(SyncError::Busy);
                }
                let rows = engine.conflicts().map_err(error)?;
                let row = rows
                    .iter()
                    .find(|r| summary(r, reviewed).id == conflict)
                    .ok_or(SyncError::Missing)?;
                let i = summary(row, reviewed)
                    .candidates
                    .iter()
                    .position(|id| *id == choice)
                    .ok_or(SyncError::InvalidData)?;
                engine.local.reviewed = Some(reviewed);
                engine
                    .resolve(
                        row,
                        row.versions
                            .iter()
                            .nth(i)
                            .cloned()
                            .ok_or(SyncError::InvalidData)?,
                    )
                    .map_err(error)?;
            }
        }
        Ok(None)
    }
}
fn summary(r: &engine::LocalRecord, reviewed: Generation) -> ConflictSummary {
    let scope = ledger::domain(r.scope);
    let id = ConflictId(vault::hash(format!("{scope:?}/{}", r.id)));
    let candidates = (0..r.versions.len())
        .map(|i| CandidateId(i.to_string()))
        .collect();
    ConflictSummary {
        id,
        scope,
        reviewed,
        candidates,
    }
}

impl<F: Directories> SyncEnginePort for SyncAdapter<F> {
    fn details(&self) -> BoxFuture<'_, Result<SyncDetails, SyncError>> {
        Box::pin(self.local_details())
    }
    fn sign_in(&self, action: SyncSignIn) -> BoxFuture<'_, Result<SyncSignInStatus, SyncError>> {
        Box::pin(async move {
            let config = details::config(self.preferences.load().await?.1);
            if matches!(
                config.map(|c| c.destination),
                Some(Destination::WebDav { .. })
            ) {
                return Err(SyncError::Conflict);
            }
            self.factory.sign_in(action).await
        })
    }
    fn confirm_sign_in(&self, flow: SyncFlowId) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async move {
            let _guard = self.writer.try_lock().map_err(|_| SyncError::Busy)?;
            let config = details::config(self.preferences.load().await?.1);
            if matches!(
                config.map(|c| c.destination),
                Some(Destination::WebDav { .. })
            ) {
                return Err(SyncError::Conflict);
            }
            let owner = self
                .device
                .owner()
                .await?
                .or_else(|| self.reconnect.owner());
            self.factory.confirm_sign_in(flow, owner).await
        })
    }
    fn test_webdav(
        &self,
        endpoint: String,
        username: Option<String>,
        secret: ProtectedInput,
    ) -> BoxFuture<'_, Result<ProtectedInput, SyncError>> {
        Box::pin(async move {
            let encoded = WebDav::credentials(&endpoint, username.as_deref(), secret)?;
            let mut encoded = Zeroizing::new(encoded.0.into_vec());
            self.factory.probe(&encoded).await?;
            Ok(ProtectedInput(std::mem::take(&mut *encoded).into()))
        })
    }
    fn encode_webdav(
        &self,
        endpoint: &str,
        username: Option<&str>,
        secret: ProtectedInput,
    ) -> Result<ProtectedInput, SyncError> {
        WebDav::credentials(endpoint, username, secret)
    }
    fn validate(&self, input: DestinationInput) -> Result<Destination, SyncError> {
        match input {
            DestinationInput::Official => Ok(Destination::Official),
            DestinationInput::WebDav { address, account } => {
                let endpoint =
                    String::from_utf8(address.0.into_vec()).map_err(|_| SyncError::InvalidData)?;
                transport::validate(&endpoint, &account)?;
                Ok(Destination::WebDav { endpoint, account })
            }
        }
    }
    fn execute(
        &self,
        _: OperationId,
        c: Consent,
        op: SyncOperation,
    ) -> BoxFuture<'_, Result<SyncOutcome, SyncError>> {
        Box::pin(async move {
            let _guard = self.writer.try_lock().map_err(|_| SyncError::Busy)?;
            self.run(c, op).await
        })
    }
    fn status(&self) -> BoxFuture<'_, Result<SyncState, SyncError>> {
        Box::pin(async move {
            match self.preferences.load().await?.1 {
                SyncSettings::Disconnected => Ok(SyncState::Disconnected),
                SyncSettings::Pending(p) => Ok(SyncState::AwaitingDisclosure(p)),
                SyncSettings::Accepted(c) if c.0.disclosure != self.disclosure => {
                    Ok(SyncState::Paused(SyncError::ConsentRequired))
                }
                SyncSettings::Accepted(c) if self.writer.try_lock().is_err() => {
                    Ok(SyncState::Synchronizing(c))
                }
                SyncSettings::Accepted(c) => self.current(c).await,
            }
        })
    }
    fn discard_recovery(&self, token: ReconnectToken) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async move { self.reconnect.discard(token) })
    }
    fn disconnect(&self) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async move {
            let _guard = self.writer.try_lock().map_err(|_| SyncError::Busy)?;
            let (revision, settings) = self.preferences.load().await?;
            let generation = self
                .data
                .head(&[Scope::Core, Scope::History, Scope::Credentials].into())?
                .generation;
            self.reset(
                settings,
                SyncBinding {
                    revision,
                    generation,
                },
            )
            .await
        })
    }
}
impl<F: Directories> SyncAdapter<F> {
    async fn reset(&self, settings: SyncSettings, binding: SyncBinding) -> Result<(), SyncError> {
        self.data.commit(
            binding.generation,
            ReplicaChange::DisconnectReviewed(binding.revision),
        )?;
        self.reconnect.clear();
        let removed = self.device.clear().await;
        let logout = matches!(settings, SyncSettings::Accepted(ref c) if c.0.disclosure == self.disclosure && c.0.config.destination == Destination::Official);
        self.factory.disconnect(logout).await?;
        let destination = match &settings {
            SyncSettings::Accepted(consent) => Some(&consent.0.config.destination),
            SyncSettings::Pending(proposal) => Some(&proposal.config.destination),
            _ => None,
        };
        if let Some(Destination::WebDav { account, .. }) = destination
            && account.slot() != account.0
        {
            match self.vault.remove(account.clone()).await {
                Ok(()) | Err(CredentialError::Missing) => (),
                Err(_) => return Err(SyncError::Storage),
            }
        }
        removed
    }
}
