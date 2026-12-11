//! Platform hook traits for desktop persistence and OS credential vaults.
//!
//! Keeps all OS-specific keyring / keychain / path differences strictly in the
//! platform host crates (`openless-macos`, `openless-windows`) while sharing the
//! persistence stores and credential vault logic without target-specific conditional compilation.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use openless_core::{credentials::SyncSecretAccount, PlatformProfile, SecretValue};

pub const APP_DIRECTORY: &str = "OpenLess";
pub const SERVICE_NAME: &str = "com.openless.app";
pub const SIWC_SERVICE: &str = "com.openless.app.siwc";
pub const KEYRING_CREDENTIALS_ACCOUNT: &str = "credentials.v1";
pub const KEYRING_SINGLE_CREDENTIALS_ACCOUNT: &str = "credentials.v2";

/// Platform path and profile resolution for desktop persistence.
pub trait PersistencePaths: Send + Sync + 'static {
    /// Non-QA base data dir (macOS `~/Library/Application Support/OpenLess`,
    /// Windows `%APPDATA%\OpenLess`).
    fn default_data_dir(&self) -> Result<PathBuf>;

    /// Non-QA legacy plaintext credentials file path (migration source only).
    fn legacy_credentials_path(&self) -> Result<PathBuf>;

    fn platform_profile(&self) -> PlatformProfile;
}

/// Platform credential vault backend (macOS Keychain single-item envelope vs
/// Windows Credential Manager chunked store).
///
/// `qa-harness` file-vault interception runs in shared code before calling
/// `read_native` / `write_native` / `delete_native`, so QA behavior stays
/// identical across desktop platforms.
pub trait CredentialVaultBackend: Send + Sync + 'static {
    fn read_native(&self, account: &str) -> Result<Option<String>>;
    fn write_native(&self, account: &str, value: &str) -> Result<()>;
    fn delete_native(&self, account: &str) -> Result<()>;

    /// Whether legacy chunked credentials should be consolidated into a single
    /// `credentials.v2` item during load.
    fn consolidate_single_item(&self) -> bool {
        false
    }

    /// Higher-level account read hook (macOS routes `credentials.v2` through its
    /// `SingleItemVault` envelope; default delegates directly to `read_raw`).
    fn read_account(
        &self,
        account: &str,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
    ) -> Result<Option<String>> {
        read_raw(account)
    }

    /// Higher-level account write hook (macOS routes `credentials.v2` through its
    /// `SingleItemVault` envelope; default delegates directly to `write_raw`).
    fn write_account(
        &self,
        account: &str,
        value: &str,
        _read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
    ) -> Result<()> {
        write_raw(account, value)
    }

    /// Whether serialized `CredsRoot` JSON is written directly into the single
    /// `credentials.v2` item (macOS) instead of chunked `credentials.v1` entries
    /// (Windows).
    fn use_single_item_credential_write(&self) -> bool {
        false
    }

    fn read_sync_secret(
        &self,
        account: &SyncSecretAccount,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        _write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
    ) -> Result<Option<SecretValue>> {
        read_raw(account.as_str())?
            .map(|raw| {
                let value = SecretValue::new(raw);
                super::validate_sync_key(&value)?;
                Ok(value)
            })
            .transpose()
    }

    fn write_sync_secret(
        &self,
        account: &SyncSecretAccount,
        value: &SecretValue,
        _bootstrap_credentials: &mut dyn FnMut() -> Result<String>,
        _read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
    ) -> Result<()> {
        write_raw(account.as_str(), value.expose_secret())
    }

    fn remove_sync_secret(
        &self,
        account: &SyncSecretAccount,
        _read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        _write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
        delete_raw: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        delete_raw(account.as_str())
    }

    fn default_asr_provider(&self) -> &'static str {
        "volcengine"
    }

    fn seed_default_asr_provider(&self) -> Option<&'static str> {
        None
    }

    fn retire_macos_metadata_view(&self) -> bool {
        false
    }

    fn classify_storage_error(&self, _cause: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
        None
    }
}

struct DefaultPersistencePaths;

impl PersistencePaths for DefaultPersistencePaths {
    fn default_data_dir(&self) -> Result<PathBuf> {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.is_empty() {
                return Ok(PathBuf::from(appdata).join(APP_DIRECTORY));
            }
        }
        let home = std::env::var("HOME").context("HOME not set")?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(APP_DIRECTORY))
    }

    fn legacy_credentials_path(&self) -> Result<PathBuf> {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.is_empty() {
                return Ok(PathBuf::from(appdata)
                    .join(APP_DIRECTORY)
                    .join("credentials.json"));
            }
        }
        let home = std::env::var("HOME").context("HOME not set")?;
        Ok(PathBuf::from(home)
            .join(".openless")
            .join("credentials.json"))
    }

    fn platform_profile(&self) -> PlatformProfile {
        PlatformProfile::macos(false)
    }
}

struct DefaultCredentialVaultBackend;

impl CredentialVaultBackend for DefaultCredentialVaultBackend {
    fn read_native(&self, _account: &str) -> Result<Option<String>> {
        Ok(None)
    }

    fn write_native(&self, _account: &str, _value: &str) -> Result<()> {
        anyhow::bail!("credential vault backend is not initialized")
    }

    fn delete_native(&self, _account: &str) -> Result<()> {
        Ok(())
    }
}

static PERSISTENCE_PATHS: OnceLock<Arc<dyn PersistencePaths>> = OnceLock::new();
static CREDENTIAL_VAULT_BACKEND: OnceLock<Arc<dyn CredentialVaultBackend>> = OnceLock::new();

pub fn install_persistence_hooks(
    paths: Arc<dyn PersistencePaths>,
    vault: Arc<dyn CredentialVaultBackend>,
) {
    let _ = PERSISTENCE_PATHS.set(paths);
    let _ = CREDENTIAL_VAULT_BACKEND.set(vault);
}

pub fn persistence_paths() -> &'static dyn PersistencePaths {
    static FALLBACK: DefaultPersistencePaths = DefaultPersistencePaths;
    PERSISTENCE_PATHS
        .get()
        .map(|p| p.as_ref())
        .unwrap_or(&FALLBACK)
}

pub fn credential_vault_backend() -> &'static dyn CredentialVaultBackend {
    static FALLBACK: DefaultCredentialVaultBackend = DefaultCredentialVaultBackend;
    CREDENTIAL_VAULT_BACKEND
        .get()
        .map(|b| b.as_ref())
        .unwrap_or(&FALLBACK)
}
