//! Sync export/restore projections, `SyncWriteGate` coordination, and E2EE
//! local sync secret management.

use std::collections::BTreeMap;
use std::sync::Arc;

use openless_core::cloud_sync_e2ee_documents::registry::{
    credential_accounts, public_credential_account, public_credential_value_safe,
};
use openless_core::cloud_sync_e2ee_documents::DocumentError;
use openless_core::credentials::{
    ChangeOrigin, ChannelKind, ChannelSummary, CredentialKey, CredentialMetadata,
    CredentialNamespace, ExclusivePermit, ProviderSlot, SecretValue, SyncChannel,
    SyncCredentialRecord, SyncCredentials, SyncNamespace, SyncSecretAccount, SyncWriteGate,
};
use openless_core::errors::{BackendError, BackendErrorCode};
use zeroize::Zeroizing;

use super::document::{
    is_foreign_local_asr_channel, normalize_local_asr_channels, upsert_value, zeroize_json_value,
    StoredOmniChannelRecord, VaultDocument,
};
use super::vault::VaultInner;
use super::{
    APPLE_SPEECH_CHANNEL_ID, APPLE_SPEECH_PROVIDER_TYPE, IOS_SENSEVOICE_CHANNEL_ID,
    IOS_SENSEVOICE_PROVIDER_TYPE,
};

pub(super) fn gate_mutation_error(err: DocumentError) -> BackendError {
    match err {
        DocumentError::SourceChanged | DocumentError::RuntimeBusy => {
            BackendError::new(BackendErrorCode::Busy, "sync restore is active").retryable(true)
        }
        DocumentError::RecoveryRequired | DocumentError::JournalUnavailable => {
            BackendError::new(BackendErrorCode::OutcomeUnknown, err.to_string())
        }
        _ => BackendError::new(BackendErrorCode::InvalidState, err.to_string()),
    }
}

pub(super) fn verify_exclusive_permit(
    gate: Option<&Arc<SyncWriteGate>>,
    permit: &ExclusivePermit,
) -> Result<(), BackendError> {
    if let Some(gate) = gate {
        if !permit.belongs_to(gate) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "credential sync permit belongs to a different gate",
            ));
        }
    }
    Ok(())
}

/// Runs a vault mutation coordinated with `SyncWriteGate` when bound.
///
/// - No-op mutations (`changed == false`) call `abort_unmodified()` without
///   bumping sync generation.
/// - Guaranteed-unchanged failures call `abort_unmodified()`.
/// - `OutcomeUnknown` failures deliberately drop the permit unfinished so
///   `SyncWriteGate` fences sync until verified reconciliation.
pub(super) fn run_gated_update<T>(
    vault: &VaultInner,
    gate: Option<Arc<SyncWriteGate>>,
    origin: ChangeOrigin,
    mutate: impl FnOnce(&mut VaultDocument) -> Result<(T, bool), BackendError>,
) -> Result<T, BackendError> {
    let permit = match gate {
        Some(gate) => match gate.begin_mutation() {
            Ok(permit) => Some(permit),
            // An unavailable sync journal must not disable device-local speech.
            Err(DocumentError::RecoveryRequired | DocumentError::JournalUnavailable)
                if matches!(origin, ChangeOrigin::LocalOnly) =>
            {
                None
            }
            Err(err) => return Err(gate_mutation_error(err)),
        },
        None => None,
    };
    let result = vault.update(mutate);
    match (result, permit) {
        (Ok((output, true)), Some(permit)) => {
            permit.commit(origin).map_err(gate_mutation_error)?;
            Ok(output)
        }
        (Ok((output, false)), Some(permit)) => {
            permit.abort_unmodified().map_err(gate_mutation_error)?;
            Ok(output)
        }
        (Err(err), Some(permit)) => {
            if err.code != BackendErrorCode::OutcomeUnknown {
                let _ = permit.abort_unmodified();
            }
            Err(err)
        }
        (Ok((output, _)), None) => Ok(output),
        (Err(err), None) => Err(err),
    }
}

pub(super) fn export_sync_credentials_from_doc(doc: &VaultDocument) -> SyncCredentials {
    let mut channels = Vec::new();
    let mut credentials = Vec::new();

    let active_asr = doc.metadata.inner().active_provider(ProviderSlot::Asr);
    let active_llm = doc.metadata.inner().active_provider(ProviderSlot::Llm);
    let active_omni = doc.metadata.inner().active_provider(ProviderSlot::Omni);

    let collect_accounts = |ns: SyncNamespace, channel_id: &str| -> BTreeMap<String, String> {
        let cred_ns = match ns {
            SyncNamespace::Asr => CredentialNamespace::Asr,
            SyncNamespace::Llm => CredentialNamespace::Llm,
            SyncNamespace::Omni => CredentialNamespace::Omni,
        };
        let allowed = credential_accounts(ns);
        let mut accounts = BTreeMap::new();
        for (key, value) in &doc.values {
            if key.namespace == cred_ns
                && key.provider_id.as_deref() == Some(channel_id)
                && allowed.contains(&key.account.as_str())
            {
                accounts.insert(key.account.clone(), value.clone());
            }
        }
        accounts
    };

    let public_config = |ns: SyncNamespace, accounts: &BTreeMap<String, String>| {
        accounts
            .iter()
            .filter(|(account, value)| {
                public_credential_account(ns, account)
                    && value.len() <= 4096
                    && public_credential_value_safe(account, value)
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<String, String>>()
    };

    for (kind, ns, active_id) in [
        (ChannelKind::Asr, SyncNamespace::Asr, active_asr.as_str()),
        (ChannelKind::Llm, SyncNamespace::Llm, active_llm.as_str()),
    ] {
        for ch in doc.metadata.inner().raw_channels(kind) {
            // Never export iOS device-local ASR engines (SenseVoice / Apple Speech)
            // or foreign local ASR engines into cross-device E2EE cloud sync.
            if kind == ChannelKind::Asr
                && (matches!(
                    ch.id.as_str(),
                    IOS_SENSEVOICE_CHANNEL_ID | APPLE_SPEECH_CHANNEL_ID
                ) || matches!(
                    ch.provider_type.as_str(),
                    IOS_SENSEVOICE_PROVIDER_TYPE | APPLE_SPEECH_PROVIDER_TYPE
                ) || is_foreign_local_asr_channel(&ch.id, &ch.provider_type))
            {
                continue;
            }
            let accounts = collect_accounts(ns, &ch.id);
            let configuration = public_config(ns, &accounts);
            channels.push(SyncChannel {
                id: ch.id.clone(),
                namespace: ns,
                provider_type: ch.provider_type.clone(),
                name: ch.name.clone(),
                enabled: ch.enabled,
                order: ch.order,
                active: ch.id == active_id && ch.enabled,
                configuration,
            });
            credentials.push(SyncCredentialRecord {
                channel_id: ch.id.clone(),
                namespace: ns,
                accounts,
            });
        }
    }

    // Export explicit Omni channels plus any legacy Omni channels present only
    // via provider-scoped credentials, deduplicated cleanly.
    let mut exported_omni_ids = std::collections::BTreeSet::new();
    for omni in doc.list_omni_channels() {
        if omni.id.trim().is_empty() || !exported_omni_ids.insert(omni.id.clone()) {
            continue;
        }
        let accounts = collect_accounts(SyncNamespace::Omni, &omni.id);
        let configuration = public_config(SyncNamespace::Omni, &accounts);
        channels.push(SyncChannel {
            id: omni.id.clone(),
            namespace: SyncNamespace::Omni,
            provider_type: if omni.provider_type.is_empty() {
                omni.id.clone()
            } else {
                omni.provider_type.clone()
            },
            name: omni.name.clone(),
            enabled: omni.enabled,
            order: omni.order,
            active: omni.id == active_omni && omni.enabled,
            configuration,
        });
        credentials.push(SyncCredentialRecord {
            channel_id: omni.id.clone(),
            namespace: SyncNamespace::Omni,
            accounts,
        });
    }

    SyncCredentials {
        channels,
        credentials,
    }
}

pub(super) fn replace_sync_credentials_in_doc(
    doc: &mut VaultDocument,
    snapshot: &SyncCredentials,
) -> Result<((), bool), BackendError> {
    // Capture existing local iOS ASR channel records (display names, enabled flags,
    // last_test) and prior local active selection so sync restore never wipes
    // device-local identities or preferences.
    let prior_local_asr: Vec<ChannelSummary> = doc
        .metadata
        .inner()
        .raw_channels(ChannelKind::Asr)
        .iter()
        .filter(|c| {
            matches!(
                c.id.as_str(),
                APPLE_SPEECH_CHANNEL_ID | IOS_SENSEVOICE_CHANNEL_ID
            )
        })
        .cloned()
        .collect();
    let prior_active_asr = doc.metadata.inner().active_provider(ProviderSlot::Asr);
    let fallback_local_active = if prior_active_asr == IOS_SENSEVOICE_CHANNEL_ID
        && prior_local_asr
            .iter()
            .find(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID)
            .is_none_or(|c| c.enabled)
    {
        IOS_SENSEVOICE_CHANNEL_ID.to_owned()
    } else {
        APPLE_SPEECH_CHANNEL_ID.to_owned()
    };

    let mut prior_omni_extra: BTreeMap<String, BTreeMap<String, serde_json::Value>> =
        BTreeMap::new();
    for omni in &doc.omni_channels {
        if !omni.extra.is_empty() {
            prior_omni_extra.insert(omni.id.clone(), omni.extra.clone());
        }
    }

    let mut asr_channels = Vec::new();
    let mut llm_channels = Vec::new();
    let mut omni_channels = Vec::new();
    let mut active_asr = fallback_local_active;
    let mut active_llm = String::new();
    let mut active_omni = String::new();

    for ch in &snapshot.channels {
        match ch.namespace {
            SyncNamespace::Asr => {
                // Never import desktop-only local ASR channels or let remote sync
                // overwrite iOS's built-in local engines.
                if is_foreign_local_asr_channel(&ch.id, &ch.provider_type)
                    || matches!(
                        ch.id.as_str(),
                        APPLE_SPEECH_CHANNEL_ID | IOS_SENSEVOICE_CHANNEL_ID
                    )
                {
                    continue;
                }
                if ch.active {
                    active_asr = ch.id.clone();
                }
                asr_channels.push(ChannelSummary {
                    id: ch.id.clone(),
                    name: ch.name.clone(),
                    provider_type: ch.provider_type.clone(),
                    enabled: ch.enabled,
                    order: ch.order,
                    last_test: None,
                });
            }
            SyncNamespace::Llm => {
                if ch.active {
                    active_llm = ch.id.clone();
                }
                llm_channels.push(ChannelSummary {
                    id: ch.id.clone(),
                    name: ch.name.clone(),
                    provider_type: ch.provider_type.clone(),
                    enabled: ch.enabled,
                    order: ch.order,
                    last_test: None,
                });
            }
            SyncNamespace::Omni => {
                if ch.active {
                    active_omni = ch.id.clone();
                }
                let extra = prior_omni_extra.remove(&ch.id).unwrap_or_default();
                omni_channels.push(StoredOmniChannelRecord {
                    id: ch.id.clone(),
                    provider_type: ch.provider_type.clone(),
                    name: ch.name.clone(),
                    enabled: ch.enabled,
                    order: ch.order,
                    extra,
                });
            }
        }
    }

    // Re-attach preserved local iOS ASR records after synced cloud ASR channels
    // so synced channel orders remain lossless and local identities stay intact.
    let has_synced_asr = !asr_channels.is_empty();
    for mut local in prior_local_asr {
        if has_synced_asr {
            local.order = asr_channels
                .iter()
                .map(|c| c.order)
                .max()
                .map(|v| v.saturating_add(1))
                .unwrap_or(0);
        }
        asr_channels.push(local);
    }

    // Preserve:
    // - Non-provider namespaces (Marketplace, Application, etc.)
    // - Legacy providerless records (`provider_id: None`) in any namespace
    // - Built-in iOS local ASR channel records (if any)
    // Zeroize every removed provider secret.
    doc.retain_values(|key, _| {
        let is_provider_namespace = matches!(
            key.namespace,
            CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
        );
        if !is_provider_namespace {
            return true;
        }
        let Some(provider_id) = key.provider_id.as_deref() else {
            return true;
        };
        key.namespace == CredentialNamespace::Asr
            && matches!(
                provider_id,
                APPLE_SPEECH_CHANNEL_ID | IOS_SENSEVOICE_CHANNEL_ID
            )
    });

    for record in &snapshot.credentials {
        let ns = match record.namespace {
            SyncNamespace::Asr => {
                if !asr_channels
                    .iter()
                    .any(|channel| channel.id == record.channel_id)
                    || matches!(
                        record.channel_id.as_str(),
                        APPLE_SPEECH_CHANNEL_ID | IOS_SENSEVOICE_CHANNEL_ID
                    )
                {
                    continue;
                }
                CredentialNamespace::Asr
            }
            SyncNamespace::Llm => CredentialNamespace::Llm,
            SyncNamespace::Omni => CredentialNamespace::Omni,
        };
        for (account, value) in &record.accounts {
            let key = CredentialKey::new(ns, Some(record.channel_id.clone()), account.clone())?;
            upsert_value(&mut doc.values, key, value.clone());
        }
    }

    let next_revision = doc.metadata.revision().saturating_add(1);
    doc.metadata.replace_inner(CredentialMetadata::from_parts(
        asr_channels,
        llm_channels,
        active_asr,
        active_llm,
        active_omni,
        next_revision,
    ));
    doc.omni_channels = omni_channels;
    for mut extra in prior_omni_extra.into_values() {
        for value in extra.values_mut() {
            zeroize_json_value(value);
        }
    }
    normalize_local_asr_channels(doc, false);
    Ok(((), true))
}

fn legacy_sync_secret_key(account: &SyncSecretAccount) -> Result<CredentialKey, BackendError> {
    CredentialKey::new(CredentialNamespace::Application, None, account.as_str())
}

pub(super) fn read_sync_secret_blocking(
    vault: &VaultInner,
    account: &SyncSecretAccount,
) -> Result<Option<SecretValue>, BackendError> {
    if let Some(raw) = vault.storage().read_named(account.as_str())? {
        let raw = Zeroizing::new(raw);
        let decoded = std::str::from_utf8(&raw).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Persistence,
                "invalid sync secret encoding",
            )
        })?;
        return Ok(Some(SecretValue::new(decoded)));
    }
    // Compatibility fallback for E2EE sync keys migrated from v1 vaults where
    // they lived inside `VaultDocument.values` under `Application`.
    let legacy_key = legacy_sync_secret_key(account)?;
    vault.read_document_checked(|doc| {
        doc.values
            .iter()
            .find(|(k, _)| k == &legacy_key)
            .map(|(_, value)| SecretValue::new(value.clone()))
    })
}

pub(super) fn write_sync_secret_blocking(
    vault: &VaultInner,
    account: &SyncSecretAccount,
    value: SecretValue,
) -> Result<(), BackendError> {
    vault
        .storage()
        .write_named(account.as_str(), value.expose_secret().as_bytes())?;
    // Scrub any legacy v1 copy so only the dedicated sync Keychain item remains.
    let legacy_key = legacy_sync_secret_key(account)?;
    let has_legacy = vault
        .read_document_checked(|doc| doc.values.iter().any(|(k, _)| k == &legacy_key))
        .unwrap_or(false);
    if has_legacy {
        let _ = vault.update(|doc| {
            let removed = doc.retain_values(|k, _| k != &legacy_key);
            Ok(((), removed))
        });
    }
    Ok(())
}

pub(super) fn remove_sync_secret_blocking(
    vault: &VaultInner,
    account: &SyncSecretAccount,
) -> Result<(), BackendError> {
    vault.storage().remove_named(account.as_str())?;
    // Ensure a forgotten sync key can never resurrect from a legacy v1 copy.
    let legacy_key = legacy_sync_secret_key(account)?;
    let has_legacy =
        vault.read_document_checked(|doc| doc.values.iter().any(|(k, _)| k == &legacy_key))?;
    if has_legacy {
        vault.update(|doc| {
            let removed = doc.retain_values(|k, _| k != &legacy_key);
            Ok(((), removed))
        })?;
    }
    Ok(())
}
