//! Main-App account and E2EE cloud sync controls.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use openless_core::{
    cloud_sync_e2ee::{
        ConflictSide, ConsentScope, RestoreMode, SyncConflictChoice, CONSENT_VERSION,
        DEFAULT_SYNC_SERVICE_ORIGIN,
    },
    credentials::{CredentialKey, CredentialNamespace, SecretValue},
    domains::{MarketplaceApi, OAuthPollResult},
    BackendError, BackendErrorCode, CredentialStore, OpenLessBackend,
    MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use uuid::Uuid;

const VERIFIED_PROFILE_ACCOUNT: &str = "github.verified_profile";

const ALL_SYNC_DOCUMENTS: &[&str] = &[
    "preferences",
    "uiPreferences",
    "channels",
    "providerCredentials",
    "dictionary",
    "vocabularyPresets",
    "corrections",
    "stylePacks",
    "history",
    "activity",
    "deviceProfile",
];

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RestoreModeInput {
    Merge,
    Replace,
    ReplaceLocal,
    KeepLocal,
}

#[derive(Deserialize)]
#[serde(
    tag = "command",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum AccountSyncCommand {
    Status {},
    BeginSignIn {},
    PollSignIn {
        #[serde(rename = "authorizationSessionID")]
        authorization_session_id: String,
    },
    CancelSignIn {
        #[serde(rename = "authorizationSessionID")]
        authorization_session_id: String,
    },
    SignOut {},
    SignOutSync {},
    PrepareEnable {
        #[serde(default)]
        consent_version: Option<String>,
        #[serde(default)]
        expected_scope: Option<ConsentScope>,
    },
    Create {
        password: String,
        password_confirmation: String,
        #[serde(default)]
        remember_key: bool,
        #[serde(default)]
        consent_version: Option<String>,
        observed_revision: String,
    },
    Unlock {
        password: String,
        #[serde(default)]
        remember_key: bool,
    },
    Lock {},
    SetEnabled {
        enabled: bool,
    },
    SyncNow {},
    RefreshMetadata {},
    PreviewRestore {
        observed_revision: String,
    },
    ApplyRestore {
        #[serde(rename = "previewId", alias = "previewID")]
        preview_id: String,
        mode: RestoreModeInput,
        #[serde(default)]
        conflict_choices: Vec<SyncConflictChoice>,
    },
    ChangePassword {
        current_password: String,
        new_password: String,
        confirmation: String,
        #[serde(default)]
        remember_key: bool,
    },
    DeleteRemote {
        #[serde(rename = "expectedVaultId", alias = "expectedVaultID")]
        expected_vault_id: String,
        observed_revision: String,
        confirmed: bool,
    },
    ConfigureServer {
        #[serde(default)]
        origin: Option<String>,
        #[serde(default)]
        token: String,
    },
    SignInWithToken {},
    CancelTask {
        #[serde(rename = "taskId", alias = "taskID")]
        task_id: String,
    },
}

struct ActiveFlow {
    id: String,
    expires_at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VerificationFreshness {
    OnlineVerified,
    CachedOffline,
}

struct VerifiedLogin {
    login: String,
    github_id: Option<u64>,
    token: SecretValue,
    freshness: VerificationFreshness,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedVerifiedProfile {
    token_sha256: String,
    login: String,
    #[serde(default)]
    github_id: Option<u64>,
}

#[derive(Default)]
struct State {
    flow: Option<ActiveFlow>,
    verified: Option<VerifiedLogin>,
    key_remembered: bool,
    last_verify_attempt: Option<Instant>,
}

pub(crate) struct AccountSync {
    marketplace: Arc<dyn MarketplaceApi>,
    credentials: Arc<dyn CredentialStore>,
    backend: Option<Arc<OpenLessBackend>>,
    // Serialize auth/sync transitions through credential persistence. A late
    // poll cannot publish or re-save a token after a successful sign-out.
    state: Mutex<State>,
}

fn failure(code: BackendErrorCode, reason: &'static str) -> BackendError {
    BackendError::new(code, reason)
}
fn auth_failed(_: BackendError) -> BackendError {
    failure(BackendErrorCode::InvalidState, "account_auth_failed")
}
fn invalid() -> BackendError {
    failure(
        BackendErrorCode::InvalidArgument,
        "invalid_account_sync_request",
    )
}
fn token_key() -> Result<CredentialKey, BackendError> {
    CredentialKey::new(
        CredentialNamespace::Marketplace,
        None,
        MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
    )
}
fn verified_profile_key() -> Result<CredentialKey, BackendError> {
    CredentialKey::new(
        CredentialNamespace::Marketplace,
        None,
        VERIFIED_PROFILE_ACCOUNT,
    )
}
fn token_digest(token: &SecretValue) -> String {
    let hash = Sha256::digest(token.expose_secret().as_bytes());
    let mut hex = String::with_capacity(hash.len() * 2);
    for byte in hash {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}
fn session_id(value: &str) -> Result<(), BackendError> {
    let parsed = Uuid::parse_str(value).map_err(|_| invalid())?;
    if parsed.get_version_num() != 4 || parsed.to_string() != value {
        return Err(invalid());
    }
    Ok(())
}
fn valid_login(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 39
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn sync_error(err: BackendError) -> BackendError {
    let reason = err
        .details
        .as_ref()
        .and_then(|details| details.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or(err.message.as_str());
    let safe = match reason {
        "sign_in_required"
        | "unlock_required"
        | "sync_documents_locked"
        | "service_unavailable"
        | "unsupported_protocol"
        | "weak_password"
        | "password_confirmation_mismatch"
        | "invalid_password_or_ciphertext"
        | "secure_storage_denied"
        | "revision_conflict"
        | "cloud_deleted"
        | "conflict"
        | "stale_preview"
        | "sync_documents_source_changed"
        | "account_changed"
        | "busy"
        | "runtime_busy"
        | "revision_rollback"
        | "cancelled"
        | "stale_task"
        | "transport_failed"
        | "rate_limited"
        | "service_failed"
        | "outcome_unknown"
        | "delete_pending_operation"
        | "delete_confirmation_required"
        | "recovery_required"
        | "local_storage_unavailable"
        | "sync_journal_unavailable"
        | "sync_restore_rolled_back"
        | "payload_too_large"
        | "consent_required"
        | "restore_review_required"
        | "sync_conflict_choice_required"
        | "invalid_response"
        | "sync_documents_invalid"
        | "sync_documents_invalid_reference"
        | "sync_documents_duplicate_id"
        | "sync_documents_excluded_field"
        | "sync_documents_missing_tombstone"
        | "sync_documents_unsupported"
        | "sync_documents_capture_failed"
        | "secure_random_unavailable"
        | "crypto_worker_failed"
        | "metadata_required" => reason,
        _ => "sync_failed",
    };
    BackendError::new(err.code, safe)
}

impl AccountSync {
    #[allow(dead_code)]
    pub(crate) fn new(
        marketplace: Arc<dyn MarketplaceApi>,
        credentials: Arc<dyn CredentialStore>,
    ) -> Self {
        Self {
            marketplace,
            credentials,
            backend: None,
            state: Mutex::new(State::default()),
        }
    }

    pub(crate) fn with_backend(
        backend: Arc<OpenLessBackend>,
        credentials: Arc<dyn CredentialStore>,
    ) -> Self {
        let marketplace = backend.services().marketplace.clone();
        Self {
            marketplace,
            credentials,
            backend: Some(backend),
            state: Mutex::new(State::default()),
        }
    }

    fn require_backend(&self) -> Result<&Arc<OpenLessBackend>, BackendError> {
        self.backend
            .as_ref()
            .ok_or_else(|| failure(BackendErrorCode::Unsupported, "service_unavailable"))
    }

    async fn read_cached_profile(&self) -> Option<CachedVerifiedProfile> {
        let key = verified_profile_key().ok()?;
        let secret = self.credentials.read(key).await.ok().flatten()?;
        let parsed: CachedVerifiedProfile = serde_json::from_str(secret.expose_secret()).ok()?;
        if valid_login(&parsed.login) && !parsed.token_sha256.is_empty() {
            Some(parsed)
        } else {
            None
        }
    }

    async fn write_cached_profile(
        &self,
        token: &SecretValue,
        login: &str,
        github_id: Option<u64>,
    ) {
        if !valid_login(login) {
            return;
        }
        let Ok(key) = verified_profile_key() else {
            return;
        };
        let payload = CachedVerifiedProfile {
            token_sha256: token_digest(token),
            login: login.to_string(),
            github_id,
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            let _ = self.credentials.write(key, SecretValue::new(json)).await;
        }
    }

    async fn remove_cached_profile(&self) {
        if let Ok(key) = verified_profile_key() {
            let _ = self.credentials.remove(key).await;
        }
    }

    async fn status(&self, state: &mut State) -> Result<Value, BackendError> {
        if self
            .backend
            .as_ref()
            .and_then(|backend| backend.startup_error())
            .is_some()
        {
            let token = self.credentials.read(token_key()?).await.ok().flatten();
            let (auth, account, identity) = match token {
                Some(current_token) => {
                    let hash = token_digest(&current_token);
                    let cached = self.read_cached_profile().await;
                    if let Some(profile) =
                        cached.filter(|profile| profile.token_sha256 == hash)
                    {
                        (
                            "signed_in",
                            json!({"githubID": profile.github_id, "login": profile.login}),
                            "cached_offline",
                        )
                    } else {
                        ("unverified", Value::Null, "unresolved")
                    }
                }
                None => ("signed_out", Value::Null, "unresolved"),
            };
            return Ok(json!({
                "schemaVersion": 2,
                "authState": auth,
                "account": account,
                "identityState": identity,
                "capabilities": {"encryptedSync": false},
                "sync": {
                    "available": false,
                    "reason": "local_storage_unavailable",
                    "allowedDocuments": ALL_SYNC_DOCUMENTS,
                    "e2ee": {
                        "sequence": "0",
                        "enabled": false,
                        "authState": "signed_out",
                        "keyState": "locked",
                        "syncState": "recovery_required",
                        "account": Value::Null,
                        "vaultId": Value::Null,
                        "keyId": Value::Null,
                        "localGeneration": "0",
                        "lastSyncedLocalGeneration": Value::Null,
                        "remoteRevision": Value::Null,
                        "lastSuccessfulSyncAt": Value::Null,
                        "pendingOperationId": Value::Null,
                        "lastError": {
                            "code": "local_storage_unavailable",
                            "retryAfterSeconds": Value::Null
                        },
                        "recoveryRequired": true,
                        "hasCloudSnapshot": Value::Null,
                        "taskId": Value::Null,
                        "serviceOrigin": DEFAULT_SYNC_SERVICE_ORIGIN,
                        "consentVersion": Value::Null,
                        "backupRetentionDays": Value::Null
                    },
                    "customServerConfigured": false,
                    "customServerOrigin": Value::Null,
                    "autoSyncEnabled": false,
                    "keyRemembered": false,
                    "consentVersion": CONSENT_VERSION,
                }
            }));
        }

        let present = self
            .marketplace
            .auth_status()
            .await
            .map_err(auth_failed)?
            .signed_in;
        let mut token = if present {
            self.credentials
                .read(token_key()?)
                .await
                .map_err(auth_failed)?
        } else {
            None
        };
        if state
            .verified
            .as_ref()
            .is_some_and(|verified| token.as_ref() != Some(&verified.token))
        {
            state.verified = None;
        }

        if let Some(current_token) = token.clone() {
            let hash = token_digest(&current_token);
            let cached = self.read_cached_profile().await;
            let cached_matches = cached
                .as_ref()
                .is_some_and(|profile| profile.token_sha256 == hash);
            if cached.is_some() && !cached_matches {
                // Token changed outside this process; never inherit a prior login label.
                self.remove_cached_profile().await;
            }
            #[cfg(not(test))]
            let recently_attempted = state
                .last_verify_attempt
                .is_some_and(|at| at.elapsed() < Duration::from_secs(30));
            #[cfg(test)]
            let recently_attempted = false;
            let needs_verify = match state.verified.as_ref() {
                None => true,
                Some(verified) => {
                    verified.freshness == VerificationFreshness::CachedOffline && !recently_attempted
                }
            };
            if needs_verify {
                state.last_verify_attempt = Some(Instant::now());
                let verification = tokio::time::timeout(
                    Duration::from_secs(6),
                    self.marketplace.verify_github_identity(),
                )
                .await;
                match verification {
                    Ok(Ok(identity)) if valid_login(&identity.login) => {
                        self.write_cached_profile(
                            &current_token,
                            &identity.login,
                            Some(identity.github_id),
                        )
                        .await;
                        state.verified = Some(VerifiedLogin {
                            login: identity.login,
                            github_id: Some(identity.github_id),
                            token: current_token,
                            freshness: VerificationFreshness::OnlineVerified,
                        });
                    }
                    Ok(Ok(_)) => {
                        state.verified = None;
                        self.remove_cached_profile().await;
                    }
                    Ok(Err(err))
                        if err.code == BackendErrorCode::PermissionDenied
                            && err.message == "github_token_revoked" =>
                    {
                        // Only perform destructive sign-out when the exact verified token
                        // is still stored; never delete a concurrently replaced token.
                        let latest = self
                            .credentials
                            .read(token_key()?)
                            .await
                            .map_err(auth_failed)?;
                        if latest.as_ref() == Some(&current_token) {
                            state.verified = None;
                            self.remove_cached_profile().await;
                            let _ = self.marketplace.logout().await;
                            token = None;
                        } else {
                            state.verified = None;
                            token = latest;
                        }
                    }
                    Ok(Err(err)) if err.code == BackendErrorCode::Cancelled => {
                        // Token changed concurrently while verification was in flight.
                        state.verified = None;
                        token = self
                            .credentials
                            .read(token_key()?)
                            .await
                            .map_err(auth_failed)?;
                    }
                    Ok(Err(_)) | Err(_) => {
                        // Offline, timeout, 403 rate-limit/policy, 429, or 5xx: preserve the token.
                        // Fall back to cached_offline so future refreshes still revalidate.
                        if cached_matches {
                            if let Some(profile) = cached {
                                state.verified = Some(VerifiedLogin {
                                    login: profile.login,
                                    github_id: profile.github_id,
                                    token: current_token,
                                    freshness: VerificationFreshness::CachedOffline,
                                });
                            }
                        } else {
                            state.verified = None;
                        }
                    }
                }
            }
        } else {
            state.verified = None;
            state.last_verify_attempt = None;
            self.remove_cached_profile().await;
        }

        let e2ee_status = self
            .backend
            .as_ref()
            .and_then(|backend| backend.cloud_sync_e2ee_status().ok());
        if let (Some(verified), Some(e2ee)) = (state.verified.as_mut(), e2ee_status.as_ref()) {
            if verified.github_id.is_none() {
                if let Some(account) = &e2ee.account {
                    if account.login == verified.login {
                        if let Ok(parsed_id) = account.github_id.parse::<u64>() {
                            verified.github_id = Some(parsed_id);
                            self.write_cached_profile(
                                &verified.token,
                                &verified.login,
                                Some(parsed_id),
                            )
                            .await;
                        }
                    }
                }
            }
        }

        let custom_server_origin = self
            .backend
            .as_ref()
            .and_then(|backend| backend.get_preferences().sync_custom_server_origin)
            .map(|origin| origin.trim().to_string())
            .filter(|origin| !origin.is_empty());

        let (auth, account, identity) = match &state.verified {
            Some(verified)
                if verified.freshness == VerificationFreshness::CachedOffline
                    && e2ee_status.is_some() =>
            {
                (
                    "signed_in",
                    json!({"githubID": verified.github_id, "login": verified.login}),
                    "cached_offline",
                )
            }
            Some(verified) if verified.github_id.is_some() && e2ee_status.is_some() => (
                "signed_in",
                json!({"githubID": verified.github_id, "login": verified.login}),
                "verified_identity",
            ),
            Some(verified) => (
                "signed_in",
                json!({"githubID": Value::Null, "login": verified.login}),
                "verified_login_only",
            ),
            None if token.is_some() => ("unverified", Value::Null, "unresolved"),
            None => ("signed_out", Value::Null, "unresolved"),
        };

        if let Some(e2ee) = e2ee_status {
            Ok(json!({
                "schemaVersion": 2,
                "authState": auth,
                "account": account,
                "identityState": identity,
                "capabilities": {"encryptedSync": true},
                "sync": {
                    "available": true,
                    "reason": Value::Null,
                    "allowedDocuments": ALL_SYNC_DOCUMENTS,
                    "e2ee": e2ee,
                    "customServerConfigured": custom_server_origin.is_some(),
                    "customServerOrigin": custom_server_origin,
                    "autoSyncEnabled": e2ee.enabled,
                    "keyRemembered": e2ee.key_remembered || state.key_remembered,
                    "consentVersion": CONSENT_VERSION,
                }
            }))
        } else {
            Ok(json!({
                "schemaVersion": 1,
                "authState": auth,
                "account": account,
                "identityState": identity,
                "capabilities": Value::Null,
                "sync": {
                    "available": false,
                    "reason": "service_unavailable",
                    "allowedDocuments": ["confirmedVocabulary", "modeStyleReferences"]
                }
            }))
        }
    }

    pub(crate) async fn execute(&self, request: Value) -> Result<Value, BackendError> {
        let command: AccountSyncCommand = serde_json::from_value(request).map_err(|_| invalid())?;
        let mut state = self.state.lock().await;
        match command {
            AccountSyncCommand::Status {} => self.status(&mut state).await,
            AccountSyncCommand::BeginSignIn {} => {
                state.flow = None;
                self.marketplace
                    .cancel_device_flow(None)
                    .await
                    .map_err(auth_failed)?;
                let flow = self
                    .marketplace
                    .start_device_flow()
                    .await
                    .map_err(auth_failed)?;
                // Core only guarantees HTTPS. Do not let server-supplied URLs
                // turn the native browser action into an arbitrary navigation.
                if session_id(&flow.flow_id).is_err()
                    || flow.verification_uri != "https://github.com/login/device"
                    || flow.user_code.is_empty()
                    || flow.user_code.len() > 64
                    || !flow
                        .user_code
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    || flow.expires_in_secs == 0
                    || flow.expires_in_secs > 3600
                    || flow.interval_secs == 0
                    || flow.interval_secs > flow.expires_in_secs
                {
                    let _ = self.marketplace.cancel_device_flow(None).await;
                    return Err(failure(
                        BackendErrorCode::InvalidState,
                        "invalid_account_auth_response",
                    ));
                }
                state.flow = Some(ActiveFlow {
                    id: flow.flow_id.clone(),
                    expires_at: Instant::now() + Duration::from_secs(flow.expires_in_secs),
                });
                Ok(json!({
                    "authorizationSessionID": flow.flow_id,
                    "userCode": flow.user_code,
                    "verificationURL": flow.verification_uri,
                    "expiresIn": flow.expires_in_secs,
                    "interval": flow.interval_secs
                }))
            }
            AccountSyncCommand::PollSignIn {
                authorization_session_id: id,
            } => {
                session_id(&id)?;
                let flow = state
                    .flow
                    .as_ref()
                    .filter(|flow| flow.id == id)
                    .ok_or_else(|| {
                        failure(BackendErrorCode::Cancelled, "account_auth_session_stale")
                    })?;
                if Instant::now() >= flow.expires_at {
                    state.flow = None;
                    self.marketplace
                        .cancel_device_flow(Some(id))
                        .await
                        .map_err(auth_failed)?;
                    return Ok(json!({"status": "expired"}));
                }
                match self
                    .marketplace
                    .poll_device_flow(id)
                    .await
                    .map_err(auth_failed)?
                {
                    OAuthPollResult::Pending => Ok(json!({"status": "pending", "slowDown": false})),
                    OAuthPollResult::SlowDown => Ok(json!({"status": "pending", "slowDown": true})),
                    OAuthPollResult::Authorized { login } => {
                        state.flow = None;
                        state.verified = None;
                        if !valid_login(&login) {
                            self.marketplace.logout().await.map_err(auth_failed)?;
                            self.remove_cached_profile().await;
                            return Err(failure(
                                BackendErrorCode::InvalidState,
                                "invalid_account_auth_response",
                            ));
                        }
                        let token = self
                            .credentials
                            .read(token_key()?)
                            .await
                            .map_err(auth_failed)?
                            .ok_or_else(|| {
                                failure(BackendErrorCode::InvalidState, "account_auth_failed")
                            })?;
                        self.write_cached_profile(&token, &login, None).await;
                        state.verified = Some(VerifiedLogin {
                            login,
                            github_id: None,
                            token,
                            freshness: VerificationFreshness::OnlineVerified,
                        });
                        Ok(json!({"status": "signed_in", "state": self.status(&mut state).await?}))
                    }
                    // Core's Error message may contain an OAuth server body.
                    // Never expose or classify by free-form upstream text.
                    OAuthPollResult::Error { .. } => {
                        state.flow = None;
                        Err(failure(
                            BackendErrorCode::InvalidState,
                            "account_authorization_failed",
                        ))
                    }
                }
            }
            AccountSyncCommand::CancelSignIn {
                authorization_session_id: id,
            } => {
                session_id(&id)?;
                if state.flow.as_ref().is_some_and(|flow| flow.id == id) {
                    state.flow = None;
                    self.marketplace
                        .cancel_device_flow(Some(id))
                        .await
                        .map_err(auth_failed)?;
                }
                Ok(json!({"cancelled": true}))
            }
            AccountSyncCommand::SignOut {} => {
                state.flow = None;
                state.verified = None;
                state.key_remembered = false;
                self.remove_cached_profile().await;
                // Attempt all cleanups even if one fails. Never clear domain data.
                let cancelled = self.marketplace.cancel_device_flow(None).await;
                let signed_out = if let Some(backend) = &self.backend {
                    let sync_out = backend.sign_out_account().await;
                    let market_out = self.marketplace.logout().await;
                    sync_out.and(market_out)
                } else {
                    self.marketplace.logout().await
                };
                signed_out.map_err(auth_failed)?;
                cancelled.map_err(auth_failed)?;
                self.status(&mut state).await
            }
            AccountSyncCommand::SignOutSync {} => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_sign_out()
                    .await
                    .map_err(sync_error)?;
                state.key_remembered = false;
                self.status(&mut state).await
            }
            AccountSyncCommand::PrepareEnable {
                consent_version,
                expected_scope,
            } => {
                let backend = self.require_backend()?;
                let version = consent_version.unwrap_or_else(|| CONSENT_VERSION.to_string());
                let prepared = backend
                    .cloud_sync_e2ee_prepare_enable(version, expected_scope)
                    .await
                    .map_err(sync_error)?;
                let account_state = self.status(&mut state).await?;
                Ok(json!({
                    "nextStep": prepared.next_step,
                    "sync": prepared.status,
                    "state": account_state,
                }))
            }
            AccountSyncCommand::Create {
                password,
                password_confirmation,
                remember_key,
                consent_version,
                observed_revision,
            } => {
                let backend = self.require_backend()?;
                let version = consent_version.unwrap_or_else(|| CONSENT_VERSION.to_string());
                backend
                    .cloud_sync_e2ee_create(
                        password,
                        password_confirmation,
                        remember_key,
                        version,
                        observed_revision,
                    )
                    .await
                    .map_err(sync_error)?;
                state.key_remembered = remember_key;
                self.status(&mut state).await
            }
            AccountSyncCommand::Unlock {
                password,
                remember_key,
            } => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_unlock(password, remember_key)
                    .await
                    .map_err(sync_error)?;
                state.key_remembered = remember_key;
                self.status(&mut state).await
            }
            AccountSyncCommand::Lock {} => {
                let backend = self.require_backend()?;
                backend.cloud_sync_e2ee_lock().await.map_err(sync_error)?;
                state.key_remembered = false;
                self.status(&mut state).await
            }
            AccountSyncCommand::SetEnabled { enabled } => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_set_enabled(enabled)
                    .await
                    .map_err(sync_error)?;
                self.status(&mut state).await
            }
            AccountSyncCommand::SyncNow {} => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_sync_now()
                    .await
                    .map_err(sync_error)?;
                self.status(&mut state).await
            }
            AccountSyncCommand::RefreshMetadata {} => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_refresh_backup_metadata()
                    .await
                    .map_err(sync_error)?;
                self.status(&mut state).await
            }
            AccountSyncCommand::PreviewRestore { observed_revision } => {
                let backend = self.require_backend()?;
                let preview = backend
                    .cloud_sync_e2ee_preview_restore(observed_revision)
                    .await
                    .map_err(sync_error)?;
                let account_state = self.status(&mut state).await?;
                Ok(json!({
                    "preview": preview,
                    "state": account_state,
                }))
            }
            AccountSyncCommand::ApplyRestore {
                preview_id,
                mode,
                conflict_choices,
            } => {
                let backend = self.require_backend()?;
                let (core_mode, resolved_choices) = match mode {
                    RestoreModeInput::Merge => (RestoreMode::Merge, conflict_choices),
                    RestoreModeInput::Replace | RestoreModeInput::ReplaceLocal => {
                        (RestoreMode::Replace, Vec::new())
                    }
                    RestoreModeInput::KeepLocal => (
                        RestoreMode::Merge,
                        conflict_choices
                            .into_iter()
                            .map(|choice| SyncConflictChoice {
                                id: choice.id,
                                side: ConflictSide::Local,
                            })
                            .collect(),
                    ),
                };
                backend
                    .cloud_sync_e2ee_apply_restore(preview_id, core_mode, resolved_choices)
                    .await
                    .map_err(sync_error)?;
                self.status(&mut state).await
            }
            AccountSyncCommand::ChangePassword {
                current_password,
                new_password,
                confirmation,
                remember_key,
            } => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_change_password(
                        current_password,
                        new_password,
                        confirmation,
                        remember_key,
                    )
                    .await
                    .map_err(sync_error)?;
                state.key_remembered = remember_key;
                self.status(&mut state).await
            }
            AccountSyncCommand::DeleteRemote {
                expected_vault_id,
                observed_revision,
                confirmed,
            } => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_delete_remote(expected_vault_id, observed_revision, confirmed)
                    .await
                    .map_err(sync_error)?;
                state.key_remembered = false;
                self.status(&mut state).await
            }
            AccountSyncCommand::ConfigureServer { origin, token } => {
                let backend = self.require_backend()?;
                let normalized_origin = origin
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty());
                backend
                    .cloud_sync_e2ee_configure_server(normalized_origin, token)
                    .await
                    .map_err(sync_error)?;
                state.key_remembered = false;
                self.status(&mut state).await
            }
            AccountSyncCommand::SignInWithToken {} => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_sign_in_with_token()
                    .await
                    .map_err(sync_error)?;
                self.status(&mut state).await
            }
            AccountSyncCommand::CancelTask { task_id } => {
                let backend = self.require_backend()?;
                backend
                    .cloud_sync_e2ee_cancel(task_id)
                    .map_err(sync_error)?;
                self.status(&mut state).await
            }
        }
    }
}
