use super::*;
use openless_core::local_documents::registry::credential_accounts;
use std::collections::{BTreeMap, BTreeSet};

fn native(ns: SyncNamespace) -> CredentialNamespace {
    match ns {
        SyncNamespace::Asr => CredentialNamespace::Asr,
        SyncNamespace::Llm => CredentialNamespace::Llm,
        SyncNamespace::Omni => CredentialNamespace::Omni,
    }
}

impl HarmonyCredentials {
    pub(super) fn check(&self, permit: &ExclusivePermit) -> Result<(), BackendError> {
        if !self
            .gate
            .lock()
            .map_err(failure)?
            .as_ref()
            .is_some_and(|gate| permit.belongs_to(gate))
        {
            return Err(failure("invalid sync permit"));
        }
        Ok(())
    }

    pub(super) fn snapshot(&self) -> Result<SyncCredentials, BackendError> {
        let values = self.values.lock().map_err(failure)?;
        let metadata = read_metadata(&self.metadata.path)?;
        let mut channels = Vec::new();
        for (kind, namespace, slot) in [
            (ChannelKind::Asr, SyncNamespace::Asr, ProviderSlot::Asr),
            (ChannelKind::Llm, SyncNamespace::Llm, ProviderSlot::Llm),
        ] {
            let active = metadata.selected_provider(slot);
            for ch in metadata.raw_channels(kind) {
                channels.push(SyncChannel {
                    id: ch.id.clone(),
                    namespace,
                    provider_type: ch.provider_type.clone(),
                    name: ch.name.clone(),
                    enabled: ch.enabled,
                    order: ch.order,
                    active: ch.enabled && ch.id == active,
                    configuration: BTreeMap::new(),
                });
            }
        }
        let active = metadata.active_provider(ProviderSlot::Omni);
        let mut ids: BTreeSet<_> = values
            .keys()
            .filter(|k| k.namespace == CredentialNamespace::Omni)
            .filter_map(|k| k.provider_id.clone())
            .collect();
        if !active.is_empty() {
            ids.insert(active.clone());
        }
        let omni = self.metadata.omni()?;
        ids.extend(omni.iter().map(|c| c.id.clone()));
        for (i, id) in ids.into_iter().enumerate() {
            let prior = omni.iter().find(|c| c.id == id);
            let enabled = prior.is_none_or(|c| c.enabled);
            channels.push(SyncChannel {
                id: id.clone(),
                namespace: SyncNamespace::Omni,
                provider_type: id.clone(),
                name: prior.map(|c| c.name.clone()).unwrap_or_default(),
                enabled,
                order: prior.map_or(i as u32, |c| c.order),
                active: enabled && id == active,
                configuration: BTreeMap::new(),
            });
        }
        channels.sort_by(|a, b| (a.namespace, a.order, &a.id).cmp(&(b.namespace, b.order, &b.id)));
        let mut credentials = Vec::new();
        for c in &channels {
            let mut accounts = BTreeMap::new();
            for &account in credential_accounts(c.namespace) {
                let key = CredentialKey::new(native(c.namespace), Some(c.id.clone()), account)?;
                if let Some(value) = values.get(&key) {
                    accounts.insert(account.to_owned(), value.expose_secret().to_owned());
                }
            }
            credentials.push(SyncCredentialRecord {
                namespace: c.namespace,
                channel_id: c.id.clone(),
                accounts,
            });
        }
        credentials.sort_by(|a, b| (a.namespace, &a.channel_id).cmp(&(b.namespace, &b.channel_id)));
        let result = SyncCredentials {
            channels,
            credentials,
        };
        result.validate()?;
        Ok(result)
    }
    pub(super) fn replace(
        &self,
        snapshot: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> Result<(), BackendError> {
        self.check(permit)?;
        snapshot.validate()?;
        let mut values = self.values.lock().map_err(failure)?;
        let mut dirty = self.dirty.lock().map_err(failure)?;
        let revision = read_metadata(&self.metadata.path)?
            .revision()
            .checked_add(1)
            .ok_or_else(|| failure("revision overflow"))?;
        let mut next = values.clone();
        next.retain(|k, _| {
            !matches!(
                k.namespace,
                CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
            )
        });
        let mut asr = Vec::new();
        let mut llm = Vec::new();
        let mut omni = Vec::new();
        let mut active = BTreeMap::new();
        for c in &snapshot.channels {
            let list = match c.namespace {
                SyncNamespace::Asr => &mut asr,
                SyncNamespace::Llm => &mut llm,
                SyncNamespace::Omni => &mut omni,
            };
            list.push(ChannelSummary {
                id: c.id.clone(),
                name: c.name.clone(),
                provider_type: c.provider_type.clone(),
                enabled: c.enabled,
                order: c.order,
                last_test: None,
            });
            if c.active {
                active.insert(c.namespace, c.id.clone());
            }
            let record = snapshot
                .credentials
                .iter()
                .find(|r| r.namespace == c.namespace && r.channel_id == c.id);
            for (name, value) in c
                .configuration
                .iter()
                .chain(record.into_iter().flat_map(|r| &r.accounts))
            {
                next.insert(
                    CredentialKey::new(native(c.namespace), Some(c.id.clone()), name)?,
                    SecretValue::new(value),
                );
            }
        }
        let meta = CredentialMetadata::from_parts(
            asr,
            llm,
            active.remove(&SyncNamespace::Asr).unwrap_or_default(),
            active.remove(&SyncNamespace::Llm).unwrap_or_default(),
            active.remove(&SyncNamespace::Omni).unwrap_or_default(),
            revision,
        );
        self.metadata.save(meta, &omni)?;
        for key in values.keys().filter(|k| !next.contains_key(*k)) {
            dirty.insert(key.clone(), None);
        }
        for (key, value) in &next {
            if values
                .get(key)
                .is_none_or(|old| old.expose_secret() != value.expose_secret())
            {
                dirty.insert(key.clone(), Some(value.clone()));
            }
        }
        *values = next;
        Ok(())
    }
}

impl DiskMetadata {
    pub(super) fn omni(&self) -> Result<Vec<ChannelSummary>, BackendError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(failure(e)),
        };
        let mut root: serde_json::Value = serde_json::from_slice(&bytes).map_err(failure)?;
        if root["omniChannels"].is_null() {
            return Ok(vec![]);
        }
        serde_json::from_value(root["omniChannels"].take()).map_err(failure)
    }
    pub(super) fn save(
        &self,
        meta: CredentialMetadata,
        omni: &[ChannelSummary],
    ) -> Result<(), BackendError> {
        let mut root = serde_json::to_value(meta).map_err(failure)?;
        root["omniChannels"] = serde_json::json!(omni);
        let temp = self.path.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec(&root).map_err(failure)?).map_err(failure)?;
        std::fs::rename(temp, &self.path).map_err(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_rejects_foreign_permits_and_keeps_assets_out_of_metadata() {
        openless_adapters_storage::filesystem::install();
        let dir = std::env::temp_dir().join(format!(
            "harmony-restore-{}",
            openless_core::SessionId::new()
        ));
        let gate = openless_core::local_store::gate::open_for_data_dir(&dir).unwrap();
        let other =
            openless_core::local_store::gate::open_for_data_dir(&dir.join("other")).unwrap();
        let store = HarmonyCredentials::new(dir.join("channels.json"));
        store.bind_sync_gate(gate.clone()).unwrap();
        let snapshot = SyncCredentials {
            channels: vec![SyncChannel {
                id: "example".into(),
                namespace: SyncNamespace::Omni,
                provider_type: "example".into(),
                name: "Example".into(),
                enabled: true,
                order: 4,
                active: true,
                configuration: BTreeMap::new(),
            }],
            credentials: vec![SyncCredentialRecord {
                namespace: SyncNamespace::Omni,
                channel_id: "example".into(),
                accounts: BTreeMap::from([("omni.api_key".into(), "fixture-only".into())]),
            }],
        };
        assert!(store
            .replace(snapshot.clone(), &other.try_exclusive().unwrap())
            .is_err());
        let permit = gate.try_exclusive().unwrap();
        store.replace(snapshot.clone(), &permit).unwrap();
        assert_eq!(store.snapshot().unwrap(), snapshot);
        assert!(!std::fs::read_to_string(dir.join("channels.json"))
            .unwrap()
            .contains("fixture-only"));
        assert_eq!(store.dirty_records().unwrap()[0]["account"], "omni.api_key");
        let key = CredentialKey::new(
            CredentialNamespace::Omni,
            Some("example".into()),
            "omni.api_key",
        )
        .unwrap();
        assert!(tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(store.remove(key))
            .is_err());
        drop(permit);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
