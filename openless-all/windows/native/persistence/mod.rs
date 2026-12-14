//! Windows persistence wiring over `openless_tauri_shared::persistence`.
#![allow(unused_imports)]

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use openless_core::PlatformProfile;

pub use openless_tauri_shared::persistence::*;

pub(crate) mod siwc;

const LEGACY_CREDS_FILE: &str = "credentials.json";

/// Windows Credential Manager (`CredReadW`) can transiently fail right after
/// login / under contention when we read the manifest entry plus every chunk
/// entry in quick succession. Retry transient errors a few times with short
/// backoff while returning immediately on definitive `NoEntry`.
const KEYRING_READ_RETRY_ATTEMPTS: usize = 4;
const KEYRING_READ_RETRY_BACKOFF_MS: u64 = 60;

fn keyring_entry_for(account: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(crate::build_identity::BUNDLE_ID, account)
        .context("open system credential vault")
}

struct WindowsPersistencePaths;

impl PersistencePaths for WindowsPersistencePaths {
    fn default_data_dir(&self) -> Result<PathBuf> {
        let appdata = std::env::var("APPDATA").context("APPDATA not set")?;
        Ok(PathBuf::from(appdata).join(crate::build_identity::DIRECTORY))
    }

    fn legacy_credentials_path(&self) -> Result<PathBuf> {
        let appdata = std::env::var("APPDATA").context("APPDATA not set")?;
        Ok(PathBuf::from(appdata)
            .join(crate::build_identity::DIRECTORY)
            .join(LEGACY_CREDS_FILE))
    }

    fn platform_profile(&self) -> PlatformProfile {
        crate::build_identity::platform_profile()
    }
}

struct WindowsCredentialVaultBackend;

impl CredentialVaultBackend for WindowsCredentialVaultBackend {
    fn read_native(&self, account: &str) -> Result<Option<String>> {
        let mut attempt = 0usize;
        loop {
            match keyring_entry_for(account)?.get_password() {
                Ok(value) => return Ok(Some(value)),
                Err(keyring::Error::NoEntry) => return Ok(None),
                Err(e) => {
                    attempt += 1;
                    if attempt >= KEYRING_READ_RETRY_ATTEMPTS {
                        return Err(anyhow!(e))
                            .with_context(|| format!("read system credential vault {account}"));
                    }
                    log::warn!(
                        "[vault] transient credential read for {account} failed \
                         (attempt {attempt}/{KEYRING_READ_RETRY_ATTEMPTS}): {e}; retrying"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(
                        KEYRING_READ_RETRY_BACKOFF_MS * attempt as u64,
                    ));
                }
            }
        }
    }

    fn write_native(&self, account: &str, value: &str) -> Result<()> {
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

    fn default_asr_provider(&self) -> &'static str {
        crate::asr::local::foundry::PROVIDER_ID
    }

    fn seed_default_asr_provider(&self) -> Option<&'static str> {
        Some(crate::asr::local::foundry::PROVIDER_ID)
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
        Arc::new(WindowsPersistencePaths),
        Arc::new(WindowsCredentialVaultBackend),
    );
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
