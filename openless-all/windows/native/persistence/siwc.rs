//! Separate vault namespace: SIWC sessions are never part of provider exports or backups.
use openless_core::{
    siwc::{error, locked_head, SiwcError, SiwcService, SiwcVault},
    SecretValue,
};
use std::sync::Arc;
struct NativeSiwcVault;
pub(crate) fn siwc_service() -> Arc<SiwcService> {
    SiwcService::new(Arc::new(NativeSiwcVault))
}
fn check_key(key: &str) -> Result<(), SiwcError> {
    if key.len() <= 100
        && !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    {
        Ok(())
    } else {
        Err(error("storage_failed"))
    }
}
fn entry(key: &str) -> Result<keyring::Entry, SiwcError> {
    check_key(key)?;
    keyring::Entry::new(crate::build_identity::SIWC_SERVICE, key)
        .map_err(|_| error("storage_failed"))
}
impl SiwcVault for NativeSiwcVault {
    fn read(&self, key: &str) -> Result<Option<SecretValue>, SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            let dir = super::data_dir().map_err(|_| error("storage_failed"))?;
            return openless_core::qa_harness::QaFileVault::read(&dir, "siwc", key)
                .map(|opt| opt.map(SecretValue::new))
                .map_err(|_| error("storage_unavailable"));
        }
        {
            match entry(key)?.get_password() {
                Ok(value) => Ok(Some(SecretValue::new(value))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => Err(error("storage_unavailable")),
            }
        }
    }
    fn write(&self, key: &str, value: &str) -> Result<(), SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            let dir = super::data_dir().map_err(|_| error("storage_failed"))?;
            return openless_core::qa_harness::QaFileVault::write(&dir, "siwc", key, value)
                .map_err(|_| error("storage_failed"));
        }
        {
            entry(key)?
                .set_password(value)
                .map_err(|_| error("storage_failed"))
        }
    }
    fn remove(&self, key: &str) -> Result<(), SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            let dir = super::data_dir().map_err(|_| error("storage_failed"))?;
            return openless_core::qa_harness::QaFileVault::remove(&dir, "siwc", key)
                .map_err(|_| error("storage_failed"));
        }
        {
            match entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(error("storage_failed")),
            }
        }
    }
    fn compare_head(&self, expected: Option<&str>, next: &str) -> Result<bool, SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            let dir = super::data_dir().map_err(|_| error("storage_failed"))?;
            return openless_core::qa_harness::QaFileVault::compare_and_swap(
                &dir, "siwc", "head", expected, next,
            )
            .map_err(|_| error("storage_failed"));
        }
        {
            let lock = super::data_dir()
                .map_err(|_| error("storage_failed"))?
                .join("siwc-local")
                .join("transaction.lock");
            locked_head(&lock, || {
                if self.read("head")?.as_ref().map(SecretValue::expose_secret) != expected {
                    return Ok(false);
                }
                self.write("head", next)?;
                Ok(true)
            })
        }
    }
}
