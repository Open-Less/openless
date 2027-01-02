//! History workflows. The store owns ordering, optimistic writes and durable removal intents.
mod report;
mod reprocess;
use openless_history_contract::*;
use openless_providers_contract::ProviderError;
use openless_values::*;
pub use report::{Report, Usage};
pub use reprocess::Inference;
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

    pub async fn cleanup(
        &self,
        now: WallTimestamp,
        op: &mut impl FnMut() -> OperationId,
    ) -> Result<(), Error> {
        let policy = self.store.state().await?.retention;
        if policy != RecordingRetention::KeepIndefinitely {
            let mut query = HistoryQuery {
                text: None,
                time: None,
                channel: None,
                page: first_page(),
            };
            loop {
                let page = self.store.search(query.clone()).await?;
                for row in page.items {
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
