//! Provider restores switch one durable pointer. A failed candidate is never
//! visible to ordinary reads or mixed into a later export. The inactive set
//! names either an interrupted candidate or the previous, now retired wallet.

use super::*;
use openless_core::credentials::{SyncChannel, SyncCredentials, SyncNamespace};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Inactive {
    generation: Option<Uuid>,
    keys: Vec<CredentialKey>,
}

impl LinuxCredentialStore {
    #[cfg(test)]
    pub(super) fn restore(
        &self,
        snapshot: SyncCredentials,
        wallet: &impl Wallet,
    ) -> Result<(), BackendError> {
        self.restore_with_permit(snapshot, wallet, None)
    }

    pub(super) fn restore_with_permit(
        &self,
        snapshot: SyncCredentials,
        wallet: &impl Wallet,
        permit: Option<&openless_core::credentials::ExclusivePermit>,
    ) -> Result<(), BackendError> {
        if let Some(permit) = permit {
            self.sync_gate.require_exclusive(permit)?;
        } else if self.sync_gate.current().is_some() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "Linux credential restore requires an exclusive sync permit",
            ));
        }
        snapshot.validate()?;
        let mut entries = Vec::new();
        for record in &snapshot.credentials {
            for (account, value) in &record.accounts {
                let key = CredentialKey::new(
                    credential_namespace(record.namespace),
                    Some(record.channel_id.clone()),
                    account,
                )?;
                entries.push((key, value));
            }
        }
        let _writer = self.wallet_transaction()?;
        if permit.is_none() && self.sync_gate.current().is_some() {
            return Err(busy());
        }
        let before = self.snapshot()?;
        if before
            .uncertain_keys
            .iter()
            .any(|pending| sync_key(&pending.key))
        {
            return Err(transactions::unknown());
        }
        // Retry only under an explicit restore. Never grow an unbounded
        // journal or perform unsolicited wallet I/O at app launch.
        self.remove_inactive(wallet)?;
        let generation = Some(Uuid::new_v4());
        let revision = before.metadata.revision();
        let next_revision = revision.checked_add(1).ok_or_else(busy)?;
        let metadata = RestoredChannels::new(snapshot.channels, next_revision);
        let keys: Vec<_> = entries.iter().map(|(key, _)| key.clone()).collect();
        self.update_metadata(|state| {
            if state.metadata.revision() != revision || state.provider_generation == generation {
                return Err(busy());
            }
            state.inactive = Some(Inactive {
                generation,
                keys: keys.clone(),
            });
            Ok(())
        })?;
        for (key, value) in &entries {
            let address = WalletKey { key, generation };
            let secret = SecretValue::new(value.as_str());
            wallet.write_key(address, Some(&secret))?;
            if wallet.read_key(address)?.as_ref() != Some(&secret) {
                return Err(transactions::unknown());
            }
        }
        self.update_metadata(|state| {
            if state.metadata.revision() != revision {
                return Err(busy());
            }
            let old_keys: Vec<_> = state
                .keys
                .iter()
                .filter(|key| sync_key(key))
                .cloned()
                .collect();
            state.inactive = (!old_keys.is_empty()).then_some(Inactive {
                generation: state.provider_generation,
                keys: old_keys,
            });
            state.keys.retain(|key| !sync_key(key));
            state.keys.extend(keys);
            state.provider_generation = generation;
            state.metadata = metadata.providers;
            state.omni_channels = metadata.omni;
            state.channel_configuration = metadata.configuration;
            Ok(())
        })?;
        // The new snapshot is committed. Reporting cleanup as a failed
        // restore could make the caller roll back unrelated local data.
        if let Err(error) = self.remove_inactive(wallet) {
            log::warn!("Retired wallet cleanup deferred ({:?})", error.code);
        }
        Ok(())
    }

    /// Called only under wallet_writer. These are exact physical addresses,
    /// never active-provider lookups (in particular, never unscoped Omni).
    fn remove_inactive(&self, wallet: &impl Wallet) -> Result<(), BackendError> {
        let state = self.snapshot()?;
        let Some(inactive) = &state.inactive else {
            return Ok(());
        };
        if inactive.generation == state.provider_generation
            || inactive.keys.iter().any(|key| !sync_key(key))
        {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "Invalid inactive wallet metadata. No credentials were removed.",
            ));
        }
        // A previous attempt could have renamed the file but failed its
        // directory fsync. Confirm the active pointer before retiring keys.
        std::fs::File::open(
            self.metadata_path
                .parent()
                .ok_or_else(transactions::unknown)?,
        )
        .and_then(|parent| parent.sync_all())
        .map_err(|_| transactions::unknown())?;
        for key in &inactive.keys {
            let address = WalletKey {
                key,
                generation: inactive.generation,
            };
            // Deleting an absent key is idempotent on all supported backends.
            // A retired ciphertext need not still be decryptable.
            wallet.write_key(address, None)?;
        }
        self.update_metadata(|state| {
            state.inactive = None;
            Ok(())
        })
    }
}

struct RestoredChannels {
    providers: CredentialMetadata,
    omni: Vec<StoredOmniChannel>,
    configuration: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl RestoredChannels {
    fn new(channels: Vec<SyncChannel>, revision: u64) -> Self {
        let mut asr = Vec::new();
        let mut llm = Vec::new();
        let mut omni = Vec::new();
        let mut active = std::collections::HashMap::new();
        let mut configuration = std::collections::BTreeMap::new();
        for channel in channels {
            if channel.active {
                active.insert(channel.namespace.as_str(), channel.id.clone());
            }
            if !channel.configuration.is_empty() {
                configuration.insert(
                    format!("{}:{}", channel.namespace.as_str(), channel.id),
                    channel.configuration,
                );
            }
            if channel.namespace == SyncNamespace::Omni {
                omni.push(StoredOmniChannel {
                    id: channel.id,
                    provider_type: channel.provider_type,
                    name: channel.name,
                    enabled: channel.enabled,
                    order: channel.order,
                });
            } else {
                let target = if channel.namespace == SyncNamespace::Asr {
                    &mut asr
                } else {
                    &mut llm
                };
                target.push(ChannelSummary {
                    id: channel.id,
                    name: channel.name,
                    provider_type: channel.provider_type,
                    enabled: channel.enabled,
                    order: channel.order,
                    last_test: None,
                });
            }
        }
        Self {
            providers: CredentialMetadata::from_parts(
                asr,
                llm,
                active.remove("asr").unwrap_or_default(),
                active.remove("llm").unwrap_or_default(),
                active.remove("omni").unwrap_or_default(),
                revision,
            ),
            omni,
            configuration,
        }
    }
}

#[cfg(test)]
mod tests;
