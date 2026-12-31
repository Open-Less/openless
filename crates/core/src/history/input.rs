//! Commit a finished dictation or selection and notify observers after
//! history and activity have both settled. Independent stores can fail
//! separately without turning a successful insertion into an error.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::config::Clock;
use crate::errors::BackendErrorCode;
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::types::{
    DictationSession, HistoryChange, NotificationLevel, NotificationPayload, SessionId,
    VocabularyChange,
};
use crate::{ActivityStore, BackendError, DictionaryStore, HistoryStore, UserPreferences};

pub(crate) struct InputHistory {
    pub(crate) entries: Arc<HistoryStore>,
    pub(crate) recovery: super::recovery::Recovery,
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
            recovery: Default::default(),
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

    pub(crate) fn write_session(
        &self,
        session: DictationSession,
        preferences: &UserPreferences,
    ) -> Result<(), BackendError> {
        let mut session = session;
        // Retry only the stable-ID transaction. SQLite already waits up to five
        // seconds for a writer, so never repeat an exhausted busy timeout.
        retry_busy(|| {
            self.entries.upsert_delivery(
                &mut session,
                preferences.history_retention_days,
                preferences.history_max_entries,
            )
        })?;
        // Retention can discard an older pending session as it settles.
        if !self.entries.contains(&session.id)? {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "history entry was not retained",
            ));
        }
        Ok(())
    }

    pub(crate) fn archive(&self, session: DictationSession, preferences: &UserPreferences) -> bool {
        let id = uuid::Uuid::parse_str(&session.id)
            .ok()
            .map(SessionId::from_uuid);
        match self.write_session(session, preferences) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("input history write unconfirmed: {:?}", error.code);
                self.events.publish(
                    id,
                    BackendEventKind::Notification(NotificationPayload {
                        action_url: None,
                        level: NotificationLevel::Warning,
                        message: super::HISTORY_WRITE_WARNING.into(),
                    }),
                );
                false
            }
        }
    }

    pub(crate) fn complete(
        &self,
        mut session: DictationSession,
        preferences: &UserPreferences,
    ) -> bool {
        let date = self.clock.today_local().to_string();
        let app = session.app_name.clone();
        let duration = session.duration_ms.unwrap_or_default();
        let chars = session.final_text.chars().count() as u64;
        session.dictionary_entry_count = match self.record_hits(&session.final_text) {
            Ok(hits) => Some(hits.min(u64::from(u32::MAX)) as u32),
            Err(_) => {
                log::warn!("failed to record input vocabulary hits");
                None
            }
        };

        let saved = self.archive(session, preferences);
        if self.activity.bump(&date, chars, duration).is_err() {
            log::warn!("failed to persist input activity");
        }
        if self.activity.bump_app(&date, app.as_deref()).is_err() {
            log::warn!("failed to persist application activity");
        }
        if saved {
            self.publish_changed();
        }
        saved
    }
}

fn retry_busy(mut write: impl FnMut() -> Result<(), BackendError>) -> Result<(), BackendError> {
    use std::time::{Duration, Instant};

    let start = Instant::now();
    for delay in [10, 30] {
        match write() {
            Err(error)
                if start.elapsed() < Duration::from_millis(150)
                    && (error.code == BackendErrorCode::Busy
                        || (error.code == BackendErrorCode::Persistence
                            && [
                                "database is locked",
                                "database table is locked",
                                "database is busy",
                            ]
                            .iter()
                            .any(|message| error.message.contains(*message)))) =>
            {
                std::thread::sleep(Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    write()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_busy_retries_only_the_same_history_write() {
        let mut calls = 0;
        retry_busy(|| {
            calls += 1;
            if calls == 1 {
                Err(BackendError::new(BackendErrorCode::Busy, "busy"))
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(calls, 2);
    }

    #[test]
    fn locked_database_is_bounded_and_other_storage_errors_are_not_retried() {
        for (message, expected) in [("database is locked", 3), ("disk full", 1)] {
            let mut calls = 0;
            let error = retry_busy(|| {
                calls += 1;
                Err(BackendError::new(BackendErrorCode::Persistence, message))
            })
            .unwrap_err();
            assert_eq!(error.message, message);
            assert_eq!(calls, expected);
        }
    }
}
