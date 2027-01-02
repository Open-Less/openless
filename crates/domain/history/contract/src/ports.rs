use openless_values::{AudioFrame, BoxFuture, BoxStream, Page, PageRequest, RecordId, RecordingId};

use crate::model::*;

pub trait HistoryStore: Send + Sync {
    fn state(&self) -> BoxFuture<'_, Result<HistoryState, HistoryError>>;

    fn read(&self, id: RecordId) -> BoxFuture<'_, Result<Option<DictationRecord>, HistoryError>>;

    /// External inference must exclude known local material markers. Stores
    /// with private legacy markers return a sanitized copy, retaining the
    /// underlying record and its local display text.
    fn for_inference(
        &self,
        record: DictationRecord,
    ) -> BoxFuture<'_, Result<DictationRecord, HistoryError>> {
        Box::pin(async move { Ok(record) })
    }
    /// Search orders results newest first with a stable tie-breaker.
    fn search(
        &self,
        query: HistoryQuery,
    ) -> BoxFuture<'_, Result<Page<DictationRecord>, HistoryError>>;

    /// Records still present locally, including retained Quick Notes. Stores
    /// with an index can count them directly without reading any transcript.
    fn retained_count(&self) -> BoxFuture<'_, Result<u64, HistoryError>> {
        Box::pin(async move {
            let mut total = 0_u64;
            let mut after = None;
            loop {
                let page = self
                    .search(HistoryQuery {
                        time: None,
                        source: None,
                        text: None,
                        channel: None,
                        page: PageRequest {
                            after: after.clone(),
                            limit: 200.try_into().unwrap(),
                        },
                    })
                    .await?;
                total = total
                    .checked_add(page.items.len() as u64)
                    .ok_or(HistoryError::Unavailable)?;
                if page.next.is_none() {
                    return Ok(total);
                }
                if page.items.is_empty() || after == page.next {
                    return Err(HistoryError::Unavailable);
                }
                after = page.next;
            }
        })
    }

    fn usage(&self, query: UsageQuery) -> BoxFuture<'_, Result<Page<UsageEntry>, HistoryError>>;

    /// Return one count and duration bucket for each supplied local-day interval.
    fn activity(
        &self,
        days: Vec<TimeRange>,
    ) -> BoxFuture<'_, Result<Vec<ActivityBucket>, HistoryError>>;

    /// When the store retains imported day-level application totals, it owns
    /// deduplication against records that were already counted at migration.
    fn application_activity(
        &self,
        _time: TimeRange,
    ) -> BoxFuture<
        '_,
        Result<Option<std::collections::BTreeMap<String, ActivityBucket>>, HistoryError>,
    > {
        Box::pin(async { Ok(None) })
    }

    /// Commit record changes and related usage atomically. Retrying a completed operation
    /// with the same ID and payload returns success without applying it again.
    fn commit(&self, commit: HistoryCommit) -> BoxFuture<'_, Result<(), HistoryError>>;

    /// Commit a capture and its private local attachments under one operation.
    /// A store without local previews still retains the underlying dictation.
    fn capture_with_materials(
        &self,
        commit: HistoryCommit,
        _items: Vec<RetainedMaterial>,
    ) -> BoxFuture<'_, Result<(), HistoryError>> {
        self.commit(commit)
    }
    fn materials(
        &self,
        _record: RecordId,
        _expected: openless_values::Revision,
    ) -> BoxFuture<'_, Result<Vec<HistoryMaterial>, HistoryError>> {
        Box::pin(async { Err(HistoryError::Unavailable) })
    }
    fn preview_material(
        &self,
        _record: RecordId,
        _expected: openless_values::Revision,
        _sequence: u32,
    ) -> BoxFuture<'_, Result<Vec<u8>, HistoryError>> {
        Box::pin(async { Err(HistoryError::Unavailable) })
    }
    fn remove_material(
        &self,
        _record: RecordId,
        _expected: openless_values::Revision,
        _sequence: u32,
    ) -> BoxFuture<'_, Result<(), HistoryError>> {
        Box::pin(async { Err(HistoryError::Unavailable) })
    }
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
