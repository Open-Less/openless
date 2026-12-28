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
    Sync,
}

pub(super) enum Outcome {
    Tested(WebDav),
    Created(CreatedVault),
    Request(PairingRequest),
    Receipt(String),
    Devices(Vec<String>),
    Conflicts(Vec<SyncConflict>),
    Clear,
    Updated,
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
                Outcome::Clear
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
                core.sync_configure_custom_webdav(
                    login.url,
                    login.username,
                    login.password.into_exposed(),
                    defaults,
                )
                .await?;
                Outcome::Clear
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
                Outcome::Clear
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
        let modal = (!background && self.has_dialog()).then(|| self.modal_id());
        if modal.is_some() {
            self.dialog_busy(true);
        }
        self.settings.cloud.busy = true;
        self.settings.cloud.error = None;
        let core = self.desktop.core.clone();
        self.work(cx, command.run(core), move |s, result, cx| {
            s.settings.cloud.busy = false;
            let owner = modal.is_some_and(|id| s.has_dialog() && id == s.modal_id());
            match result {
                Ok(outcome) => {
                    if owner {
                        s.confirmed(cx);
                    }
                    if !probe || owner {
                        s.settings.cloud.apply(outcome);
                    }
                    if joining {
                        s.history.clear_saved_state();
                    }
                    if unlocked {
                        s.schedule_sync(cx);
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
