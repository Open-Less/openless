use super::*;
use openless_core::cloud_sync_e2ee_documents::registry::{
    credential_accounts, public_credential_account, public_credential_value_safe,
};
use std::collections::BTreeMap;

impl HarmonyCredentials {
    pub(crate) fn begin_sync_edit(&self) -> Result<Option<MutationPermit>, BackendError> {
        self.sync_gate
            .lock()
            .map_err(failure)?
            .as_ref()
            .map(|gate| gate.begin_mutation().map_err(failure))
            .transpose()
    }
    pub(super) fn sync_mutation<T: Send + 'static>(
        &self,
        provider: bool,
        task: BoxFuture<'static, Result<T, BackendError>>,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let gate = self
            .sync_gate
            .lock()
            .map(|gate| gate.clone())
            .map_err(failure);
        Box::pin(async move {
            let gate = gate?;
            let permit = if provider {
                gate.map(|gate| gate.begin_mutation().map_err(failure))
                    .transpose()?
            } else {
                None
            };
            let result = task.await;
            // A failed operation may have persisted a partial metadata write, so
            // conservatively advance the coherent capture epoch on either path.
            if let Some(permit) = permit {
                permit.commit(ChangeOrigin::User).map_err(failure)?;
            }
            result
        })
    }
    pub(super) fn verify_sync_permit(&self, permit: &ExclusivePermit) -> Result<(), BackendError> {
        let gate = self.sync_gate.lock().map_err(failure)?;
        if gate.as_ref().is_some_and(|gate| permit.belongs_to(gate)) {
            Ok(())
        } else {
            Err(failure("encrypted sync permit mismatch"))
        }
    }

    pub(super) fn queue_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: Option<SecretValue>,
    ) -> Result<(), BackendError> {
        let key = CredentialKey::new(CredentialNamespace::Application, None, account.as_str())?;
        let mut values = self.values.lock().map_err(failure)?;
        let mut dirty = self.dirty.lock().map_err(failure)?;
        dirty.insert(key.clone(), value.clone());
        if let Some(value) = value {
            values.insert(key, value);
        } else {
            values.remove(&key);
        }
        Ok(())
    }

    pub(super) fn capture_sync_credentials(&self) -> Result<SyncCredentials, BackendError> {
        let metadata = read_metadata(&self.metadata.path)?;
        let omni = self.omni.load().map_err(failure)?;
        let values = self.values.lock().map_err(failure)?;
        let mut snapshot = SyncCredentials {
            channels: Vec::new(),
            credentials: Vec::new(),
        };
        let mut extra_omni: Vec<String> = values
            .keys()
            .filter(|k| k.namespace == CredentialNamespace::Omni)
            .filter_map(|k| k.provider_id.clone())
            .collect();
        let active_omni = metadata.active_provider(ProviderSlot::Omni);
        if !active_omni.is_empty() {
            extra_omni.push(active_omni.clone());
        }
        extra_omni.sort();
        extra_omni.dedup();
        for (namespace, credential_namespace, channels, active) in [
            (
                SyncNamespace::Asr,
                CredentialNamespace::Asr,
                metadata.sync_channels(ChannelKind::Asr),
                metadata.active_provider(ProviderSlot::Asr),
            ),
            (
                SyncNamespace::Llm,
                CredentialNamespace::Llm,
                metadata.sync_channels(ChannelKind::Llm),
                metadata.active_provider(ProviderSlot::Llm),
            ),
            (
                SyncNamespace::Omni,
                CredentialNamespace::Omni,
                omni.list(extra_omni),
                omni.selected(&active_omni).to_owned(),
            ),
        ] {
            for channel in channels {
                let mut accounts = BTreeMap::new();
                let mut configuration = BTreeMap::new();
                for (key, value) in values.iter() {
                    if key.namespace != credential_namespace
                        || !(key.provider_id.as_deref() == Some(&channel.id)
                            || (key.provider_id.is_none() && channel.id == active))
                        || !credential_accounts(namespace).contains(&key.account.as_str())
                    {
                        continue;
                    }
                    let value = value.expose_secret().to_owned();
                    if public_credential_account(namespace, &key.account)
                        && public_credential_value_safe(&key.account, &value)
                        && value.len() <= 4096
                    {
                        configuration.insert(key.account.clone(), value.clone());
                    }
                    accounts.insert(key.account.clone(), value);
                }
                snapshot.channels.push(SyncChannel {
                    id: channel.id.clone(),
                    namespace,
                    provider_type: channel.provider_type,
                    name: channel.name,
                    enabled: channel.enabled,
                    order: channel.order,
                    active: channel.enabled && channel.id == active,
                    configuration,
                });
                snapshot.credentials.push(SyncCredentialRecord {
                    channel_id: channel.id,
                    namespace,
                    accounts,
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

    pub(super) fn restore_sync_credentials(
        &self,
        snapshot: SyncCredentials,
    ) -> Result<(), BackendError> {
        snapshot.validate()?;
        let old = read_metadata(&self.metadata.path)?;
        let mut asr = Vec::new();
        let mut llm = Vec::new();
        let mut omni = Vec::new();
        let mut active_asr = String::new();
        let mut active_llm = String::new();
        let mut active_omni = String::new();
        for channel in snapshot.channels {
            let summary = ChannelSummary {
                id: channel.id.clone(),
                name: channel.name,
                provider_type: channel.provider_type,
                enabled: channel.enabled,
                order: channel.order,
                last_test: None,
            };
            match channel.namespace {
                SyncNamespace::Asr => {
                    if channel.active {
                        active_asr = channel.id;
                    }
                    asr.push(summary);
                }
                SyncNamespace::Llm => {
                    if channel.active {
                        active_llm = channel.id;
                    }
                    llm.push(summary);
                }
                SyncNamespace::Omni => {
                    if channel.active {
                        active_omni = channel.id;
                    }
                    omni.push(summary);
                }
            }
        }
        // Core's durable restore journal owns replay/rollback across metadata and
        // Asset writes; never replace Marketplace or Application key material.
        let metadata = CredentialMetadata::from_parts(
            asr,
            llm,
            active_asr,
            active_llm,
            active_omni.clone(),
            old.revision().saturating_add(1),
        );
        let temporary = self.metadata.path.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_vec(&metadata).map_err(failure)?)
            .map_err(failure)?;
        std::fs::rename(temporary, &self.metadata.path).map_err(failure)?;
        self.omni
            .update(|directory| {
                directory.channels = omni;
                directory.selected = Some(active_omni);
                Ok(())
            })
            .map_err(failure)?;
        let mut values = self.values.lock().map_err(failure)?;
        let mut dirty = self.dirty.lock().map_err(failure)?;
        let removed: Vec<_> = values
            .keys()
            .filter(|k| {
                matches!(
                    k.namespace,
                    CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
                )
            })
            .cloned()
            .collect();
        for key in removed {
            values.remove(&key);
            dirty.insert(key, None);
        }
        for mut record in snapshot.credentials {
            let namespace = match record.namespace {
                SyncNamespace::Asr => CredentialNamespace::Asr,
                SyncNamespace::Llm => CredentialNamespace::Llm,
                SyncNamespace::Omni => CredentialNamespace::Omni,
            };
            for (account, value) in std::mem::take(&mut record.accounts) {
                let key = CredentialKey::new(namespace, Some(record.channel_id.clone()), account)?;
                let value = SecretValue::new(value);
                values.insert(key.clone(), value.clone());
                dirty.insert(key, Some(value));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sync_round_trip_preserves_gapped_disabled_duplicate_orders_and_active_channel() {
        let dir = std::env::temp_dir().join(format!("harmony-channel-order-{}", uuid_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = HarmonyCredentials::new(dir.join("channels.json"));
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&dir).unwrap();
        vault.bind_sync_gate(gate.clone()).unwrap();
        let permit = gate.try_exclusive().unwrap();
        let channels: Vec<_> = [SyncNamespace::Asr, SyncNamespace::Llm, SyncNamespace::Omni].into_iter()
            .flat_map(|namespace| [("disabled", false, 1), ("enabled", true, 9), ("tie", true, 9)].into_iter().map(move |(id, enabled, order)| SyncChannel {
                id: id.into(), namespace, provider_type: if namespace == SyncNamespace::Omni { id.into() } else { "openai".into() }, name: id.into(), enabled, order,
                active: id == "tie", configuration: BTreeMap::new(),
            })).collect();
        let credentials = channels.iter().map(|channel| SyncCredentialRecord {
            channel_id: channel.id.clone(), namespace: channel.namespace, accounts: BTreeMap::new(),
        }).collect();
        let snapshot = SyncCredentials { channels, credentials };
        vault.restore_sync_credentials(snapshot.clone()).unwrap();
        let captured = vault.capture_sync_credentials().unwrap();
        for expected in &snapshot.channels {
            let actual = captured.channels.iter().find(|channel| channel.id == expected.id && channel.namespace == expected.namespace).unwrap();
            assert!(actual == expected);
        }
        drop(permit); drop(vault);
        let cold = HarmonyCredentials::new(dir.join("channels.json"));
        assert!(cold.capture_sync_credentials().unwrap().channels == captured.channels);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn provider_snapshot_restores_real_secrets_but_never_exports_account_or_wrapping_keys() {
        let dir = std::env::temp_dir().join(format!("harmony-sync-provider-{}", uuid_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = HarmonyCredentials::new(dir.join("channels.json"));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let metadata = CredentialMetadata::from_parts(
            Vec::new(),
            vec![ChannelSummary {
                id: "fixture-openai".into(),
                provider_type: "openai".into(),
                name: "Fixture".into(),
                enabled: true,
                order: 0,
                last_test: None,
            }],
            "",
            "fixture-openai",
            "",
            1,
        );
        rt.block_on(vault.metadata.save_metadata(metadata)).unwrap();
        // Legacy unscoped provider slots must be captured for the active channel.
        vault
            .hydrate(
                CredentialKey::new(CredentialNamespace::Llm, None, "ark.api_key").unwrap(),
                SecretValue::new("provider-secret"),
            )
            .unwrap();
        let oauth = CredentialKey::new(
            CredentialNamespace::Marketplace,
            None,
            openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
        )
        .unwrap();
        vault
            .hydrate(oauth.clone(), SecretValue::new("oauth-secret"))
            .unwrap();
        let snapshot = vault.capture_sync_credentials().unwrap();
        assert_eq!(snapshot.credentials.len(), 1);
        assert_eq!(
            snapshot.credentials[0].accounts["ark.api_key"],
            "provider-secret"
        );
        assert!(
            snapshot.channels[0].configuration.is_empty(),
            "provider keys are never public channel metadata"
        );
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&dir).unwrap();
        vault.bind_sync_gate(gate.clone()).unwrap();
        let permit = gate.try_exclusive().unwrap();
        let provider = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("fixture-openai".into()),
            "ark.api_key",
        )
        .unwrap();
        assert!(
            rt.block_on(vault.write(provider.clone(), SecretValue::new("must-not-write")))
                .is_err(),
            "restore barrier must fence ordinary key writes"
        );
        rt.block_on(vault.replace_sync_credentials(snapshot, &permit))
            .unwrap();
        assert_eq!(
            rt.block_on(vault.read(provider.clone()))
                .unwrap()
                .unwrap()
                .expose_secret(),
            "provider-secret"
        );
        assert_eq!(
            rt.block_on(vault.read(oauth))
                .unwrap()
                .unwrap()
                .expose_secret(),
            "oauth-secret"
        );
        drop(permit);
        let before = gate.generation().unwrap();
        rt.block_on(vault.write(provider, SecretValue::new("new-provider-secret")))
            .unwrap();
        assert_ne!(
            gate.generation().unwrap(),
            before,
            "provider edits must wake automatic encrypted sync"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn acknowledging_an_asset_image_never_drops_newer_background_key_writes() {
        let dir = std::env::temp_dir().join(format!("harmony-sync-ack-{}", uuid_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = HarmonyCredentials::new(dir.join("channels.json"));
        let account =
            SyncSecretAccount::new(format!("cloud-sync.e2ee.key.{}", "b".repeat(64))).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(vault.write_sync_secret(account.clone(), SecretValue::new("first")))
            .unwrap();
        let saved = vault.dirty_records().unwrap();
        rt.block_on(vault.write_sync_secret(account.clone(), SecretValue::new("second")))
            .unwrap();
        vault.acknowledge_dirty(&saved).unwrap();
        assert_eq!(vault.dirty_records().unwrap().as_array().unwrap().len(), 1);
        let latest = vault.dirty_records().unwrap();
        vault.acknowledge_dirty(&latest).unwrap();
        assert_eq!(vault.dirty_records().unwrap(), serde_json::json!([]));
        assert_eq!(
            rt.block_on(vault.read_sync_secret(account))
                .unwrap()
                .unwrap()
                .expose_secret(),
            "second"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sync_secrets_use_asset_queue_and_provider_capture_excludes_them() {
        let dir = std::env::temp_dir().join(format!("harmony-sync-vault-{}", uuid_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = HarmonyCredentials::new(dir.join("channels.json"));
        let account =
            SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(vault.write_sync_secret(account.clone(), SecretValue::new("wrapping-secret")))
            .unwrap();
        assert_eq!(
            rt.block_on(vault.read_sync_secret(account.clone()))
                .unwrap()
                .unwrap()
                .expose_secret(),
            "wrapping-secret"
        );
        assert!(vault
            .dirty_records()
            .unwrap()
            .to_string()
            .contains(account.as_str()));
        let captured = vault.capture_sync_credentials().unwrap();
        assert!(captured
            .credentials
            .iter()
            .all(|v| !v.accounts.values().any(|v| v == "wrapping-secret")));
        rt.block_on(vault.remove_sync_secret(account.clone()))
            .unwrap();
        assert!(rt
            .block_on(vault.read_sync_secret(account))
            .unwrap()
            .is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn uuid_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }
}
