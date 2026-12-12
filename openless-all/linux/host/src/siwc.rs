use openless_core::{
    siwc::{error, locked_head, SiwcError, SiwcService, SiwcVault},
    SecretValue,
};
use std::{path::PathBuf, sync::Arc};
pub(crate) fn service(directory: PathBuf) -> Arc<SiwcService> {
    SiwcService::new(Arc::new(Vault {
        secrets: crate::secret_backend::SecretBackend::open(&directory),
        directory,
    }))
}
struct Vault {
    directory: PathBuf,
    secrets: crate::secret_backend::SecretBackend,
}
const SERVICE: &str = concat!(env!("OPENLESS_BUILD_BUNDLE_ID"), ".siwc");
impl SiwcVault for Vault {
    fn read(&self, key: &str) -> Result<Option<SecretValue>, SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::read(&self.directory, "siwc", key)
                .map(|opt| opt.map(SecretValue::new))
                .map_err(|_| error("storage_unavailable"));
        }
        self.secrets
            .read(SERVICE, key)
            .map_err(|_| error("storage_unavailable"))
    }
    fn write(&self, key: &str, value: &str) -> Result<(), SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::write(&self.directory, "siwc", key, value)
                .map_err(|_| error("storage_failed"));
        }
        self.secrets
            .write(SERVICE, key, Some(&SecretValue::new(value)))
            .map_err(|_| error("storage_failed"))
    }
    fn remove(&self, key: &str) -> Result<(), SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::remove(&self.directory, "siwc", key)
                .map_err(|_| error("storage_failed"));
        }
        self.secrets
            .write(SERVICE, key, None)
            .map_err(|_| error("storage_failed"))
    }
    fn compare_head(&self, expected: Option<&str>, next: &str) -> Result<bool, SiwcError> {
        #[cfg(feature = "qa-harness")]
        if openless_core::qa_harness::is_enabled() {
            return openless_core::qa_harness::QaFileVault::compare_and_swap(
                &self.directory, "siwc", "head", expected, next,
            )
            .map_err(|_| error("storage_failed"));
        }
        locked_head(&self.directory.join("siwc-transaction.lock"), || {
            if self.read("head")?.as_ref().map(SecretValue::expose_secret) != expected {
                return Ok(false);
            }
            self.write("head", next)?;
            Ok(true)
        })
    }
}
