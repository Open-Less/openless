use super::*;

pub(super) struct WebDav {
    pub url: String,
    pub username: String,
    pub password: SecretValue,
}

impl WebDav {
    pub fn new(url: String, username: String, password: String) -> Option<Self> {
        let url = url.trim();
        let parsed = url::Url::parse(url).ok()?;
        (parsed.scheme() == "https"
            && parsed.has_host()
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && !password.is_empty())
        .then(|| Self {
            url: url.into(),
            username,
            password: SecretValue::new(password),
        })
    }
}

pub(super) enum Command {
    Official,
    Probe(WebDav),
    Connect(WebDav),
    Create(Option<String>),
    Pair(String, String),
    Approve(String, String),
    Receipt(String),
    Enroll(String, Option<String>),
    Recover(String, Option<String>, Option<String>),
    Unlock(String),
    Lock,
    Change(Option<String>, Option<String>),
    Devices,
    Revoke(String),
    Rotate,
    Scopes(Scopes),
    Conflicts,
    Resolve(String, Versions, Option<String>),
    Disconnect,
    Restart(Box<SyncStatus>, Option<PendingRecovery>),
    Sync,
}

pub(super) enum Outcome {
    Tested(WebDav),
    Connected(Option<String>),
    Restart(Option<PendingRecovery>),
    Created(CreatedVault),
    Request(PairingRequest),
    Receipt(String),
    Devices(Vec<String>),
    Conflicts(Vec<SyncConflict>),
    Clear,
    Updated,
}

fn same_binding(expected: &SyncStatus, current: &SyncStatus) -> bool {
    current.state != SyncState::Syncing
        && expected.mode == current.mode
        && expected.vault_address == current.vault_address
        && expected.device_id == current.device_id
}

impl Command {
    pub(super) fn blocked_by_cleanup(&self, status: &SyncStatus) -> bool {
        ConnectionView::from_status(status) == ConnectionView::RetryDisconnect
            && !matches!(self, Self::Disconnect)
    }

    pub fn resolve(item: &SyncConflict, choice: Option<String>) -> Option<Self> {
        item.reviewed_versions.contains(&choice).then(|| {
            Self::Resolve(
                item.conflict_id.clone(),
                item.reviewed_versions.clone(),
                choice,
            )
        })
    }

    pub fn scope(mut scopes: Scopes, scope: SyncScope, enabled: bool) -> Self {
        if enabled {
            scopes.insert(scope);
        } else {
            scopes.remove(&scope);
        }
        scopes.insert(SyncScope::Core);
        Self::Scopes(scopes)
    }

    async fn run(self, core: Arc<OpenLessBackend>) -> anyhow::Result<Outcome> {
        let defaults = [SyncScope::Core].into();
        let outcome = match self {
            Self::Official => {
                let status = core.sync_status()?;
                let scopes = if status.mode == SyncMode::OfficialWebDav {
                    status.scopes
                } else {
                    defaults
                };
                core.sync_configure_official(scopes).await?;
                Outcome::Connected(None)
            }
            Self::Probe(login) => {
                let result = core
                    .sync_probe_webdav(
                        login.url.clone(),
                        login.username.clone(),
                        login.password.expose_secret().into(),
                    )
                    .await?;
                anyhow::ensure!(result == ProbeState::Passed, "probe_failed");
                Outcome::Tested(login)
            }
            Self::Connect(login) => {
                // Keep only the origin for the advanced view. Paths may include secrets.
                let origin = url::Url::parse(&login.url)
                    .ok()
                    .map(|u| u.origin().ascii_serialization());
                core.sync_configure_custom_webdav(
                    login.url,
                    login.username,
                    login.password.into_exposed(),
                    defaults,
                )
                .await?;
                Outcome::Connected(origin)
            }
            Self::Create(pass) => Outcome::Created(core.sync_create_vault(pass).await?),
            Self::Pair(address, pin) => {
                Outcome::Request(core.sync_pairing_request(address, pin).await?)
            }
            Self::Approve(request, fingerprint) => {
                Outcome::Receipt(core.sync_approve_device(request, fingerprint).await?)
            }
            Self::Receipt(id) => Outcome::Receipt(core.sync_device_receipt(id).await?),
            Self::Enroll(receipt, pass) => {
                core.sync_enroll_device(receipt, pass).await?;
                Outcome::Clear
            }
            Self::Recover(phrase, receipt, pass) => {
                core.sync_recover_with_phrase(phrase, receipt, pass).await?;
                Outcome::Clear
            }
            Self::Unlock(pass) => {
                core.sync_unlock(pass).await?;
                Outcome::Updated
            }
            Self::Lock => {
                core.sync_lock().await?;
                Outcome::Clear
            }
            Self::Change(old, new) => {
                core.sync_change_local_passphrase(old, new).await?;
                Outcome::Updated
            }
            Self::Devices => Outcome::Devices(core.sync_list_devices().await?),
            Self::Revoke(id) => {
                core.sync_revoke_device(id).await?;
                Outcome::Clear
            }
            Self::Rotate => {
                core.sync_rotate_keys().await?;
                Outcome::Clear
            }
            Self::Scopes(scopes) => {
                let status = core.sync_set_scopes(scopes).await?;
                if status.remote_pin.is_some() {
                    core.sync_now().await?;
                }
                Outcome::Conflicts(Vec::new())
            }
            Self::Conflicts => Outcome::Conflicts(core.sync_list_conflicts().await?),
            Self::Resolve(id, versions, choice) => {
                let status = core.sync_resolve_conflict(id, versions, choice).await?;
                if status.conflict_count == 0 {
                    Outcome::Conflicts(vec![])
                } else {
                    Outcome::Conflicts(core.sync_list_conflicts().await?)
                }
            }
            Self::Disconnect => {
                core.sync_disconnect(true).await?;
                Outcome::Clear
            }
            Self::Restart(expected, recovery) => {
                let status = core.sync_status()?;
                if !same_binding(&expected, &status) {
                    return Err(openless_core::BackendError::new(
                        openless_core::BackendErrorCode::InvalidState,
                        "stale_binding",
                    )
                    .into());
                }
                if let Some(plan) = &recovery {
                    status
                        .check_recovery_key(plan.phrase.expose_secret(), plan.receipt.as_deref())?;
                }
                core.sync_disconnect(true).await?;
                Outcome::Restart(recovery)
            }
            Self::Sync => {
                core.sync_now().await?;
                Outcome::Updated
            }
        };
        Ok(outcome)
    }
}

impl Workspace {
    pub(crate) fn configure_official(&mut self, cx: &mut Context<Self>) {
        self.settings.cloud.epoch += 1;
        self.settings.cloud.market_loading = false;
        self.settings.cloud.marketplace = Some(true);
        self.run_sync_command(Command::Official, cx);
    }

    pub(super) fn run_sync_command(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.settings.cloud.busy || self.settings.cloud.created.is_some() {
            return;
        }
        // A login or probe dialog may have been opened before the status changed.
        if self
            .desktop
            .core
            .sync_status()
            .is_ok_and(|status| command.blocked_by_cleanup(&status))
        {
            self.problem(self.t("vaultSync.cleanupPending"), cx);
            return;
        }
        let background = matches!(command, Command::Sync);
        let official = matches!(command, Command::Official);
        let resolving = matches!(command, Command::Resolve(..));
        let joining = matches!(command, Command::Enroll(..) | Command::Recover(..));
        let probe = matches!(command, Command::Probe(_));
        let unlocked = matches!(command, Command::Unlock(_) | Command::Official);
        let update_devices = joining
            || unlocked
            || background
            || matches!(
                command,
                Command::Revoke(_)
                    | Command::Approve(..)
                    | Command::Rotate
                    | Command::Scopes(_)
                    | Command::Resolve(..)
            );
        let modal = (!background && self.has_dialog()).then(|| self.modal_id());
        if modal.is_some() {
            self.dialog_busy(true);
        }
        if let Command::Scopes(scopes) = &command {
            self.settings.cloud.pending_scopes = Some(scopes.clone());
        }
        self.settings.cloud.busy = true;
        self.settings.cloud.error = None;
        let core = self.desktop.core.clone();
        self.work(cx, command.run(core), move |s, result, cx| {
            s.settings.cloud.busy = false;
            s.settings.cloud.pending_scopes = None;
            let owner = modal.is_some_and(|id| s.has_dialog() && id == s.modal_id());
            match result {
                Ok(outcome) => {
                    if owner {
                        s.confirmed(cx);
                    }
                    if (!probe && !matches!(outcome, Outcome::Restart(Some(_)))) || owner {
                        s.settings.cloud.apply(outcome);
                    }
                    if joining {
                        s.history.clear_saved_state();
                    }
                    if unlocked || joining {
                        s.schedule_sync(cx);
                    }
                    if update_devices {
                        s.load_trusted_devices(cx);
                    }
                }
                Err(err) => {
                    let reason = error_reason(&err);
                    let official_mode = official
                        || s.desktop
                            .core
                            .sync_status()
                            .is_ok_and(|status| status.mode == SyncMode::OfficialWebDav);
                    s.settings
                        .cloud
                        .clear_stale_official_sign_in(reason, official_mode);
                    let label = if probe {
                        s.t("vaultSync.davError")
                    } else {
                        error_message(s.lang, reason)
                    };
                    if owner {
                        s.problem(label, cx);
                    } else {
                        s.settings.cloud.error = Some(label);
                    }
                    if resolving {
                        s.settings.cloud.conflicts.clear();
                        if reason == "busy"
                            && s.page == Page::Settings
                            && s.settings.section == "cloudServices"
                        {
                            s.run_sync_command(Command::Conflicts, cx);
                        }
                    }
                    if background
                        && matches!(
                            reason,
                            "busy"
                                | "runtime_busy"
                                | "sync_documents_source_changed"
                                | "transport_failed"
                                | "rate_limited"
                        )
                    {
                        s.retry_sync_later(cx);
                    }
                }
            }
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{SyncMode, SyncState, SyncStatus, same_binding};

    #[test]
    fn reset_confirmation_cannot_target_another_vault_or_an_active_write() {
        let expected = SyncStatus {
            mode: SyncMode::OfficialWebDav,
            state: SyncState::Locked,
            vault_address: Some("original".into()),
            device_id: Some("here".into()),
            ..Default::default()
        };
        assert!(same_binding(&expected, &expected));
        for different in [
            SyncStatus {
                mode: SyncMode::CustomWebDav,
                ..expected.clone()
            },
            SyncStatus {
                vault_address: Some("replacement".into()),
                ..expected.clone()
            },
            SyncStatus {
                device_id: Some("elsewhere".into()),
                ..expected.clone()
            },
            SyncStatus {
                state: SyncState::Syncing,
                ..expected.clone()
            },
        ] {
            assert!(!same_binding(&expected, &different));
        }
    }
}
