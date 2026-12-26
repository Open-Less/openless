//! GitHub device-flow auth (with offline cached `VerifiedGithubIdentity`) and
//! 8-class whitelist E2EE cloud sync controller.
//!
//! All status/disclosure reads stay strictly read-only. `cloud_sync_e2ee_prepare_enable`
//! is invoked only through explicit user-confirmed sync actions with strict consent
//! version and scope verification; old consent is never inherited. Self-hosted custom
//! token auth and marketplace GitHub auth remain strictly isolated across status,
//! sign-in, and sign-out paths.

use std::sync::Arc;

use openless_core::cloud_sync_e2ee::{
    ConflictSide, ConsentScope, EnableStep, EncryptedSyncStatus, ExternalChoice,
    ExternalSyncConfig, ExternalSyncProvider, ExternalSyncStatus, KeyState, RestoreMode,
    SyncConflictChoice, SyncState, CONSENT_VERSION, MOBILE_PRODUCT_SYNC_DOCUMENTS,
};
use openless_core::cloud_sync_e2ee_store::{
    LocalRecoveryReport, QuarantineRecord, QuarantinedCandidateSummary,
};
use openless_core::credentials::{
    CredentialKey, CredentialNamespace, CredentialStore, SecretValue,
    CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
};
use openless_core::domains::OAuthPollResult;
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::{OpenLessBackend, MARKETPLACE_GITHUB_TOKEN_ACCOUNT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use zeroize::Zeroize;

const VERIFIED_PROFILE_ACCOUNT: &str = "github.verified_profile";
const SYNC_DISCLOSURE_JSON: &str = include_str!("../../../shared/sync-disclosure.json");

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedVerifiedProfile {
    token_sha256: String,
    login: String,
    github_id: u64,
}

#[derive(Default)]
struct SyncRuntimeCache {
    last_preview_id: Option<String>,
}

#[derive(Clone, Copy)]
enum SyncAuthMode {
    Github,
    CustomToken,
}

impl SyncAuthMode {
    const fn as_wire_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::CustomToken => "token",
        }
    }
}

pub struct AccountSyncController {
    backend: Arc<OpenLessBackend>,
    credentials: Arc<dyn CredentialStore>,
    cache: Mutex<SyncRuntimeCache>,
}

impl AccountSyncController {
    pub fn new(backend: Arc<OpenLessBackend>, credentials: Arc<dyn CredentialStore>) -> Self {
        Self {
            backend,
            credentials,
            cache: Mutex::new(SyncRuntimeCache::default()),
        }
    }

    fn token_key() -> Result<CredentialKey, BackendError> {
        CredentialKey::new(
            CredentialNamespace::Marketplace,
            None,
            MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
        )
    }

    fn cached_profile_key() -> Result<CredentialKey, BackendError> {
        CredentialKey::new(
            CredentialNamespace::Marketplace,
            None,
            VERIFIED_PROFILE_ACCOUNT,
        )
    }

    fn custom_token_key() -> Result<CredentialKey, BackendError> {
        CredentialKey::new(
            CredentialNamespace::Application,
            None,
            CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT,
        )
    }

    fn custom_server_origin(&self) -> Option<String> {
        self.backend
            .get_preferences()
            .sync_custom_server_origin
            .map(|origin| origin.trim().to_owned())
            .filter(|origin| !origin.is_empty())
    }

    async fn has_non_empty_credential(&self, key: CredentialKey) -> Result<bool, BackendError> {
        Ok(self
            .credentials
            .read(key)
            .await?
            .is_some_and(|secret| !secret.expose_secret().trim().is_empty()))
    }

    async fn has_github_token(&self) -> Result<bool, BackendError> {
        self.has_non_empty_credential(Self::token_key()?).await
    }

    async fn has_custom_token(&self) -> Result<bool, BackendError> {
        self.has_non_empty_credential(Self::custom_token_key()?).await
    }

    async fn resolve_active_identity(&self) -> Result<(Option<String>, SyncAuthMode, bool), BackendError> {
        let custom_origin = self.custom_server_origin();
        if custom_origin.is_some() {
            let has_custom = self.has_custom_token().await?;
            Ok((custom_origin, SyncAuthMode::CustomToken, has_custom))
        } else {
            let has_github = self.has_github_token().await?;
            Ok((None, SyncAuthMode::Github, has_github))
        }
    }

    fn token_digest(token: &SecretValue) -> String {
        let mut hasher = Sha256::new();
        hasher.update(token.expose_secret().as_bytes());
        let digest = hasher.finalize();
        let mut out = String::with_capacity(digest.len() * 2);
        for byte in digest {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

    async fn save_cached_profile(
        &self,
        token: &SecretValue,
        github_id: u64,
        login: &str,
    ) -> Result<(), BackendError> {
        let profile = CachedVerifiedProfile {
            token_sha256: Self::token_digest(token),
            login: login.to_owned(),
            github_id,
        };
        let encoded = serde_json::to_string(&profile).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Persistence,
                "failed to encode cached GitHub identity",
            )
        })?;
        self.credentials
            .write(Self::cached_profile_key()?, SecretValue::new(encoded))
            .await
    }

    async fn read_cached_profile(
        &self,
        token: &SecretValue,
    ) -> Result<Option<CachedVerifiedProfile>, BackendError> {
        let Some(raw) = self.credentials.read(Self::cached_profile_key()?).await? else {
            return Ok(None);
        };
        let Ok(profile) = serde_json::from_str::<CachedVerifiedProfile>(raw.expose_secret()) else {
            return Ok(None);
        };
        if profile.token_sha256 == Self::token_digest(token) && !profile.login.trim().is_empty() {
            Ok(Some(profile))
        } else {
            Ok(None)
        }
    }

    async fn clear_cached_profile(&self) {
        if let Ok(key) = Self::cached_profile_key() {
            let _ = self.credentials.remove(key).await;
        }
    }

    fn sync_reason_error(code: BackendErrorCode, reason: &'static str) -> BackendError {
        let mut err = BackendError::new(code, reason);
        err.details = Some(json!({ "reason": reason }));
        err
    }

    fn origins_match(left: &str, right: &str) -> bool {
        left.trim()
            .trim_end_matches('/')
            .eq_ignore_ascii_case(right.trim().trim_end_matches('/'))
    }

    fn consent_scope_from_status(status: &EncryptedSyncStatus) -> ConsentScope {
        ConsentScope {
            service_origin: status.service_origin.clone(),
            account_id: status.account.as_ref().map(|account| account.github_id.clone()),
            vault_id: status.vault_id.clone(),
        }
    }

    fn parse_expected_scope(
        args: &Value,
        current: &EncryptedSyncStatus,
    ) -> Result<ConsentScope, BackendError> {
        if let Some(scope_obj) = args.get("expectedScope").and_then(Value::as_object) {
            let origin = scope_obj
                .get("serviceOrigin")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(current.service_origin.as_str());
            if !Self::origins_match(origin, &current.service_origin) {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "account_changed",
                ));
            }
            let account_id = scope_obj
                .get("accountId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let vault_id = scope_obj
                .get("vaultId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let current_account_id = current.account.as_ref().map(|a| a.github_id.clone());
            if current_account_id.is_some() && account_id != current_account_id {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "account_changed",
                ));
            }
            if current.vault_id.is_some() && vault_id.is_some() && vault_id != current.vault_id {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "account_changed",
                ));
            }
            return Ok(ConsentScope {
                service_origin: current.service_origin.clone(),
                account_id: account_id.or(current_account_id),
                vault_id: vault_id.or_else(|| current.vault_id.clone()),
            });
        }
        Ok(Self::consent_scope_from_status(current))
    }

    fn validate_expected_context(
        args: &Value,
        current: &EncryptedSyncStatus,
        active_mode: SyncAuthMode,
    ) -> Result<(), BackendError> {
        if let Some(expected_origin) = args["expectedServiceOrigin"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !Self::origins_match(expected_origin, &current.service_origin) {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "account_changed",
                ));
            }
        }
        if let Some(expected_mode) = args["expectedAuthMode"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if expected_mode != active_mode.as_wire_str() {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "account_changed",
                ));
            }
        }
        Ok(())
    }

    fn require_current_consent_flag(status: &EncryptedSyncStatus) -> Result<(), BackendError> {
        if status.consent_version.as_deref() != Some(CONSENT_VERSION) {
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "consent_required",
            ));
        }
        Ok(())
    }

    async fn resolve_prepare_authorization(
        &self,
        args: &Value,
        current: &EncryptedSyncStatus,
        require_explicit_version: bool,
    ) -> Result<Option<ConsentScope>, BackendError> {
        let (_, active_mode, has_identity) = self.resolve_active_identity().await?;
        if !has_identity {
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "sign_in_required",
            ));
        }
        Self::validate_expected_context(args, current, active_mode)?;

        let already_consented = current.consent_version.as_deref() == Some(CONSENT_VERSION);
        let consent_accepted = args["consentAccepted"].as_bool() == Some(true);
        let requested_version = args["consentVersion"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if require_explicit_version && requested_version != Some(CONSENT_VERSION) {
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "consent_required",
            ));
        }
        if consent_accepted {
            if requested_version != Some(CONSENT_VERSION) {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::PermissionDenied,
                    "consent_required",
                ));
            }
            if current.account.is_some() {
                return Ok(Some(Self::parse_expected_scope(args, current)?));
            }
            // Fresh explicit user consent with no loaded Core account yet: allow Core to
            // transition away from a previous signed-out owner_id only after the caller
            // explicitly reviewed this disclosure for the verified origin and auth mode.
            if !already_consented {
                if args.get("expectedScope").is_some() {
                    let _ = Self::parse_expected_scope(args, current)?;
                }
                return Ok(None);
            }
            return Ok(Some(Self::parse_expected_scope(args, current)?));
        }

        if !already_consented {
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "consent_required",
            ));
        }
        // Continuing under existing consent must keep Core's owner/origin check active
        // so switching credentials can never inherit another account's consent.
        Ok(Some(Self::parse_expected_scope(args, current)?))
    }

    pub async fn get_auth_status(&self) -> Result<Value, BackendError> {
        let token = self.credentials.read(Self::token_key()?).await?;
        let Some(token) = token else {
            self.clear_cached_profile().await;
            return Ok(json!({
                "signedIn": false,
                "login": Value::Null,
                "githubId": Value::Null,
                "offlineCached": false,
            }));
        };

        match self.backend.services().marketplace.verify_github_identity().await {
            Ok(identity) => {
                let _ = self
                    .save_cached_profile(&token, identity.github_id, &identity.login)
                    .await;
                Ok(json!({
                    "signedIn": true,
                    "login": identity.login,
                    "githubId": identity.github_id.to_string(),
                    "offlineCached": false,
                }))
            }
            Err(err) if err.code == BackendErrorCode::PermissionDenied => {
                // Token rejected/revoked by GitHub: clear stale cache and report signed out.
                self.clear_cached_profile().await;
                Ok(json!({
                    "signedIn": false,
                    "login": Value::Null,
                    "githubId": Value::Null,
                    "offlineCached": false,
                    "expired": true,
                }))
            }
            Err(_) => {
                // Transient offline/network error: fall back to cached verified identity bound to token.
                if let Some(cached) = self.read_cached_profile(&token).await? {
                    Ok(json!({
                        "signedIn": true,
                        "login": cached.login,
                        "githubId": cached.github_id.to_string(),
                        "offlineCached": true,
                    }))
                } else {
                    Ok(json!({
                        "signedIn": true,
                        "login": Value::Null,
                        "githubId": Value::Null,
                        "offlineCached": true,
                    }))
                }
            }
        }
    }

    pub async fn start_github_device_flow(&self) -> Result<Value, BackendError> {
        let flow = self.backend.services().marketplace.start_device_flow().await?;
        Ok(json!({
            "flowId": flow.flow_id,
            "deviceCode": flow.flow_id,
            "authorizationSessionId": flow.flow_id,
            "userCode": flow.user_code,
            "verificationUri": flow.verification_uri,
            "expiresInSecs": flow.expires_in_secs,
            "intervalSecs": flow.interval_secs,
        }))
    }

    pub async fn poll_github_device_flow(&self, args: Value) -> Result<Value, BackendError> {
        let flow_id = args["deviceCode"]
            .as_str()
            .or_else(|| args["flowId"].as_str())
            .or_else(|| args["authorizationSessionId"].as_str())
            .or_else(|| args["authorizationSessionID"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "deviceCode is required",
                )
            })?;

        match self
            .backend
            .services()
            .marketplace
            .poll_device_flow(flow_id.to_owned())
            .await?
        {
            OAuthPollResult::Authorized { login } => {
                let mut github_id = None;
                if let Ok(Some(token)) = self.credentials.read(Self::token_key()?).await {
                    if let Ok(identity) = self
                        .backend
                        .services()
                        .marketplace
                        .verify_github_identity()
                        .await
                    {
                        github_id = Some(identity.github_id.to_string());
                        let _ = self
                            .save_cached_profile(&token, identity.github_id, &identity.login)
                            .await;
                    }
                }
                Ok(json!({
                    "status": "authorized",
                    "signedIn": true,
                    "login": login,
                    "githubId": github_id,
                }))
            }
            OAuthPollResult::Pending => Ok(json!({
                "status": "pending",
                "slowDown": false,
            })),
            OAuthPollResult::SlowDown => Ok(json!({
                "status": "slow_down",
                "slowDown": true,
            })),
            OAuthPollResult::Error { message } => Ok(json!({
                "status": "error",
                "error": message,
            })),
        }
    }

    pub async fn sign_out_github(&self) -> Result<Value, BackendError> {
        // Propagate keychain read errors so we never clear the wrong identity.
        let has_custom_origin = self.custom_server_origin().is_some();
        let has_custom_token = self.has_custom_token().await?;

        self.backend.sign_out_account().await?;
        self.clear_cached_profile().await;
        let sync_preserved = has_custom_origin || has_custom_token;
        if !sync_preserved {
            self.cache.lock().await.last_preview_id = None;
        }
        Ok(json!({
            "signedIn": false,
            "syncPreserved": sync_preserved,
        }))
    }

    pub async fn sign_out_custom_sync(&self) -> Result<Value, BackendError> {
        // Propagate keychain read errors and refuse to fall through to GitHub logout.
        let has_custom_origin = self.custom_server_origin().is_some();
        let has_custom_token = self.has_custom_token().await?;
        if !has_custom_origin && !has_custom_token {
            return Err(Self::sync_reason_error(
                BackendErrorCode::InvalidState,
                "sign_in_required",
            ));
        }

        self.backend.cloud_sync_e2ee_sign_out().await?;
        self.cache.lock().await.last_preview_id = None;
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub fn get_sync_disclosure(&self) -> Result<Value, BackendError> {
        let disclosure: Value = serde_json::from_str(SYNC_DISCLOSURE_JSON).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "failed to decode bundled sync disclosure",
            )
        })?;
        Ok(json!({
            "consentVersion": CONSENT_VERSION,
            "whitelistedDocuments": MOBILE_PRODUCT_SYNC_DOCUMENTS,
            "mobileWhitelistEnabled": true,
            "disclosure": disclosure,
        }))
    }

    pub(crate) fn encode_sync_status(
        &self,
        status: EncryptedSyncStatus,
        next_step: Option<EnableStep>,
    ) -> Result<Value, BackendError> {
        let consent_current = status.consent_version.as_deref() == Some(CONSENT_VERSION);
        let custom_origin = self.custom_server_origin();
        let mut value = serde_json::to_value(status).map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "failed to encode sync status")
        })?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "whitelistedDocuments".into(),
                json!(MOBILE_PRODUCT_SYNC_DOCUMENTS),
            );
            obj.insert("mobileWhitelistEnabled".into(), json!(true));
            obj.insert("currentConsentVersion".into(), json!(CONSENT_VERSION));
            obj.insert("consentCurrent".into(), json!(consent_current));
            obj.insert("customServerConfigured".into(), json!(custom_origin.is_some()));
            obj.insert(
                "customServerOrigin".into(),
                custom_origin.map_or(Value::Null, Value::String),
            );
            if let Some(step) = next_step {
                let encoded_step = serde_json::to_value(step).map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Internal,
                        "failed to encode sync nextStep",
                    )
                })?;
                obj.insert("nextStep".into(), encoded_step);
            }
        }
        Ok(value)
    }

    async fn encode_sync_status_with_identity(
        &self,
        status: EncryptedSyncStatus,
        next_step: Option<EnableStep>,
    ) -> Result<Value, BackendError> {
        let custom_origin = self.custom_server_origin();
        let has_custom_token = self.has_custom_token().await.ok();
        let has_github_token = self.has_github_token().await.ok();
        let has_sync_identity = if custom_origin.is_some() {
            has_custom_token == Some(true)
        } else {
            has_github_token == Some(true)
        };
        let auth_mode = if custom_origin.is_some() {
            Value::String(SyncAuthMode::CustomToken.as_wire_str().to_owned())
        } else if has_github_token == Some(true) {
            Value::String(SyncAuthMode::Github.as_wire_str().to_owned())
        } else {
            Value::Null
        };

        let mut value = self.encode_sync_status(status, next_step)?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "hasCustomToken".into(),
                has_custom_token.map_or(Value::Null, Value::Bool),
            );
            obj.insert(
                "hasGithubToken".into(),
                has_github_token.map_or(Value::Null, Value::Bool),
            );
            obj.insert("hasSyncIdentity".into(), json!(has_sync_identity));
            obj.insert("authMode".into(), auth_mode);
        }
        Ok(value)
    }

    pub fn get_sync_status_local(&self) -> Result<Value, BackendError> {
        let status = self.backend.cloud_sync_e2ee_status()?;
        self.encode_sync_status(status, None)
    }

    /// Strictly read-only status inspection. Never calls `prepare_enable`, never records
    /// consent, and never inherits older consent versions.
    pub async fn get_sync_status_with_probe(
        &self,
        _force_refresh: bool,
    ) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        self.encode_sync_status_with_identity(current, None).await
    }

    /// Only explicit user action (after reviewing V2 disclosure, or continuing under
    /// an already-recorded matching V2 consent) may invoke `prepare_enable`.
    pub async fn prepare_enable_sync(&self, args: Value) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        let expected_scope = self
            .resolve_prepare_authorization(&args, &current, false)
            .await?;
        let preparation = self
            .backend
            .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.to_owned(), expected_scope)
            .await?;
        self.encode_sync_status_with_identity(preparation.status, Some(preparation.next_step))
            .await
    }

    pub async fn set_sync_server_origin(&self, args: Value) -> Result<Value, BackendError> {
        let origin = args["origin"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let token = args["token"]
            .as_str()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        if origin.is_some() && token.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "token is required for custom sync server",
            ));
        }
        if origin.is_none() && !token.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "origin is required when setting a custom sync token",
            ));
        }
        let should_connect = origin.is_some() && args["connect"].as_bool().unwrap_or(true);
        self.backend
            .cloud_sync_e2ee_configure_server(origin, token)
            .await?;
        self.cache.lock().await.last_preview_id = None;
        if should_connect {
            self.backend.cloud_sync_e2ee_sign_in_with_token().await?;
        }
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn sign_in_with_sync_token(&self) -> Result<Value, BackendError> {
        let status = self.backend.cloud_sync_e2ee_sign_in_with_token().await?;
        self.encode_sync_status_with_identity(status, None).await
    }

    pub async fn set_sync_enabled(&self, args: Value) -> Result<Value, BackendError> {
        let enabled = args["enabled"].as_bool().ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "enabled is required")
        })?;
        if enabled {
            let current = self.backend.cloud_sync_e2ee_status()?;
            Self::require_current_consent_flag(&current)?;
        }
        let status = self.backend.cloud_sync_e2ee_set_enabled(enabled).await?;
        self.encode_sync_status_with_identity(status, None).await
    }

    pub async fn enable_encrypted_sync(&self, args: Value) -> Result<Value, BackendError> {
        let password = args["password"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "password is required")
            })?
            .to_owned();
        let explicit_confirmation = args["passwordConfirmation"]
            .as_str()
            .or_else(|| args["confirmation"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let remember_key = args["rememberKey"].as_bool().unwrap_or(false);
        let expected_step = args["expectedStep"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let current = self.backend.cloud_sync_e2ee_status()?;
        let expected_scope = self
            .resolve_prepare_authorization(&args, &current, true)
            .await?;

        let preparation = self
            .backend
            .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.to_owned(), expected_scope)
            .await?;

        if expected_step == Some("create") && preparation.next_step != EnableStep::Create {
            // Remote vault appeared concurrently; never feed a newly chosen create password
            // into unlock or silently bypass restore review.
            return self
                .encode_sync_status_with_identity(preparation.status, Some(preparation.next_step))
                .await;
        }

        match preparation.next_step {
            EnableStep::Create => {
                let confirmation = explicit_confirmation.ok_or_else(|| {
                    Self::sync_reason_error(
                        BackendErrorCode::InvalidArgument,
                        "password_confirmation_mismatch",
                    )
                })?;
                let observed = args["observedRevision"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| preparation.status.remote_revision.clone())
                    .ok_or_else(|| {
                        Self::sync_reason_error(
                            BackendErrorCode::InvalidState,
                            "metadata_required",
                        )
                    })?;
                self.backend
                    .cloud_sync_e2ee_create(
                        password,
                        confirmation,
                        remember_key,
                        CONSENT_VERSION.to_owned(),
                        observed,
                    )
                    .await?;
            }
            EnableStep::Unlock => {
                let status = self
                    .backend
                    .cloud_sync_e2ee_unlock(password, remember_key)
                    .await?;
                if !status.enabled
                    && status.key_state == KeyState::Unlocked
                    && matches!(
                        status.sync_state,
                        SyncState::Ready | SyncState::Pending | SyncState::Disabled
                    )
                {
                    self.backend.cloud_sync_e2ee_set_enabled(true).await?;
                }
            }
            EnableStep::RestoreReview => {
                // Unlocked remote exists and requires restore review before enabling.
                return self
                    .encode_sync_status_with_identity(
                        self.backend.cloud_sync_e2ee_status()?,
                        Some(EnableStep::RestoreReview),
                    )
                    .await;
            }
            EnableStep::Ready => {
                self.backend.cloud_sync_e2ee_set_enabled(true).await?;
            }
        }
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn unlock_encrypted_sync(&self, args: Value) -> Result<Value, BackendError> {
        let password = args["password"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "password is required")
            })?
            .to_owned();
        let remember_key = args["rememberKey"].as_bool().unwrap_or(false);
        let enable_if_ready = args["enableIfReady"].as_bool().unwrap_or(false);

        let current = self.backend.cloud_sync_e2ee_status()?;
        Self::require_current_consent_flag(&current)?;

        let status = self
            .backend
            .cloud_sync_e2ee_unlock(password, remember_key)
            .await?;
        if enable_if_ready
            && !status.enabled
            && status.key_state == KeyState::Unlocked
            && matches!(
                status.sync_state,
                SyncState::Ready | SyncState::Pending | SyncState::Disabled
            )
        {
            self.backend.cloud_sync_e2ee_set_enabled(true).await?;
        }
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn lock_encrypted_sync(&self) -> Result<Value, BackendError> {
        self.backend.cloud_sync_e2ee_lock().await?;
        self.cache.lock().await.last_preview_id = None;
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn change_sync_password(&self, args: Value) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        Self::require_current_consent_flag(&current)?;

        let old_password = args["oldPassword"]
            .as_str()
            .or_else(|| args["currentPassword"].as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "oldPassword is required",
                )
            })?
            .to_owned();
        let new_password = args["newPassword"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "newPassword is required",
                )
            })?
            .to_owned();
        let confirmation = args["confirmation"]
            .as_str()
            .or_else(|| args["passwordConfirmation"].as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                Self::sync_reason_error(
                    BackendErrorCode::InvalidArgument,
                    "password_confirmation_mismatch",
                )
            })?
            .to_owned();
        let remember_key = args["rememberKey"].as_bool().unwrap_or(false);
        self.backend
            .cloud_sync_e2ee_change_password(old_password, new_password, confirmation, remember_key)
            .await?;
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn sync_now(&self) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        Self::require_current_consent_flag(&current)?;
        let (_, _, has_identity) = self.resolve_active_identity().await?;
        if !has_identity {
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "sign_in_required",
            ));
        }
        if !current.enabled {
            if current.sync_state == SyncState::Conflict {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "restore_review_required",
                ));
            }
            if current.key_state != KeyState::Unlocked && !current.key_remembered {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::PermissionDenied,
                    "unlock_required",
                ));
            }
            return Err(Self::sync_reason_error(
                BackendErrorCode::InvalidState,
                "sync_disabled",
            ));
        }
        self.backend.cloud_sync_e2ee_sync_now().await?;
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn preview_sync_conflicts(&self, args: Value) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        Self::require_current_consent_flag(&current)?;
        if current.key_state != KeyState::Unlocked {
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "unlock_required",
            ));
        }
        let explicit_observed = args["observedRevision"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let observed = match &explicit_observed {
            Some(rev) => rev.clone(),
            None => current.remote_revision.clone().ok_or_else(|| {
                Self::sync_reason_error(BackendErrorCode::InvalidState, "metadata_required")
            })?,
        };
        let preview = match self.backend.cloud_sync_e2ee_preview_restore(observed).await {
            Ok(preview) => preview,
            Err(err)
                if explicit_observed.is_none()
                    && err
                        .details
                        .as_ref()
                        .and_then(|d| d.get("reason"))
                        .and_then(Value::as_str)
                        == Some("stale_preview") =>
            {
                let latest = self
                    .backend
                    .cloud_sync_e2ee_status()
                    .ok()
                    .and_then(|s| s.remote_revision)
                    .ok_or(err)?;
                self.backend.cloud_sync_e2ee_preview_restore(latest).await?
            }
            Err(err) => return Err(err),
        };
        self.cache.lock().await.last_preview_id = Some(preview.preview_id.clone());
        serde_json::to_value(preview).map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "failed to encode sync preview")
        })
    }

    fn parse_restore_mode(raw: Option<&str>) -> Result<RestoreMode, BackendError> {
        match raw.unwrap_or("merge").trim().to_ascii_lowercase().as_str() {
            "replace" | "replace_local" => Ok(RestoreMode::Replace),
            "keep_local" | "keeplocal" => Ok(RestoreMode::KeepLocal),
            "merge" => Ok(RestoreMode::Merge),
            _ => Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid restore mode",
            )),
        }
    }

    fn parse_conflict_side(raw: Option<&str>) -> Result<ConflictSide, BackendError> {
        match raw.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "cloud" | "remote" => Ok(ConflictSide::Cloud),
            "local" => Ok(ConflictSide::Local),
            _ => Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid conflict choice side",
            )),
        }
    }

    pub async fn resolve_sync_conflicts(&self, args: Value) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        Self::require_current_consent_flag(&current)?;

        let cached_preview = self.cache.lock().await.last_preview_id.clone();
        let preview_id = args["previewId"]
            .as_str()
            .or_else(|| args["previewID"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or(cached_preview)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "previewId is required; call previewSyncConflicts first",
                )
            })?;

        let mode = Self::parse_restore_mode(args["mode"].as_str())?;

        let mut choices = Vec::new();
        if let Some(arr) = args["choices"].as_array() {
            for item in arr {
                let id = item["id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "conflict choice id is required",
                        )
                    })?
                    .to_owned();
                let side = Self::parse_conflict_side(item["side"].as_str())?;
                choices.push(SyncConflictChoice { id, side });
            }
        }

        self.backend
            .cloud_sync_e2ee_apply_restore(preview_id, mode, choices)
            .await?;
        self.cache.lock().await.last_preview_id = None;
        self.encode_sync_status_with_identity(self.backend.cloud_sync_e2ee_status()?, None)
            .await
    }

    pub async fn reset_local_sync_state(&self) -> Result<Value, BackendError> {
        let result = self.backend.cloud_sync_e2ee_reset_local_state().await;
        self.cache.lock().await.last_preview_id = None;
        Ok(json!({
            "reset": true,
            "status": self.encode_sync_status_with_identity(result?, None).await?,
        }))
    }

    fn redact_quarantine_record(record: &QuarantineRecord) -> Value {
        json!({
            "quarantineId": record.quarantine_id,
            "createdAt": record.created_at,
            "reason": record.reason,
            "preservedJournal": record.preserved_journal,
            "canInspectJournal": record.can_inspect_journal,
            "preservedLocalSnapshot": record.preserved_local_snapshot,
            "preservedProtectedCache": record.preserved_protected_cache,
        })
    }

    fn redact_local_recovery_report(report: &LocalRecoveryReport) -> Result<Value, BackendError> {
        let kind = serde_json::to_value(&report.kind).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "failed to encode local recovery kind",
            )
        })?;
        Ok(json!({
            "kind": kind,
            "syncFenced": report.sync_fenced,
            "activeRestoreInProgress": report.active_restore_in_progress,
            "localRuntimeAvailable": report.local_runtime_available,
            "localEditingAvailable": report.local_editing_available,
            "pendingJournalReady": report.pending_journal_ready,
            "canRetryRecovery": report.can_retry_recovery,
            "canQuarantine": report.can_quarantine,
            "canAcceptQuarantinedLocal": report.can_accept_quarantined_local,
            "activeQuarantine": report.active_quarantine.as_ref().map(Self::redact_quarantine_record),
        }))
    }

    fn redact_quarantined_summary(
        summary: &QuarantinedCandidateSummary,
    ) -> Result<Value, BackendError> {
        let local_match = serde_json::to_value(summary.local_match).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "failed to encode quarantined candidate match",
            )
        })?;
        Ok(json!({
            "quarantineId": summary.quarantine_id,
            "durablePhaseCommitted": summary.durable_phase_committed,
            "beforeDocumentCount": summary.before_document_count,
            "afterDocumentCount": summary.after_document_count,
            "localMatch": local_match,
            "journalAvailable": summary.journal_available,
        }))
    }

    fn parse_quarantine_id(args: &Value) -> Result<String, BackendError> {
        args["quarantineId"]
            .as_str()
            .or_else(|| args["quarantineID"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "quarantineId is required",
                )
            })
    }

    /// Strictly read-only local recovery report executed on a blocking pool thread so it
    /// works even while signed out and offline without performing writes or blocking the UI.
    pub async fn get_local_sync_recovery_report(&self) -> Result<Value, BackendError> {
        let backend = Arc::clone(&self.backend);
        let report = tokio::task::spawn_blocking(move || backend.local_sync_recovery_report())
            .await
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    "local sync recovery report task failed",
                )
            })??;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn retry_local_sync_recovery(&self) -> Result<Value, BackendError> {
        let report = self.backend.retry_local_sync_recovery().await?;
        self.cache.lock().await.last_preview_id = None;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn quarantine_local_sync_recovery(&self) -> Result<Value, BackendError> {
        let report = self.backend.quarantine_local_sync_recovery().await?;
        self.cache.lock().await.last_preview_id = None;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn accept_quarantined_local_state(&self, args: Value) -> Result<Value, BackendError> {
        let quarantine_id = Self::parse_quarantine_id(&args)?;
        let report = self
            .backend
            .accept_quarantined_local_state(&quarantine_id)
            .await?;
        self.cache.lock().await.last_preview_id = None;
        Self::redact_local_recovery_report(&report)
    }

    pub async fn inspect_quarantined_sync_recovery(
        &self,
        args: Value,
    ) -> Result<Value, BackendError> {
        let quarantine_id = Self::parse_quarantine_id(&args)?;
        let summary = self
            .backend
            .inspect_quarantined_sync_recovery(&quarantine_id)
            .await?;
        Self::redact_quarantined_summary(&summary)
    }

    // MARK: - External Object-Store E2EE Sync (WebDAV / S3 / GitHub private repo / Azure)

    fn encode_external_status(status: ExternalSyncStatus) -> Result<Value, BackendError> {
        serde_json::to_value(status).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "failed to encode external sync status",
            )
        })
    }

    fn zeroize_json_value(value: &mut Value) {
        match value {
            Value::String(s) => s.zeroize(),
            Value::Array(items) => {
                for item in items {
                    Self::zeroize_json_value(item);
                }
            }
            Value::Object(map) => {
                for item in map.values_mut() {
                    Self::zeroize_json_value(item);
                }
            }
            _ => {}
        }
    }

    fn take_optional_string(
        map: &mut serde_json::Map<String, Value>,
        key: &str,
    ) -> Result<String, BackendError> {
        match map.remove(key) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(s)) => Ok(s),
            Some(mut other) => {
                Self::zeroize_json_value(&mut other);
                Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    format!("{key} must be a string"),
                ))
            }
        }
    }

    fn take_non_empty_secret(
        args: &mut Value,
        keys: &[&str],
    ) -> Option<String> {
        let map = args.as_object_mut()?;
        for key in keys {
            if let Some(value) = map.remove(*key) {
                match value {
                    Value::String(s) if !s.is_empty() => {
                        return Some(s);
                    }
                    mut other => {
                        Self::zeroize_json_value(&mut other);
                    }
                }
            }
        }
        None
    }

    fn parse_external_config(args: &mut Value) -> Result<ExternalSyncConfig, BackendError> {
        let mut raw = match args.as_object_mut().and_then(|obj| obj.remove("config")) {
            Some(Value::Object(map)) => map,
            Some(mut other) => {
                Self::zeroize_json_value(&mut other);
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "config is required",
                ));
            }
            None => {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "config is required",
                ));
            }
        };

        let result = (|| {
            let provider_value = raw.remove("provider").ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "provider is required")
            })?;
            let provider: ExternalSyncProvider =
                serde_json::from_value(provider_value).map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "invalid external sync provider",
                    )
                })?;
            let endpoint = Self::take_optional_string(&mut raw, "endpoint")?;
            let username = Self::take_optional_string(&mut raw, "username")?;
            let secret = Self::take_optional_string(&mut raw, "secret")?;
            let region = Self::take_optional_string(&mut raw, "region")?;
            let branch = Self::take_optional_string(&mut raw, "branch")?;
            let session_token = Self::take_optional_string(&mut raw, "session_token")?;
            if !raw.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "unexpected field in external sync config",
                ));
            }
            if secret.trim().is_empty() {
                let mut config = ExternalSyncConfig {
                    provider,
                    endpoint,
                    username,
                    secret,
                    region,
                    branch,
                    session_token,
                };
                config.endpoint.zeroize();
                config.username.zeroize();
                config.secret.zeroize();
                config.session_token.zeroize();
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidArgument,
                    "invalid_argument",
                ));
            }
            Ok(ExternalSyncConfig {
                provider,
                endpoint,
                username,
                secret,
                region,
                branch,
                session_token,
            })
        })();

        for value in raw.values_mut() {
            Self::zeroize_json_value(value);
        }
        result
    }

    pub fn external_sync_status(&self) -> Result<Value, BackendError> {
        let status = self.backend.cloud_sync_external_status()?;
        Self::encode_external_status(status)
    }

    /// Configures an external encrypted object-store target (WebDAV / S3 / GitHub private repo / Azure)
    /// without borrowing GitHub marketplace sign-in state. Requires explicit consent and two matching
    /// independent sync passwords.
    pub async fn external_sync_configure(&self, mut args: Value) -> Result<Value, BackendError> {
        let update = match args.get("updateCredentials") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => {
                Self::zeroize_json_value(&mut args);
                return Err(BackendError::new(BackendErrorCode::InvalidArgument, "invalid update mode"));
            }
        };
        let consent = args["consent"].as_bool() == Some(true);
        let remember = args["remember"].as_bool().unwrap_or(false);
        let mut password = Self::take_non_empty_secret(&mut args, &["password"]);
        let mut confirmation =
            Self::take_non_empty_secret(&mut args, &["passwordConfirmation", "confirmation"]);

        if !consent {
            if let Some(p) = password.as_mut() {
                p.zeroize();
            }
            if let Some(c) = confirmation.as_mut() {
                c.zeroize();
            }
            Self::zeroize_json_value(&mut args);
            return Err(Self::sync_reason_error(
                BackendErrorCode::PermissionDenied,
                "consent_required",
            ));
        }

        let Some(mut password) = password else {
            if let Some(c) = confirmation.as_mut() {
                c.zeroize();
            }
            Self::zeroize_json_value(&mut args);
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "password is required",
            ));
        };

        let Some(mut confirmation) = confirmation else {
            password.zeroize();
            Self::zeroize_json_value(&mut args);
            return Err(Self::sync_reason_error(
                BackendErrorCode::InvalidArgument,
                "password_confirmation_mismatch",
            ));
        };

        if password != confirmation {
            password.zeroize();
            confirmation.zeroize();
            Self::zeroize_json_value(&mut args);
            return Err(Self::sync_reason_error(
                BackendErrorCode::InvalidArgument,
                "password_confirmation_mismatch",
            ));
        }
        confirmation.zeroize();
        drop(confirmation);

        let config = match Self::parse_external_config(&mut args) {
            Ok(cfg) => cfg,
            Err(err) => {
                password.zeroize();
                Self::zeroize_json_value(&mut args);
                return Err(err);
            }
        };
        Self::zeroize_json_value(&mut args);

        let status = if update {
            self.backend
                .cloud_sync_external_update_credentials(config, password, remember, consent)
                .await?
        } else {
            self.backend
                .cloud_sync_external_configure(config, password, remember, consent)
                .await?
        };
        Self::encode_external_status(status)
    }

    pub async fn external_sync_unlock(&self, mut args: Value) -> Result<Value, BackendError> {
        let remember = args["remember"].as_bool().unwrap_or(false);
        let password = Self::take_non_empty_secret(&mut args, &["password"]);
        Self::zeroize_json_value(&mut args);
        let Some(password) = password else {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "password is required",
            ));
        };
        let status = self
            .backend
            .cloud_sync_external_unlock(password, remember)
            .await?;
        Self::encode_external_status(status)
    }

    pub async fn external_sync_sync_now(&self) -> Result<Value, BackendError> {
        let status = self.backend.cloud_sync_external_sync_now().await?;
        Self::encode_external_status(status)
    }

    pub async fn external_sync_resolve(&self, args: Value) -> Result<Value, BackendError> {
        let review = args["review"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "review token is required")
            })?;
        if let Some(items) = args.get("choices") {
            let invalid = || BackendError::new(BackendErrorCode::InvalidArgument, "invalid external conflict choices");
            let rows = items.as_object().ok_or_else(invalid)?;
            if args.get("choice").is_some() || rows.len() > 100_000 {
                return Err(invalid());
            }
            let choices = rows.iter().map(|(id, choice)| {
                if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(invalid()); }
                let side = match choice.as_str() {
                    Some("local") => ExternalChoice::Local,
                    Some("remote") => ExternalChoice::Remote,
                    _ => return Err(invalid()),
                };
                Ok((id.clone(), side))
            }).collect::<Result<_, BackendError>>()?;
            let status = self.backend.cloud_sync_external_resolve_items(review, choices).await?;
            return Self::encode_external_status(status);
        }
        let choice_value = args.get("choice").cloned().ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "choice is required")
        })?;
        let choice: ExternalChoice = serde_json::from_value(choice_value).map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid external conflict choice",
            )
        })?;
        let status = self
            .backend
            .cloud_sync_external_resolve(review, choice)
            .await?;
        Self::encode_external_status(status)
    }

    pub async fn external_sync_set_enabled(&self, args: Value) -> Result<Value, BackendError> {
        let enabled = args["enabled"].as_bool().ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "enabled is required")
        })?;
        let status = self.backend.cloud_sync_external_set_enabled(enabled).await?;
        Self::encode_external_status(status)
    }

    pub async fn external_sync_disconnect(&self) -> Result<Value, BackendError> {
        let status = self.backend.cloud_sync_external_disconnect().await?;
        Self::encode_external_status(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreHost, CoreHostHandle, InitConfig, IosCredentialStore, NativeCallbacks};
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openless-ios-account-sync-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_host(root: &std::path::Path) -> CoreHostHandle {
        let creds = Arc::new(IosCredentialStore::in_memory().unwrap());
        let cfg = InitConfig {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            locale: "zh-CN".into(),
            app_version: "2.0.3-test".into(),
            developer_mode: false,
            sync_origin: Some("https://127.0.0.1:1".into()),
        };
        CoreHost::create_with_credentials(
            cfg,
            NativeCallbacks {
                event: None,
                audio: None,
                context: 0,
            },
            creds,
        )
        .unwrap()
    }

    fn assert_reason(err: BackendError, expected: &str) {
        let actual = err
            .details
            .as_ref()
            .and_then(|d| d.get("reason"))
            .and_then(Value::as_str)
            .unwrap_or(&err.message);
        assert_eq!(actual, expected, "unexpected error: {err:?}");
    }

    #[test]
    fn get_sync_disclosure_exposes_single_source_version_and_whitelist() {
        let root = temp_dir("disclosure");
        let host = make_host(&root);
        let payload = host.inner.account_sync.get_sync_disclosure().unwrap();
        assert_eq!(payload["consentVersion"], CONSENT_VERSION);
        assert_eq!(payload["mobileWhitelistEnabled"], true);
        assert_eq!(payload["whitelistedDocuments"].as_array().unwrap().len(), 8);
        assert!(payload["disclosure"]["zh-CN"]["apiKeyNotice"].as_str().is_some());
        assert!(payload["disclosure"]["en"]["sections"].as_array().is_some());
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn read_status_stays_read_only_and_never_records_consent() {
        let root = temp_dir("readonly");
        let host = make_host(&root);
        host.runtime.block_on(async {
            let gh_key = AccountSyncController::token_key().unwrap();
            host.inner
                .credentials
                .write(gh_key, SecretValue::new("gho_test_token"))
                .await
                .unwrap();

            let status = host
                .inner
                .account_sync
                .get_sync_status_with_probe(true)
                .await
                .unwrap();
            assert_eq!(status["consentVersion"], Value::Null);
            assert_eq!(status["consentCurrent"], false);
            assert_eq!(status["currentConsentVersion"], CONSENT_VERSION);
            assert_eq!(status["hasGithubToken"], true);
            assert_eq!(status["hasCustomToken"], false);
            assert_eq!(status["hasSyncIdentity"], true);
            assert_eq!(status["authMode"], "github");
            assert!(status.get("nextStep").is_none());

            let after = host.inner.backend.cloud_sync_e2ee_status().unwrap();
            assert!(after.consent_version.is_none());
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn mutating_actions_reject_missing_identity_and_missing_consent() {
        let root = temp_dir("guards");
        let host = make_host(&root);
        host.runtime.block_on(async {
            let no_id_err = host
                .inner
                .account_sync
                .prepare_enable_sync(json!({
                    "consentAccepted": true,
                    "consentVersion": CONSENT_VERSION,
                }))
                .await
                .unwrap_err();
            assert_reason(no_id_err, "sign_in_required");

            host.inner
                .credentials
                .write(
                    AccountSyncController::token_key().unwrap(),
                    SecretValue::new("gho_test_token"),
                )
                .await
                .unwrap();

            let prep_err = host
                .inner
                .account_sync
                .prepare_enable_sync(json!({}))
                .await
                .unwrap_err();
            assert_reason(prep_err, "consent_required");

            let enable_err = host
                .inner
                .account_sync
                .enable_encrypted_sync(json!({
                    "password": "ValidPassword123",
                    "passwordConfirmation": "ValidPassword123",
                }))
                .await
                .unwrap_err();
            assert_reason(enable_err, "consent_required");

            let unlock_err = host
                .inner
                .account_sync
                .unlock_encrypted_sync(json!({ "password": "ValidPassword123" }))
                .await
                .unwrap_err();
            assert_reason(unlock_err, "consent_required");

            let sync_err = host.inner.account_sync.sync_now().await.unwrap_err();
            assert_reason(sync_err, "consent_required");

            let preview_err = host
                .inner
                .account_sync
                .preview_sync_conflicts(json!({}))
                .await
                .unwrap_err();
            assert_reason(preview_err, "consent_required");

            let after = host.inner.backend.cloud_sync_e2ee_status().unwrap();
            assert!(after.consent_version.is_none());
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn custom_token_and_github_marketplace_sign_out_remain_isolated() {
        let root = temp_dir("isolation");
        let host = make_host(&root);
        host.runtime.block_on(async {
            let gh_key = AccountSyncController::token_key().unwrap();
            let custom_key = AccountSyncController::custom_token_key().unwrap();

            // 1. Custom sign-out refuses to run when no custom mode/token exists.
            host.inner
                .credentials
                .write(gh_key.clone(), SecretValue::new("gho_market"))
                .await
                .unwrap();
            let refuse = host
                .inner
                .account_sync
                .sign_out_custom_sync()
                .await
                .unwrap_err();
            assert_reason(refuse, "sign_in_required");
            assert!(host.inner.credentials.read(gh_key.clone()).await.unwrap().is_some());

            // 2. Reject partial server config before touching stores.
            assert!(host
                .inner
                .account_sync
                .set_sync_server_origin(json!({ "origin": "https://sync.example", "token": "" }))
                .await
                .is_err());
            assert!(host
                .inner
                .account_sync
                .set_sync_server_origin(json!({ "origin": "", "token": "tok" }))
                .await
                .is_err());

            // 3. Configure custom server without connecting (offline test).
            let configured = host
                .inner
                .account_sync
                .set_sync_server_origin(json!({
                    "origin": "https://sync.example",
                    "token": "custom_tok",
                    "connect": false,
                }))
                .await
                .unwrap();
            assert_eq!(configured["customServerConfigured"], true);
            assert_eq!(configured["authMode"], "token");
            assert_eq!(configured["hasGithubToken"], true);
            assert_eq!(configured["hasCustomToken"], true);

            // 4. Signing out GitHub preserves custom sync token.
            let gh_out = host.inner.account_sync.sign_out_github().await.unwrap();
            assert_eq!(gh_out["signedIn"], false);
            assert_eq!(gh_out["syncPreserved"], true);
            assert!(host.inner.credentials.read(gh_key.clone()).await.unwrap().is_none());
            assert!(host.inner.credentials.read(custom_key.clone()).await.unwrap().is_some());

            // 5. Re-seed GitHub token, then signing out custom sync preserves GitHub token.
            host.inner
                .credentials
                .write(gh_key.clone(), SecretValue::new("gho_market_2"))
                .await
                .unwrap();
            let custom_out = host
                .inner
                .account_sync
                .sign_out_custom_sync()
                .await
                .unwrap();
            assert_eq!(custom_out["hasCustomToken"], false);
            assert_eq!(custom_out["hasGithubToken"], true);
            assert!(host.inner.credentials.read(custom_key).await.unwrap().is_none());
            assert!(host.inner.credentials.read(gh_key).await.unwrap().is_some());
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn resolve_sync_conflicts_requires_consent_and_rejects_invalid_mode_and_side() {
        assert_eq!(
            AccountSyncController::parse_restore_mode(Some("merge")).unwrap(),
            RestoreMode::Merge
        );
        assert_eq!(
            AccountSyncController::parse_restore_mode(Some("replace_local")).unwrap(),
            RestoreMode::Replace
        );
        assert_eq!(
            AccountSyncController::parse_restore_mode(Some("keep_local")).unwrap(),
            RestoreMode::KeepLocal
        );
        assert!(AccountSyncController::parse_restore_mode(Some("bogus")).is_err());

        assert_eq!(
            AccountSyncController::parse_conflict_side(Some("local")).unwrap(),
            ConflictSide::Local
        );
        assert_eq!(
            AccountSyncController::parse_conflict_side(Some("remote")).unwrap(),
            ConflictSide::Cloud
        );
        assert_eq!(
            AccountSyncController::parse_conflict_side(Some("cloud")).unwrap(),
            ConflictSide::Cloud
        );
        assert!(AccountSyncController::parse_conflict_side(Some("auto")).is_err());
        assert!(AccountSyncController::parse_conflict_side(None).is_err());

        let root = temp_dir("resolve-validation");
        let host = make_host(&root);
        host.runtime.block_on(async {
            let err = host
                .inner
                .account_sync
                .resolve_sync_conflicts(json!({
                    "previewId": "p1",
                    "mode": "merge",
                }))
                .await
                .unwrap_err();
            assert_reason(err, "consent_required");
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn local_recovery_works_signed_out_offline_and_redacts_internal_ids() {
        let root = temp_dir("local-recovery-offline");
        let sync_dir = root.join("data").join("encrypted-sync");
        std::fs::create_dir_all(&sync_dir).unwrap();
        std::fs::write(sync_dir.join("generation.json"), b"{corrupt-json").unwrap();
        let host = make_host(&root);
        host.runtime.block_on(async {
            let initial = host
                .inner
                .account_sync
                .get_local_sync_recovery_report()
                .await
                .unwrap();
            assert_eq!(initial["kind"], "sync_metadata_dirty");
            assert_eq!(initial["syncFenced"], true);
            assert_eq!(initial["canQuarantine"], true);
            assert!(initial.get("pendingOperationId").is_none());
            assert!(initial.get("pendingScopeId").is_none());

            let quarantined = host
                .inner
                .account_sync
                .quarantine_local_sync_recovery()
                .await
                .unwrap();
            let quarantined = &quarantined["activeQuarantine"];
            assert_eq!(quarantined["reason"], "gate_metadata_fault");
            assert!(quarantined.get("previousOperationId").is_none());
            assert!(quarantined.get("previousScopeId").is_none());

            let post_q = host
                .inner
                .account_sync
                .get_local_sync_recovery_report()
                .await
                .unwrap();
            assert_eq!(post_q["kind"], "quarantined");
            assert_eq!(post_q["syncFenced"], true);
            assert_eq!(post_q["canAcceptQuarantinedLocal"], true);

            assert_eq!(&post_q["activeQuarantine"], quarantined);
            assert_eq!(quarantined["canInspectJournal"], false);
            assert!(host
                .inner
                .account_sync
                .accept_quarantined_local_state(json!({}))
                .await
                .is_err());
            let accepted = host
                .inner
                .account_sync
                .accept_quarantined_local_state(json!({"quarantineId":quarantined["quarantineId"]}))
                .await
                .unwrap();
            assert_eq!(accepted["kind"], "healthy");
            assert_eq!(accepted["syncFenced"], false);
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn external_sync_wire_names_validation_and_secret_redaction() {
        assert_eq!(
            serde_json::to_value(ExternalSyncProvider::WebDav).unwrap(),
            json!("web_dav")
        );
        assert_eq!(
            serde_json::to_value(ExternalSyncProvider::S3).unwrap(),
            json!("s3")
        );
        assert_eq!(
            serde_json::to_value(ExternalSyncProvider::GitHub).unwrap(),
            json!("git_hub")
        );
        assert_eq!(
            serde_json::to_value(ExternalSyncProvider::Azure).unwrap(),
            json!("azure")
        );
        assert_eq!(
            serde_json::to_value(ExternalChoice::Local).unwrap(),
            json!("local")
        );
        assert_eq!(
            serde_json::to_value(ExternalChoice::Remote).unwrap(),
            json!("remote")
        );

        let status = AccountSyncController::encode_external_status(ExternalSyncStatus::default())
            .unwrap();
        assert_eq!(status["provider"], Value::Null);
        assert_eq!(status["enabled"], false);
        assert_eq!(status["busy"], false);
        assert_eq!(status["locked"], false);
        assert_eq!(status["remembered"], false);
        assert!(status.get("lastSuccess").is_some());
        assert!(status.get("endpoint").is_none());
        assert!(status.get("secret").is_none());

        let root = temp_dir("external-sync-guards");
        let host = make_host(&root);
        host.runtime.block_on(async {
            let initial = host.inner.account_sync.external_sync_status().unwrap();
            assert_eq!(initial["provider"], Value::Null);
            assert_eq!(initial["enabled"], false);

            let secret = "super-secret-value-123";
            let password = "StrongPassword123";
            let endpoint = "http://insecure.example/vault.enc";

            let no_consent = host
                .inner
                .account_sync
                .external_sync_configure(json!({
                    "consent": false,
                    "password": password,
                    "passwordConfirmation": password,
                    "remember": false,
                    "config": {
                        "provider": "web_dav",
                        "endpoint": endpoint,
                        "username": "alice",
                        "secret": secret,
                        "region": "",
                        "branch": "",
                        "session_token": "",
                    }
                }))
                .await
                .unwrap_err();
            assert_reason(no_consent, "consent_required");

            let mismatch = host
                .inner
                .account_sync
                .external_sync_configure(json!({
                    "consent": true,
                    "password": password,
                    "passwordConfirmation": "DifferentPassword123",
                    "remember": false,
                    "config": {
                        "provider": "s3",
                        "endpoint": endpoint,
                        "username": "AKIA_TEST",
                        "secret": secret,
                        "region": "us-east-1",
                        "branch": "",
                        "session_token": "",
                    }
                }))
                .await
                .unwrap_err();
            assert_reason(mismatch, "password_confirmation_mismatch");

            let bad_provider = host
                .inner
                .account_sync
                .external_sync_configure(json!({
                    "consent": true,
                    "password": password,
                    "passwordConfirmation": password,
                    "remember": false,
                    "config": {
                        "provider": "dropbox",
                        "endpoint": endpoint,
                        "username": "",
                        "secret": secret,
                        "region": "",
                        "branch": "",
                        "session_token": "",
                    }
                }))
                .await
                .unwrap_err();
            assert!(!bad_provider.message.contains(secret));
            assert!(!bad_provider.message.contains(password));

            let empty_secret = host
                .inner
                .account_sync
                .external_sync_configure(json!({
                    "consent": true,
                    "password": password,
                    "passwordConfirmation": password,
                    "remember": false,
                    "config": {
                        "provider": "azure",
                        "endpoint": "https://acct.blob.core.windows.net/c/vault.enc",
                        "username": "",
                        "secret": "   ",
                        "region": "",
                        "branch": "",
                        "session_token": "",
                    }
                }))
                .await
                .unwrap_err();
            assert_reason(empty_secret, "invalid_argument");

            // Without GitHub login, Core validates the target directly (never fails with sign_in_required).
            let insecure_err = host
                .inner
                .account_sync
                .external_sync_configure(json!({
                    "consent": true,
                    "password": password,
                    "passwordConfirmation": password,
                    "remember": false,
                    "config": {
                        "provider": "web_dav",
                        "endpoint": endpoint,
                        "username": "alice",
                        "secret": secret,
                        "region": "",
                        "branch": "",
                        "session_token": "",
                    }
                }))
                .await
                .unwrap_err();
            assert_ne!(
                insecure_err
                    .details
                    .as_ref()
                    .and_then(|d| d.get("reason"))
                    .and_then(Value::as_str),
                Some("sign_in_required")
            );
            assert!(!insecure_err.message.contains(secret));
            assert!(!insecure_err.message.contains(password));
            assert!(!insecure_err.message.contains(endpoint));

            assert!(host
                .inner
                .account_sync
                .external_sync_unlock(json!({ "password": "" }))
                .await
                .is_err());
            assert!(host
                .inner
                .account_sync
                .external_sync_resolve(json!({ "review": "   ", "choice": "local" }))
                .await
                .is_err());
            assert!(host
                .inner
                .account_sync
                .external_sync_resolve(json!({ "review": "rev-token", "choice": "auto" }))
                .await
                .is_err());
            assert!(host
                .inner
                .account_sync
                .external_sync_set_enabled(json!({}))
                .await
                .is_err());
        });
        host.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }
}
