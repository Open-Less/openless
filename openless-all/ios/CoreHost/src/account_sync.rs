//! GitHub device-flow auth (with offline cached `VerifiedGithubIdentity`) and
//! 8-class whitelist E2EE cloud sync controller.

use std::sync::Arc;

use openless_core::cloud_sync_e2ee::{
    ConflictSide, EnableStep, EncryptedSyncStatus, KeyState, RestoreMode, SyncConflictChoice,
    SyncState, CONSENT_VERSION, MOBILE_PRODUCT_SYNC_DOCUMENTS,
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

const VERIFIED_PROFILE_ACCOUNT: &str = "github.verified_profile";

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

    async fn has_sync_credential(&self) -> bool {
        if let Ok(key) = Self::token_key() {
            if matches!(self.credentials.read(key).await, Ok(Some(_))) {
                return true;
            }
        }
        if let Ok(key) = Self::custom_token_key() {
            if matches!(self.credentials.read(key).await, Ok(Some(_))) {
                return true;
            }
        }
        self.backend
            .get_preferences()
            .sync_custom_server_origin
            .as_deref()
            .is_some_and(|origin| !origin.trim().is_empty())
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
        self.clear_cached_profile().await;
        self.backend.sign_out_account().await?;
        self.cache.lock().await.last_preview_id = None;
        Ok(json!({ "signedIn": false }))
    }

    pub(crate) fn encode_sync_status(
        &self,
        status: EncryptedSyncStatus,
        next_step: Option<EnableStep>,
    ) -> Result<Value, BackendError> {
        let mut value = serde_json::to_value(status).map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "failed to encode sync status")
        })?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "whitelistedDocuments".into(),
                json!(MOBILE_PRODUCT_SYNC_DOCUMENTS),
            );
            obj.insert("mobileWhitelistEnabled".into(), json!(true));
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

    pub fn get_sync_status_local(&self) -> Result<Value, BackendError> {
        let status = self.backend.cloud_sync_e2ee_status()?;
        self.encode_sync_status(status, None)
    }

    pub async fn get_sync_status_with_probe(
        &self,
        force_refresh: bool,
    ) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        let has_credential = self.has_sync_credential().await;
        let should_probe = has_credential
            && current.sync_state != SyncState::Syncing
            && (force_refresh || current.has_cloud_snapshot.is_none());

        if should_probe {
            match self
                .backend
                .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.to_owned(), None)
                .await
            {
                Ok(prep) => return self.encode_sync_status(prep.status, Some(prep.next_step)),
                Err(_) => {
                    let fallback = self.backend.cloud_sync_e2ee_status()?;
                    return self.encode_sync_status(fallback, None);
                }
            }
        }

        self.encode_sync_status(current, None)
    }

    pub async fn set_sync_server_origin(&self, args: Value) -> Result<Value, BackendError> {
        let origin = args["origin"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let token = args["token"].as_str().unwrap_or_default().to_owned();
        self.backend
            .cloud_sync_e2ee_configure_server(origin, token)
            .await?;
        self.get_sync_status_local()
    }

    pub async fn enable_encrypted_sync(&self, args: Value) -> Result<Value, BackendError> {
        let password = args["password"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "password is required")
            })?
            .to_owned();
        let confirmation = args["passwordConfirmation"]
            .as_str()
            .or_else(|| args["confirmation"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| password.clone());
        let remember_key = args["rememberKey"].as_bool().unwrap_or(true);
        let consent = args["consentVersion"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(CONSENT_VERSION)
            .to_owned();

        let preparation = self
            .backend
            .cloud_sync_e2ee_prepare_enable(consent.clone(), None)
            .await?;

        match preparation.next_step {
            EnableStep::Create => {
                let observed = args["observedRevision"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| preparation.status.remote_revision.clone())
                    .unwrap_or_else(|| "0".into());
                self.backend
                    .cloud_sync_e2ee_create(
                        password,
                        confirmation,
                        remember_key,
                        consent,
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
                    let _ = self.backend.cloud_sync_e2ee_set_enabled(true).await;
                }
            }
            EnableStep::RestoreReview => {
                // Unlocked remote exists and requires restore review before enabling.
                return self.encode_sync_status(
                    self.backend.cloud_sync_e2ee_status()?,
                    Some(EnableStep::RestoreReview),
                );
            }
            EnableStep::Ready => {
                self.backend.cloud_sync_e2ee_set_enabled(true).await?;
            }
        }
        self.get_sync_status_local()
    }

    pub async fn unlock_encrypted_sync(&self, args: Value) -> Result<Value, BackendError> {
        let password = args["password"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "password is required")
            })?
            .to_owned();
        let remember_key = args["rememberKey"].as_bool().unwrap_or(true);
        let current = self.backend.cloud_sync_e2ee_status()?;
        if current.consent_version.as_deref() != Some(CONSENT_VERSION)
            || current.has_cloud_snapshot.is_none()
        {
            let _ = self
                .backend
                .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.to_owned(), None)
                .await;
        }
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
            let _ = self.backend.cloud_sync_e2ee_set_enabled(true).await;
        }
        self.encode_sync_status(self.backend.cloud_sync_e2ee_status()?, None)
    }

    pub async fn lock_encrypted_sync(&self) -> Result<Value, BackendError> {
        self.backend.cloud_sync_e2ee_lock().await?;
        self.cache.lock().await.last_preview_id = None;
        self.get_sync_status_local()
    }

    pub async fn change_sync_password(&self, args: Value) -> Result<Value, BackendError> {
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
            .map(str::to_owned)
            .unwrap_or_else(|| new_password.clone());
        let remember_key = args["rememberKey"].as_bool().unwrap_or(true);
        self.backend
            .cloud_sync_e2ee_change_password(old_password, new_password, confirmation, remember_key)
            .await?;
        self.get_sync_status_local()
    }

    fn sync_reason_error(code: BackendErrorCode, reason: &'static str) -> BackendError {
        let mut err = BackendError::new(code, reason);
        err.details = Some(json!({ "reason": reason }));
        err
    }

    pub async fn sync_now(&self) -> Result<Value, BackendError> {
        let current = self.backend.cloud_sync_e2ee_status()?;
        if current.consent_version.as_deref() != Some(CONSENT_VERSION) {
            let prep = self
                .backend
                .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.to_owned(), None)
                .await?;
            match prep.next_step {
                EnableStep::Unlock => {
                    return Err(Self::sync_reason_error(
                        BackendErrorCode::PermissionDenied,
                        "unlock_required",
                    ));
                }
                EnableStep::RestoreReview => {
                    return Err(Self::sync_reason_error(
                        BackendErrorCode::InvalidState,
                        "restore_review_required",
                    ));
                }
                EnableStep::Create => {
                    return Err(Self::sync_reason_error(
                        BackendErrorCode::InvalidState,
                        "consent_required",
                    ));
                }
                EnableStep::Ready => {}
            }
        }
        let refreshed = self.backend.cloud_sync_e2ee_status()?;
        if !refreshed.enabled {
            if refreshed.key_state != KeyState::Unlocked {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::PermissionDenied,
                    "unlock_required",
                ));
            }
            if refreshed.sync_state == SyncState::Conflict
                || refreshed.last_synced_local_generation.is_none()
            {
                return Err(Self::sync_reason_error(
                    BackendErrorCode::InvalidState,
                    "restore_review_required",
                ));
            }
            self.backend.cloud_sync_e2ee_set_enabled(true).await?;
        }
        self.backend.cloud_sync_e2ee_sync_now().await?;
        self.get_sync_status_local()
    }

    pub async fn preview_sync_conflicts(&self, args: Value) -> Result<Value, BackendError> {
        let explicit_observed = args["observedRevision"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let observed = match &explicit_observed {
            Some(rev) => rev.clone(),
            None => {
                if self
                    .backend
                    .cloud_sync_e2ee_status()
                    .ok()
                    .and_then(|s| s.remote_revision)
                    .is_none()
                {
                    let _ = self
                        .backend
                        .cloud_sync_e2ee_prepare_enable(CONSENT_VERSION.to_owned(), None)
                        .await;
                }
                self.backend
                    .cloud_sync_e2ee_status()
                    .ok()
                    .and_then(|s| s.remote_revision)
                    .ok_or_else(|| {
                        Self::sync_reason_error(
                            BackendErrorCode::InvalidState,
                            "metadata_required",
                        )
                    })?
            }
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

    pub async fn resolve_sync_conflicts(&self, args: Value) -> Result<Value, BackendError> {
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

        let mode = match args["mode"]
            .as_str()
            .unwrap_or("merge")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "replace" | "replace_local" => RestoreMode::Replace,
            "keep_local" | "keeplocal" => RestoreMode::KeepLocal,
            _ => RestoreMode::Merge,
        };

        let mut choices = Vec::new();
        if let Some(arr) = args["choices"].as_array() {
            for item in arr {
                let id = item["id"]
                    .as_str()
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "conflict choice id is required",
                        )
                    })?
                    .to_owned();
                let side = match item["side"]
                    .as_str()
                    .unwrap_or("local")
                    .trim()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "cloud" | "remote" => ConflictSide::Cloud,
                    _ => ConflictSide::Local,
                };
                choices.push(SyncConflictChoice { id, side });
            }
        }

        self.backend
            .cloud_sync_e2ee_apply_restore(preview_id, mode, choices)
            .await?;
        self.cache.lock().await.last_preview_id = None;
        self.get_sync_status_local()
    }

    pub async fn reset_local_sync_state(&self) -> Result<Value, BackendError> {
        let _ = self.backend.cloud_sync_e2ee_lock().await;
        self.cache.lock().await.last_preview_id = None;
        let sync_dir = self.backend.data_dir().join("encrypted-sync");
        if sync_dir.is_dir() {
            // Preserve `device-id` and `generation.*` so an active `LocalStorage`
            // instance never subsequently writes ciphertext into `protected/` without
            // `device-id` (which would otherwise fail `load_device_id` with
            // `recovery_required` on the next launch).
            if let Ok(entries) = std::fs::read_dir(&sync_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy();
                    let should_remove = matches!(
                        name_str.as_ref(),
                        "protected" | "local-migration-protected" | "unlock-disabled"
                    ) || (name_str.starts_with("restore-")
                        && name_str.ends_with(".bin"))
                        || name_str.ends_with(".enc");
                    if should_remove {
                        let path = entry.path();
                        if path.is_dir() {
                            let _ = std::fs::remove_dir_all(&path);
                        } else {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
            }
            let device_id_path = sync_dir.join("device-id");
            let valid_device_id = std::fs::read_to_string(&device_id_path)
                .ok()
                .is_some_and(|raw| uuid::Uuid::parse_str(raw.trim()).is_ok());
            if !valid_device_id {
                let _ = std::fs::write(&device_id_path, uuid::Uuid::new_v4().to_string());
            }
        }
        Ok(json!({
            "reset": true,
            "status": self.get_sync_status_local().ok(),
        }))
    }
}
