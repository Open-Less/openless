//! Sync login and WebDAV setup have no authority to publish user records.
//! Only the checked endpoint and its private credential can become a proposal.
use crate::{Core, Job, Outcome, ResultOf, facade::*};
use OperationError::{InvalidInput, Sync};
use openless_credentials_contract::{ProtectedInput, SecretPurpose};
use openless_sync_contract::*;
use zeroize::Zeroize;

struct Probe {
    id: WebDavTestId,
    revision: Revision,
    endpoint: String,
    credential: ProtectedInput,
}
impl Drop for Probe {
    fn drop(&mut self) {
        self.credential.0.zeroize()
    }
}

#[derive(Default)]
pub(super) struct Setup {
    probe: Option<Probe>,
    flow: Option<SyncFlowId>,
    retired: Option<SyncFlowId>,
    pub(super) reconnect: Option<ReconnectToken>,
}

impl Setup {
    pub(super) fn pending(&self) -> bool {
        self.flow.is_some() || self.probe.is_some() || self.reconnect.is_some()
    }
    pub(super) fn discard(&mut self, test: WebDavTestId) -> ResultOf {
        self.probe.take_if(|p| p.id == test).ok_or(InvalidInput)?;
        Ok(())
    }
    pub(super) fn invalidate(&mut self) {
        self.probe = None;
    }

    pub(super) async fn test(
        &mut self,
        core: &Core,
        job: &Job,
        endpoint: String,
        username: Option<String>,
        secret: ProtectedInput,
    ) -> Outcome {
        self.invalidate();
        let ports = &core.ports.exchange;
        let (revision, _) = job.wait(ports.sync_settings.load()).await?.map_err(Sync)?;
        let credential = job
            .wait(ports.sync.test_webdav(endpoint.clone(), username, secret))
            .await?
            .map_err(Sync)?;
        let id = WebDavTestId(core.id().0);
        let probe = Probe {
            id,
            revision,
            endpoint,
            credential,
        };
        job.commit()?;
        self.probe = Some(probe);
        Ok(OperationOutput::WebDavTested(id))
    }
    pub(super) async fn connect(
        &mut self,
        core: &Core,
        job: &Job,
        test: WebDavTestId,
        scopes: Scopes,
    ) -> ResultOf {
        if !scopes.contains(&Scope::Core) {
            return Err(InvalidInput);
        }
        let mut probe = self.probe.take_if(|p| p.id == test).ok_or(InvalidInput)?;
        self.cancel_flow(core).await?;
        let (rev, _) = job
            .wait(core.ports.exchange.sync_settings.load())
            .await?
            .map_err(Sync)?;
        if rev != probe.revision {
            return Err(Sync(SyncError::Conflict));
        }
        let secret = ProtectedInput(std::mem::take(&mut probe.credential.0));
        core.stage_dav(
            job,
            std::mem::take(&mut probe.endpoint),
            secret,
            scopes,
            Some(rev),
        )
        .await
    }
    pub(super) async fn cancel_flow(&mut self, core: &Core) -> ResultOf {
        if let Some(flow) = self.flow.take() {
            core.ports
                .exchange
                .sync
                .sign_in(SyncSignIn::Cancel(flow))
                .await
                .map_err(Sync)?;
        }
        Ok(())
    }
    pub(super) async fn sign_in(&mut self, core: &Core, job: &Job, action: SyncSignIn) -> Outcome {
        use SyncSignIn::*;
        match action {
            // A matching explicit cancel may have interrupted Poll. Acknowledge
            // its completed cleanup without touching a newer authorization.
            Cancel(id) if self.flow.is_none() && self.retired == Some(id) => {
                job.commit()?;
                self.retired = None;
                return Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Cancelled));
            }
            Poll(id) | Cancel(id) if self.flow != Some(id) => return Err(InvalidInput),
            Begin => {
                self.invalidate();
                self.retired = None;
                self.cancel_flow(core).await?;
            }
            SignOut => {
                job.commit()?;
                self.invalidate();
                self.flow = None;
            }
            Cancel(_) => job.commit()?,
            Poll(_) => {}
        }
        let engine = &core.ports.exchange.sync;
        let response = match job.wait(engine.sign_in(action)).await {
            Ok(result) => result.map_err(Sync)?,
            Err(reason) => {
                if let Poll(flow) = action
                    && self.cancel_flow(core).await.is_ok()
                {
                    self.retired = Some(flow)
                }
                return Err(reason);
            }
        };
        match &response {
            SyncSignInStatus::Authorized(_) => {
                let Poll(id) = action else {
                    return Err(InvalidInput);
                };
                if let Err(reason) = job.commit() {
                    if self.cancel_flow(core).await.is_ok() {
                        self.retired = Some(id)
                    }
                    return Err(reason);
                }
                if let Err(reason) = engine.confirm_sign_in(id).await {
                    let _ = self.cancel_flow(core).await;
                    return Err(Sync(reason));
                }
                self.flow = None;
            }
            SyncSignInStatus::Verification(code) => self.flow = Some(code.flow),
            SyncSignInStatus::Pending { .. } => {}
            _ => self.flow = None,
        }
        core.restore_sync().await;
        Ok(OperationOutput::SyncSignIn(response))
    }
}

impl Core {
    pub(super) async fn stage_dav(
        &self,
        job: &Job,
        endpoint: String,
        secret: ProtectedInput,
        scopes: Scopes,
        checked: Option<Revision>,
    ) -> ResultOf {
        job.check()?;
        let vault = &self.ports.storage.credentials;
        let account = vault
            .stage(SecretPurpose::SyncAccount, secret)
            .await
            .map_err(OperationError::Credentials)?;
        let destination = DestinationInput::WebDav {
            address: ProtectedInput(endpoint.into_bytes().into()),
            account: account.clone(),
        };
        let result = self.configure_sync(job, destination, scopes, checked).await;
        if result.is_err() {
            vault
                .remove(account)
                .await
                .map_err(OperationError::Credentials)?;
        }
        result
    }
}

#[derive(Clone, Copy)]
enum Action {
    Login(Option<SyncFlowId>),
    Test,
    Replica,
    Automatic,
}
#[derive(Default)]
pub(super) struct Running(std::sync::Mutex<Option<(Job, Action)>>);

pub(super) struct Guard<'a>(&'a Running);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().take();
    }
}
impl Running {
    // Interrupt only the matching pending work. The sync mutex remains
    // authoritative for durable commits and restoration of the projection.
    pub(super) fn interrupt(&self, command: &SyncCommand) {
        use SyncCommand::*;
        if let Some((job, action)) = &*self.0.lock().unwrap() {
            let cancel = match (command, action) {
                (Disconnect, _) | (_, Action::Automatic) => true,
                (
                    TestWebDav { .. }
                    | Configure { .. }
                    | ConfigureWebDav { .. }
                    | SignIn(SyncSignIn::Begin | SyncSignIn::SignOut),
                    Action::Login(_) | Action::Test,
                ) => true,
                (
                    Configure { .. }
                    | ConfigureWebDav { .. }
                    | SignIn(SyncSignIn::SignOut)
                    | Perform(SyncOperation::Lock),
                    Action::Replica,
                ) => true,
                (SignIn(SyncSignIn::Cancel(id)), Action::Login(Some(active))) => id == active,
                _ => false,
            };
            if cancel {
                job.cancel();
            }
        }
    }
    pub(super) fn automatic(&self, job: &Job) -> Guard<'_> {
        *self.0.lock().unwrap() = Some((job.clone(), Action::Automatic));
        Guard(self)
    }
    pub(super) fn register(&self, job: &Job, command: &SyncCommand) -> Option<Guard<'_>> {
        let action = match command {
            SyncCommand::TestWebDav { .. } => Action::Test,
            SyncCommand::SignIn(SyncSignIn::Begin) => Action::Login(None),
            SyncCommand::SignIn(SyncSignIn::Poll(flow)) => Action::Login(Some(*flow)),
            SyncCommand::Perform(_) => Action::Replica,
            _ => return None,
        };
        *self.0.lock().unwrap() = Some((job.clone(), action));
        Some(Guard(self))
    }
}
