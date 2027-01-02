use super::setup::Setup;
use crate::{Core, Job, Outcome, facade::*};
use OperationError::Sync;
use openless_domain_lifecycle::{accept_disclosure, current_consent};
use openless_sync_contract::*;

impl Core {
    pub(super) fn sync_state(&self, value: SyncState) {
        self.events.change(Feature::Sync, |s| s.sync = value);
    }
    pub async fn restore_sync(&self) {
        self.sync_state(
            self.restore_consent()
                .await
                .unwrap_or_else(SyncState::Paused),
        );
    }
    async fn restore_consent(&self) -> Result<SyncState, SyncError> {
        let store = &self.ports.exchange.sync_settings;
        let (revision, saved) = store.load().await?;
        let mut proposal = match saved {
            SyncSettings::Disconnected => return Ok(SyncState::Disconnected),
            SyncSettings::Accepted(c) if c.0.disclosure == self.options.disclosure => {
                // Pin the startup binding or the exact proposal just approved.
                // Never enlarge authority on an idle wake or after a retry.
                let reviewed = self.events.read(|view| match &view.sync {
                    SyncState::Disconnected => true,
                    SyncState::AwaitingDisclosure(proposal) => *proposal == c.0,
                    _ => false,
                });
                if reviewed {
                    *self.exchange.schedule.reviewed.lock().unwrap() = Some(c);
                }
                return self.ports.exchange.sync.status().await;
            }
            SyncSettings::Pending(p) if p.disclosure == self.options.disclosure => {
                return Ok(SyncState::AwaitingDisclosure(p));
            }
            SyncSettings::Accepted(Consent(p)) | SyncSettings::Pending(p) => p,
        };
        proposal.disclosure = self.options.disclosure;
        proposal.revision = Revision(
            revision
                .0
                .max(proposal.revision.0)
                .checked_add(1)
                .ok_or(SyncError::Limit)?,
        );
        store
            .save(revision, SyncSettings::Pending(proposal.clone()))
            .await?;
        Ok(SyncState::AwaitingDisclosure(proposal))
    }
    pub async fn sync(&self, job: &Job, command: SyncCommand) -> Outcome {
        self.exchange.running.interrupt(&command);
        let mut setup = job.wait(self.exchange.sync.lock()).await?;
        let _running = self.exchange.running.register(job, &command);
        let manual = matches!(command, SyncCommand::Perform(SyncOperation::Synchronize));
        let result = self.run_sync(job, &mut setup, command, None).await;
        self.after_sync(&setup, &result, manual);
        result
    }
    pub(super) async fn run_sync(
        &self,
        job: &Job,
        setup: &mut Setup,
        command: SyncCommand,
        approved: Option<&Consent>,
    ) -> Outcome {
        use SyncCommand::*;
        job.check()?;
        if matches!(
            command,
            TestWebDav { .. } | Configure { .. } | ConfigureWebDav { .. }
        ) {
            setup.cancel_flow(self).await?;
        }
        let engine = &self.ports.exchange.sync;
        let store = &*self.ports.exchange.sync_settings;
        let disclosure = self.options.disclosure;
        match command {
            DiscardRecovery(token) => {
                job.commit()?;
                if setup.reconnect != Some(token) {
                    return Err(OperationError::InvalidInput);
                }
                match engine.discard_recovery(token).await {
                    Ok(()) | Err(SyncError::Missing) => setup.reconnect = None,
                    Err(error) => return Err(Sync(error)),
                }
            }
            SignIn(action) => return setup.sign_in(self, job, action).await,
            TestWebDav {
                endpoint,
                username,
                secret,
            } => return setup.test(self, job, endpoint, username, secret).await,
            ConnectWebDav { test, scopes } => setup.connect(self, job, test, scopes).await?,
            DiscardWebDav(id) => {
                job.commit()?;
                setup.discard(id)?;
            }
            ConfigureWebDav {
                endpoint,
                username,
                secret,
                scopes,
            } => {
                if !scopes.contains(&Scope::Core) {
                    return Err(OperationError::InvalidInput);
                }
                let input = engine
                    .encode_webdav(&endpoint, username.as_deref(), secret)
                    .map_err(Sync)?;
                self.stage_dav(job, endpoint, input, scopes, None).await?;
                setup.invalidate();
            }
            Configure {
                destination,
                scopes,
            } => {
                if let DestinationInput::WebDav { address, account } = &destination {
                    let (_, prior) = store.load().await.map_err(Sync)?;
                    let stored = match prior {
                        SyncSettings::Pending(p) | SyncSettings::Accepted(Consent(p)) => {
                            Some(p.config.destination)
                        }
                        _ => None,
                    };
                    let proposed = engine
                        .validate(DestinationInput::WebDav {
                            address: credentials::ProtectedInput(address.0.clone()),
                            account: account.clone(),
                        })
                        .map_err(Sync)?;
                    if stored.as_ref() != Some(&proposed) {
                        return Err(OperationError::InvalidInput);
                    }
                }
                self.configure_sync(job, destination, scopes, None).await?;
                setup.invalidate();
            }
            AcceptDisclosure { proposal } => {
                let current = self.events.read(|s| s.sync.clone());
                let SyncState::AwaitingDisclosure(reviewed) = current else {
                    return Err(Sync(SyncError::ConsentRequired));
                };
                if proposal != reviewed.revision {
                    return Err(Sync(SyncError::ConsentRequired));
                }
                job.commit()?;
                let result = accept_disclosure(store, &reviewed, disclosure).await;
                self.restore_sync().await;
                result.map_err(Sync)?;
                setup.invalidate();
            }
            Perform(operation) => {
                let consent = match current_consent(store, disclosure).await {
                    Ok(c) => c,
                    Err(e) => {
                        self.restore_sync().await;
                        return Err(Sync(e));
                    }
                };
                if approved.is_some_and(|expected| expected != &consent) {
                    self.restore_sync().await;
                    return Err(Sync(SyncError::ConsentRequired));
                }
                let complete = if let SyncOperation::CompleteRecovery(token) = &operation {
                    if setup.reconnect != Some(*token) {
                        return Err(OperationError::InvalidInput);
                    }
                    true
                } else {
                    false
                };
                let acknowledge = matches!(
                    operation,
                    SyncOperation::AcknowledgeRecovery(_)
                        | SyncOperation::CheckRecovery { .. }
                        | SyncOperation::CompleteRecovery(_)
                );
                if acknowledge {
                    job.commit()?;
                }
                self.sync_state(SyncState::Synchronizing(consent.clone()));
                let result = job
                    .wait(engine.execute(job.id, consent, operation))
                    .await
                    .and_then(|r| r.map_err(Sync));
                let output = match result {
                    Ok(SyncOutcome::RecoveryChecked { token, valid_for }) => {
                        let now = self.ports.lifecycle.clock.monotonic();
                        let lifetime = u64::try_from(valid_for.as_nanos()).unwrap_or(u64::MAX);
                        let expires_at = MonotonicTick(now.0.saturating_add(lifetime));
                        setup.invalidate();
                        setup.reconnect = Some(token);
                        self.restore_sync().await;
                        return Ok(OperationOutput::RecoveryChecked { token, expires_at });
                    }
                    Ok(SyncOutcome::Updated(state)) => {
                        self.sync_state(state);
                        OperationOutput::Completed
                    }
                    Ok(SyncOutcome::Invitation { address, pin }) => {
                        self.restore_sync().await;
                        return Ok(OperationOutput::Invitation { address, pin });
                    }
                    Ok(SyncOutcome::PairingRequest {
                        request,
                        fingerprint,
                    }) => {
                        self.restore_sync().await;
                        return Ok(OperationOutput::PairingRequest {
                            request,
                            fingerprint,
                        });
                    }
                    Ok(SyncOutcome::Pairing(value)) => {
                        self.restore_sync().await;
                        OperationOutput::Pairing(value)
                    }
                    Ok(SyncOutcome::RecoveryPhrase(value, receipt)) => {
                        self.restore_sync().await;
                        OperationOutput::RecoveryPhrase(value, receipt)
                    }
                    Err(Sync(error)) if acknowledge => {
                        if complete && error == SyncError::Missing {
                            setup.reconnect = None;
                        }
                        self.restore_sync().await;
                        return Err(Sync(error));
                    }
                    Err(Sync(error)) => {
                        self.sync_state(SyncState::Paused(error));
                        return Err(Sync(error));
                    }
                    Err(error) => {
                        self.restore_sync().await;
                        return Err(error);
                    }
                };
                if complete {
                    setup.reconnect = None;
                }
                // Remote projections are not local writes. Do not schedule
                // another transfer just to replay these invalidations.
                for feature in [Feature::Knowledge, Feature::History, Feature::Providers] {
                    self.events.emit(EventPayload::Changed(feature))
                }
                // A successful private operation is irreplaceable, even if a
                // subsequent local settings reload encounters a host error.
                if let Err(error) = self.refresh_settings().await {
                    self.events.emit(EventPayload::OperationFailed {
                        operation: self.id(),
                        error,
                    });
                }
                return Ok(output);
            }
            Disconnect => {
                job.commit()?;
                setup.invalidate();
                if let Some(token) = setup.reconnect.take() {
                    let _ = engine.discard_recovery(token).await;
                }
                let cancelled = setup.cancel_flow(self).await;
                let result = engine.disconnect().await;
                self.restore_sync().await;
                result.map_err(Sync)?;
                cancelled?;
            }
        }
        Ok(OperationOutput::Completed)
    }

    pub(super) async fn configure_sync(
        &self,
        job: &Job,
        input: DestinationInput,
        scopes: Scopes,
        checked: Option<Revision>,
    ) -> crate::ResultOf {
        let store = &*self.ports.exchange.sync_settings;
        let disclosure = self.options.disclosure;
        if !scopes.contains(&Scope::Core) {
            return Err(OperationError::InvalidInput);
        }
        let destination = self.ports.exchange.sync.validate(input).map_err(Sync)?;
        let (revision, value) = store.load().await.map_err(Sync)?;
        if checked.is_some_and(|v| v != revision) {
            return Err(Sync(SyncError::Conflict));
        }
        let previous = match value {
            SyncSettings::Disconnected => 0,
            SyncSettings::Pending(p) | SyncSettings::Accepted(Consent(p)) => p.revision.0,
        };
        let proposal = DisclosureProposal {
            revision: Revision(
                revision
                    .0
                    .max(previous)
                    .checked_add(1)
                    .ok_or(Sync(SyncError::Limit))?,
            ),
            disclosure,
            config: SyncConfig {
                destination,
                scopes,
            },
        };
        job.commit()?;
        store
            .save(revision, SyncSettings::Pending(proposal.clone()))
            .await
            .map_err(Sync)?;
        self.sync_state(SyncState::AwaitingDisclosure(proposal));

        Ok(())
    }
}
