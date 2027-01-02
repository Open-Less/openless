use crate::model::*;
use openless_credentials_contract::ProtectedInput;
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

/// No replication before consent. Stopping a run must preserve any unsettled publication.
pub trait SyncEnginePort: Send + Sync {
    /// Read account and local replica state without connecting to a provider.
    fn details(&self) -> BoxFuture<'_, Result<SyncDetails, SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
    /// Explicit provider authorization, independent of any disclosure or replica.
    fn sign_in(&self, _action: SyncSignIn) -> BoxFuture<'_, Result<SyncSignInStatus, SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
    /// Publish only the authorization returned by a specific completed poll.
    /// The caller commits its job before crossing this keychain write boundary.
    fn confirm_sign_in(&self, _flow: SyncFlowId) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async { Ok(()) })
    }
    /// An explicitly requested capability check has no access to user records.
    fn test_webdav(
        &self,
        _endpoint: String,
        _username: Option<String>,
        _secret: ProtectedInput,
    ) -> BoxFuture<'_, Result<ProtectedInput, SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
    fn encode_webdav(
        &self,
        _endpoint: &str,
        _username: Option<&str>,
        _secret: openless_credentials_contract::ProtectedInput,
    ) -> Result<openless_credentials_contract::ProtectedInput, SyncError> {
        Err(SyncError::Unsupported)
    }
    /// Parse locally before projection or persistence. Never contact the endpoint here.
    fn validate(&self, input: DestinationInput) -> Result<Destination, SyncError>;
    fn execute(
        &self,
        id: OperationId,
        consent: Consent,
        operation: SyncOperation,
    ) -> BoxFuture<'_, Result<SyncOutcome, SyncError>>;
    fn status(&self) -> BoxFuture<'_, Result<SyncState, SyncError>>;
    fn discard_recovery(&self, _token: ReconnectToken) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
    fn disconnect(&self) -> BoxFuture<'_, Result<(), SyncError>>;
}

/// One writer per binding. Each local edit updates its working value and ordered outbox
/// atomically. These calls run on a storage worker, with no transaction across an await.
pub trait SyncData: Send + Sync {
    fn bind(&self, binding: Binding) -> Result<(), SyncError>;
    /// Track a confirmed transfer locally. This must not enqueue another edit.
    fn mark_synced(
        &self,
        consent: &Consent,
        at: openless_values::WallTimestamp,
    ) -> Result<(), SyncError>;
    fn head(&self, scopes: &Scopes) -> Result<ReplicaHead, SyncError>;
    /// Stable order. Checkpoints include clean values and explicit deletions.
    fn scan(
        &self,
        scopes: &Scopes,
        mode: Scan,
        emit: &mut dyn FnMut(ReplicaRecord) -> Result<(), SyncError>,
    ) -> Result<(), SyncError>;
    /// Backends may count pending rows directly without decoding private values.
    fn pending_count(&self, scopes: &Scopes) -> Result<u64, SyncError> {
        let mut count = 0;
        self.scan(scopes, Scan::Pending, &mut |_| {
            count += 1;
            Ok(())
        })?;
        Ok(count)
    }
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
