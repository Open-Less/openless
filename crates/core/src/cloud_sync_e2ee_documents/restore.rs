//! Crash-recoverable logical restore with authenticated, encrypted before/after images.

use std::fmt;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use openless_sync_client::{
    crypto::{self, DerivedKey},
    types::{DocumentSet, Revision},
};

use super::export::export_snapshot;
use super::types::*;
use super::validate::{
    excluded_preference_document, uuid_v4, validate_scope, validate_sync_documents,
};

pub struct RestorePlan {
    desired: ValidatedSyncDocuments,
    context: RestoreContext,
    android_revision: Option<String>,
}
impl RestorePlan {
    pub(crate) fn with_android_revision(mut self, revision: Option<String>) -> Self {
        self.android_revision = revision;
        self
    }
}
impl fmt::Debug for RestorePlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RestorePlan([REDACTED])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestoreReceipt {
    pub operation_id: String,
    pub generation: Revision,
    pub committed: bool,
    pub journal_cleanup_pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    NoPending,
    Committed(RestoreReceipt),
    RolledBack(RestoreReceipt),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SealedJournal {
    pub operation_id: String,
    pub ciphertext: Vec<u8>,
}
impl fmt::Debug for SealedJournal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SealedJournal([REDACTED])")
    }
}

pub trait JournalStore: Send + Sync {
    fn load(&self, scope: SyncScope) -> BoxFuture<'_, DocumentResult<Option<SealedJournal>>>;
    fn save(&self, scope: SyncScope, journal: SealedJournal) -> BoxFuture<'_, DocumentResult<()>>;
    fn clear(&self, scope: SyncScope) -> BoxFuture<'_, DocumentResult<()>>;
}

pub trait JournalProtector: Send + Sync {
    fn seal(
        &self,
        scope: &SyncScope,
        operation_id: &str,
        plaintext: &[u8],
    ) -> DocumentResult<Vec<u8>>;
    fn open(
        &self,
        scope: &SyncScope,
        operation_id: &str,
        ciphertext: &[u8],
    ) -> DocumentResult<Zeroizing<Vec<u8>>>;
}

pub struct CryptoJournalProtector {
    key: Arc<DerivedKey>,
}
impl CryptoJournalProtector {
    pub(crate) fn new(key: Arc<DerivedKey>) -> Self {
        Self { key }
    }
}
impl fmt::Debug for CryptoJournalProtector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CryptoJournalProtector([REDACTED])")
    }
}
impl JournalProtector for CryptoJournalProtector {
    fn seal(
        &self,
        scope: &SyncScope,
        operation_id: &str,
        plaintext: &[u8],
    ) -> DocumentResult<Vec<u8>> {
        crypto::seal_local(&self.key, &journal_aad(scope, operation_id)?, plaintext)
            .map_err(|_| DocumentError::Locked)
    }
    fn open(
        &self,
        scope: &SyncScope,
        operation_id: &str,
        ciphertext: &[u8],
    ) -> DocumentResult<Zeroizing<Vec<u8>>> {
        crypto::open_local(&self.key, &journal_aad(scope, operation_id)?, ciphertext)
            .map_err(|_| DocumentError::Locked)
    }
}

fn journal_aad(scope: &SyncScope, operation_id: &str) -> DocumentResult<Vec<u8>> {
    validate_scope(scope)?;
    uuid_v4(operation_id)?;
    serde_json::to_vec(&("openless-sync-restore-journal-v1", scope, operation_id))
        .map_err(|_| DocumentError::InvalidDocument)
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Prepared,
    Committed,
    RolledBack,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Journal {
    schema_version: u32,
    scope: SyncScope,
    operation_id: String,
    observed_revision: Revision,
    phase: Phase,
    before: DocumentSet,
    after: DocumentSet,
    #[serde(default)]
    local_before: SecretJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalImageMatch {
    MatchesTarget,
    MatchesOther,
    Diverged,
    Unreadable,
}

pub(crate) struct OpenedJournal {
    pub scope: SyncScope,
    pub operation_id: String,
    pub observed_revision: Revision,
    pub committed: bool,
    pub rolled_back: bool,
    pub before: DocumentSet,
    pub after: DocumentSet,
    pub local_before: SecretJson,
}

pub(crate) fn open_sealed_journal(
    scope: &SyncScope,
    sealed: &SealedJournal,
    protector: &dyn JournalProtector,
) -> DocumentResult<OpenedJournal> {
    validate_scope(scope)?;
    uuid_v4(&sealed.operation_id)?;
    if sealed.ciphertext.len() > MAX_JOURNAL_BYTES + 128 {
        return Err(DocumentError::RecoveryRequired);
    }
    let plaintext = protector.open(scope, &sealed.operation_id, &sealed.ciphertext)?;
    if plaintext.len() > MAX_JOURNAL_BYTES {
        return Err(DocumentError::RecoveryRequired);
    }
    let journal: Journal =
        serde_json::from_slice(&plaintext).map_err(|_| DocumentError::RecoveryRequired)?;
    if journal.schema_version != 1
        || journal.scope != *scope
        || journal.operation_id != sealed.operation_id
    {
        return Err(DocumentError::RecoveryRequired);
    }
    Ok(OpenedJournal {
        scope: journal.scope,
        operation_id: journal.operation_id,
        observed_revision: journal.observed_revision,
        committed: journal.phase == Phase::Committed,
        rolled_back: journal.phase == Phase::RolledBack,
        before: journal.before,
        after: journal.after,
        local_before: journal.local_before,
    })
}

pub(crate) fn same_logical_image(left: &DocumentSet, right: &DocumentSet) -> bool {
    left.documents == right.documents && left.tombstones == right.tombstones
}

fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Prepared => "prepared",
        Phase::Committed => "committed",
        Phase::RolledBack => "rolled_back",
    }
}

pub fn prepare_sync_restore(
    desired: ValidatedSyncDocuments,
    context: RestoreContext,
) -> DocumentResult<RestorePlan> {
    validate_scope(&context.scope)?;
    uuid_v4(&context.operation_id)?;
    if desired.observed_revision() != context.observed_revision
        || context.target_device.id != context.scope.device_id
    {
        return Err(DocumentError::StalePreview);
    }
    Ok(RestorePlan {
        desired,
        context,
        android_revision: None,
    })
}

pub async fn apply_sync_restore(
    plan: RestorePlan,
    backend: &dyn RestoreBackend,
    storage: &dyn JournalStore,
    protector: &dyn JournalProtector,
) -> DocumentResult<RestoreReceipt> {
    if storage.load(plan.context.scope.clone()).await?.is_some() {
        return Err(DocumentError::RecoveryRequired);
    }
    let mut lease = backend
        .acquire(
            plan.context.scope.clone(),
            Some(plan.context.local_generation),
        )
        .await?;
    lease.prepare_target(&plan.desired, plan.android_revision.as_deref())?;
    let before = export_snapshot(lease.capture().await?)?;
    if before.generation != plan.context.local_generation {
        return Err(DocumentError::StalePreview);
    }
    let mut after = plan.desired.set.clone();
    let local_profile = before.documents.set.documents.iter().find(|doc| {
        doc.kind == openless_sync_client::types::DocumentKind::DeviceProfile
            && doc.id == plan.context.target_device.id
    });
    if let Some(profile) = local_profile {
        if !after
            .documents
            .iter()
            .any(|doc| doc.kind == profile.kind && doc.id == profile.id)
        {
            after.documents.push(profile.clone());
        }
    }
    materialize_receiver_fields(
        &mut after,
        before.documents.documents(),
        &plan.context.target_device,
    )?;
    preserve_applicable_asr_selection(
        &mut after,
        before.documents.documents(),
        &plan.context.target_device,
    )?;
    after.source_device = plan.context.target_device.clone();
    let after = validate_sync_documents(after, plan.context.observed_revision)?;
    lease.preflight(&after).await?;
    let mut journal = Journal {
        schema_version: 1,
        scope: plan.context.scope.clone(),
        operation_id: plan.context.operation_id.clone(),
        observed_revision: plan.context.observed_revision,
        phase: Phase::Prepared,
        before: before.documents.set.clone(),
        after: after.set.clone(),
        local_before: lease.capture_rollback_state(None).await?,
    };
    lease.mark_recovery_pending(&journal.operation_id)?;
    save_journal(&journal, storage, protector).await?;
    lease.mark_journal_ready(&journal.operation_id)?;
    if let Err(apply_error) = replace_and_verify(lease.as_mut(), after).await {
        log::warn!(
            "[e2ee-restore] stage=replace_after error={apply_error}; attempting rollback"
        );
        let before = validate_sync_documents(journal.before.clone(), journal.observed_revision)?;
        if let Err(rollback_error) = replace_and_verify(lease.as_mut(), before).await {
            log::warn!(
                "[e2ee-restore] stage=rollback_replace error={rollback_error}; recovery_required"
            );
            return Err(DocumentError::RecoveryRequired);
        }
        restore_local_rollback_state(lease.as_mut(), &journal.local_before)
            .await
            .map_err(|rollback_error| {
                log::warn!(
                    "[e2ee-restore] stage=rollback_local_state error={rollback_error}; recovery_required"
                );
                DocumentError::RecoveryRequired
            })?;
        journal.phase = Phase::RolledBack;
        save_journal(&journal, storage, protector)
            .await
            .map_err(|journal_error| {
                log::warn!(
                    "[e2ee-restore] stage=rollback_journal error={journal_error}; recovery_required"
                );
                DocumentError::RecoveryRequired
            })?;
        let _ = finish(&journal, lease.as_mut(), storage).await?;
        return Err(DocumentError::RestoreRolledBack);
    }
    journal.phase = Phase::Committed;
    save_journal(&journal, storage, protector)
        .await
        .map_err(|journal_error| {
            log::warn!(
                "[e2ee-restore] stage=commit_journal error={journal_error}; recovery_required"
            );
            DocumentError::RecoveryRequired
        })?;
    finish(&journal, lease.as_mut(), storage).await
}

fn materialize_receiver_fields(
    after: &mut DocumentSet,
    before: &DocumentSet,
    target: &openless_sync_client::types::SourceDevice,
) -> DocumentResult<()> {
    use openless_sync_client::types::DocumentKind;
    for old in &before.documents {
        let required = matches!(
            old.kind,
            DocumentKind::Preferences | DocumentKind::UiPreferences
        ) || old.kind == DocumentKind::VocabularyPresets
            && old.id.starts_with("builtin:")
            || old.kind == DocumentKind::StylePacks && old.value["pack"]["kind"] == "builtin";
        if !required
            || after
                .documents
                .iter()
                .any(|doc| doc.kind == old.kind && doc.id == old.id)
        {
            continue;
        }
        let deleted = after
            .tombstones
            .iter()
            .any(|mark| mark.kind == old.kind && mark.id == old.id);
        if deleted {
            let native_required = old.kind == DocumentKind::Preferences
                && super::registry::preference_field(&old.id).is_some()
                && !super::is_optional_portable_preference(&old.id)
                || old.kind == DocumentKind::UiPreferences
                    && matches!(old.id.as_str(), "locale" | "fontScale")
                || old.kind == DocumentKind::VocabularyPresets
                || old.kind == DocumentKind::StylePacks;
            if native_required {
                return Err(DocumentError::Unsupported);
            }
        } else {
            after.documents.push(old.clone());
        }
    }
    if let Some(profile) = after
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == target.id)
    {
        let mut value: DeviceProfileRecord = serde_json::from_value(profile.value.clone())
            .map_err(|_| DocumentError::InvalidDocument)?;
        if value.device.os != target.os || value.device.arch != target.arch {
            return Err(DocumentError::Unsupported);
        }
        if let Some(previous) = before
            .documents
            .iter()
            .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == target.id)
        {
            let previous: DeviceProfileRecord = serde_json::from_value(previous.value.clone())
                .map_err(|_| DocumentError::InvalidDocument)?;
            let preferences = value
                .preferences
                .expose_mut()
                .as_object_mut()
                .ok_or(DocumentError::InvalidDocument)?;
            for (key, old) in previous
                .preferences
                .expose()
                .as_object()
                .ok_or(DocumentError::InvalidDocument)?
            {
                preferences
                    .entry(key.clone())
                    .or_insert_with(|| old.clone());
            }
        }
        value.device = target.clone();
        profile.value = serde_json::to_value(value).map_err(|_| DocumentError::InvalidDocument)?;
    }
    Ok(())
}

fn preserve_applicable_asr_selection(
    after: &mut DocumentSet,
    before: &DocumentSet,
    target_device: &openless_sync_client::types::SourceDevice,
) -> DocumentResult<()> {
    use openless_sync_client::types::DocumentKind;
    let target_device_id = target_device.id.as_str();
    let foreign_local_active = after
        .documents
        .iter()
        .filter(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id != target_device_id)
        .try_fold(false, |found, doc| {
            let profile: DeviceProfileRecord = serde_json::from_value(doc.value.clone())
                .map_err(|_| DocumentError::InvalidDocument)?;
            Ok::<_, DocumentError>(
                found
                    || profile
                        .channels
                        .iter()
                        .any(|channel| channel.namespace == SyncNamespace::Asr && channel.active),
            )
        })?;
    let mut active = std::collections::BTreeSet::new();
    for doc in after
        .documents
        .iter()
        .filter(|doc| doc.kind == DocumentKind::Channels)
    {
        let channel: ChannelRecord = serde_json::from_value(doc.value.clone())
            .map_err(|_| DocumentError::InvalidDocument)?;
        if channel.active {
            active.insert(channel.namespace);
        }
    }
    if foreign_local_active && !active.contains(&SyncNamespace::Asr) {
        if let Some(current) = before.documents.iter().find(|doc| {
            doc.kind == DocumentKind::Channels
                && doc.value["namespace"] == "asr"
                && doc.value["active"] == true
                && !after.tombstones.iter().any(|mark| {
                    mark.id == doc.id
                        && matches!(
                            mark.kind,
                            DocumentKind::Channels | DocumentKind::ProviderCredentials
                        )
                })
        }) {
            if let Some(existing) = after
                .documents
                .iter_mut()
                .find(|doc| doc.kind == DocumentKind::Channels && doc.id == current.id)
            {
                existing.value["active"] = serde_json::Value::Bool(true);
                existing.value["enabled"] = serde_json::Value::Bool(true);
            } else {
                after.documents.push(current.clone());
                if let Some(credential) = before.documents.iter().find(|doc| {
                    doc.kind == DocumentKind::ProviderCredentials && doc.id == current.id
                }) {
                    after.documents.push(credential.clone());
                }
            }
            active.insert(SyncNamespace::Asr);
        }
    }
    if let Some(profile) = after
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == target_device_id)
    {
        let mut value: DeviceProfileRecord = serde_json::from_value(profile.value.clone())
            .map_err(|_| DocumentError::InvalidDocument)?;
        for channel in &mut value.channels {
            if active.contains(&channel.namespace) {
                channel.active = false;
            }
        }
        profile.value = serde_json::to_value(value).map_err(|_| DocumentError::InvalidDocument)?;
    }
    align_receiver_channel_selection(after, target_device)
}

/// Ensures the active ASR/LLM channel is also the first enabled channel by `(order, id)`
/// across top-level cloud channels and this receiver's `DeviceProfile.channels`.
///
/// Desktop and Android hosts derive `active` from `first_enabled_channel` on reload; if a
/// seeded device-local channel (such as `foundry-local-whisper` at `order = 0`) or an
/// inactive channel precedes the chosen active channel, `reload -> capture` would re-select
/// it and fail post-restore verification (#1521).
pub(crate) fn align_receiver_channel_selection(
    set: &mut DocumentSet,
    target_device: &openless_sync_client::types::SourceDevice,
) -> DocumentResult<()> {
    use openless_sync_client::types::DocumentKind;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ChannelLoc {
        TopLevel(usize),
        DeviceProfile(usize),
    }
    struct ChannelSlot {
        loc: ChannelLoc,
        id: String,
        enabled: bool,
        order: u32,
        active: bool,
    }

    let profile_idx = set
        .documents
        .iter()
        .position(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == target_device.id);
    let mut profile_record = match profile_idx {
        Some(idx) => Some(
            serde_json::from_value::<DeviceProfileRecord>(set.documents[idx].value.clone())
                .map_err(|_| DocumentError::InvalidDocument)?,
        ),
        None => None,
    };
    let mut profile_changed = false;

    for namespace in [SyncNamespace::Asr, SyncNamespace::Llm] {
        let mut slots = Vec::new();
        let mut max_top_order: Option<u32> = None;
        let mut top_active = false;

        for (doc_idx, doc) in set.documents.iter().enumerate() {
            if doc.kind != DocumentKind::Channels {
                continue;
            }
            let channel: ChannelRecord = serde_json::from_value(doc.value.clone())
                .map_err(|_| DocumentError::InvalidDocument)?;
            if channel.namespace != namespace {
                continue;
            }
            max_top_order = Some(max_top_order.map_or(channel.order, |cur| cur.max(channel.order)));
            if channel.active {
                top_active = true;
            }
            slots.push(ChannelSlot {
                loc: ChannelLoc::TopLevel(doc_idx),
                id: channel.id,
                enabled: channel.enabled,
                order: channel.order,
                active: channel.active,
            });
        }

        if let Some(profile) = profile_record.as_mut() {
            for (local_idx, channel) in profile.channels.iter_mut().enumerate() {
                if channel.namespace != namespace {
                    continue;
                }
                if top_active && channel.active {
                    channel.active = false;
                    profile_changed = true;
                }
                slots.push(ChannelSlot {
                    loc: ChannelLoc::DeviceProfile(local_idx),
                    id: channel.id.clone(),
                    enabled: channel.enabled,
                    order: channel.order,
                    active: channel.active,
                });
            }
        }

        if slots.is_empty() {
            continue;
        }

        let mut active_pos = slots.iter().position(|slot| slot.active && slot.enabled);
        // Desktop/Android hosts unconditionally select `first_enabled_channel` when an
        // enabled channel exists and no explicit active channel was stored (e.g. restoring
        // an iOS snapshot whose implicit local Apple Speech was active). iOS keeps its own
        // implicit device-local fallback, and Linux preserves explicit active pointers.
        if active_pos.is_none()
            && matches!(
                target_device.os.as_str(),
                "windows" | "macos" | "android"
            )
        {
            if let Some((winner_idx, _)) = slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.enabled)
                .min_by(|(_, a), (_, b)| (a.order, &a.id).cmp(&(b.order, &b.id)))
            {
                slots[winner_idx].active = true;
                match slots[winner_idx].loc {
                    ChannelLoc::TopLevel(doc_idx) => {
                        set.documents[doc_idx].value["active"] = serde_json::Value::Bool(true);
                    }
                    ChannelLoc::DeviceProfile(local_idx) => {
                        if let Some(profile) = profile_record.as_mut() {
                            profile.channels[local_idx].active = true;
                            profile_changed = true;
                        }
                    }
                }
                active_pos = Some(winner_idx);
            }
        }

        let Some(winner_idx) = active_pos else {
            continue;
        };
        let winner_key = (slots[winner_idx].order, slots[winner_idx].id.as_str());
        let preempted = slots
            .iter()
            .enumerate()
            .filter(|(idx, slot)| {
                *idx != winner_idx
                    && slot.enabled
                    && (slot.order, slot.id.as_str()) <= winner_key
            })
            .collect::<Vec<_>>();
        if preempted.is_empty() {
            continue;
        }

        let winner_is_top = matches!(slots[winner_idx].loc, ChannelLoc::TopLevel(_));
        let all_preemptors_local = preempted
            .iter()
            .all(|(_, slot)| matches!(slot.loc, ChannelLoc::DeviceProfile(_)));
        let local_slots: Vec<usize> = slots
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                matches!(slot.loc, ChannelLoc::DeviceProfile(_)).then_some(idx)
            })
            .collect();

        log::info!(
            "[e2ee-restore] stage=align_channel_order namespace={} winner_local={} preempted_count={} total_channels={}",
            namespace.as_str(),
            !winner_is_top,
            preempted.len(),
            slots.len(),
        );

        // Fast path (#1521): keep cloud channel orders verbatim and move receiver-local
        // device channels (e.g. seeded `foundry-local-whisper`) strictly after all cloud
        // channels in this namespace so `first_enabled_channel` converges on the active cloud ASR.
        if winner_is_top
            && all_preemptors_local
            && max_top_order.is_some_and(|max_top| {
                u32::try_from(local_slots.len())
                    .ok()
                    .and_then(|count| max_top.checked_add(count))
                    .is_some()
            })
        {
            let base = max_top_order.unwrap() + 1;
            let mut ordered_local = local_slots;
            ordered_local.sort_by(|a, b| {
                (
                    !slots[*a].enabled,
                    slots[*a].order,
                    slots[*a].id.as_str(),
                )
                    .cmp(&(!slots[*b].enabled, slots[*b].order, slots[*b].id.as_str()))
            });
            if let Some(profile) = profile_record.as_mut() {
                for (offset, slot_idx) in ordered_local.into_iter().enumerate() {
                    if let ChannelLoc::DeviceProfile(local_idx) = slots[slot_idx].loc {
                        profile.channels[local_idx].order = base + offset as u32;
                        profile_changed = true;
                    }
                }
            }
            continue;
        }

        // General path: promote the active winner to order 0 and assign dense orders
        // matching `domain::channel::{promote_channel, normalize_channel_order}`.
        let mut ordered: Vec<usize> = (0..slots.len()).collect();
        ordered.sort_by(|a, b| {
            (
                *a != winner_idx,
                !slots[*a].enabled,
                slots[*a].order,
                slots[*a].id.as_str(),
            )
                .cmp(&(
                    *b != winner_idx,
                    !slots[*b].enabled,
                    slots[*b].order,
                    slots[*b].id.as_str(),
                ))
        });
        for (new_order, slot_idx) in ordered.into_iter().enumerate() {
            let new_order =
                u32::try_from(new_order).map_err(|_| DocumentError::PayloadTooLarge)?;
            match slots[slot_idx].loc {
                ChannelLoc::TopLevel(doc_idx) => {
                    set.documents[doc_idx].value["order"] = serde_json::Value::from(new_order);
                }
                ChannelLoc::DeviceProfile(local_idx) => {
                    if let Some(profile) = profile_record.as_mut() {
                        profile.channels[local_idx].order = new_order;
                        profile_changed = true;
                    }
                }
            }
        }
    }

    if profile_changed {
        if let (Some(idx), Some(profile)) = (profile_idx, profile_record) {
            set.documents[idx].value =
                serde_json::to_value(profile).map_err(|_| DocumentError::InvalidDocument)?;
        }
    }
    Ok(())
}

fn normalize_recovery_image(
    lease: &dyn RestoreLease,
    mut set: DocumentSet,
    observed_revision: Revision,
) -> DocumentResult<ValidatedSyncDocuments> {
    // Older writers accepted these deletion markers. Ignore them only when reopening
    // an authenticated local journal, before applying today's document validation.
    set.tombstones
        .retain(|mark| !excluded_preference_document(mark.kind, &mark.id));
    validate_sync_documents(set, observed_revision)
        .and_then(|documents| lease.normalize_recovery_documents(documents))
        .map_err(|_| DocumentError::RecoveryRequired)
}

pub async fn recover_sync_restore(
    scope: SyncScope,
    backend: &dyn RestoreBackend,
    storage: &dyn JournalStore,
    protector: &dyn JournalProtector,
) -> DocumentResult<RecoveryOutcome> {
    validate_scope(&scope)?;
    let mut lease = backend.acquire(scope.clone(), None).await?;
    let Some(sealed) = storage.load(scope.clone()).await? else {
        lease.recover_without_journal()?;
        return Ok(RecoveryOutcome::NoPending);
    };
    let opened = open_sealed_journal(&scope, &sealed, protector)?;
    let mut journal = Journal {
        schema_version: 1,
        scope: opened.scope,
        operation_id: opened.operation_id,
        observed_revision: opened.observed_revision,
        phase: if opened.committed {
            Phase::Committed
        } else if opened.rolled_back {
            Phase::RolledBack
        } else {
            Phase::Prepared
        },
        before: opened.before,
        after: opened.after,
        local_before: opened.local_before,
    };
    let before = normalize_recovery_image(
        lease.as_ref(),
        journal.before.clone(),
        journal.observed_revision,
    )?;
    let after = normalize_recovery_image(
        lease.as_ref(),
        journal.after.clone(),
        journal.observed_revision,
    )?;
    if let Some(mut receipt) = lease.completed_restore(&journal.operation_id)? {
        lease.prepare_target(if receipt.committed { &after } else { &before }, None)?;
        lease.finish_local_state()?;
        receipt.journal_cleanup_pending = storage.clear(scope).await.is_err();
        return Ok(if receipt.committed {
            RecoveryOutcome::Committed(receipt)
        } else {
            RecoveryOutcome::RolledBack(receipt)
        });
    }
    lease.mark_recovery_pending(&journal.operation_id)?;
    lease.mark_journal_ready(&journal.operation_id)?;
    let committed = journal.phase == Phase::Committed;
    let target = if committed { &after } else { &before };
    let other = if committed { &before } else { &after };
    lease.prepare_target(target, None)?;

    // First verify current local before/after images before doing any destructive rewrite.
    let local_before_expected = (!committed).then_some(&journal.local_before);
    let initial_match =
        inspect_local_image(lease.as_mut(), target, other, local_before_expected).await;
    log::info!(
        "[e2ee-restore] stage=recovery_verify_images phase={} match={:?}",
        phase_label(journal.phase),
        initial_match,
    );

    let mut converged_without_rewrite = false;
    if initial_match == LocalImageMatch::MatchesTarget {
        lease.reload().await.map_err(|error| {
            log::warn!(
                "[e2ee-restore] stage=recovery_reload_verified error={error}; recovery_required"
            );
            DocumentError::RecoveryRequired
        })?;
        let post_reload_match =
            inspect_local_image(lease.as_mut(), target, other, local_before_expected).await;
        if post_reload_match == LocalImageMatch::MatchesTarget {
            converged_without_rewrite = true;
        } else {
            log::warn!(
                "[e2ee-restore] stage=recovery_post_reload_drift match={:?}; replaying target",
                post_reload_match,
            );
        }
    }

    if !converged_without_rewrite {
        replace_and_verify(lease.as_mut(), target.clone())
            .await
            .map_err(|error| {
                log::warn!(
                    "[e2ee-restore] stage=recovery_replay phase={} error={error}; recovery_required",
                    phase_label(journal.phase),
                );
                DocumentError::RecoveryRequired
            })?;
        if !committed {
            restore_local_rollback_state(lease.as_mut(), &journal.local_before)
                .await
                .map_err(|error| {
                    log::warn!(
                        "[e2ee-restore] stage=recovery_rollback_local_state error={error}; recovery_required"
                    );
                    DocumentError::RecoveryRequired
                })?;
        }
    }

    if !committed && journal.phase != Phase::RolledBack {
        journal.phase = Phase::RolledBack;
        save_journal(&journal, storage, protector)
            .await
            .map_err(|error| {
                log::warn!(
                    "[e2ee-restore] stage=recovery_save_rolled_back error={error}; recovery_required"
                );
                DocumentError::RecoveryRequired
            })?;
    }
    let receipt = finish(&journal, lease.as_mut(), storage).await?;
    Ok(if committed {
        RecoveryOutcome::Committed(receipt)
    } else {
        RecoveryOutcome::RolledBack(receipt)
    })
}

async fn save_journal(
    journal: &Journal,
    storage: &dyn JournalStore,
    protector: &dyn JournalProtector,
) -> DocumentResult<()> {
    let plaintext =
        Zeroizing::new(serde_json::to_vec(journal).map_err(|_| DocumentError::InvalidDocument)?);
    if plaintext.len() > MAX_JOURNAL_BYTES {
        return Err(DocumentError::PayloadTooLarge);
    }
    let ciphertext = protector.seal(&journal.scope, &journal.operation_id, &plaintext)?;
    if ciphertext.is_empty() || ciphertext.len() > MAX_JOURNAL_BYTES + 128 {
        return Err(DocumentError::JournalUnavailable);
    }
    storage
        .save(
            journal.scope.clone(),
            SealedJournal {
                operation_id: journal.operation_id.clone(),
                ciphertext,
            },
        )
        .await
}

async fn restore_local_rollback_state(
    lease: &mut dyn RestoreLease,
    expected: &SecretJson,
) -> DocumentResult<()> {
    lease.restore_rollback_state(expected).await?;
    if lease.capture_rollback_state(Some(expected)).await? != *expected {
        return Err(DocumentError::RecoveryRequired);
    }
    Ok(())
}

async fn inspect_local_image(
    lease: &mut dyn RestoreLease,
    target: &ValidatedSyncDocuments,
    other: &ValidatedSyncDocuments,
    expected_local_before: Option<&SecretJson>,
) -> LocalImageMatch {
    let Ok(snapshot) = lease.capture().await else {
        return LocalImageMatch::Unreadable;
    };
    let Ok(exported) = export_snapshot(snapshot) else {
        return LocalImageMatch::Unreadable;
    };
    let actual = exported.documents.documents();
    if same_logical_image(actual, target.documents()) {
        if let Some(expected_local) = expected_local_before {
            match lease.capture_rollback_state(Some(expected_local)).await {
                Ok(current_local) if current_local == *expected_local => {
                    LocalImageMatch::MatchesTarget
                }
                Ok(_) => LocalImageMatch::Diverged,
                Err(_) => LocalImageMatch::Unreadable,
            }
        } else {
            LocalImageMatch::MatchesTarget
        }
    } else if same_logical_image(actual, other.documents()) {
        LocalImageMatch::MatchesOther
    } else {
        LocalImageMatch::Diverged
    }
}

async fn replace_and_verify(
    lease: &mut dyn RestoreLease,
    expected: ValidatedSyncDocuments,
) -> DocumentResult<()> {
    lease.replace(expected.clone()).await.map_err(|error| {
        log::warn!("[e2ee-restore] stage=replace error={error}");
        error
    })?;
    lease.reload().await.map_err(|error| {
        log::warn!("[e2ee-restore] stage=reload error={error}");
        error
    })?;
    let snapshot = lease.capture().await.map_err(|error| {
        log::warn!("[e2ee-restore] stage=capture error={error}");
        error
    })?;
    let actual = export_snapshot(snapshot)
        .map_err(|error| {
            log::warn!("[e2ee-restore] stage=export_verify error={error}");
            error
        })?
        .documents;
    if !same_logical_image(&actual.set, &expected.set) {
        log_verify_mismatch(&expected.set, &actual.set);
        return Err(DocumentError::RecoveryRequired);
    }
    Ok(())
}

/// Logs strictly redacted document-kind diff counts (no secrets, paths, or contents).
fn log_verify_mismatch(expected: &DocumentSet, actual: &DocumentSet) {
    use std::collections::BTreeMap;
    let mut expected_map = BTreeMap::new();
    for doc in &expected.documents {
        expected_map.insert((doc.kind, doc.id.as_str()), &doc.value);
    }
    let mut actual_map = BTreeMap::new();
    for doc in &actual.documents {
        actual_map.insert((doc.kind, doc.id.as_str()), &doc.value);
    }
    let mut missing = BTreeMap::new();
    let mut extra = BTreeMap::new();
    let mut changed = BTreeMap::new();
    for (key, value) in &expected_map {
        match actual_map.get(key) {
            None => *missing.entry(format!("{:?}", key.0)).or_insert(0usize) += 1,
            Some(actual_value) if actual_value != value => {
                *changed.entry(format!("{:?}", key.0)).or_insert(0usize) += 1;
            }
            Some(_) => {}
        }
    }
    for key in actual_map.keys() {
        if !expected_map.contains_key(key) {
            *extra.entry(format!("{:?}", key.0)).or_insert(0usize) += 1;
        }
    }
    let tombstone_diff = expected.tombstones != actual.tombstones;
    log::warn!(
        "[e2ee-restore] stage=verify_mismatch missing={missing:?} extra={extra:?} changed={changed:?} tombstone_diff={tombstone_diff}"
    );
}

async fn finish(
    journal: &Journal,
    lease: &mut dyn RestoreLease,
    storage: &dyn JournalStore,
) -> DocumentResult<RestoreReceipt> {
    let mut receipt =
        lease.finish_restore(&journal.operation_id, journal.phase == Phase::Committed)?;
    lease.finish_local_state()?;
    receipt.journal_cleanup_pending = storage.clear(journal.scope.clone()).await.is_err();
    Ok(receipt)
}
