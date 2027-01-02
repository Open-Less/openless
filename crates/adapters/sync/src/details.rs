use super::*;
use openless_values::WallTimestamp;

pub(super) fn now() -> Result<WallTimestamp, SyncError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| d.as_millis().try_into().ok())
        .map(WallTimestamp)
        .ok_or(SyncError::Storage)
}

pub(super) fn config(settings: SyncSettings) -> Option<SyncConfig> {
    match settings {
        SyncSettings::Disconnected => None,
        SyncSettings::Accepted(Consent(proposal)) | SyncSettings::Pending(proposal) => {
            Some(proposal.config)
        }
    }
}

impl<F: Directories> SyncAdapter<F> {
    pub(super) async fn local_details(&self) -> Result<SyncDetails, SyncError> {
        let (revision, settings) = self.preferences.load().await?;
        let accepted =
            matches!(&settings,SyncSettings::Accepted(c) if c.0.disclosure==self.disclosure);
        let mut result = SyncDetails {
            config: config(settings),
            ..Default::default()
        };
        let official = matches!(
            result.config.as_ref().map(|c| &c.destination),
            Some(Destination::Official)
        );
        if result.config.is_none() || official {
            result.account = self.factory.account().await?;
            result.login_required = official && result.account.is_none();
        }
        let Some(config) = result.config.as_ref() else {
            result.cleanup_pending = self.device.exists().await?;
            return Ok(result);
        };
        if !accepted {
            return Ok(result);
        }
        if self.device.exists().await? {
            result.binding = Some(SyncBinding {
                revision,
                generation: self.data.head(&config.scopes)?.generation,
            });
        }
        (result.passphrase_required, result.locked) = self.device.protection().await?;
        if result.locked {
            return Ok(result);
        }
        let Some(actor) = Device::load(&self.device, &config.destination).await? else {
            return Ok(result);
        };
        let ledger = self.ledger(&config.scopes);
        let generation = ledger.generation().map_err(error)?;
        let me = actor.keys.id.as_str();
        result.current_device = members(std::iter::once(me))?.into_keys().next();
        result.device_fingerprint = Some(me.to_owned());
        result.vault_fingerprint = Some(actor.address.root.clone());
        if let Some(a) = ledger.anchor().map_err(error)? {
            let file = Tip::locator(&a.head).map_err(protocol_error)?;
            let epoch =
                Epoch::read(&actor.address, &actor.keys, file, a.grants).map_err(protocol_error)?;
            Tip::open(&actor.address, &epoch, &a.head).map_err(protocol_error)?;
            result.devices = members(epoch.member_ids().filter(|id| *id != actor.address.root))?
                .into_iter()
                .map(|(id, fp)| SyncDevice {
                    id,
                    fingerprint: fp.to_owned(),
                })
                .collect();
        }
        result.conflict_count = self.data.conflicts(&config.scopes)?.len() as u64;
        result.pending_changes = self.data.pending_count(&config.scopes)?;
        result.last_synced_at = self.data.head(&config.scopes)?.last_synced_at;
        if generation != ledger.generation().map_err(error)?
            || revision != self.preferences.load().await?.0
        {
            return Err(SyncError::Busy);
        }
        Ok(result)
    }
}
