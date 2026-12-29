use openless_core::{
    siwc::{error, locked_head, SiwcError, SiwcService, SiwcVault},
    SecretValue,
};
use std::sync::Arc;
struct NativeSiwcVault;
pub(crate) fn siwc_service(task_spawner: Arc<dyn openless_core::TaskSpawner>) -> Arc<SiwcService> {
    SiwcService::new(Arc::new(NativeSiwcVault), task_spawner)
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

#[cfg(windows)]
impl SiwcVault for NativeSiwcVault {
    fn read(&self, key: &str) -> Result<Option<SecretValue>, SiwcError> {
        {
            match entry(key)?.get_password() {
                Ok(value) => Ok(Some(SecretValue::new(value))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => Err(error("storage_unavailable")),
            }
        }
    }
    fn write(&self, key: &str, value: &str) -> Result<(), SiwcError> {
        {
            entry(key)?
                .set_password(value)
                .map_err(|_| error("storage_failed"))
        }
    }
    fn remove(&self, key: &str) -> Result<(), SiwcError> {
        {
            match entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(error("storage_failed")),
            }
        }
    }
    fn compare_head(&self, expected: Option<&str>, next: &str) -> Result<bool, SiwcError> {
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

#[cfg(target_os = "macos")]
impl SiwcVault for NativeSiwcVault {
    fn read(&self, key: &str) -> Result<Option<SecretValue>, SiwcError> {
        {
            Ok(macos_values()?.remove(key).map(SecretValue::new))
        }
    }
    fn write(&self, key: &str, value: &str) -> Result<(), SiwcError> {
        {
            macos_update(|values| {
                values.insert(key.into(), value.into());
                Ok(())
            })
        }
    }
    fn remove(&self, key: &str) -> Result<(), SiwcError> {
        {
            macos_update(|values| {
                values.remove(key);
                Ok(())
            })
        }
    }
    fn compare_head(&self, expected: Option<&str>, next: &str) -> Result<bool, SiwcError> {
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

#[cfg(target_os = "macos")]
fn macos_values() -> Result<std::collections::BTreeMap<String, String>, SiwcError> {
    let raw = match entry("vault.v1")?.get_password() {
        Ok(raw) => zeroize::Zeroizing::new(raw),
        Err(keyring::Error::NoEntry) => return Ok(Default::default()),
        Err(_) => return Err(error("storage_unavailable")),
    };
    serde_json::from_str(&raw).map_err(|_| error("storage_corrupt"))
}

#[cfg(target_os = "macos")]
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
        entry("vault.v1")?
            .set_password(&payload)
            .map_err(|_| error("storage_failed"))?;
        Ok(result)
    })
}
