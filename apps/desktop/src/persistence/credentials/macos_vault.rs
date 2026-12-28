use std::collections::BTreeMap;

use anyhow::{anyhow, Result};
use openless_core::{credentials::SyncSecretAccount, SecretValue};
use serde_json::Value;
use zeroize::Zeroizing;

use super::{
    decode_single_credentials, is_unchanged_commit_error, sync_capture_read_error_code,
    validate_sync_key, VaultCommitFailure, KEYRING_SINGLE_CREDENTIALS_ACCOUNT,
    MACOS_LOCAL_SYNC_KEYS_FIELD,
};

const LOCAL_KEYS: &str = MACOS_LOCAL_SYNC_KEYS_FIELD;

#[derive(Default)]
pub(super) struct SingleItemVault {
    primary: Option<Option<Zeroizing<String>>>,
    legacy_keys: BTreeMap<String, Option<SecretValue>>,
}

type Reader<'a> = dyn FnMut(&str) -> Result<Option<String>> + 'a;
type Writer<'a> = dyn FnMut(&str, &str) -> Result<()> + 'a;

fn parse_payload(raw: &str) -> Result<Value> {
    decode_single_credentials(raw)
        .map_err(|_| anyhow!("could not decode macOS credential envelope"))?;
    let value: Value = serde_json::from_str(raw)
        .map_err(|_| anyhow!("could not decode macOS credential envelope"))?;
    Ok(value)
}

fn key_from(payload: &Value, account: &SyncSecretAccount) -> Result<Option<Option<SecretValue>>> {
    let Some(keys) = payload.get(LOCAL_KEYS) else {
        return Ok(None);
    };
    let keys = keys
        .as_object()
        .ok_or_else(|| anyhow!("invalid macOS local key envelope"))?;
    let Some(value) = keys.get(account.as_str()) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(Some(None));
    }
    let value = value
        .as_str()
        .ok_or_else(|| anyhow!("invalid macOS local key value"))?;
    let secret = SecretValue::new(value);
    validate_sync_key(account, &secret)?;
    Ok(Some(Some(secret)))
}

fn put_key(payload: &mut Value, account: &str, secret: Option<&SecretValue>) -> Result<()> {
    let object = payload
        .as_object_mut()
        .expect("validated credential object");
    let keys = object
        .entry(LOCAL_KEYS)
        .or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut()
        .ok_or_else(|| anyhow!("invalid macOS local key envelope"))?;
    keys.insert(
        account.to_owned(),
        secret.map_or(Value::Null, |secret| {
            Value::String(secret.expose_secret().into())
        }),
    );
    Ok(())
}

impl SingleItemVault {
    pub(super) fn invalidate_primary(&mut self) {
        self.primary = None;
    }

    pub(super) fn read_credentials(&mut self, read: &mut Reader<'_>) -> Result<Option<String>> {
        if self.primary.is_none() {
            let raw = read(KEYRING_SINGLE_CREDENTIALS_ACCOUNT)?.map(Zeroizing::new);
            if let Some(raw) = raw.as_deref() {
                parse_payload(raw)?;
            }
            self.primary = Some(raw);
        }
        Ok(self
            .primary
            .as_ref()
            .and_then(|value| value.as_ref())
            .map(|raw| raw.to_string()))
    }

    fn merged_credentials(&self, raw: &str) -> Result<Zeroizing<String>> {
        let mut next = parse_payload(raw)?;
        if let Some(Some(previous)) = self.primary.as_ref() {
            if let Some(keys) = parse_payload(previous)?.get(LOCAL_KEYS) {
                next.as_object_mut()
                    .expect("validated object")
                    .insert(LOCAL_KEYS.into(), keys.clone());
            }
        }
        for (account, secret) in &self.legacy_keys {
            if secret.is_some()
                || next
                    .get(LOCAL_KEYS)
                    .and_then(|keys| keys.get(account))
                    .is_some()
            {
                put_key(&mut next, account, secret.as_ref())?;
            }
        }
        Ok(Zeroizing::new(serde_json::to_string(&next)?))
    }

    pub(super) fn write_credentials(
        &mut self,
        raw: &str,
        read: &mut Reader<'_>,
        write: &mut Writer<'_>,
    ) -> Result<()> {
        self.read_credentials(read)
            .map_err(|_| anyhow::Error::new(VaultCommitFailure::Unchanged))?;
        let next = self
            .merged_credentials(raw)
            .map_err(|_| anyhow::Error::new(VaultCommitFailure::Unchanged))?;
        if let Err(error) = write(KEYRING_SINGLE_CREDENTIALS_ACCOUNT, &next) {
            self.primary = None;
            if is_unchanged_commit_error(&error) {
                return Err(VaultCommitFailure::Unchanged.into());
            }
            return Err(VaultCommitFailure::Unknown.into());
        }
        self.primary = Some(Some(next));
        Ok(())
    }

    pub(super) fn read_sync_secret(
        &mut self,
        account: &SyncSecretAccount,
        read: &mut Reader<'_>,
        write: &mut Writer<'_>,
    ) -> Result<Option<SecretValue>> {
        let primary = self.read_credentials(read)?.map(Zeroizing::new);
        if let Some(raw) = primary.as_deref() {
            if let Some(value) = key_from(&parse_payload(raw)?, account)? {
                return Ok(value);
            }
        }
        if let Some(value) = self.legacy_keys.get(account.as_str()) {
            return Ok(value.clone());
        }
        let value = read(account.as_str())?.map(SecretValue::new);
        if let Some(value) = &value {
            validate_sync_key(account, value)?;
        }
        self.legacy_keys
            .insert(account.as_str().into(), value.clone());
        if value.is_some() {
            if let Some(raw) = primary.as_deref() {
                let next = self.merged_credentials(raw)?;
                if let Err(error) = write(KEYRING_SINGLE_CREDENTIALS_ACCOUNT, &next) {
                    log::warn!(
                        "[vault] macOS local key consolidation deferred code={}",
                        sync_capture_read_error_code(&error)
                    );
                } else {
                    self.primary = Some(Some(next));
                }
            }
        }
        Ok(value)
    }

    pub(super) fn write_sync_secret(
        &mut self,
        account: &SyncSecretAccount,
        secret: &SecretValue,
        bootstrap: impl FnOnce() -> Result<String>,
        read: &mut Reader<'_>,
        write: &mut Writer<'_>,
    ) -> Result<()> {
        validate_sync_key(account, secret)?;
        let raw = self.read_credentials(read)?.map_or_else(bootstrap, Ok)?;
        let raw = Zeroizing::new(raw);
        let mut next = parse_payload(&self.merged_credentials(&raw)?)?;
        put_key(&mut next, account.as_str(), Some(secret))?;
        self.persist_verified(next, read, write)?;
        self.legacy_keys
            .insert(account.as_str().into(), Some(secret.clone()));
        Ok(())
    }

    pub(super) fn remove_sync_secret(
        &mut self,
        account: &SyncSecretAccount,
        read: &mut Reader<'_>,
        write: &mut Writer<'_>,
        delete: impl FnOnce(&str) -> Result<()>,
    ) -> Result<()> {
        if let Some(raw) = self.read_credentials(read)? {
            let mut next = parse_payload(&raw)?;
            put_key(&mut next, account.as_str(), None)?;
            self.persist_verified(next, read, write)?;
        }
        self.legacy_keys.insert(account.as_str().into(), None);
        delete(account.as_str())
    }

    fn persist_verified(
        &mut self,
        next: Value,
        read: &mut Reader<'_>,
        write: &mut Writer<'_>,
    ) -> Result<()> {
        let raw = Zeroizing::new(serde_json::to_string(&next)?);
        self.primary = None;
        write(KEYRING_SINGLE_CREDENTIALS_ACCOUNT, &raw)?;
        let stored = Zeroizing::new(
            read(KEYRING_SINGLE_CREDENTIALS_ACCOUNT)?
                .ok_or_else(|| anyhow!("macOS local key write could not be verified"))?,
        );
        anyhow::ensure!(
            parse_payload(&stored)? == next,
            "macOS local key write verification failed"
        );
        self.primary = Some(Some(stored));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    fn account(kind: &str) -> SyncSecretAccount {
        if kind == "local" {
            SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap()
        } else {
            SyncSecretAccount::new(kind).unwrap()
        }
    }

    fn secret() -> SecretValue {
        SecretValue::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
    }

    fn payload() -> Value {
        serde_json::json!({"version":2,"active":{"asr":"existing"},"providers":{},"metadataRevision":7})
    }

    #[test]
    fn rotating_and_removing_each_sync_secret_preserves_other_accounts() {
        let names = [
            "sync.device_seed",
            "sync.dav_password",
            "sync.session_token",
        ];
        for target in names {
            let mut initial = payload();
            initial["marketplace"] = serde_json::json!({"githubAccessToken":"github-canary"});
            initial["providers"] =
                serde_json::json!({"asr":{"existing":{"apiKey":"provider-canary"}}});
            put_key(&mut initial, account("local").as_str(), Some(&secret())).unwrap();
            let stored = RefCell::new(initial.to_string());
            let mut read = |name: &str| {
                assert_eq!(name, KEYRING_SINGLE_CREDENTIALS_ACCOUNT);
                Ok(Some(stored.borrow().clone()))
            };
            let mut write = |_: &str, raw: &str| {
                *stored.borrow_mut() = raw.into();
                Ok(())
            };
            let mut vault = SingleItemVault::default();
            for name in names {
                for value in ["initial".to_owned(), format!("  {name} 雪\n")] {
                    vault
                        .write_sync_secret(
                            &account(name),
                            &SecretValue::new(value.clone()),
                            || unreachable!(),
                            &mut read,
                            &mut write,
                        )
                        .unwrap();
                    assert_eq!(
                        vault
                            .read_sync_secret(&account(name), &mut read, &mut write)
                            .unwrap(),
                        Some(SecretValue::new(value))
                    );
                }
            }
            for _ in 0..2 {
                vault
                    .remove_sync_secret(&account(target), &mut read, &mut write, |name| {
                        assert_eq!(name, target);
                        Ok(())
                    })
                    .unwrap();
            }
            let mut reopened = SingleItemVault::default();
            for name in names {
                let actual = reopened
                    .read_sync_secret(&account(name), &mut read, &mut write)
                    .unwrap();
                assert_eq!(
                    actual,
                    (name != target).then(|| SecretValue::new(format!("  {name} 雪\n")))
                );
            }
            let saved = parse_payload(&stored.borrow()).unwrap();
            assert_eq!(saved["providers"], initial["providers"]);
            assert_eq!(saved["marketplace"], initial["marketplace"]);
            assert_eq!(
                saved[LOCAL_KEYS][account("local").as_str()],
                initial[LOCAL_KEYS][account("local").as_str()]
            );
        }
    }

    #[test]
    fn credentials_and_both_sync_key_kinds_share_one_native_read() {
        let mut value = payload();
        for kind in ["local", "sync.device_seed"] {
            put_key(&mut value, account(kind).as_str(), Some(&secret())).unwrap();
        }
        let reads = Cell::new(0);
        let mut read = |name: &str| {
            assert_eq!(name, KEYRING_SINGLE_CREDENTIALS_ACCOUNT);
            reads.set(reads.get() + 1);
            Ok(Some(value.to_string()))
        };
        let mut vault = SingleItemVault::default();
        let mut write = |_: &str, _: &str| panic!("startup must not rewrite a consolidated vault");
        for _ in 0..3 {
            vault.read_credentials(&mut read).unwrap();
            for kind in ["local", "sync.device_seed"] {
                assert_eq!(
                    vault
                        .read_sync_secret(&account(kind), &mut read, &mut write)
                        .unwrap(),
                    Some(secret())
                );
            }
        }
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn provider_writes_preserve_device_only_keys_and_unknown_fields() {
        let mut value = payload();
        value["futureFeature"] = serde_json::json!({"flag": true});
        put_key(
            &mut value,
            account("sync.device_seed").as_str(),
            Some(&secret()),
        )
        .unwrap();
        let stored = RefCell::new(value.to_string());
        let mut read = |_: &str| Ok(Some(stored.borrow().clone()));
        let mut write = |_: &str, raw: &str| {
            *stored.borrow_mut() = raw.into();
            Ok(())
        };
        let mut vault = SingleItemVault::default();
        let mut replacement = decode_single_credentials(&stored.borrow()).unwrap();
        replacement.active.asr = "restored".into();
        let encoded = serde_json::to_string(&replacement).unwrap();
        assert!(!encoded.contains(LOCAL_KEYS));
        vault
            .write_credentials(&encoded, &mut read, &mut write)
            .unwrap();
        assert_eq!(
            vault
                .read_sync_secret(&account("sync.device_seed"), &mut read, &mut write)
                .unwrap(),
            Some(secret())
        );
        let parsed = parse_payload(&stored.borrow()).unwrap();
        assert_eq!(parsed["active"]["asr"], "restored");
        assert_eq!(parsed["futureFeature"], serde_json::json!({"flag": true}));
    }

    #[test]
    fn write_credentials_classifies_unchanged_vs_unknown_and_drops_primary() {
        let stored = RefCell::new(payload().to_string());
        let mut read = |_: &str| Ok(Some(stored.borrow().clone()));
        let mut vault = SingleItemVault::default();
        vault.read_credentials(&mut read).unwrap();
        assert!(vault.primary.is_some());

        let unchanged = vault
            .write_credentials(&payload().to_string(), &mut read, &mut |_, _| {
                Err(VaultCommitFailure::Unchanged.into())
            })
            .unwrap_err();
        assert_eq!(
            unchanged.downcast_ref::<VaultCommitFailure>(),
            Some(&VaultCommitFailure::Unchanged)
        );
        assert!(vault.primary.is_none());

        let unknown = vault
            .write_credentials(&payload().to_string(), &mut read, &mut |_, _| {
                Err(anyhow!("lost ack"))
            })
            .unwrap_err();
        assert_eq!(
            unknown.downcast_ref::<VaultCommitFailure>(),
            Some(&VaultCommitFailure::Unknown)
        );
        assert!(vault.primary.is_none());
    }

    #[test]
    fn corrupt_sync_key_remains_an_error_without_disabling_provider_access_or_using_legacy() {
        let mut value = payload();
        value[LOCAL_KEYS] = serde_json::json!({(account("local").as_str()): "invalid-key-canary"});
        let stored = RefCell::new(value.to_string());
        let mut read = |name: &str| {
            assert_eq!(
                name, KEYRING_SINGLE_CREDENTIALS_ACCOUNT,
                "corruption must not fall back"
            );
            Ok(Some(stored.borrow().clone()))
        };
        let mut write = |_: &str, raw: &str| {
            *stored.borrow_mut() = raw.into();
            Ok(())
        };
        let mut vault = SingleItemVault::default();
        assert!(vault.read_credentials(&mut read).unwrap().is_some());
        let error = vault
            .read_sync_secret(&account("local"), &mut read, &mut write)
            .unwrap_err();
        assert!(!format!("{error:#}").contains("invalid-key-canary"));
        vault
            .write_credentials(&payload().to_string(), &mut read, &mut write)
            .unwrap();
        assert_eq!(
            parse_payload(&stored.borrow()).unwrap()[LOCAL_KEYS],
            value[LOCAL_KEYS]
        );
    }

    #[test]
    fn first_sync_key_creation_preserves_the_complete_legacy_bootstrap_and_verifies_storage() {
        let stored = RefCell::new(None::<String>);
        let mut read = |name: &str| {
            assert_eq!(name, KEYRING_SINGLE_CREDENTIALS_ACCOUNT);
            Ok(stored.borrow().clone())
        };
        let mut write = |_: &str, raw: &str| {
            *stored.borrow_mut() = Some(raw.into());
            Ok(())
        };
        let mut vault = SingleItemVault::default();
        vault
            .write_sync_secret(
                &account("local"),
                &secret(),
                || Ok(payload().to_string()),
                &mut read,
                &mut write,
            )
            .unwrap();
        let mut value = parse_payload(stored.borrow().as_deref().unwrap()).unwrap();
        value.as_object_mut().unwrap().remove(LOCAL_KEYS);
        assert_eq!(value, payload());
        assert_eq!(
            vault
                .read_sync_secret(&account("local"), &mut read, &mut write)
                .unwrap(),
            Some(secret())
        );
    }

    #[test]
    fn denied_legacy_consolidation_keeps_the_authorized_key_and_does_not_read_it_again() {
        let reads = Cell::new(0);
        let mut read = |name: &str| {
            reads.set(reads.get() + 1);
            Ok(Some(if name == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
                payload().to_string()
            } else {
                secret().into_exposed()
            }))
        };
        let mut vault = SingleItemVault::default();
        let mut write = |_: &str, _: &str| Err(anyhow!("write denied"));
        for _ in 0..3 {
            assert_eq!(
                vault
                    .read_sync_secret(&account("local"), &mut read, &mut write)
                    .unwrap(),
                Some(secret())
            );
        }
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn authorization_denial_and_invalid_payload_do_not_fall_back_to_legacy_items() {
        for raw in [None, Some("{}".to_owned())] {
            let reads = Cell::new(0);
            let mut read = |_: &str| {
                reads.set(reads.get() + 1);
                raw.clone()
                    .map_or_else(|| Err(anyhow!("authorization denied")), |raw| Ok(Some(raw)))
            };
            let mut vault = SingleItemVault::default();
            assert!(vault
                .read_sync_secret(&account("sync.device_seed"), &mut read, &mut |_, _| Ok(()))
                .is_err());
            assert_eq!(reads.get(), 1);
        }
    }

    #[test]
    fn failed_new_key_write_readback_is_an_error_and_does_not_cache_the_key() {
        let mut read = |_: &str| Ok(Some(payload().to_string()));
        let mut vault = SingleItemVault::default();
        assert!(vault
            .write_sync_secret(
                &account("local"),
                &secret(),
                || panic!(),
                &mut read,
                &mut |_, _| Ok(())
            )
            .is_err());
        assert!(vault.primary.is_none());
        assert!(!vault.legacy_keys.contains_key(account("local").as_str()));
    }

    #[test]
    fn forgetting_a_key_cannot_resurrect_a_legacy_item() {
        let stored = RefCell::new(payload().to_string());
        let mut read = |name: &str| {
            if name == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
                Ok(Some(stored.borrow().clone()))
            } else {
                Ok(Some(secret().into_exposed()))
            }
        };
        let mut write = |_: &str, raw: &str| {
            *stored.borrow_mut() = raw.into();
            Ok(())
        };
        let mut vault = SingleItemVault::default();
        assert!(vault
            .remove_sync_secret(
                &account("sync.device_seed"),
                &mut read,
                &mut write,
                |_| Err(anyhow!("denied"))
            )
            .is_err());
        assert_eq!(
            vault
                .read_sync_secret(&account("sync.device_seed"), &mut read, &mut write)
                .unwrap(),
            None
        );
        let mut next_process = SingleItemVault::default();
        assert_eq!(
            next_process
                .read_sync_secret(&account("sync.device_seed"), &mut read, &mut write)
                .unwrap(),
            None
        );
    }
}
