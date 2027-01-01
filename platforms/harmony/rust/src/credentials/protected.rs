//! Asset Store has a 1024-byte record limit. Commit a new generation only
//! after verifying every fragment. The IME only loads the provider label.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use openless_core::siwc::SiwcVault;

type Vault = Arc<dyn SiwcVault>;
pub(super) struct Protected {
    vault: Vault,
    lock: Mutex<()>,
}

fn denied() -> BackendError {
    failure("secure_storage_denied")
}

impl Protected {
    pub(super) fn new(vault: Vault) -> Self {
        Self {
            vault,
            lock: Mutex::new(()),
        }
    }
    fn manifest(&self, key: &str) -> Result<Option<(String, usize)>, BackendError> {
        let Some(value) = self.vault.read(key).map_err(|_| denied())? else {
            return Ok(None);
        };
        let (id, n) = value.expose_secret().split_once(':').ok_or_else(denied)?;
        let n = n.parse::<usize>().map_err(|_| denied())?;
        if !(1..=1024).contains(&n)
            || id.is_empty()
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(denied());
        }
        Ok(Some((id.into(), n)))
    }
    pub(super) fn read(
        &self,
        account: &SyncSecretAccount,
    ) -> Result<Option<SecretValue>, BackendError> {
        let _lock = self.lock.lock().map_err(|_| denied())?;
        let key = account.as_str();
        let Some((id, n)) = self.manifest(key)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        for i in 0..n {
            let part = self
                .vault
                .read(&format!("{key}.{id}.{i}"))
                .map_err(|_| denied())?
                .ok_or_else(denied)?;
            STANDARD
                .decode_vec(part.expose_secret(), &mut bytes)
                .map_err(|_| denied())?;
        }
        Ok(Some(SecretValue::new(
            String::from_utf8(bytes).map_err(|_| denied())?,
        )))
    }
    pub(super) fn update(
        &self,
        account: &SyncSecretAccount,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        let _lock = self.lock.lock().map_err(|_| denied())?;
        let key = account.as_str();
        let previous = self.manifest(key)?;
        if let Some(value) = value {
            let id = openless_core::SessionId::new().to_string();
            let chunks = value.expose_secret().as_bytes().chunks(768);
            let count = chunks.len();
            if !(1..=1024).contains(&count) {
                return Err(denied());
            }
            for (i, chunk) in chunks.enumerate() {
                let name = format!("{key}.{id}.{i}");
                let text = SecretValue::new(STANDARD.encode(chunk));
                self.vault
                    .write(&name, text.expose_secret())
                    .map_err(|_| denied())?;
                let verified = self
                    .vault
                    .read(&name)
                    .map_err(|_| denied())?
                    .ok_or_else(denied)?;
                if verified.expose_secret() != text.expose_secret() {
                    return Err(denied());
                }
            }
            self.vault
                .write(key, &format!("{id}:{count}"))
                .map_err(|_| denied())?;
        } else if previous.is_some() {
            self.vault.remove(key).map_err(|_| denied())?;
        }
        if let Some((old, n)) = previous {
            for i in 0..n {
                self.vault
                    .remove(&format!("{key}.{old}.{i}"))
                    .map_err(|_| denied())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::siwc::SiwcError;
    #[derive(Default)]
    struct Assets(Mutex<HashMap<String, SecretValue>>);
    impl SiwcVault for Assets {
        fn read(&self, k: &str) -> Result<Option<SecretValue>, SiwcError> {
            Ok(self.0.lock().unwrap().get(k).cloned())
        }
        fn write(&self, k: &str, v: &str) -> Result<(), SiwcError> {
            assert!(v.len() <= 1024);
            self.0.lock().unwrap().insert(k.into(), SecretValue::new(v));
            Ok(())
        }
        fn remove(&self, k: &str) -> Result<(), SiwcError> {
            self.0.lock().unwrap().remove(k);
            Ok(())
        }
        fn compare_head(&self, _: Option<&str>, _: &str) -> Result<bool, SiwcError> {
            unreachable!()
        }
    }
    #[test]
    fn fragmented_assets_round_trip_replace_and_delete_independently() {
        let assets = Arc::new(Assets::default());
        let vault = Protected::new(assets.clone());
        let key = SyncSecretAccount::new("sync.dav_password").unwrap();
        let other = SyncSecretAccount::new("sync.device_seed").unwrap();
        let value = SecretValue::new("凭据".repeat(500));
        vault.update(&key, Some(&value)).unwrap();
        vault.update(&other, Some(&value)).unwrap();
        assert_eq!(vault.read(&key).unwrap().as_ref(), Some(&value));
        vault.update(&key, Some(&SecretValue::new("next"))).unwrap();
        assert_eq!(vault.read(&key).unwrap().unwrap().expose_secret(), "next");
        for _ in 0..2 {
            vault.update(&key, None).unwrap();
        }
        assert!(vault.read(&key).unwrap().is_none());
        assert_eq!(vault.read(&other).unwrap().as_ref(), Some(&value));
        vault.update(&other, None).unwrap();
        assert!(assets.0.lock().unwrap().is_empty());
    }
}
