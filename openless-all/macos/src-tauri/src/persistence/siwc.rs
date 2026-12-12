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
            Ok(macos_values()?.remove(key).map(SecretValue::new))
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
            macos_update(|values| {
                values.insert(key.into(), value.into());
                Ok(())
            })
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
            macos_update(|values| {
                values.remove(key);
                Ok(())
            })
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
            macos_update(|values| {
                if values.get("head").map(String::as_str) != expected {
                    return Ok(false);
                }
                values.insert("head".into(), next.into());
                Ok(true)
            })
        }
    }
}

fn macos_values() -> Result<std::collections::BTreeMap<String, String>, SiwcError> {
    let raw = match entry("vault.v1")?.get_password() {
        Ok(raw) => zeroize::Zeroizing::new(raw),
        Err(keyring::Error::NoEntry) => return Ok(Default::default()),
        Err(_) => return Err(error("storage_unavailable")),
    };
    serde_json::from_str(&raw).map_err(|_| error("storage_corrupt"))
}

fn macos_update<T>(
    update: impl FnOnce(&mut std::collections::BTreeMap<String, String>) -> Result<T, SiwcError>,
) -> Result<T, SiwcError> {
    let lock = super::data_dir()
        .map_err(|_| error("storage_failed"))?
        .join("siwc-local/transaction.lock");
    locked_head(&lock, || {
        let mut values = macos_values()?;
        let result = update(&mut values)?;
        let payload = zeroize::Zeroizing::new(
            serde_json::to_string(&values).map_err(|_| error("storage_failed"))?,
        );
        // Keep one stable Keychain item instead of prompting for every generation's chunks.
        entry("vault.v1")?
            .set_password(&payload)
            .map_err(|_| error("storage_failed"))?;
        Ok(result)
    })
}
