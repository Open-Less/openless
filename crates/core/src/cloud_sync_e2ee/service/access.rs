//! Server configuration, credential binding and short-lived sessions.

use super::*;

#[derive(Clone, Copy, Eq, PartialEq)]
enum SignOut {
    Github,
    Sync,
}

#[derive(Serialize, Deserialize)]
struct ServerConfiguration {
    origin: Option<String>,
    token: Option<String>,
}

impl EncryptedSyncService {
    fn custom_token_key() -> SyncResult<CredentialKey> {
        CredentialKey::new(
            CredentialNamespace::Application,
            None,
            CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
        )
        .map_err(|_| error("service_unavailable"))
    }

    async fn read_custom_token(&self) -> SyncResult<Option<SecretValue>> {
        self.0
            .credential_store
            .read(Self::custom_token_key()?)
            .await
            .map_err(|_| error("secure_storage_denied"))
    }

    async fn credential_is_current(&self, credential: &ConnectionCredential) -> SyncResult<bool> {
        let custom = self.read_custom_token().await?;
        Ok(match credential {
            ConnectionCredential::Github(token) => {
                custom.is_none()
                    && self.0.data.custom_server_origin().is_none()
                    && self
                        .0
                        .github
                        .current_token()
                        .await
                        .map_err(|_| error("sign_in_required"))?
                        == *token
            }
            ConnectionCredential::CustomToken(token) => {
                self.0.data.custom_server_origin().is_some() && custom.as_ref() == Some(token)
            }
        })
    }

    pub(super) async fn current_account(&self, runtime: &Runtime) -> SyncResult<()> {
        self.check_cancelled()?;
        self.verify_account(runtime).await?;
        self.check_cancelled()
    }

    pub(super) async fn verify_account(&self, runtime: &Runtime) -> SyncResult<()> {
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        if canonical_origin(&self.remote_origin()).map_err(protocol_error)?
            != connection.transport.service_origin().trim_end_matches('/')
            || !self.credential_is_current(&connection.credential).await?
        {
            return Err(error("account_changed"));
        }
        Ok(())
    }

    async fn write_custom_token(&self, token: Option<&str>) -> SyncResult<()> {
        let key = Self::custom_token_key()?;
        match token {
            Some(token) => {
                self.0
                    .credential_store
                    .write(key, SecretValue::new(token))
                    .await
            }
            None => self.0.credential_store.remove(key).await,
        }
        .map_err(|_| error("secure_storage_denied"))
    }

    pub(super) async fn recover_configuration(&self) -> SyncResult<()> {
        let Some(before) = self
            .0
            .local
            .read::<ServerConfiguration>("device", "server-configuration-pending")
            .await?
        else {
            return Ok(());
        };
        // Attempt both restorations even when one store is temporarily unavailable.
        let token = self.write_custom_token(before.token.as_deref()).await;
        let origin = self.0.data.set_custom_server_origin(before.origin);
        token.and(origin)?;
        self.0
            .local
            .remove("device", "server-configuration-pending")
            .await
    }

    pub(crate) async fn configure_server(
        &self,
        origin: Option<String>,
        token: String,
    ) -> SyncResult<EncryptedSyncStatus> {
        let origin = origin
            .map(|origin| canonical_origin(&origin).map_err(protocol_error))
            .transpose()?;
        let token = token.trim();
        if origin.is_some() == token.is_empty() {
            return Err(error("unsupported_protocol"));
        }
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        let result = async {
            self.initialize(&mut runtime).await?;
            self.require_no_external(&runtime)?;
            runtime.connection = None;
            runtime.metadata = None;
            runtime.snapshot = None;
            runtime.baseline = None;
            runtime.retry_at = None;
            self.update(|status| {
                status.auth_state = AuthState::SignedOut;
                status.account = None;
                status.has_cloud_snapshot = None;
                status.remote_revision = None;
                status.vault_id = None;
                status.key_id = None;
                status.pending_operation_id = None;
            });
            runtime.settings.enabled = false;
            runtime.settings.remember_key = false;
            // A disclosure belongs to one service and sign-in mode. Persist the
            // revocation before changing either store, including on rollback.
            runtime.settings.consent_version = None;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            runtime.key = None;
            runtime.preview = None;
            self.0.local.set_lockout(true).await?;
            self.save_settings(&runtime).await?;
            self.forget_unlock_material(&runtime).await?;
            let before = ServerConfiguration {
                origin: self.0.data.custom_server_origin(),
                token: self
                    .read_custom_token()
                    .await?
                    .map(|token| token.expose_secret().to_owned()),
            };
            // This device-only encrypted journal recovers a dropped IPC future before reconnect.
            self.0
                .local
                .write("device", "server-configuration-pending", before)
                .await?;
            let saved = async {
                self.write_custom_token((!token.is_empty()).then_some(token))
                    .await?;
                self.0.data.set_custom_server_origin(origin)?;
                self.0
                    .local
                    .remove("device", "server-configuration-pending")
                    .await
            }
            .await;
            if let Err(failure) = saved {
                self.recover_configuration()
                    .await
                    .map_err(|_| error("recovery_required"))?;
                return Err(failure);
            }
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(super) async fn connect(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.initialize(runtime).await?;
        self.connect_initialized(runtime, crate::net::use_system_proxy(), false)
            .await
    }

    async fn connect_initialized(
        &self,
        runtime: &mut Runtime,
        use_system_proxy: bool,
        require_custom: bool,
    ) -> SyncResult<()> {
        self.require_no_external(runtime)?;
        self.check_cancelled()?;
        if runtime.retry_at.is_some_and(|at| at > Instant::now()) {
            return Err(error("rate_limited"));
        }
        let origin = canonical_origin(&self.remote_origin()).map_err(protocol_error)?;
        let custom_token = self.read_custom_token().await?;
        if custom_token.is_none()
            && (require_custom || self.0.data.custom_server_origin().is_some())
        {
            return Err(error("sign_in_required"));
        }
        let policy = ProxyPolicy::for_origin(&origin, use_system_proxy);
        self.connect_with_proxy_policy(runtime, policy, origin, custom_token, None)
            .await
    }

    async fn connect_with_proxy_policy(
        &self,
        runtime: &mut Runtime,
        proxy_policy: ProxyPolicy,
        origin: String,
        custom_token: Option<SecretValue>,
        expected_owner: Option<&str>,
    ) -> SyncResult<()> {
        let mode = if custom_token.is_some() {
            AuthMode::Token
        } else {
            AuthMode::Github
        };
        // Fail before discovery or credential exchange if the split settings
        // and secure store do not agree about which identity this origin uses.
        if self.0.data.custom_server_origin().is_some() != custom_token.is_some() {
            return Err(error("sign_in_required"));
        }
        if expected_owner.is_some() && runtime.settings.auth_mode != Some(mode) {
            return Err(error("account_changed"));
        }
        let valid = if let Some(connection) = &runtime.connection {
            let credential_unchanged = match (&connection.credential, &custom_token) {
                (ConnectionCredential::CustomToken(existing), Some(current)) => existing == current,
                (ConnectionCredential::Github(existing), None) => {
                    self.0.github.current_token().await.ok().as_ref() == Some(existing)
                }
                // Switching between GitHub and custom-token mode (token just
                // added, or just cleared) always forces a fresh connect.
                _ => false,
            };
            let expires = connection.expires_at > Instant::now() + Duration::from_secs(30);
            let origin_matches = connection.transport.service_origin().trim_end_matches('/')
                == origin.trim_end_matches('/');
            let proxy_matches = connection.transport.proxy_policy() == proxy_policy;
            expires
                && origin_matches
                && proxy_matches
                && credential_unchanged
                && runtime.settings.auth_mode == Some(mode)
        } else {
            false
        };
        if valid {
            if expected_owner.is_some_and(|owner| {
                runtime.settings.owner_id.as_deref() != Some(owner)
                    || self.status().account.as_ref().map(|a| a.github_id.as_str()) != Some(owner)
            }) {
                return Err(error("account_changed"));
            }
            return Ok(());
        }
        #[cfg(not(test))]
        let transport = Transport::new(&origin, &self.0.config.github_client_id, proxy_policy)
            .await
            .map_err(protocol_error)?;
        #[cfg(test)]
        let transport = if origin.starts_with("http://127.0.0.1:") {
            Transport::for_test_with_proxy_policy(
                &origin,
                &self.0.config.github_client_id,
                proxy_policy,
            )
            .await
            .map_err(protocol_error)?
        } else {
            Transport::new(&origin, &self.0.config.github_client_id, proxy_policy)
                .await
                .map_err(protocol_error)?
        };
        let (session, credential, account) = if let Some(token) = custom_token {
            self.check_cancelled()?;
            let session = transport
                .exchange_with_token(token.expose_secret())
                .await
                .map_err(protocol_error)?;
            if transport.service_origin().trim_end_matches('/') != origin.trim_end_matches('/') {
                return Err(error("account_changed"));
            }
            let account = session.account().clone();
            (session, ConnectionCredential::CustomToken(token), account)
        } else {
            let (token, account) = self
                .0
                .github
                .verified_session()
                .await
                .map_err(|_| error("sign_in_required"))?;
            self.check_cancelled()?;
            let session = transport
                .exchange(token.expose_secret(), &account.github_id)
                .await
                .map_err(protocol_error)?;
            if session.account().github_id != account.github_id
                || transport.service_origin().trim_end_matches('/') != origin.trim_end_matches('/')
            {
                return Err(error("account_changed"));
            }
            if self
                .0
                .github
                .current_token()
                .await
                .map_err(|_| error("sign_in_required"))?
                != token
            {
                return Err(error("account_changed"));
            }
            (session, ConnectionCredential::Github(token), account)
        };
        self.check_cancelled()?;
        if canonical_origin(&self.remote_origin()).map_err(protocol_error)? != origin
            || !self.credential_is_current(&credential).await?
        {
            return Err(error("account_changed"));
        }
        if expected_owner.is_some_and(|owner| account.github_id.as_str() != owner) {
            return Err(error("account_changed"));
        }
        let backup_retention_days = transport.capabilities().max_backup_retention_days;
        let owner = account.github_id.as_str().to_string();
        if runtime.settings.owner_id.as_deref() != Some(&owner)
            || runtime.settings.auth_mode != Some(mode)
            || runtime.settings.service_origin.as_deref() != Some(origin.as_str())
        {
            if runtime.settings.owner_id.is_some() {
                runtime.settings.enabled = false;
                runtime.settings.remember_key = false;
                self.save_settings(runtime).await?;
            }
            self.forget_unlock_material(runtime).await?;
            runtime.settings.enabled = false;
            runtime.settings.consent_version = None;
            runtime.settings.remember_key = false;
            runtime.settings.last_success = None;
            runtime.settings.last_generation = None;
            runtime.settings.vault_id = None;
            runtime.settings.key_id = None;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            runtime.retry_at = None;
            runtime.key = None;
            runtime.baseline = None;
            runtime.preview = None;
            runtime.metadata = None;
            runtime.snapshot = None;
        }
        runtime.settings.owner_id = Some(owner.clone());
        runtime.settings.auth_mode = Some(mode);
        runtime.settings.service_origin = Some(origin);
        self.save_settings(runtime).await?;
        let expires_at = Instant::now() + Duration::from_secs(u64::from(session.expires_in()));
        runtime.connection = Some(Connection {
            transport,
            session,
            credential,
            expires_at,
        });
        let storage_owner = self.image_owner(runtime)?;
        runtime.baseline = self
            .0
            .local
            .read::<Baseline>(&storage_owner, "baseline")
            .await?
            .filter(|baseline| self.accepts_baseline(baseline));
        let pending: Option<Pending> = self.0.local.read(&storage_owner, "pending").await?;
        self.update(|s| {
            s.account = Some(SyncAccount {
                github_id: owner,
                login: account.login,
            });
            s.auth_state = AuthState::SignedIn;
            s.backup_retention_days = Some(backup_retention_days);
            s.pending_operation_id = pending.map(|p| p.operation_id);
            s.has_cloud_snapshot = None;
        });
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::cloud_sync_e2ee) async fn connect_with_proxy_setting_for_test(
        &self,
        use_system_proxy: bool,
    ) -> SyncResult<()> {
        let mut runtime = self.0.runtime.lock().await;
        self.initialize(&mut runtime).await?;
        self.connect_initialized(&mut runtime, use_system_proxy, false)
            .await
    }

    pub(super) async fn refresh_metadata(&self, runtime: &mut Runtime) -> SyncResult<()> {
        self.current_account(runtime).await?;
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let metadata = match connection
            .transport
            .metadata(&connection.session, None)
            .await
            .map_err(protocol_error)?
        {
            MetadataResult::Modified(value) => *value,
            MetadataResult::NotModified => return Err(error("invalid_response")),
        };
        self.current_account(runtime).await?;
        let value = metadata.value();
        let owner = self.storage_owner(runtime)?;
        let seen: Option<Revision> = self.0.local.read(&owner, "last-seen-revision").await?;
        if seen.is_some_and(|seen| value.revision < seen)
            || runtime
                .baseline
                .as_ref()
                .is_some_and(|base| value.revision < base.revision)
        {
            return Err(error("revision_rollback"));
        }
        self.0
            .local
            .write(&owner, "last-seen-revision", value.revision)
            .await?;
        let key_binding_changed = runtime.key.is_some()
            && (runtime.settings.vault_id.as_deref()
                != value.vault_id.as_ref().map(UuidV4::as_str)
                || runtime.settings.key_id.as_deref() != value.key_id.as_ref().map(UuidV4::as_str));
        if value.state != VaultState::Active
            || key_binding_changed
            || runtime.snapshot.as_ref().is_some_and(|s| {
                Some(&s.key_id) != value.key_id.as_ref()
                    || Some(&s.vault_id) != value.vault_id.as_ref()
            })
        {
            runtime.key = None;
            runtime.snapshot = None;
            runtime.preview = None;
        }
        if value.state == VaultState::Deleted {
            runtime.settings.enabled = false;
        }
        self.update(|s| {
            s.remote_revision = Some(value.revision.as_str().into());
            s.vault_id = value.vault_id.as_ref().map(|v| v.as_str().into());
            s.key_id = value.key_id.as_ref().map(|v| v.as_str().into());
            s.has_cloud_snapshot = Some(value.state == VaultState::Active);
        });
        runtime.metadata = Some(metadata);
        Ok(())
    }

    pub(crate) async fn refresh_backup_metadata(&self) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.initialize(&mut runtime).await?;
            if runtime.settings.consent_version.is_none()
                || runtime.settings.consent_version.as_deref() == Some(CONSENT_VERSION)
            {
                return Err(error("consent_required"));
            }
            let owner = runtime
                .settings
                .owner_id
                .clone()
                .ok_or_else(|| error("sign_in_required"))?;
            let origin = canonical_origin(&self.remote_origin()).map_err(protocol_error)?;
            if runtime.settings.service_origin.as_deref() != Some(origin.as_str()) {
                return Err(error("account_changed"));
            }
            if runtime.retry_at.is_some_and(|at| at > Instant::now()) {
                return Err(error("rate_limited"));
            }
            let custom_token = self.read_custom_token().await?;
            if custom_token.is_none() && self.0.data.custom_server_origin().is_some() {
                return Err(error("sign_in_required"));
            }
            let policy = ProxyPolicy::for_origin(&origin, crate::net::use_system_proxy());
            self.connect_with_proxy_policy(
                &mut runtime,
                policy,
                origin,
                custom_token,
                Some(&owner),
            )
            .await?;
            self.refresh_metadata(&mut runtime).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn sign_out(&self) -> SyncResult<EncryptedSyncStatus> {
        self.end_session(SignOut::Sync).await
    }

    pub(crate) async fn sign_out_github(&self) -> SyncResult<()> {
        self.end_session(SignOut::Github).await.map(|_| ())
    }

    pub(super) async fn finish_device_sign_out(&self, runtime: &mut Runtime) -> SyncResult<()> {
        runtime.settings.consent_version = None;
        runtime.settings.enabled = false;
        runtime.settings.remember_key = false;
        runtime.settings.key_preference_epoch = runtime
            .settings
            .key_preference_epoch
            .checked_add(1)
            .ok_or_else(|| error("recovery_required"))?;
        self.save_settings(runtime).await?;
        self.forget_unlock_material(runtime).await?;
        self.0.local.set_sign_out_pending(false).await
    }

    async fn end_session(&self, target: SignOut) -> SyncResult<EncryptedSyncStatus> {
        if target == SignOut::Sync {
            self.0.auto_suspended.store(true, Ordering::Release);
            self.0.cancelled.store(true, Ordering::Release);
        }
        let mut runtime = self.0.runtime.lock().await;
        let configured_token = self.read_custom_token().await;
        let custom = matches!(
            runtime.connection.as_ref().map(|c| &c.credential),
            Some(ConnectionCredential::CustomToken(_))
        ) || self.0.data.custom_server_origin().is_some()
            || matches!(&configured_token, Ok(Some(_)));
        if target == SignOut::Github && custom {
            self.0.github.sign_out().await?;
            return Ok(self.status());
        }
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        runtime.key = None;
        runtime.preview = None;
        runtime.settings.enabled = false;
        runtime.settings.remember_key = false;
        let connection = runtime.connection.take();
        // A device with a missing identity can still revoke login credentials.
        // Remember the key cleanup across a crash or a delayed identity repair.
        let intent = self.0.local.set_sign_out_pending(true).await;
        let lockout = self.0.local.set_lockout(true).await;
        let logout_result = if custom {
            // Never let a pending configuration rollback resurrect a signed-out token.
            let rollback = self
                .0
                .local
                .remove("device", "server-configuration-pending")
                .await;
            self.write_custom_token(None).await.and(rollback)
        } else if target == SignOut::Sync && configured_token.is_err() {
            configured_token.map(|_| ())
        } else {
            self.0
                .github
                .sign_out()
                .await
                .map_err(|_| error("secure_storage_denied"))
        };
        runtime.initialized = false;
        let cleanup_result = async {
            intent?;
            lockout?;
            self.load_client_state(&mut runtime).await
        }
        .await;
        if let Some(Connection {
            transport,
            session,
            credential,
            ..
        }) = connection
        {
            drop(credential);
            // Local sign-out remains possible offline; the discarded session
            // also has a short server-enforced expiry.
            let _ = tokio::time::timeout(Duration::from_secs(5), transport.revoke_session(session))
                .await;
        }
        runtime.settings.enabled = false;
        runtime.settings.remember_key = false;
        runtime.settings.consent_version = None;
        runtime.metadata = None;
        runtime.snapshot = None;
        runtime.baseline = None;
        self.update(|s| {
            s.account = None;
            s.auth_state = AuthState::SignedOut;
            s.has_cloud_snapshot = None;
            s.vault_id = None;
            s.key_id = None;
            s.remote_revision = None;
            s.pending_operation_id = None;
        });
        let logged_out = logout_result.is_ok();
        let result = logout_result.and(cleanup_result);
        self.finish(&mut runtime, &result);
        match result {
            // The identity is unavailable. The durable marker forces cleanup
            // before a later connection, while the host can drop its profile now.
            Err(failure) if logged_out && failure.message == "recovery_required" => {
                Ok(self.status())
            }
            result => result.map(|()| self.status()),
        }
    }

    /// Single-shot equivalent of the GitHub device-flow sign-in for a
    /// self-hosted server: there is no polling loop because the token
    /// exchange is one HTTP round trip, not an out-of-band user approval.
    /// Requires a custom token to already be saved (see `CloudSyncSection`'s
    /// save action) — this never falls back to a GitHub identity, so clicking
    /// it without a saved token fails clearly instead of silently doing the
    /// wrong thing.
    pub(crate) async fn sign_in_with_custom_token(&self) -> SyncResult<EncryptedSyncStatus> {
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.initialize(&mut runtime).await?;
            self.connect_initialized(&mut runtime, crate::net::use_system_proxy(), true)
                .await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn begin_sign_in(&self) -> SyncResult<EncryptedSyncSignIn> {
        self.0.github.begin().await
    }

    pub(crate) async fn poll_sign_in(
        &self,
        session: String,
    ) -> SyncResult<EncryptedSyncSignInResult> {
        self.0.github.poll(session).await
    }

    pub(crate) async fn cancel_sign_in(&self, session: String) -> SyncResult<()> {
        self.0.github.cancel(session).await
    }
}
