//! A recovery check disconnects the old binding before its receipt can arrive.
//! Ownership therefore follows the visible recovery flow, separately from consent revisions.
use super::*;

pub(super) struct Reconnect {
    token: ReconnectToken,
    expires: MonotonicTick,
    destination: Destination,
    account: Option<SyncAccount>,
    pub(super) acknowledged: Option<Revision>,
}
impl Reconnect {
    pub(super) fn webdav(&self) -> Option<&str> {
        match &self.destination {
            Destination::Official => None,
            Destination::WebDav { endpoint, .. } => Some(endpoint),
        }
    }
    pub(super) fn matches_account(&self, account: Option<&SyncAccount>) -> bool {
        self.webdav().is_some() || self.account.is_none() || self.account.as_ref() == account
    }
    pub(super) fn matches(&self, config: &SyncConfig, account: Option<&SyncAccount>) -> bool {
        match (&self.destination, &config.destination) {
            (Destination::Official, Destination::Official) => self.matches_account(account),
            (Destination::WebDav { endpoint, .. }, Destination::WebDav { endpoint: next, .. }) => {
                endpoint == next
            }
            _ => false,
        }
    }
}
impl Desktop {
    pub(super) fn check_recovery(
        &mut self,
        binding: SyncBinding,
        phrase: ProtectedInput,
        receipt: Option<ProtectedInput>,
        passphrase: Option<ProtectedInput>,
    ) {
        let Some(details) = &self.settings.cloud.details else {
            return;
        };
        let Some(config) = details
            .config
            .clone()
            .filter(|_| details.binding == Some(binding))
        else {
            self.settings.cloud.problem = Some("vaultSync.changed");
            self.read_sync();
            return;
        };
        let account = details.account.clone();
        let request = self.new_id();
        self.settings.cloud.checking = Some(request);
        self.start_tracked(
            Command::Sync(SyncCommand::Perform(SyncOperation::CheckRecovery {
                binding,
                phrase,
                receipt,
                passphrase,
            })),
            move |d| {
                if d.settings.cloud.checking == Some(request) {
                    d.settings.cloud.checking = None
                }
            },
            |_, _| {},
            move |d, _, result| {
                if d.settings.cloud.checking != Some(request) || !d.sync_visible() {
                    if let Ok(OperationOutput::RecoveryChecked { token, .. }) = result {
                        d.command(Command::Sync(SyncCommand::DiscardRecovery(token)))
                    }
                    return;
                }
                d.settings.cloud.checking = None;
                match result {
                    Ok(OperationOutput::RecoveryChecked {
                        token,
                        expires_at: expires,
                    }) => {
                        d.settings.cloud.reconnect = Some(Reconnect {
                            token,
                            expires,
                            destination: config.destination,
                            account,
                            acknowledged: None,
                        });
                        d.expire_checked_key();
                        d.read_sync();
                    }
                    Err(error) => d.sync_problem(error),
                    _ => d.sync_problem(OperationError::Sync(SyncError::InvalidData)),
                }
            },
        )
    }
    pub(super) fn discard_recovery(&mut self) {
        self.settings.cloud.checking = None;
        if let Some(pending) = self.settings.cloud.reconnect.take() {
            self.command(Command::Sync(SyncCommand::DiscardRecovery(pending.token)))
        }
    }
    pub(super) fn cancel_recovery(&mut self) {
        self.discard_recovery();
        self.end_sync_connection();
        self.return_to_sync();
        self.read_sync()
    }
    pub(crate) fn expire_checked_key(&mut self) {
        if self
            .settings
            .cloud
            .reconnect
            .as_ref()
            .is_some_and(|p| p.expires <= self.env.uptime)
        {
            self.cancel_recovery();
            self.settings.cloud.problem = Some("vaultSync.reconnectExpired");
        }
    }
    pub(super) fn finish_recovery_card(
        &self,
        u: &Ui,
        pending: &Reconnect,
        consent: &Consent,
        details: &SyncDetails,
    ) -> Control {
        let valid = pending.acknowledged == Some(consent.0.revision)
            && pending.matches(&consent.0.config, details.account.as_ref());
        let mut rows = vec![
            step(u, 2, "vaultSync.chooseVault"),
            u.label(if valid {
                "vaultSync.recoverHint"
            } else {
                "vaultSync.changed"
            }),
        ];
        rows.push(
            u.row(vec![
                u.button("vaultSync.recover", Button::Primary, |d| {
                    d.expire_checked_key();
                    if let Some(resume) = d.settings.cloud.reconnect.take() {
                        d.sync_action(SyncOperation::CompleteRecovery(resume.token))
                    }
                })
                .active_if(valid),
                u.button("common.cancel", Button::Secondary, Self::cancel_recovery),
            ])
            .wrap(),
        );
        u.card(rows)
    }
}
