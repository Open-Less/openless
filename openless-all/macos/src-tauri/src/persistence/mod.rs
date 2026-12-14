//! macOS persistence wiring over `openless_tauri_shared::persistence`.
#![allow(unused_imports)]

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, Context, Result};
use openless_core::{credentials::SyncSecretAccount, PlatformProfile, SecretValue};
use parking_lot::Mutex;

pub use openless_tauri_shared::persistence::*;

#[path = "credentials/macos_keychain.rs"]
mod macos_keychain;
#[path = "credentials/macos_vault.rs"]
mod macos_vault;
pub(crate) mod siwc;

const LEGACY_CREDS_DIR: &str = env!("OPENLESS_BUILD_LEGACY_DIR");
const LEGACY_CREDS_FILE: &str = "credentials.json";

static MACOS_SINGLE_ITEM_VAULT: OnceLock<Mutex<macos_vault::SingleItemVault>> = OnceLock::new();

fn macos_single_item_vault() -> &'static Mutex<macos_vault::SingleItemVault> {
    MACOS_SINGLE_ITEM_VAULT.get_or_init(|| Mutex::new(Default::default()))
}

fn keyring_entry_for(account: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(crate::build_identity::BUNDLE_ID, account)
        .context("open system credential vault")
}

struct MacosPersistencePaths;

impl PersistencePaths for MacosPersistencePaths {
    fn default_data_dir(&self) -> Result<PathBuf> {
        let home = std::env::var("HOME").context("HOME not set")?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(crate::build_identity::DIRECTORY))
    }

    fn legacy_credentials_path(&self) -> Result<PathBuf> {
        let home = std::env::var("HOME").context("HOME not set")?;
        Ok(PathBuf::from(home)
            .join(LEGACY_CREDS_DIR)
            .join(LEGACY_CREDS_FILE))
    }

    fn platform_profile(&self) -> PlatformProfile {
        crate::build_identity::platform_profile()
    }
}

struct MacosCredentialVaultBackend;

impl CredentialVaultBackend for MacosCredentialVaultBackend {
    fn read_native(&self, account: &str) -> Result<Option<String>> {
        log::info!(
            "[vault-access] macOS native read kind={}",
            if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
                "credentials"
            } else if account.starts_with("cloud-sync.e2ee.local.") {
                "legacy-local-sync-key"
            } else if account.starts_with("cloud-sync.e2ee.key.") {
                "legacy-remembered-sync-key"
            } else {
                "legacy-credentials"
            }
        );
        if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
            return macos_keychain::read_primary();
        }
        match keyring_entry_for(account)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => {
                Err(anyhow!(e)).with_context(|| format!("read system credential vault {account}"))
            }
        }
    }

    fn write_native(&self, account: &str, value: &str) -> Result<()> {
        if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
            return macos_keychain::write_primary(value);
        }
        keyring_entry_for(account)?
            .set_password(value)
            .with_context(|| format!("write system credential vault {account}"))
    }

    fn delete_native(&self, account: &str) -> Result<()> {
        match keyring_entry_for(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(anyhow!(e))
                .with_context(|| format!("delete system credential vault {account}")),
        }
    }

    fn consolidate_single_item(&self) -> bool {
        true
    }

    fn read_account(
        &self,
        account: &str,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
    ) -> Result<Option<String>> {
        if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
            return macos_single_item_vault()
                .lock()
                .read_credentials(read_raw);
        }
        read_raw(account)
    }

    fn write_account(
        &self,
        account: &str,
        value: &str,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
    ) -> Result<()> {
        if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
            return macos_single_item_vault()
                .lock()
                .write_credentials(value, read_raw, write_raw);
        }
        write_raw(account, value)
    }

    fn use_single_item_credential_write(&self) -> bool {
        true
    }

    fn read_sync_secret(
        &self,
        account: &SyncSecretAccount,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
    ) -> Result<Option<SecretValue>> {
        macos_single_item_vault()
            .lock()
            .read_sync_secret(account, read_raw, write_raw)
    }

    fn write_sync_secret(
        &self,
        account: &SyncSecretAccount,
        value: &SecretValue,
        bootstrap_credentials: &mut dyn FnMut() -> Result<String>,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
    ) -> Result<()> {
        macos_single_item_vault().lock().write_sync_secret(
            account,
            value,
            || bootstrap_credentials(),
            read_raw,
            write_raw,
        )
    }

    fn remove_sync_secret(
        &self,
        account: &SyncSecretAccount,
        read_raw: &mut dyn FnMut(&str) -> Result<Option<String>>,
        write_raw: &mut dyn FnMut(&str, &str) -> Result<()>,
        delete_raw: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        macos_single_item_vault().lock().remove_sync_secret(
            account,
            read_raw,
            write_raw,
            |_| delete_raw(account.as_str()),
        )
    }

    fn default_asr_provider(&self) -> &'static str {
        "volcengine"
    }

    fn retired_asr_providers(&self) -> &'static [&'static str] {
        crate::build_identity::RETIRED_ASR_PROVIDERS
    }

    fn classify_storage_error(
        &self,
        cause: &(dyn std::error::Error + 'static),
    ) -> Option<&'static str> {
        let error = cause.downcast_ref::<keyring::Error>()?;
        Some(match error {
            keyring::Error::NoStorageAccess(_) => "keyring_access_denied",
            keyring::Error::NoEntry => "keyring_no_entry",
            keyring::Error::BadEncoding(_) => "keyring_bad_encoding",
            keyring::Error::TooLong(_, _) => "keyring_attribute_too_long",
            keyring::Error::Invalid(_, _) => "keyring_invalid_attribute",
            keyring::Error::Ambiguous(_) => "keyring_ambiguous",
            keyring::Error::PlatformFailure(_) => "keyring_platform_failure",
            _ => "keyring_other",
        })
    }
}

pub(crate) fn init_platform_hooks() {
    install_persistence_hooks(
        Arc::new(MacosPersistencePaths),
        Arc::new(MacosCredentialVaultBackend),
    );
}

/// One-way read-only import of provider channels, API keys, DeepSeek suite, and Web Search
/// credentials from production `com.openless.app` into `com.openless.app.gpui.dev`.
#[allow(dead_code)]
pub fn import_production_credentials() -> Result<usize> {
    anyhow::ensure!(
        crate::build_identity::BUNDLE_ID == "com.openless.app.gpui.dev",
        "Production credential import is only available in the isolated development profile"
    );
    let Some(raw) = macos_keychain::read_production_primary()? else {
        return Ok(0);
    };
    let raw = zeroize::Zeroizing::new(raw);
    let normalized = zeroize::Zeroizing::new(
        validate_single_credentials_json(&raw)
            .map_err(|_| anyhow!("could not decode production credential envelope"))?,
    );
    CredentialsVault::import_sanitized_providers_json(&normalized)
}

#[cfg(test)]
mod tests {
    #[test]
    fn keyring_causes_are_classified_without_formatting_secret_material() {
        super::init_platform_hooks();
        let private = "fixture-private-value-never-log";
        let cases: Vec<(keyring::Error, &str)> = vec![
            (
                keyring::Error::NoStorageAccess(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    private,
                ))),
                "keyring_access_denied",
            ),
            (
                keyring::Error::PlatformFailure(Box::new(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    private,
                ))),
                "io_timed_out",
            ),
            (
                keyring::Error::BadEncoding(private.as_bytes().to_vec()),
                "keyring_bad_encoding",
            ),
            (
                keyring::Error::Invalid(private.into(), private.into()),
                "keyring_invalid_attribute",
            ),
            (keyring::Error::NoEntry, "keyring_no_entry"),
        ];
        for (error, expected) in cases {
            assert_eq!(
                super::sync_capture_read_error_code(&anyhow::Error::new(error).context(private)),
                expected
            );
        }
    }
}
