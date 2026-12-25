//! Local history, activity and retranscription operations.

use super::*;

impl OpenLessBackend {
    pub fn list_history(&self) -> Result<Vec<DictationSession>, BackendError> {
        self.history.list()
    }

    pub fn enable_main_dictation_trace(&self) {
        self.main_dictation_trace.enable();
    }

    pub fn main_dictation_trace_enabled(&self) -> bool {
        self.main_dictation_trace.enabled()
    }

    pub fn trace_main_dictation_app_route(&self, event: &crate::BackendEvent, emitted: bool) {
        self.main_dictation_trace.app_route(event, emitted);
    }

    pub(in crate::api) fn trace_main_dictation_history(
        &self,
        session: SessionId,
        checkpoint: &'static str,
    ) {
        let Some(previous) = self.main_dictation_trace.previous(session) else {
            return;
        };
        let Ok(records) = self.list_history() else {
            self.main_dictation_trace.record(
                session,
                format_args!("stage=history checkpoint={checkpoint} status=unavailable"),
            );
            return;
        };
        let status = |id: SessionId| {
            let id = id.to_string();
            let Some(row) = records.iter().find(|row| row.id == id) else {
                return "absent";
            };
            match (
                !row.raw_transcript.trim().is_empty(),
                !row.final_text.trim().is_empty(),
            ) {
                (true, true) => "raw_and_final",
                (true, false) => "raw_only",
                (false, true) => "final_only",
                (false, false) => "empty",
            }
        };
        self.main_dictation_trace.record(
            session,
            format_args!(
                "stage=history checkpoint={checkpoint} current={} previous={}",
                status(session),
                previous.map_or("none", status),
            ),
        );
    }

    pub fn recent_history_within_minutes(
        &self,
        minutes: u32,
    ) -> Result<Vec<DictationSession>, BackendError> {
        self.history.recent_within_minutes(minutes)
    }

    pub fn list_activity(&self) -> Result<Vec<ActivityDay>, BackendError> {
        self.activity.snapshot()
    }

    pub fn list_activity_apps(&self, year: u32) -> Result<Vec<(String, u32)>, BackendError> {
        self.activity.app_counts(&format!("{year:04}-"))
    }

    pub fn record_activity(
        &self,
        date: &str,
        chars: u64,
        duration_ms: u64,
    ) -> Result<(), BackendError> {
        self.activity.bump(date, chars, duration_ms)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn append_history(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        self.history
            .append_with_retention(session, retention_days, max_entries)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn upsert_history(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        self.history
            .upsert_with_retention(session, retention_days, max_entries)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn delete_history(&self, id: &str) -> Result<(), BackendError> {
        self.delete_history_if_present(id).map(|_| ())
    }

    pub(crate) fn delete_history_if_present(&self, id: &str) -> Result<bool, BackendError> {
        let removed = self.history.delete(id)?;
        if removed {
            self.publish_history_changed();
        }
        Ok(removed)
    }

    pub fn delete_history_reference_image(
        &self,
        id: &str,
        sequence: u32,
    ) -> Result<Option<DictationSession>, BackendError> {
        let updated = self.history.delete_reference_image(id, sequence)?;
        if updated.is_some() {
            self.publish_history_changed();
        }
        Ok(updated)
    }

    pub fn update_history_entry(&self, session: DictationSession) -> Result<bool, BackendError> {
        let updated = self.history.update_entry(session)?;
        if updated {
            self.publish_history_changed();
        }
        Ok(updated)
    }

    pub fn apply_history_repolish(
        &self,
        session_id: &str,
        text: String,
        style_pack_id: Option<String>,
    ) -> Result<DictationSession, BackendError> {
        if text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "repolish text is empty",
            ));
        }
        let mut entry = self
            .list_history()?
            .into_iter()
            .find(|entry| entry.id == session_id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
            })?;
        if entry.source != HistorySource::QuickNote {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "only quick-note history can apply repolish results",
            ));
        }
        entry.final_text = text;
        entry.error_code = None;
        entry.provider_failure = None;
        if style_pack_id.is_some() {
            entry.style_pack_id = style_pack_id;
        }
        if !self.update_history_entry(entry.clone())? {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "history entry not found",
            ));
        }
        Ok(entry)
    }

    pub fn apply_history_retranscription(
        &self,
        session_id: &str,
        text: String,
        source_text: Option<String>,
        channel: crate::auxiliary::RetranscriptionChannel,
        provider_label: &crate::auxiliary::AsrCallLabel,
        elapsed_ms: u64,
    ) -> Result<DictationSession, BackendError> {
        // Core owns the record attribution for every retranscription.
        if text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "retranscription text is empty",
            ));
        }
        let mut entry = self
            .list_history()?
            .into_iter()
            .find(|entry| entry.id == session_id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
            })?;
        if !entry.can_apply_retranscription() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "history entry is not a failed transcription",
            ));
        }
        entry.raw_transcript = source_text.clone().unwrap_or_else(|| text.clone());
        entry.final_text = text;
        entry.polish_source = source_text;
        entry.error_code = None;
        entry.provider_failure = None;
        match channel {
            crate::auxiliary::RetranscriptionChannel::Omni => {
                entry.asr_provider = None;
                entry.asr_model = None;
                entry.asr_ms = None;
                entry.llm_provider = Some(provider_label.provider.clone());
                entry.llm_model = provider_label.model.clone();
                entry.polish_ms = Some(elapsed_ms);
            }
            crate::auxiliary::RetranscriptionChannel::Asr => {
                entry.asr_provider = Some(provider_label.provider.clone());
                entry.asr_model = provider_label.model.clone();
                entry.asr_ms = Some(elapsed_ms);
                entry.llm_provider = None;
                entry.llm_model = None;
                entry.polish_ms = None;
            }
        }
        if !self.update_history_entry(entry.clone())? {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "history entry not found",
            ));
        }
        Ok(entry)
    }

    pub fn clear_history(&self) -> Result<(), BackendError> {
        self.clear_history_with_removed_ids().map(|_| ())
    }

    pub fn clear_history_with_removed_ids(&self) -> Result<Vec<String>, BackendError> {
        let ids = self.history.clear_with_removed_ids()?;
        self.publish_history_changed();
        Ok(ids)
    }

    fn publish_history_changed(&self) {
        let revision = self.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::HistoryChanged(HistoryChange { revision }),
        );
    }
}
