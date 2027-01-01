use openless_values::{AudioFrame, BoxFuture, BoxStream, Page, PageRequest, RecordId, RecordingId};

use crate::model::*;

pub trait HistoryStore: Send + Sync {
    fn state(&self) -> BoxFuture<'_, Result<HistoryState, HistoryError>>;

    fn read(&self, id: RecordId) -> BoxFuture<'_, Result<Option<DictationRecord>, HistoryError>>;

    /// Search orders results newest first with a stable tie-breaker.
    fn search(
        &self,
        query: HistoryQuery,
    ) -> BoxFuture<'_, Result<Page<DictationRecord>, HistoryError>>;

    fn usage(&self, query: UsageQuery) -> BoxFuture<'_, Result<Page<UsageEntry>, HistoryError>>;

    /// Return one count and duration bucket for each supplied local-day interval.
    fn activity(
        &self,
        days: Vec<TimeRange>,
    ) -> BoxFuture<'_, Result<Vec<ActivityBucket>, HistoryError>>;

    /// Commit record changes and related usage atomically. Retrying a completed operation
    /// with the same ID and payload returns success without applying it again.
    fn commit(&self, commit: HistoryCommit) -> BoxFuture<'_, Result<(), HistoryError>>;

    /// Deleting or detaching a recording queues removal in the same commit. A queued
    /// recording stays here until an acknowledgement follows successful physical removal.
    fn recordings_due_for_removal(
        &self,
        page: PageRequest,
    ) -> BoxFuture<'_, Result<Page<RecordingId>, HistoryError>>;
}

pub trait RecordingStore: Send + Sync {
    /// Publish the recording only after all frames have been stored successfully.
    fn write(&self, recording: RecordingWrite) -> BoxFuture<'_, Result<(), RecordingError>>;

    fn read(
        &self,
        recording: RecordingId,
    ) -> BoxFuture<'_, Result<BoxStream<'static, Result<AudioFrame, RecordingError>>, RecordingError>>;

    /// Removing an already-absent recording succeeds.
    fn remove(&self, recording: RecordingId) -> BoxFuture<'_, Result<(), RecordingError>>;
}
