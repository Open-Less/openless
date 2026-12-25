//! Commit a finished dictation or selection and notify observers after
//! history and activity have both settled. Independent stores can fail
//! separately without turning a successful insertion into an error.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::config::Clock;
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::types::{DictationSession, HistoryChange, VocabularyChange};
use crate::{ActivityStore, BackendError, DictionaryStore, HistoryStore, UserPreferences};

pub(crate) struct InputHistory {
    pub(crate) entries: Arc<HistoryStore>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) revision: Arc<AtomicU64>,
    pub(crate) vocabulary_revision: AtomicU64,
    activity: Arc<ActivityStore>,
    vocabulary: Arc<DictionaryStore>,
    events: BackendEventPublisher,
}

impl InputHistory {
    pub(crate) fn new(
        entries: Arc<HistoryStore>,
        activity: Arc<ActivityStore>,
        vocabulary: Arc<DictionaryStore>,
        clock: Arc<dyn Clock>,
        events: BackendEventPublisher,
    ) -> Self {
        Self {
            entries,
            activity,
            vocabulary,
            clock,
            events,
            revision: Arc::new(AtomicU64::new(0)),
            vocabulary_revision: AtomicU64::new(0),
        }
    }

    pub(crate) fn publish_changed(&self) {
        let revision = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::HistoryChanged(HistoryChange { revision }),
        );
    }

    pub(crate) fn publish_vocabulary_changed(&self) {
        let revision = self.vocabulary_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::VocabularyChanged(VocabularyChange { revision }),
        );
    }

    pub(crate) fn record_hits(&self, text: &str) -> Result<u64, BackendError> {
        let hits = self.vocabulary.record_hits(text)?;
        if hits > 0 {
            self.publish_vocabulary_changed();
        }
        Ok(hits)
    }

    pub(crate) fn complete(&self, mut session: DictationSession, preferences: &UserPreferences) {
        let date = self.clock.today_local().format("%Y-%m-%d").to_string();
        let app = session.app_name.clone();
        let duration = session.duration_ms.unwrap_or_default();
        let chars = session.final_text.chars().count() as u64;
        session.dictionary_entry_count = match self.record_hits(&session.final_text) {
            Ok(hits) => Some(hits.min(u64::from(u32::MAX)) as u32),
            Err(error) => {
                log::warn!("failed to record input vocabulary hits: {error}");
                None
            }
        };

        let history = self
            .entries
            .upsert_with_retention(
                session,
                preferences.history_retention_days,
                preferences.history_max_entries,
            )
            .inspect_err(|error| log::warn!("failed to persist completed input: {error}"));
        let activity = self
            .activity
            .bump(&date, chars, duration)
            .inspect_err(|error| log::warn!("failed to persist input activity: {error}"));
        let application = self
            .activity
            .bump_app(&date, app.as_deref())
            .inspect_err(|error| log::warn!("failed to persist application activity: {error}"));
        if history.is_ok() || activity.is_ok() || application.is_ok() {
            self.publish_changed();
        }
    }
}
