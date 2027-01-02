//! History workflows. The store owns ordering, optimistic writes and durable removal intents.
mod report;
mod reprocess;
use openless_history_contract::*;
pub use openless_history_contract::{Report, Usage};
use openless_providers_contract::ProviderError;
use openless_values::*;
pub use reprocess::{
    Inference, ReprocessContext, Reprocessing, eligible, pipeline_stage, unreported_call,
    usage_role, word_count,
};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Audio(RecordingError),
    Store(HistoryError),
    Provider(ProviderError),
}
impl From<HistoryError> for Error {
    fn from(value: HistoryError) -> Self {
        Self::Store(value)
    }
}
impl From<ProviderError> for Error {
    fn from(value: ProviderError) -> Self {
        Self::Provider(value)
    }
}

/// Clear History excludes Quick Notes. A newer client's source has no
/// inferred deletion policy and can only be removed explicitly.
pub fn clearable(row: &DictationRecord) -> bool {
    row.source != RecordSource::QuickNote && row.pipeline.original_source.is_none()
}
fn settled(row: &DictationRecord) -> bool {
    clearable(row)
        && (row.source == RecordSource::Qa
            || !matches!(
                row.pipeline.error_code.as_deref(),
                Some("recording" | "selectionProcessing")
            ))
}
pub struct History<'a> {
    store: &'a dyn HistoryStore,
    audio: &'a dyn RecordingStore,
}

fn first_page() -> PageRequest {
    PageRequest {
        after: None,
        limit: 128.try_into().unwrap(),
    }
}

impl<'a> History<'a> {
    pub fn new(store: &'a dyn HistoryStore, audio: &'a dyn RecordingStore) -> Self {
        Self { store, audio }
    }

    /// Collect a complete filtered selection before applying batch mutations.
    pub async fn find(
        &self,
        text: Option<String>,
        time: Option<TimeRange>,
        channel: Option<ChannelId>,
    ) -> Result<Vec<DictationRecord>, Error> {
        let mut query = HistoryQuery {
            source: None,
            text,
            channel,
            time,
            page: first_page(),
        };
        let mut result = Vec::new();
        loop {
            let page = self.store.search(query.clone()).await?;
            result.extend(page.items);
            if page.next.is_none() {
                return Ok(result);
            }
            query.page.after = page.next;
        }
    }

    /// Count recordings independently from text rows. Collect only mutation
    /// receipts while paging, then commit to avoid shifting the read cursor.
    pub async fn prune(
        &self,
        now: WallTimestamp,
        days: u32,
        max_records: Option<u32>,
        max_audio: Option<u32>,
        op: &mut impl FnMut() -> OperationId,
    ) -> Result<(), Error> {
        self.prune_after(now, days, max_records, max_audio, None, op)
            .await
    }
    /// A write spends only its own history budget. On an explicit policy
    /// edit, evaluate both budgets independently in the same ordered scan.
    pub async fn prune_after(
        &self,
        now: WallTimestamp,
        days: u32,
        max_records: Option<u32>,
        max_audio: Option<u32>,
        source: Option<RecordSource>,
        op: &mut impl FnMut() -> OperationId,
    ) -> Result<(), Error> {
        // Never let corrupt imported limits authorize destructive pruning.
        let max_records = match max_records {
            Some(n) if !(5..=200).contains(&n) => None,
            Some(n) => Some(n),
            None => Some(200),
        };
        let max_audio = match max_audio {
            Some(0) => None,
            Some(n) => Some(n),
            None => Some(200),
        };
        let cutoff = now.0.saturating_sub(i64::from(days) * 86_400_000);
        let mut query = HistoryQuery {
            source: None,
            text: None,
            channel: None,
            time: None,
            page: first_page(),
        };
        let mut counts = [0u64; 2];
        let mut audio = 0u64;
        let mut changes = Vec::new();
        loop {
            let page = self.store.search(query.clone()).await?;
            for row in page.items {
                if !settled(&row) {
                    continue;
                }
                let ask = row.source == RecordSource::Qa;
                let records = &mut counts[usize::from(ask)];
                let selected = source.is_none_or(|s| (s == RecordSource::Qa) == ask);
                if selected
                    && (days > 0 && row.captured_at.0 < cutoff
                        || max_records.is_some_and(|v| *records >= u64::from(v)))
                {
                    changes.push(HistoryChange::Delete {
                        record: row.id,
                        expected_revision: row.revision,
                    });
                    continue;
                }
                *records += 1;
                if let Some(recording) = row.recording {
                    audio += 1;
                    if max_audio.is_some_and(|v| audio > u64::from(v)) {
                        changes.push(HistoryChange::DetachRecording {
                            record: row.id,
                            expected_revision: row.revision,
                            recording,
                        });
                    }
                }
            }
            query.page.after = page.next;
            if query.page.after.is_none() {
                break;
            }
        }
        for change in changes {
            self.store
                .commit(HistoryCommit {
                    operation: op(),
                    change,
                })
                .await?
        }
        self.drain(op).await
    }

    pub async fn cleanup(
        &self,
        now: WallTimestamp,
        op: &mut impl FnMut() -> OperationId,
    ) -> Result<(), Error> {
        let policy = self.store.state().await?.retention;
        if policy != RecordingRetention::KeepIndefinitely {
            let mut query = HistoryQuery {
                source: None,
                text: None,
                time: None,
                channel: None,
                page: first_page(),
            };
            loop {
                let page = self.store.search(query.clone()).await?;
                for row in page.items {
                    if !settled(&row) {
                        continue;
                    }
                    let Some(recording) = row.recording else {
                        continue;
                    };
                    if let RecordingRetention::KeepFor(interval) = policy {
                        let age = now.0.saturating_sub(row.captured_at.0);
                        if age < 0 || Duration::from_millis(age as u64) < interval {
                            continue;
                        }
                    }
                    self.store
                        .commit(HistoryCommit {
                            operation: op(),
                            change: HistoryChange::DetachRecording {
                                record: row.id,
                                expected_revision: row.revision,
                                recording,
                            },
                        })
                        .await?;
                }
                if page.next.is_none() {
                    break;
                }
                query.page.after = page.next;
            }
        }
        self.drain(op).await
    }

    /// One compare-and-delete per record. A conflict leaves subsequent records untouched.
    pub async fn delete(
        &self,
        selection: &[(RecordId, Revision)],
        op: &mut impl FnMut() -> OperationId,
    ) -> Result<(), Error> {
        for &(record, expected_revision) in selection {
            self.store
                .commit(HistoryCommit {
                    operation: op(),
                    change: HistoryChange::Delete {
                        record,
                        expected_revision,
                    },
                })
                .await?;
        }
        self.drain(op).await
    }
    async fn drain(&self, op: &mut impl FnMut() -> OperationId) -> Result<(), Error> {
        // Acknowledgement shrinks the queue. Advancing an offset would skip work.
        loop {
            let due = self.store.recordings_due_for_removal(first_page()).await?;
            if due.items.is_empty() {
                return Ok(());
            }
            for recording in due.items {
                self.audio.remove(recording).await.map_err(Error::Audio)?;
                self.store
                    .commit(HistoryCommit {
                        operation: op(),
                        change: HistoryChange::AcknowledgeRecordingRemoval(recording),
                    })
                    .await?;
            }
        }
    }
}
