//! Core sync projections and app-owned Keystore bindings. No OAuth/keys in snapshots.
use super::*;
use base64::Engine;
use openless_core::cloud_sync_e2ee_documents::registry::{
    ASR_ACCOUNTS, LLM_ACCOUNTS, OMNI_ACCOUNTS,
};
use std::collections::BTreeMap;

fn namespace(ns: SyncNamespace) -> CredentialNamespace {
    match ns {
        SyncNamespace::Asr => CredentialNamespace::Asr,
        SyncNamespace::Llm => CredentialNamespace::Llm,
        SyncNamespace::Omni => CredentialNamespace::Omni,
    }
}
fn slot(ns: SyncNamespace) -> ProviderSlot {
    match ns {
        SyncNamespace::Asr => ProviderSlot::Asr,
        SyncNamespace::Llm => ProviderSlot::Llm,
        SyncNamespace::Omni => ProviderSlot::Omni,
    }
}
fn accounts(ns: SyncNamespace) -> &'static [&'static str] {
    match ns {
        SyncNamespace::Asr => ASR_ACCOUNTS,
        SyncNamespace::Llm => LLM_ACCOUNTS,
        SyncNamespace::Omni => OMNI_ACCOUNTS,
    }
}
fn export(root: &Value) -> Result<SyncCredentials, BackendError> {
    let mut snapshot = SyncCredentials {
        channels: vec![],
        credentials: vec![],
    };
    for ns in [SyncNamespace::Asr, SyncNamespace::Llm, SyncNamespace::Omni] {
        let providers = match ns {
            SyncNamespace::Asr => &root["providers"]["asr"],
            SyncNamespace::Llm => &root["providers"]["llm"],
            SyncNamespace::Omni => &root["omni"]["providers"],
        };
        let active = raw_active(root, slot(ns));
        let mut ids: Vec<String> = providers
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        if ns == SyncNamespace::Omni && !active.is_empty() && !ids.contains(&active) {
            ids.push(active.clone());
        }
        ids.sort();
        for (index, id) in ids.iter().enumerate() {
            let e = entry(root, slot(ns), id);
            snapshot.channels.push(SyncChannel {
                id: id.clone(),
                namespace: ns,
                provider_type: e["providerType"].as_str().unwrap_or(id).into(),
                name: e["displayName"].as_str().unwrap_or("").into(),
                enabled: e["enabled"].as_bool().unwrap_or(true),
                order: e["order"]
                    .as_u64()
                    .map(|n| n as u32)
                    .unwrap_or(index as u32),
                active: id == &active,
                configuration: BTreeMap::new(),
            });
            let mut values = BTreeMap::new();
            for account in accounts(ns) {
                let key = CredentialKey::new(namespace(ns), Some(id.clone()), *account)?;
                if let Some(value) = read_key(root, &key)? {
                    values.insert((*account).into(), value.into_exposed());
                }
            }
            snapshot.credentials.push(SyncCredentialRecord {
                channel_id: id.clone(),
                namespace: ns,
                accounts: values,
            });
        }
    }
    snapshot
        .channels
        .sort_by(|a, b| (a.namespace, a.order, &a.id).cmp(&(b.namespace, b.order, &b.id)));
    snapshot
        .credentials
        .sort_by(|a, b| (a.namespace, &a.channel_id).cmp(&(b.namespace, &b.channel_id)));
    snapshot.validate()?;
    Ok(snapshot)
}
fn replace(root: &mut Value, snapshot: &SyncCredentials) -> Result<(), BackendError> {
    snapshot.validate()?;
    root["version"] = json!(2);
    root["providers"]["asr"] = json!({});
    root["providers"]["llm"] = json!({});
    root["omni"]["providers"] = json!({});
    root["active"]["asr"] = json!("");
    root["active"]["llm"] = json!("");
    root["omni"]["active"] = json!("");
    for channel in &snapshot.channels {
        let ns = channel.namespace;
        let mut e = json!({"providerType":channel.provider_type,"displayName":channel.name,"enabled":channel.enabled,"order":channel.order});
        let record = snapshot
            .credentials
            .iter()
            .find(|r| r.namespace == ns && r.channel_id == channel.id)
            .ok_or_else(invalid)?;
        for (account, value) in &record.accounts {
            let key = CredentialKey::new(namespace(ns), Some(channel.id.clone()), account)?;
            let f = field(&key)?;
            e[f] = match f {
                "temperature" => {
                    let t: f64 = value.parse().map_err(|_| invalid())?;
                    if !t.is_finite() || !(0.0..=2.0).contains(&t) {
                        return Err(invalid());
                    }
                    json!(t)
                }
                "extraHeaders" => {
                    let h: BTreeMap<String, String> =
                        serde_json::from_str(value).map_err(|_| invalid())?;
                    json!(h)
                }
                _ => json!(value),
            };
        }
        match ns {
            SyncNamespace::Asr => {
                root["providers"]["asr"][&channel.id] = e;
                if channel.active {
                    root["active"]["asr"] = json!(channel.id);
                }
            }
            SyncNamespace::Llm => {
                root["providers"]["llm"][&channel.id] = e;
                if channel.active {
                    root["active"]["llm"] = json!(channel.id);
                }
            }
            SyncNamespace::Omni => {
                root["omni"]["providers"][&channel.id] = e;
                if channel.active {
                    root["omni"]["active"] = json!(channel.id);
                }
            }
        }
    }
    root["metadata_revision"] = json!(root["metadata_revision"]
        .as_u64()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(failure)?);
    validate_root(root)
}
fn verify(storage: &Storage, permit: &ExclusivePermit) -> Result<(), BackendError> {
    let gate = storage.gate.lock().map_err(|_| failure())?;
    if !gate.as_ref().is_some_and(|g| permit.belongs_to(g)) {
        return Err(invalid());
    }
    Ok(())
}
pub(super) fn export_readonly(
    storage: Arc<Storage>,
) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
    run(move || {
        if storage.gate.lock().map_err(|_| failure())?.is_none() {
            return Err(invalid());
        }
        storage.inspect(export)
    })
}
pub(super) fn export_exclusive(
    storage: Arc<Storage>,
    permit: ExclusivePermit,
) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
    run(move || {
        verify(&storage, &permit)?;
        storage.inspect(export)
    })
}
pub(super) fn replace_exclusive(
    storage: Arc<Storage>,
    snapshot: SyncCredentials,
    permit: ExclusivePermit,
) -> BoxFuture<'static, Result<(), BackendError>> {
    run(move || {
        // Retain the owned exclusive lease inside the blocking worker even if the JNI awaiter is cancelled.
        verify(&storage, &permit)?;
        let _operation = storage.operation.lock().map_err(|_| failure())?;
        let mut root = storage.root()?;
        storage.disk.validate_main_root(validate_root)?;
        let mut changed = false;
        storage.disk.recover(&mut changed)?;
        replace(&mut root.0, &snapshot)?;
        let plaintext =
            zeroize::Zeroizing::new(serde_json::to_vec(&root.0).map_err(|_| failure())?);
        // Core's outer restore journal owns generation, rollback, and uncertainty.
        storage.disk.persist(&plaintext, &mut changed)
    })
}
struct SecretCrypto {
    inner: Arc<dyn Crypto>,
    account: String,
    prefix: &'static [u8],
}
impl SecretCrypto {
    fn aad(&self, original: &[u8]) -> Vec<u8> {
        let mut aad = self.prefix.to_vec();
        aad.extend(self.account.as_bytes());
        aad.push(0);
        aad.extend(original);
        aad
    }
}
impl Crypto for SecretCrypto {
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, BackendError> {
        self.inner.open(packet, &self.aad(aad))
    }
    fn seal(&self, plain: &[u8], aad: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, BackendError> {
        self.inner.seal(plain, &self.aad(aad))
    }
    fn mark_migration_complete(&self) -> Result<(), BackendError> {
        Ok(())
    }
}
fn key_disk(storage: &Storage, account: &SyncSecretAccount) -> Result<Disk, BackendError> {
    let parent = storage
        .disk
        .path
        .parent()
        .ok_or_else(failure)?
        .join("sync-secrets");
    match std::fs::symlink_metadata(&parent) {
        Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => return Err(failure()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failure()),
        _ => (),
    }
    Ok(Disk::new(
        parent.join(format!("{}.json", account.as_str())),
        Arc::new(SecretCrypto {
            inner: storage.disk.crypto.clone(),
            account: account.as_str().into(),
            prefix: b"openless-e2ee-local-keystore\0v1\0",
        }),
    ))
}
fn validate_key(value: &str) -> Result<(), BackendError> {
    let decoded = zeroize::Zeroizing::new(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(value)
            .map_err(|_| invalid())?,
    );
    if value.len() != 43
        || decoded.len() != 32
        || base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&*decoded) != value
    {
        return Err(invalid());
    }
    Ok(())
}
fn read_secret(
    disk: &Disk,
    account: &SyncSecretAccount,
) -> Result<Option<SecretValue>, BackendError> {
    for path in [disk.path.clone(), disk.pending()] {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            if !meta.is_file() || meta.len() > 16384 {
                return Err(failure());
            }
        }
    }
    let Some(bytes) = disk.read()? else {
        return Ok(None);
    };
    let root = Root(serde_json::from_slice(&bytes).map_err(|_| failure())?);
    if root.0["version"] != 1 || root.0["account"].as_str() != Some(account.as_str()) {
        return Err(failure());
    }
    let value = root.0["value"].as_str().ok_or_else(failure)?;
    validate_key(value)?;
    Ok(Some(SecretValue::new(value)))
}
pub(super) fn secret(
    storage: Arc<Storage>,
    account: SyncSecretAccount,
    change: Option<Option<SecretValue>>,
) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
    run(move || {
        let _operation = storage.operation.lock().map_err(|_| failure())?;
        let disk = key_disk(&storage, &account)?;
        let existing = read_secret(&disk, &account)?;
        match change {
            None => Ok(existing),
            Some(None) => {
                for path in [
                    disk.path.clone(),
                    disk.pending(),
                    disk.path.with_extension("json.tmp"),
                ] {
                    match std::fs::symlink_metadata(&path) {
                        Ok(meta) if meta.is_file() => {
                            std::fs::remove_file(&path).map_err(|_| failure())?
                        }
                        Ok(_) => return Err(failure()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                        Err(_) => return Err(failure()),
                    }
                }
                if let Some(parent) = disk.path.parent().filter(|p| p.exists()) {
                    std::fs::File::open(parent)
                        .and_then(|f| f.sync_all())
                        .map_err(|_| failure())?;
                }
                Ok(None)
            }
            Some(Some(value)) => {
                validate_key(value.expose_secret())?;
                if let Some(old) = existing {
                    if old == value {
                        return Ok(None);
                    }
                    return Err(invalid());
                }
                let root = Root(
                    json!({"version":1,"account":account.as_str(),"value":value.expose_secret()}),
                );
                let bytes =
                    zeroize::Zeroizing::new(serde_json::to_vec(&root.0).map_err(|_| failure())?);
                let mut changed = false;
                disk.recover(&mut changed)?;
                disk.persist(&bytes, &mut changed)?;
                if read_secret(&disk, &account)?.as_ref() != Some(&value) {
                    return Err(failure());
                }
                Ok(None)
            }
        }
    })
}

// OAuth is a local-only binding, independent of the provider restore gate. In
// particular a recovery fence must not prevent the user from signing out.
pub(super) fn oauth(
    storage: Arc<Storage>,
    change: Option<Option<SecretValue>>,
) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
    oauth_binding(
        storage,
        change,
        "github.oauth_token",
        "native-account.enc.json",
    )
}
pub(super) fn pending_oauth(
    storage: Arc<Storage>,
    change: Option<Option<SecretValue>>,
) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
    oauth_binding(
        storage,
        change,
        "github.device_flow",
        "pending-account-login.enc.json",
    )
}
fn oauth_binding(
    storage: Arc<Storage>,
    change: Option<Option<SecretValue>>,
    account: &'static str,
    filename: &'static str,
) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
    run(move || {
        let _operation = storage.operation.lock().map_err(|_| failure())?;
        let path = storage.disk.path.with_file_name(filename);
        let disk = Disk::new(
            path,
            Arc::new(SecretCrypto {
                inner: storage.disk.crypto.clone(),
                account: account.into(),
                prefix: b"openless-native-account\0v1\0",
            }),
        );
        let read = || -> Result<Option<SecretValue>, BackendError> {
            let Some(bytes) = disk.read()? else {
                return Ok(None);
            };
            let root = Root(serde_json::from_slice(&bytes).map_err(|_| failure())?);
            if root.0["version"] != 1 || root.0["account"] != account {
                return Err(failure());
            }
            let value = root.0["value"]
                .as_str()
                .filter(|v| !v.is_empty() && v.len() <= 65536)
                .ok_or_else(failure)?;
            Ok(Some(SecretValue::new(value)))
        };
        match change {
            None => read(),
            Some(None) => {
                // Remove even a corrupt token envelope: explicit logout owns only
                // this exact local binding, never a provider file or master key.
                for path in [
                    disk.path.clone(),
                    disk.pending(),
                    disk.path.with_extension("json.tmp"),
                ] {
                    match std::fs::symlink_metadata(&path) {
                        Ok(meta) if meta.is_file() => {
                            std::fs::remove_file(path).map_err(|_| failure())?
                        }
                        Ok(_) => return Err(failure()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                        Err(_) => return Err(failure()),
                    }
                }
                std::fs::File::open(disk.path.parent().ok_or_else(failure)?)
                    .and_then(|f| f.sync_all())
                    .map_err(|_| failure())?;
                Ok(None)
            }
            Some(Some(value)) => {
                if value.expose_secret().is_empty() || value.expose_secret().len() > 65536 {
                    return Err(invalid());
                }
                let _existing = read()?; // Never overwrite unreadable or unrecognized state.
                let root =
                    Root(json!({"version":1,"account":account,"value":value.expose_secret()}));
                let bytes =
                    zeroize::Zeroizing::new(serde_json::to_vec(&root.0).map_err(|_| failure())?);
                let mut changed = false;
                disk.recover(&mut changed)?;
                disk.persist(&bytes, &mut changed)?;
                if read()?.as_ref() != Some(&value) {
                    return Err(failure());
                }
                Ok(None)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_export_preserves_sparse_duplicate_and_disabled_channel_order_not_ui_rank() {
        let mut root = json!({"version":2,"active":{"asr":"","llm":"z"},"providers":{"asr":{},"llm":{
            "z":{"providerType":"custom","order":81,"enabled":true},
            "a":{"providerType":"custom","order":81,"enabled":false},
            "b":{"providerType":"custom","order":900,"enabled":true}
        }},"omni":{"active":"","providers":{}}});
        let before = export(&root).unwrap();
        assert_eq!(before.channels.iter().map(|c| (c.id.as_str(),c.order,c.enabled)).collect::<Vec<_>>(), vec![("a",81,false),("z",81,true),("b",900,true)]);
        replace(&mut root, &before).unwrap();
        assert_eq!(export(&root).unwrap(), before);
        assert_eq!(root["providers"]["llm"]["b"]["order"], 900);
        // Reading the UI list must not rewrite the raw vault projection.
        let _ = metadata(&root).unwrap().list_channels(ChannelKind::Llm);
        assert_eq!(export(&root).unwrap(), before);
    }
    #[test]
    fn provider_projection_roundtrips_without_local_tokens_or_keys() {
        let mut root = json!({"version":2,"active":{"asr":"a","llm":"l"},"providers":{"asr":{"a":{"providerType":"custom","apiKey":"asr-secret","enabled":true}},"llm":{"l":{"providerType":"custom","model":"m","temperature":0.7,"apiKey":"llm-secret"}}},"omni":{"active":"custom","providers":{}},"cloud_sync":{"customToken":"local-only"},"unknown":{"preserve":true}});
        let snapshot = export(&root).unwrap();
        assert!(snapshot
            .credentials
            .iter()
            .all(|c| c.accounts.values().all(|v| v != "local-only")));
        replace(&mut root, &snapshot).unwrap();
        assert_eq!(root["unknown"]["preserve"], true);
        assert_eq!(root["cloud_sync"]["customToken"], "local-only");
        assert_eq!(export(&root).unwrap(), snapshot);
        assert_eq!(root["providers"]["llm"]["l"]["apiKey"], "llm-secret");
    }
}
