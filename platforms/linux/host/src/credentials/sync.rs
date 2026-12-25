//! Shared `SyncWriteGate` coordination for `LinuxCredentialStore`.
//!
//! Lock order:
//! 1. `wallet_writer` (only for wallet mutations and restores)
//! 2. `SyncWriteGate` internal lock (via `begin_mutation` / `coherent_generation` / `commit` / `abort_unmodified`)
//! 3. `access` RwLock (brief metadata snapshot or atomic file commit)
//! 4. `state` / `sync_gate` leaf mutexes (never held across I/O or other locks)
//!
//! No lock is ever held across an `.await`.

use std::sync::Arc;

use openless_core::cloud_sync_e2ee_documents::DocumentError;
use openless_core::credentials::{
    ChangeOrigin, ChannelKind, ChannelMutation, CredentialKey, CredentialMetadata,
    CredentialNamespace, ExclusivePermit, MutationPermit, ProviderSlot, SyncWriteGate,
};
use openless_core::{BackendError, BackendErrorCode};

use super::{busy, sync_key, transactions};

pub(super) struct SyncGateSlot(parking_lot::Mutex<Option<Arc<SyncWriteGate>>>);

impl SyncGateSlot {
    pub(super) fn new() -> Self {
        Self(parking_lot::Mutex::new(None))
    }

    pub(super) fn bind(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        let mut installed = self.0.lock();
        if let Some(existing) = installed.as_ref() {
            if !Arc::ptr_eq(existing, &gate) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Linux credential store is already bound to a different sync gate",
                ));
            }
            return Ok(());
        }
        *installed = Some(gate);
        Ok(())
    }

    pub(super) fn current(&self) -> Option<Arc<SyncWriteGate>> {
        self.0.lock().clone()
    }

    pub(super) fn require_exclusive(
        &self,
        permit: &ExclusivePermit,
    ) -> Result<Arc<SyncWriteGate>, BackendError> {
        let gate = self.current().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Linux credential sync gate is not bound",
            )
        })?;
        if !permit.belongs_to(&gate) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "Linux credential sync permit belongs to a different gate",
            ));
        }
        Ok(gate)
    }
}

pub(super) fn gate_error(error: DocumentError) -> BackendError {
    match error {
        DocumentError::SourceChanged | DocumentError::RuntimeBusy => busy(),
        DocumentError::RecoveryRequired | DocumentError::JournalUnavailable => {
            BackendError::new(BackendErrorCode::OutcomeUnknown, error.to_string())
        }
        other => BackendError::new(BackendErrorCode::InvalidState, other.to_string()),
    }
}

/// Guard a readonly credential export against overlapping mutations, restores,
/// recovery fences, or late gate binding when a `SyncWriteGate` is attached.
pub(super) fn with_export_guard<T>(
    slot: &SyncGateSlot,
    read: impl FnOnce() -> Result<T, BackendError>,
) -> Result<T, BackendError> {
    let gate = slot.current();
    let token = gate
        .as_ref()
        .map(|gate| gate.coherent_generation())
        .transpose()
        .map_err(gate_error)?;
    let value = read()?;
    match (gate, token) {
        (Some(gate), Some(expected)) => {
            if gate.coherent_generation().map_err(gate_error)? != expected {
                return Err(busy());
            }
        }
        (None, None) => {
            if slot.current().is_some() {
                return Err(busy());
            }
        }
        _ => return Err(busy()),
    }
    Ok(value)
}

pub(super) fn may_affect_sync(key: &CredentialKey) -> bool {
    matches!(
        key.namespace,
        CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
    ) && (key.provider_id.is_some() || key.namespace == CredentialNamespace::Omni)
}

pub(super) struct SyncMutation<'a> {
    slot: &'a SyncGateSlot,
    was_unbound: bool,
    permit: Option<MutationPermit>,
}

impl<'a> SyncMutation<'a> {
    pub(super) fn begin(slot: &'a SyncGateSlot) -> Result<Self, BackendError> {
        Self::begin_if(slot, true)
    }

    pub(super) fn begin_if(slot: &'a SyncGateSlot, tracked: bool) -> Result<Self, BackendError> {
        if !tracked {
            return Ok(Self::untracked(slot));
        }
        let gate = slot.current();
        let was_unbound = gate.is_none();
        let permit = gate
            .map(|gate| gate.begin_mutation())
            .transpose()
            .map_err(gate_error)?;
        if was_unbound && slot.current().is_some() {
            return Err(busy());
        }
        Ok(Self {
            slot,
            was_unbound,
            permit,
        })
    }

    /// Used when an explicit read verifies a previously interrupted write.
    /// If sync is already fenced by that interrupted write, allow confirming
    /// Linux's local metadata without clearing the sync fence. An active
    /// exclusive restore still rejects the confirmation with `Busy`.
    pub(super) fn begin_recovery_confirmation(
        slot: &'a SyncGateSlot,
        tracked: bool,
    ) -> Result<Self, BackendError> {
        if !tracked {
            return Ok(Self::untracked(slot));
        }
        let Some(gate) = slot.current() else {
            return Ok(Self {
                slot,
                was_unbound: true,
                permit: None,
            });
        };
        match gate.begin_mutation() {
            Ok(permit) => Ok(Self {
                slot,
                was_unbound: false,
                permit: Some(permit),
            }),
            Err(DocumentError::RecoveryRequired | DocumentError::JournalUnavailable) => {
                Ok(Self::untracked(slot))
            }
            Err(error) => Err(gate_error(error)),
        }
    }

    pub(super) fn untracked(slot: &'a SyncGateSlot) -> Self {
        Self {
            slot,
            was_unbound: false,
            permit: None,
        }
    }

    pub(super) fn ensure_binding_stable(&self) -> Result<(), BackendError> {
        if self.was_unbound && self.slot.current().is_some() {
            Err(busy())
        } else {
            Ok(())
        }
    }

    pub(super) fn commit(self, origin: ChangeOrigin) -> Result<(), BackendError> {
        if let Some(permit) = self.permit {
            permit.commit(origin).map_err(gate_error)?;
        }
        Ok(())
    }

    pub(super) fn abort_unmodified(self) -> Result<(), BackendError> {
        if let Some(permit) = self.permit {
            permit.abort_unmodified().map_err(gate_error)?;
        }
        Ok(())
    }

    pub(super) fn finish_result<T>(
        self,
        result: Result<T, BackendError>,
        origin: ChangeOrigin,
    ) -> Result<T, BackendError> {
        match result {
            Ok(value) => {
                self.commit(origin)?;
                Ok(value)
            }
            Err(error) => {
                if error.code != BackendErrorCode::OutcomeUnknown {
                    let _ = self.abort_unmodified();
                }
                Err(error)
            }
        }
    }

    pub(super) fn finish_changed_result<T>(
        self,
        result: Result<(T, bool), BackendError>,
        origin: ChangeOrigin,
    ) -> Result<T, BackendError> {
        match result {
            Ok((value, true)) => {
                self.commit(origin)?;
                Ok(value)
            }
            Ok((value, false)) => {
                self.abort_unmodified()?;
                Ok(value)
            }
            Err(error) => {
                if error.code != BackendErrorCode::OutcomeUnknown {
                    let _ = self.abort_unmodified();
                }
                Err(error)
            }
        }
    }

    pub(super) fn finish_partial_error<T>(
        self,
        error: BackendError,
        prior_committed: bool,
    ) -> Result<T, BackendError> {
        if error.code != BackendErrorCode::OutcomeUnknown {
            if prior_committed {
                let _ = self.commit(ChangeOrigin::User);
            } else {
                let _ = self.abort_unmodified();
            }
        }
        // On OutcomeUnknown the unfinished permit drops here, keeping SyncWriteGate fenced.
        Err(error)
    }

    pub(super) fn binding_lost_error(&self, prior_committed: bool) -> Result<(), BackendError> {
        self.ensure_binding_stable().map_err(|error| {
            if prior_committed {
                transactions::unknown()
            } else {
                error
            }
        })
    }
}

pub(super) fn mutation_kind(mutation: &ChannelMutation) -> ChannelKind {
    match mutation {
        ChannelMutation::ActivateLocalAsr { .. }
        | ChannelMutation::RegisterExperimentalAsr { .. } => ChannelKind::Asr,
        ChannelMutation::Create { kind, .. }
        | ChannelMutation::SetProviderType { kind, .. }
        | ChannelMutation::InvalidateTest { kind, .. }
        | ChannelMutation::InvalidateTests { kind }
        | ChannelMutation::DeleteIfBlank { kind, .. }
        | ChannelMutation::Rename { kind, .. }
        | ChannelMutation::Delete { kind, .. }
        | ChannelMutation::SetEnabled { kind, .. }
        | ChannelMutation::Reorder { kind, .. }
        | ChannelMutation::RecordTest { kind, .. } => *kind,
    }
}

pub(super) fn slot_for_kind(kind: ChannelKind) -> ProviderSlot {
    match kind {
        ChannelKind::Asr => ProviderSlot::Asr,
        ChannelKind::Llm => ProviderSlot::Llm,
    }
}

pub(super) type SyncChannelProjection = (Vec<(String, String, String, bool, u32)>, String);

pub(super) fn channel_sync_state(
    metadata: &CredentialMetadata,
    kind: ChannelKind,
) -> SyncChannelProjection {
    let channels = metadata
        .raw_channels(kind)
        .iter()
        .map(|channel| {
            (
                channel.id.clone(),
                channel.name.clone(),
                channel.provider_type.clone(),
                channel.enabled,
                channel.order,
            )
        })
        .collect();
    (channels, metadata.active_provider(slot_for_kind(kind)))
}

fn namespace_rank(namespace: CredentialNamespace) -> u8 {
    match namespace {
        CredentialNamespace::Asr => 0,
        CredentialNamespace::Llm => 1,
        CredentialNamespace::Omni => 2,
        CredentialNamespace::Marketplace => 3,
        CredentialNamespace::Application => 4,
    }
}

pub(super) fn full_sync_state(
    metadata: &CredentialMetadata,
    keys: &[CredentialKey],
) -> (
    SyncChannelProjection,
    SyncChannelProjection,
    String,
    Vec<CredentialKey>,
) {
    let mut synced_keys: Vec<_> = keys.iter().filter(|key| sync_key(key)).cloned().collect();
    synced_keys.sort_by(|a, b| {
        (namespace_rank(a.namespace), &a.provider_id, &a.account).cmp(&(
            namespace_rank(b.namespace),
            &b.provider_id,
            &b.account,
        ))
    });
    (
        channel_sync_state(metadata, ChannelKind::Asr),
        channel_sync_state(metadata, ChannelKind::Llm),
        metadata.active_provider(ProviderSlot::Omni),
        synced_keys,
    )
}

#[cfg(test)]
mod tests;
