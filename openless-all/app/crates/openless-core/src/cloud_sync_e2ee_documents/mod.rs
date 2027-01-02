//! Client-side logical documents for encrypted sync. No network or UI effects live here.

mod export;
pub(crate) use export::legacy_builtin_style_id;
mod limited;
mod merge;
pub mod mobile_whitelist;
pub mod registry;
mod restore;
mod restore_diagnostics;
mod types;
mod validate;

pub use crate::cloud_sync_e2ee_protocol::types::{
    DocumentKind, DocumentSet, LogicalDocument, Revision, SourceDevice, Tombstone,
};
pub use export::{
    activity_record, export_provider_credentials_for_sync, export_snapshot, export_style_packs,
    export_sync_documents, secret_rows, ui_preferences, vocabulary_records,
};
pub use limited::{
    AllowedSyncScope, ConfirmedVocabularySelection, LimitedMergePreview, LimitedSyncDocuments,
    LIMITED_SYNC_NAMESPACE,
};
pub use merge::{
    diff_local_replace_documents, diff_sync_documents, record_missing_tombstones, ConflictChoice,
    ConflictReason, ConflictSide, MergePreview, RedactedConflict,
};
pub use restore::{
    apply_sync_restore, prepare_sync_restore, recover_sync_restore, CryptoJournalProtector,
    JournalProtector, JournalStore, RecoveryOutcome, RestorePlan, RestoreReceipt, SealedJournal,
};
pub use types::*;
pub(crate) use validate::{identifier, validate_scope};
pub use validate::{validate_credential_set, validate_icon, validate_sync_documents};

pub(crate) fn is_optional_portable_preference(id: &str) -> bool {
    // These fields have a meaningful absent state. In particular, a journal's
    // before image may predate the first V2 capsule mode. Rebuilding that image
    // must clear a V2 value partially written by the failed target, not retain
    // it from the receiver's current preferences and fail strict verification.
    // Translation target language lists default to empty and were added after
    // some saved baselines. A missing value without a tombstone is materialized
    // from the receiver, while an explicit tombstone clears the list.
    matches!(
        id,
        "translationShiftTapCount" | "capsuleDisplayModeV2" | "translationTargetLanguages"
    )
}

fn is_legacy_leaked_device_asr_provider(provider: &str) -> bool {
    matches!(
        provider,
        "experimental-sensevoice" | "ios-sensevoice" | "apple-whisper"
    )
}

fn is_legacy_leaked_device_asr_doc_id(id: &str) -> bool {
    matches!(
        id,
        "asr:experimental-sensevoice" | "asr:ios-sensevoice" | "asr:apple-whisper"
    )
}

/// Earlier desktop builds exported `experimental-sensevoice` (macOS local SenseVoice)
/// as a global channel document before it was classified as device-local. Strip those
/// legacy leaked channel + credential documents (and matching tombstones) during
/// validation so existing vaults remain valid across every decrypt/unlock/merge path
/// and never propagate machine-local models to other devices.
pub(super) fn strip_legacy_leaked_device_channels(
    set: &mut crate::cloud_sync_e2ee_protocol::types::DocumentSet,
) {
    let mut leaked_ids = std::collections::BTreeSet::new();
    for doc in &set.documents {
        if doc.kind == DocumentKind::Channels {
            let is_asr = doc
                .value
                .get("namespace")
                .and_then(serde_json::Value::as_str)
                == Some("asr");
            let provider = doc
                .value
                .get("providerType")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if is_asr && is_legacy_leaked_device_asr_provider(provider) {
                leaked_ids.insert(doc.id.clone());
            }
        }
    }
    let should_strip = |kind: DocumentKind, id: &str| {
        matches!(
            kind,
            DocumentKind::Channels | DocumentKind::ProviderCredentials
        ) && (leaked_ids.contains(id) || is_legacy_leaked_device_asr_doc_id(id))
    };
    set.documents.retain(|doc| !should_strip(doc.kind, &doc.id));
    set.tombstones
        .retain(|mark| !should_strip(mark.kind, &mark.id));
}

pub fn parse_redacted_sync_documents(
    bytes: &[u8],
    observed_revision: crate::cloud_sync_e2ee_protocol::types::Revision,
) -> DocumentResult<ValidatedSyncDocuments> {
    let mut set = crate::cloud_sync_e2ee_protocol::types::DocumentSet::from_json_bytes(bytes)
        .map_err(|_| DocumentError::InvalidDocument)?;
    strip_legacy_leaked_device_channels(&mut set);
    let channel_ids: Vec<_> = set
        .documents
        .iter()
        .filter(|document| document.kind == DocumentKind::Channels)
        .map(|document| document.id.clone())
        .collect();
    for channel_id in channel_ids {
        let (namespace, id) = channel_id
            .split_once(':')
            .ok_or(DocumentError::InvalidDocument)?;
        if !matches!(namespace, "asr" | "llm" | "omni") {
            return Err(DocumentError::InvalidDocument);
        }
        set.documents
            .push(crate::cloud_sync_e2ee_protocol::types::LogicalDocument {
                id: channel_id.clone(),
                kind: DocumentKind::ProviderCredentials,
                schema_version: DOCUMENT_SCHEMA_VERSION,
                value: serde_json::json!({
                    "channelId": id,
                    "namespace": namespace,
                    "accounts": {}
                }),
            });
    }
    let mut validated = validate_sync_documents(set, observed_revision)?;
    validated
        .set
        .documents
        .retain(|document| document.kind != DocumentKind::ProviderCredentials);
    Ok(validated)
}

/// Revalidate a logical set after a bundle adapter restores target-device-only fields.
pub fn revalidate_sync_documents(
    documents: crate::cloud_sync_e2ee_protocol::types::DocumentSet,
    observed_revision: crate::cloud_sync_e2ee_protocol::types::Revision,
) -> DocumentResult<ValidatedSyncDocuments> {
    validate_sync_documents(documents, observed_revision)
}

/// Parses and validates a bounded logical document set.
pub fn parse_sync_documents(
    bytes: &[u8],
    observed_revision: crate::cloud_sync_e2ee_protocol::types::Revision,
) -> DocumentResult<ValidatedSyncDocuments> {
    let mut set = crate::cloud_sync_e2ee_protocol::types::DocumentSet::from_json_bytes(bytes)
        .map_err(|_| DocumentError::InvalidDocument)?;
    strip_legacy_leaked_device_channels(&mut set);
    validate_sync_documents(set, observed_revision)
}

pub fn serialize_sync_documents(documents: &ValidatedSyncDocuments) -> DocumentResult<Vec<u8>> {
    serde_json::to_vec(documents.documents()).map_err(|_| DocumentError::InvalidDocument)
}

#[cfg(test)]
mod limited_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod tests;
