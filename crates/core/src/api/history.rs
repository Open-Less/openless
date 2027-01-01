//! Local history, activity and retranscription operations.

use super::*;
use crate::history::report::{HistorySnapshot, OverviewReport, ReportPeriod};
use crate::usage_ledger::report::UsageReport;

impl OpenLessBackend {
    /// A cheap freshness watermark for a suspended or hidden history view.
    pub fn history_revision(&self) -> u64 {
        self.input_history.revision.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn list_history(&self) -> Result<Vec<DictationSession>, BackendError> {
        self.history.list_visible()
    }

    pub fn history_snapshot(&self) -> Result<HistorySnapshot, BackendError> {
        // Sample first so a concurrent commit forces reconciliation after this read.
        let revision = self.history_revision();
        let records = self.list_history()?;
        let overview = self.overview_for(&records);
        Ok(HistorySnapshot {
            revision,
            records,
            overview,
        })
    }

    pub fn overview_for(&self, records: &[DictationSession]) -> OverviewReport {
        let today = self.clock.today_local();
        OverviewReport::summarize(
            today,
            &jiff::tz::TimeZone::system(),
            records,
            self.list_activity().ok(),
            self.list_activity_apps(today.year() as u32).ok(),
        )
    }

    pub fn usage_report(&self, period: ReportPeriod) -> Result<UsageReport, BackendError> {
        let now = self
            .clock
            .now_utc()
            .to_zoned_datetime(jiff::tz::TimeZone::system());
        let history = self.list_history()?;
        let (ledger, missed) = self
            .services()
            .usage_recorder
            .as_ref()
            .map(|recorder| recorder.snapshot())
            .transpose()?
            .unwrap_or_default();
        UsageReport::from_records(&now, period, history, ledger, missed)
    }

    pub fn clear_usage(&self) -> Result<(), BackendError> {
        self.services()
            .usage_recorder
            .as_ref()
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::Unsupported, "usage ledger unavailable")
            })?
            .clear()
    }

    /// Look up a single record, retaining storage errors for that record.
    pub fn read_history_entry(&self, id: &str) -> Result<Option<DictationSession>, BackendError> {
        self.history.read_entry(id)
    }

    /// Check a recovery action without copying either transcript into the UI.
    pub fn has_unsaved_dictation(&self, session: SessionId) -> bool {
        self.unsaved_dictation_remaining(session).is_some()
    }

    pub fn unsaved_dictation_remaining(&self, session: SessionId) -> Option<std::time::Duration> {
        self.input_history.recovery.remaining(session)
    }

    /// Oldest first. A lagged UI can rebuild its actions without enumerating the text.
    pub fn unsaved_dictation_sessions(&self) -> Vec<(SessionId, std::time::Duration)> {
        self.input_history.recovery.sessions()
    }

    /// Explicit user recovery only. Never add a temporary result to the ordinary history read path.
    pub fn unsaved_dictation_text(&self, session: SessionId, original: bool) -> Option<String> {
        self.input_history.recovery.read(session, original)
    }

    pub fn enable_main_dictation_trace(&self) {
        self.main_dictation_trace.enable();
    }

    pub fn main_dictation_trace_enabled(&self) -> bool {
        self.main_dictation_trace.enabled()
    }

    /// First layout with both input regions. This is not a display or microphone timestamp.
    pub fn trace_main_dictation_controls(&self, session: SessionId) {
        self.main_dictation_trace
            .record(session, format_args!("stage=controls_layout"));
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
        let status = |id: SessionId| {
            let row = match self.read_history_entry(&id.to_string()) {
                Ok(Some(row)) => row,
                Ok(None) => return "absent",
                Err(_) => return "unavailable",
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
        self.delete_history_if_present(id, false).map(|_| ())
    }

    pub(crate) fn delete_history_if_present(
        &self,
        id: &str,
        remove_audio: bool,
    ) -> Result<bool, BackendError> {
        let removed = self.history.delete_with_cleanup(id, remove_audio)?;
        if removed {
            if let Ok(id) = uuid::Uuid::parse_str(id) {
                self.input_history
                    .recovery
                    .discard(Some(SessionId::from_uuid(id)));
            }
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

    pub fn delete_matching_history_image(
        &self,
        id: &str,
        reference: &crate::HistoryReference,
    ) -> Result<(), BackendError> {
        if self
            .history
            .delete_reference_image_checked(id, reference.sequence, Some(reference))?
            .is_some()
        {
            self.publish_history_changed();
        }
        Ok(())
    }

    pub fn update_history_entry(&self, session: DictationSession) -> Result<bool, BackendError> {
        let updated = self.history.update_entry(session)?;
        if updated {
            self.publish_history_changed();
        }
        Ok(updated)
    }

    pub async fn repolish_history(
        &self,
        request: crate::RepolishRequest,
    ) -> Result<String, crate::history::record::RepolishError> {
        use crate::history::record::RepolishError;
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            self.services().auxiliary.repolish(request),
        )
        .await
        .map_err(|_| RepolishError::Timeout)?
        .map_err(RepolishError::Provider)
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
        let mut entry = self.read_history_entry(session_id)?.ok_or_else(|| {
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
        let mut entry = self.read_history_entry(session_id)?.ok_or_else(|| {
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
        self.clear_history_with_cleanup(false)
    }

    pub(crate) fn clear_history_with_cleanup(
        &self,
        remove_audio: bool,
    ) -> Result<Vec<String>, BackendError> {
        let previous = self.input_history.recovery.snapshot();
        let ids = self.history.clear_with_removed_ids(remove_audio)?;
        self.input_history.recovery.discard_snapshot(&previous);
        self.publish_history_changed();
        Ok(ids)
    }

    pub(super) fn retry_recording_cleanup(&self) {
        match self.history.pending_recording_cleanup() {
            Ok(ids) => self.cleanup_deleted_recordings(ids),
            Err(error) => log::warn!("Cannot load recording cleanup queue: {error}"),
        }
    }

    pub(crate) fn cleanup_deleted_recordings(&self, ids: impl IntoIterator<Item = String>) {
        let completed = ids
            .into_iter()
            .filter(|id| {
                match self.history.contains(id) {
                    Ok(true) => true, // A restored row owns the recording again.
                    Err(_) => false,
                    Ok(false) => match crate::recording_retention::remove_session_recordings(
                        self.data_dir(),
                        id,
                    ) {
                        Ok(_) => true,
                        Err(error) => {
                            log::warn!("Recording cleanup for {id}: {error}");
                            false
                        }
                    },
                }
            })
            .collect::<Vec<_>>();
        if let Err(error) = self.history.finish_recording_cleanup(&completed) {
            log::warn!("Cannot acknowledge recording cleanup: {error}");
        }
    }

    fn publish_history_changed(&self) {
        self.input_history.publish_changed();
    }
}
