//! Project native data through the same validated, protected restore path as local migration.
//! The native generation and the ledger generation guard different transactions.
#[cfg(test)]
mod backend_tests;
mod projection;
#[cfg(test)]
mod tests;

use super::{document_error, SyncResult};
use crate::local_documents::{DocumentError, ExportedDocuments, RestoreContext, Revision};
use crate::local_store::{CoreSyncStore, NativeSelection};
use openless_sync_client::{LocalRecord, Scopes, SyncScope};
use projection::Projection;
pub(crate) use projection::{is_channel_selection, CHANNEL_SELECTIONS};

pub(super) async fn capture(
    store: &CoreSyncStore,
    scopes: &Scopes,
    mobile: bool,
) -> SyncResult<(Revision, Vec<LocalRecord>)> {
    snapshot(store, scopes, mobile, false).await
}

/// Factory defaults on a joining device do not constitute competing user edits.
pub(super) async fn capture_initial(
    store: &CoreSyncStore,
    scopes: &Scopes,
    mobile: bool,
) -> SyncResult<(Revision, Vec<LocalRecord>)> {
    snapshot(store, scopes, mobile, true).await
}

fn selection(scopes: &Scopes) -> NativeSelection {
    NativeSelection {
        history: scopes.contains(&SyncScope::History),
        credentials: scopes.contains(&SyncScope::Credentials),
    }
}

async fn read(store: &CoreSyncStore, scopes: &Scopes) -> SyncResult<ExportedDocuments> {
    store
        .export_scope(store.projection_scope(selection(scopes)))
        .await
        .map_err(document_error)
}

async fn snapshot(
    store: &CoreSyncStore,
    scopes: &Scopes,
    mobile: bool,
    joining: bool,
) -> SyncResult<(Revision, Vec<LocalRecord>)> {
    let current = read(store, scopes).await?;
    let projection = Projection::new(store.platform_profile(), scopes, mobile);
    let rows = projection
        .records(current.documents.documents(), joining)
        .map_err(document_error)?;
    Ok((current.generation, rows))
}

/// Return the actual normalized native image for the ledger's applied marker. A competing
/// local mutation leaves that marker untouched, so a retry ingests the edit before pulling.
pub(super) async fn apply(
    store: &CoreSyncStore,
    scopes: &Scopes,
    generation: Revision,
    rows: Vec<LocalRecord>,
    mobile: bool,
) -> SyncResult<Vec<LocalRecord>> {
    let current = read(store, scopes).await?;
    if current.generation != generation {
        return Err(document_error(DocumentError::SourceChanged));
    }
    let projection = Projection::new(store.platform_profile(), scopes, mobile);
    let before = projection
        .records(current.documents.documents(), false)
        .map_err(document_error)?;
    let Some(target) = projection
        .overlay(&current.documents, &before, rows)
        .map_err(document_error)?
    else {
        return Ok(before);
    };
    let context = RestoreContext {
        scope: store.projection_scope(selection(scopes)),
        operation_id: uuid::Uuid::new_v4().to_string(),
        observed_revision: target.observed_revision(),
        local_generation: generation,
        target_device: store.device(),
    };
    let result = store
        .restore_scope(target, context)
        .await
        .map_err(document_error)?;
    if generation.checked_next().ok() != Some(result.generation) {
        return Err(document_error(DocumentError::SourceChanged));
    }
    projection
        .records(result.documents.documents(), false)
        .map_err(document_error)
}
