use super::*;

pub(super) fn github(key: &CredentialKey) -> bool {
    key.namespace == CredentialNamespace::Marketplace
        && key.provider_id.is_none()
        && key.account == openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
}

impl Storage {
    pub(super) fn replace(
        &self,
        snapshot: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> Result<(), BackendError> {
        snapshot.validate()?;
        let gate = self
            .gate
            .lock()
            .map_err(|_| failure())?
            .clone()
            .ok_or_else(failure)?;
        if !permit.belongs_to(&gate) {
            return Err(invalid());
        }
        let mut state = self.operation.lock().map_err(|_| failure())?;
        let _lock = self.disk.lock_exclusive()?;
        let mut root = match self.read_resolved()? {
            Some(v) => {
                self.complete_migration(&v)?;
                v.root
            }
            None => default_root()?,
        };
        if export_sync_credentials_root(&root.0)? == snapshot {
            return Ok(());
        }
        restore_channels(&mut root.0, &snapshot)?;
        validate_root(&root.0)?;
        let plaintext =
            zeroize::Zeroizing::new(serde_json::to_vec(&root.0).map_err(|_| failure())?);
        let mut changed = false;
        if let Err(err) = self.disk.persist(&plaintext, &[], &mut changed) {
            if changed {
                *state = CommitState::Uncertain;
                return Err(uncertain_commit_error());
            }
            return Err(err);
        }
        *state = CommitState::Ready;
        Ok(())
    }
}

fn restore_channels(root: &mut Value, snapshot: &SyncCredentials) -> Result<(), BackendError> {
    let revision = metadata(root)?
        .revision()
        .checked_add(1)
        .ok_or_else(invalid)?;
    let mut next = default_root()?;
    next.0["active"] = json!({"asr":"","llm":""});
    next.0["omni"]["active"] = json!("");
    for channel in &snapshot.channels {
        let id = &channel.id;
        let group = channel.namespace.as_str();
        let ns = match channel.namespace {
            SyncNamespace::Asr => CredentialNamespace::Asr,
            SyncNamespace::Llm => CredentialNamespace::Llm,
            SyncNamespace::Omni => CredentialNamespace::Omni,
        };
        let entry = json!({"providerType":channel.provider_type,"displayName":channel.name,"enabled":channel.enabled,"order":channel.order});
        if ns == CredentialNamespace::Omni {
            next.0["omni"]["providers"][id] = entry;
            if channel.active {
                next.0["omni"]["active"] = json!(id);
            }
        } else {
            next.0["providers"][group][id] = entry;
            if channel.active {
                next.0["active"][group] = json!(id);
            }
        }
        let accounts = snapshot
            .credentials
            .iter()
            .find(|c| c.namespace == channel.namespace && c.channel_id == *id);
        for (name, value) in channel
            .configuration
            .iter()
            .chain(accounts.into_iter().flat_map(|c| &c.accounts))
        {
            let key = CredentialKey::new(ns, Some(id.clone()), name)?;
            write_key(&mut next.0, &key, Some(value))?;
        }
    }
    for field in ["active", "providers", "omni"] {
        drop(Root(std::mem::replace(
            &mut root[field],
            next.0[field].take(),
        )));
    }
    root["metadata_revision"] = json!(revision);
    Ok(())
}
