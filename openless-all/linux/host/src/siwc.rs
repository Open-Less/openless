use openless_core::{
    siwc::{error, locked_head, SiwcError, SiwcService, SiwcVault},
    SecretValue,
};
use std::{path::PathBuf, sync::Arc};
pub(crate) fn service(directory: PathBuf) -> Arc<SiwcService> {
    SiwcService::new(Arc::new(Vault(directory)))
}
struct Vault(PathBuf);
#[cfg(target_os = "linux")]
fn entry(key: &str) -> Result<keyring::Entry, SiwcError> {
    keyring::Entry::new("top.openless.linux.siwc", key).map_err(|_| error("storage_failed"))
}
impl SiwcVault for Vault {
    fn read(&self, key: &str) -> Result<Option<SecretValue>, SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::read(&self.0, "siwc", key)
                .map(|opt| opt.map(SecretValue::new))
                .map_err(|_| error("storage_unavailable"));
        }
        #[cfg(target_os = "linux")]
        {
            crate::passive_secret::read("top.openless.linux.siwc", key)
                .map_err(|_| error("storage_unavailable"))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = key;
            Err(error("storage_unavailable"))
        }
    }
    fn write(&self, key: &str, value: &str) -> Result<(), SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::write(&self.0, "siwc", key, value)
                .map_err(|_| error("storage_failed"));
        }
        #[cfg(target_os = "linux")]
        {
            entry(key)?
                .set_password(value)
                .map_err(|_| error("storage_failed"))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (key, value);
            Err(error("storage_unavailable"))
        }
    }
    fn remove(&self, key: &str) -> Result<(), SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::remove(&self.0, "siwc", key)
                .map_err(|_| error("storage_failed"));
        }
        #[cfg(target_os = "linux")]
        {
            match entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(error("storage_failed")),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = key;
            Err(error("storage_unavailable"))
        }
    }
    fn compare_head(&self, expected: Option<&str>, next: &str) -> Result<bool, SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::compare_and_swap(
                &self.0, "siwc", "head", expected, next,
            )
            .map_err(|_| error("storage_failed"));
        }
        locked_head(&self.0.join("siwc-transaction.lock"), || {
            if self.read("head")?.as_ref().map(SecretValue::expose_secret) != expected {
                return Ok(false);
            }
            self.write("head", next)?;
            Ok(true)
        })
    }
}
