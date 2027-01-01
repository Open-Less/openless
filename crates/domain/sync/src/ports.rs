use crate::model::*;
use openless_values::{BoxFuture, Generation, OperationId, Revision};

/// Reload before scheduling any work. Persist only the reviewed proposal, atomically
/// rejecting stale acceptance if the settings revision has changed.
pub trait SyncPreferences: Send + Sync {
    fn load(&self) -> BoxFuture<'_, Result<(Revision, SyncSettings), SyncError>>;
    fn save(
        &self,
        expected: Revision,
        settings: SyncSettings,
    ) -> BoxFuture<'_, Result<Revision, SyncError>>;
}

/// No network work before consent. Stopping a run must preserve any unsettled publication.
pub trait SyncEnginePort: Send + Sync {
    /// Parse locally before projection or persistence. Never contact the endpoint here.
    fn validate(&self, input: DestinationInput) -> Result<Destination, SyncError>;
    fn execute(
        &self,
        id: OperationId,
        consent: Consent,
        operation: SyncOperation,
    ) -> BoxFuture<'_, Result<SyncOutcome, SyncError>>;
    fn status(&self) -> BoxFuture<'_, Result<SyncState, SyncError>>;
    fn disconnect(&self) -> BoxFuture<'_, Result<(), SyncError>>;
}

/// One writer per binding. Each local edit updates its working value and ordered outbox
/// atomically. These calls run on a storage worker, with no transaction across an await.
pub trait SyncData: Send + Sync {
    fn bind(&self, binding: Binding) -> Result<(), SyncError>;
    fn head(&self, scopes: &Scopes) -> Result<ReplicaHead, SyncError>;
    /// Stable order. Checkpoints include clean values and explicit deletions.
    fn scan(
        &self,
        scopes: &Scopes,
        mode: Scan,
        emit: &mut dyn FnMut(ReplicaRecord) -> Result<(), SyncError>,
    ) -> Result<(), SyncError>;
    fn conflicts(&self, scopes: &Scopes) -> Result<Vec<ReplicaRecord>, SyncError>;

    /// Reject stale generations. Settlement atomically moves the base, applies staged merges,
    /// advances the anchor and clears the settled journal. Only published rows through the
    /// frozen cut may leave the outbox. An absent record never denotes deletion.
    fn commit(&self, expected: Generation, change: ReplicaChange) -> Result<Generation, SyncError>;
}

/// Shares one transaction authority with SyncData. Freezing captures the selected working
/// rows and intent together. Progress updates preserve that frozen set and generation.
pub trait SyncJournal: Send + Sync {
    fn load(&self) -> Result<Option<Publication>, SyncError>;
    /// Confirm uploads only for the matching head and object set. Discard only after
    /// proof of non-publication, preserving working rows, base, anchor and outbox.
    fn apply(&self, expected: Generation, change: JournalChange) -> Result<(), SyncError>;
}
