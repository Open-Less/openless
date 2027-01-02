//! Keep device-local choices and handles outside portable documents.
use super::*;
use openless_providers_contract::*;
use openless_values::{ChannelId, Revision};
use serde_json::json;

pub(super) fn outgoing(id: &str, mut value: Value) -> Db<Value> {
    match id {
        "preferences" => return Ok(json!([value[1], value[3], value[4]])),
        "knowledge" => {
            value["rules"] = json!([]);
            value["categories"] = json!([]);
            value["memberships"] = json!([]);
            value["unassigned"] = json!([]);
            value["suggestionRecords"] = json!({});
            value["suggestions"] = json!([]);
        }
        _ if id.starts_with("record/") => value["audio"] = Value::Null,
        _ => {}
    }
    Ok(value)
}

pub(super) fn incoming(db: &Connection, id: &str, bytes: &[u8]) -> Db<Vec<u8>> {
    let mut value: Value = serde_json::from_slice(bytes)?;
    match id {
        "preferences" => {
            let old = fetch(db, id)?.unwrap_or_else(|| json!([0, "system", false, false, null, 0]));
            let (language, voice, translation): (String, bool, Option<String>) = parse(&value)?;
            let rev = parse::<u64>(&old[0])?
                .checked_add(1)
                .ok_or(Failure::Invalid)?;
            value = old;
            let row = value
                .as_array_mut()
                .filter(|row| row.len() >= 6)
                .ok_or(Failure::Invalid)?;
            row[0] = rev.into();
            row[1] = language.into();
            row[3] = voice.into();
            row[4] = json!(translation);
        }
        "knowledge" => {
            if !value.is_object() {
                return Err(Failure::Invalid);
            }
            let old = fetch(db, id)?.unwrap_or_default();
            let mut rules = old["rules"].as_array().cloned().unwrap_or_default();
            let styles = value["styles"].as_array().ok_or(Failure::Invalid)?;
            rules.retain(|r| styles.iter().any(|s| s[0] == r[3]));
            let mut groups = old["categories"].as_array().cloned().unwrap_or_default();
            for group in &mut groups {
                if !styles.iter().any(|s| s[0] == group[2]) {
                    group[2] = Value::Null;
                }
            }
            value["categories"] = Value::Array(groups);
            value["unassigned"] = old.get("unassigned").cloned().unwrap_or_else(|| json!([]));
            value["memberships"] = old.get("memberships").cloned().unwrap_or_else(|| json!([]));
            value["suggestionRecords"] = old
                .get("suggestionRecords")
                .cloned()
                .unwrap_or_else(|| json!({}));
            value["rules"] = Value::Array(rules);
            value["suggestions"] = old.get("suggestions").cloned().unwrap_or_else(|| json!([]));
        }
        _ if id.starts_with("record/") => {
            if !value.is_object() {
                return Err(Failure::Invalid);
            }
            let prior = fetch(db, id)?.unwrap_or_default();
            value["audio"] = prior["audio"].clone();
            history::markers::retain_local(db, id, &prior, &mut value)?;
        }
        _ => {}
    }
    Ok(serde_json::to_vec(&value)?)
}

// The encrypted outbox contains portable provider keys. Local rows store only
// protected references. Read keys outside SQL, then commit the snapshot atomically.
pub(super) async fn channels(
    store: &Storage,
    c: &ProviderConfiguration,
) -> Result<Vec<u8>, CredentialError> {
    let doc = documents::encode_channels(c).map_err(|_| CredentialError::Conflict)?;
    let mut cloud = Vec::new();
    for (channel, row) in c.channels.iter().zip(doc[3].as_array().unwrap()) {
        let ChannelTarget::Cloud(target) = &channel.target else {
            continue;
        };
        let mut row = row.clone();
        row[5]["credential"] = if let Some(reference) = &target.credential
            && !target.service.is_oauth()
            && reference.account_channel().is_none()
        {
            let secret = (store.read_provider)(channel.id, reference.clone()).await?;
            json!(secret.0)
        } else {
            Value::Null
        };
        cloud.push(row)
    }
    serde_json::to_vec(&json!([doc[1], cloud])).map_err(|_| CredentialError::Unavailable)
}

pub(super) fn save_channels(
    db: &Connection,
    c: &ProviderConfiguration,
    cipher: &XChaCha20Poly1305,
    portable: &[u8],
) -> Db<()> {
    documents::put_channels(db, c)?;
    let data = serde_json::to_vec(&[Some(portable)])?;
    let protected = replica::encrypt(cipher, b"credential/channels", &data)?;
    replica::enqueue(db, "channels", protected)
}

fn split(bytes: &[u8]) -> Db<(Value, Vec<(ChannelId, ProtectedInput)>)> {
    let (pipeline, mut rows): (u8, Vec<Value>) = serde_json::from_slice(bytes)?;
    let mut inputs = Vec::new();
    for row in &mut rows {
        let id = ChannelId(parse(&row[0])?);
        let target = row
            .get_mut(5)
            .and_then(Value::as_object_mut)
            .ok_or(Failure::Invalid)?;
        if target.contains_key("local") {
            return Err(Failure::Invalid);
        }
        if let Some(value) = target.remove("credential").filter(|k| !k.is_null()) {
            let service = ServiceId(parse(target.get("service").ok_or(Failure::Invalid)?)?);
            if service.is_oauth() {
                return Err(Failure::Invalid);
            }
            inputs.push((id, ProtectedInput(parse(&value)?)));
        }
    }
    let value = json!([0, pipeline, false, rows]);
    let config = documents::decode_channels(&value)?;
    documents::encode_channels(&config)?;
    Ok((value, inputs))
}

// Never transfer a remote vault reference. Keep the encrypted import pending
// across restarts until the native vault has confirmed all writes, including rotations after the original migration.
pub(super) fn stage_channels(db: &Connection, bytes: Option<&[u8]>, encrypted: &[u8]) -> Db<()> {
    if let Some(bytes) = bytes {
        split(bytes)?;
    }
    db.execute("UPDATE profile SET channel_import=?", [encrypted])?;
    Ok(())
}

impl Storage {
    pub(super) async fn import_channels(&self) -> Result<ProviderConfiguration, ChannelStoreError> {
        let _guard = self.channel_writer.lock().await;
        let unavailable = ChannelStoreError::Unavailable;
        let (current, pending) = self
            .read_db(|db| {
                Ok((
                    documents::channels(db)?,
                    db.query_row("SELECT channel_import FROM profile", [], |r| {
                        r.get::<_, Option<Vec<u8>>>(0)
                    })?,
                ))
            })
            .map_err(|_| unavailable)?;
        let Some(blob) = pending else {
            return Ok(current);
        };
        let wire = self
            .unpack(2, "channels", &blob)
            .map_err(|_| unavailable)?
            .pop()
            .ok_or(unavailable)?;
        let mut staged = Vec::new();
        let imported = async {
            let mut next = if let Some(bytes) = wire {
                let (doc, inputs) = split(&bytes).map_err(|_| unavailable)?;
                let mut config = documents::decode_channels(&doc).map_err(|_| unavailable)?;
                // Reattach only this device's registration for this exact account
                // provider and channel, never a peer's identity or an API key.
                for channel in &mut config.channels {
                    let ChannelTarget::Cloud(target) = &mut channel.target else {
                        continue;
                    };
                    if !target.service.is_oauth() {
                        continue;
                    }
                    target.credential = current.channels.iter().find_map(|local| {
                        let ChannelTarget::Cloud(own) = &local.target else {
                            return None;
                        };
                        let reference = own.credential.as_ref()?;
                        (local.id == channel.id
                            && local.role == channel.role
                            && own.endpoint == target.endpoint
                            && own.service == target.service
                            && reference.account_channel() == Some(local.id))
                        .then(|| reference.clone())
                    });
                }
                for (id, secret) in inputs {
                    let reference = self
                        .vault
                        .stage(SecretPurpose::Provider(id), secret)
                        .await
                        .map_err(|_| unavailable)?;
                    staged.push(reference.clone());
                    let target = &mut config
                        .channels
                        .iter_mut()
                        .find(|c| c.id == id)
                        .ok_or(unavailable)?
                        .target;
                    let ChannelTarget::Cloud(target) = target else {
                        return Err(unavailable);
                    };
                    target.credential = Some(reference);
                }
                config
            } else {
                ProviderConfiguration {
                    channels: vec![],
                    ..current.clone()
                }
            };
            next.revision = Revision(current.revision.0.checked_add(1).ok_or(unavailable)?);
            next.local_asr_backup = current.local_asr_backup;
            next.channels.extend(
                current
                    .channels
                    .into_iter()
                    .filter(|c| matches!(c.target, ChannelTarget::LocalAsr { .. })),
            );
            self.write_db(|db| {
                if db.execute(
                    "UPDATE profile SET channel_import=NULL WHERE channel_import=?",
                    [blob],
                )? != 1
                {
                    return Err(Failure::Invalid);
                }
                documents::put_channels(db, &next)
            })
            .map_err(|_| unavailable)?;
            Ok(next)
        }
        .await;
        if imported.is_err() {
            for candidate in staged {
                let _ = self.vault.remove(candidate).await;
            }
        }
        imported
    }
}
