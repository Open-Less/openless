//! Archive dictation outcomes with the provider and route that actually ran.

use super::*;

#[derive(Default)]
pub(in crate::api) struct FailedDictation<'a> {
    pub(in crate::api) error_code: &'static str,
    pub(in crate::api) raw_text: String,
    pub(in crate::api) final_text: String,
    pub(in crate::api) polish_source: Option<String>,
    pub(in crate::api) duration_ms: Option<u64>,
    pub(in crate::api) asr_ms: Option<u64>,
    pub(in crate::api) polish_ms: Option<u64>,
    pub(in crate::api) has_audio_recording: Option<bool>,
    pub(in crate::api) llm_used: bool,
    pub(in crate::api) asr_call_label: Option<crate::auxiliary::AsrCallLabel>,
    pub(in crate::api) llm_call_label: Option<crate::polish::LlmCallLabel>,
    pub(in crate::api) captured_references: Option<&'a [crate::dictation_references::Reference]>,
    pub(in crate::api) provider_failure: Option<crate::ProviderFailure>,
}

pub(in crate::api) fn insertion_failure_code(error: &BackendError) -> &'static str {
    if error.code == BackendErrorCode::OutcomeUnknown {
        "insertOutcomeUnknown"
    } else if error.is_target_unavailable() {
        "insertTargetChanged"
    } else {
        "insertFailed"
    }
}

pub(in crate::api) fn recording_history_entry(
    context: &DictationContext,
    session_id: SessionId,
    created_at: String,
) -> DictationSession {
    let front_app = context.captured_front_app();
    let pipeline_mode = match context.pipeline_mode {
        crate::shared_types::PipelineMode::Traditional => "traditional",
        crate::shared_types::PipelineMode::Deepseek => "deepseek",
        crate::shared_types::PipelineMode::Multimodal => "multimodal",
    };
    DictationSession {
        id: session_id.to_string(),
        created_at,
        source: OpenLessBackend::history_source_for_context(context),
        raw_transcript: String::new(),
        asr_transcript: None,
        final_text: String::new(),
        mode: context.polish.mode,
        style_pack_id: Some(context.polish.style_pack_id.clone()),
        translation_active: context.polish.translation_active,
        polish_source: None,
        app_bundle_id: front_app.bundle_id,
        app_name: front_app.name,
        provider_failure: None,
        insert_status: HistoryInsertStatus::NotRequested,
        error_code: Some("recording".into()),
        duration_ms: None,
        dictionary_entry_count: None,
        has_audio_recording: Some(context.recording.archive_enabled),
        asr_provider: Some(context.asr.provider_id.clone()),
        asr_model: context.asr.model.clone(),
        llm_provider: None,
        llm_model: None,
        pipeline_mode: Some(pipeline_mode.into()),
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    }
}

struct HistoryProviderAttribution {
    asr_provider: Option<String>,
    asr_model: Option<String>,
    llm_provider: Option<String>,
    llm_model: Option<String>,
    asr_ms: Option<u64>,
    polish_ms: Option<u64>,
}

impl HistoryProviderAttribution {
    fn from_context(
        context: &DictationContext,
        llm_used: bool,
        asr_ms: Option<u64>,
        polish_ms: Option<u64>,
        asr_call_label: Option<&crate::auxiliary::AsrCallLabel>,
        llm_call_label: Option<&crate::polish::LlmCallLabel>,
    ) -> Self {
        match context.pipeline_mode {
            crate::shared_types::PipelineMode::Traditional
            | crate::shared_types::PipelineMode::Deepseek => Self {
                asr_provider: Some(
                    asr_call_label
                        .map(|label| label.provider.clone())
                        .unwrap_or_else(|| context.asr.provider_id.clone()),
                ),
                asr_model: asr_call_label
                    .and_then(|label| label.model.clone())
                    .or_else(|| context.asr.model.clone()),
                llm_provider: llm_used.then(|| {
                    llm_call_label
                        .map(|label| label.provider.clone())
                        .unwrap_or_else(|| context.llm.provider_id.clone())
                }),
                llm_model: llm_used
                    .then(|| {
                        llm_call_label
                            .map(|label| label.model.clone())
                            .or_else(|| context.llm.model.clone())
                    })
                    .flatten(),
                asr_ms,
                polish_ms,
            },
            crate::shared_types::PipelineMode::Multimodal => Self {
                asr_provider: None,
                asr_model: None,
                llm_provider: Some(context.omni.provider_id.clone()),
                llm_model: context.omni.model.clone(),
                asr_ms: None,
                polish_ms,
            },
        }
    }
}

impl OpenLessBackend {
    fn history_source_for_context(context: &DictationContext) -> HistorySource {
        if context.output_target == DictationOutputTarget::QuickNote {
            HistorySource::QuickNote
        } else {
            HistorySource::Voice
        }
    }

    pub(in crate::api) async fn persist_recording_started_if_starting(
        &self,
        context: Arc<DictationContext>,
        session_id: SessionId,
        resources: Arc<crate::voice_session::VoiceResourceHold>,
    ) -> Result<(), BackendError> {
        let state = Arc::clone(&self.state);
        let history = Arc::clone(&self.history);
        let events = Arc::clone(&self.events);
        let revision = Arc::clone(&self.history_revision);
        let marker = self.cloud_note_marker(session_id);
        let prefs = self.get_preferences();
        let now = self.clock.now_utc();
        tokio::task::spawn_blocking(move || {
            // Keep restore/admission fenced even if the async caller is dropped.
            let _resources = resources;
            let gate = history.recording_io(session_id);
            let _io = gate.lock().expect("recording IO poisoned");
            {
                let state = state.read().expect("backend state lock poisoned");
                if state.dictation.session_id != Some(session_id)
                    || state.dictation.phase != DictationPhase::Starting
                {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
            }
            if !matches!(
                context.output_target,
                DictationOutputTarget::CloudNote | DictationOutputTarget::AskComposer
            ) && !crate::fs_ops::is_file(&marker)
            {
                let row = recording_history_entry(&context, session_id, now.to_rfc3339());
                match history.upsert_with_retention(
                    row,
                    prefs.history_retention_days,
                    prefs.history_max_entries,
                ) {
                    Ok(()) => {
                        let revision = revision.fetch_add(1, Ordering::AcqRel) + 1;
                        events.publish(
                            None,
                            BackendEventKind::HistoryChanged(HistoryChange { revision }),
                        );
                    }
                    Err(error) => log::warn!("failed to persist recording-start history: {error}"),
                }
            }
            ensure_capture_session(
                &state.read().expect("backend state lock poisoned"),
                session_id,
            )
        })
        .await
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "recording draft task interrupted",
            )
        })??;
        self.trace_main_dictation_history(session_id, "draft");
        Ok(())
    }

    pub(in crate::api) fn remove_recording_draft(&self, session_id: SessionId) {
        let gate = self.history.recording_io(session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        self.remove_recording_draft_locked(session_id);
    }

    fn remove_recording_draft_locked(&self, session_id: SessionId) {
        let id = session_id.to_string();
        if self
            .list_history()
            .ok()
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == id))
            .is_some_and(|entry| entry.error_code.as_deref() == Some("recording"))
        {
            let _ = self.delete_history(&id);
        }
    }

    pub(in crate::api) async fn reconcile_aborted_recording_draft(
        &self,
        session_id: SessionId,
        context: &DictationContext,
    ) {
        let _ = self
            .settle_cancelled_history_off_thread(
                session_id,
                context.output_target == DictationOutputTarget::QuickNote,
                CancelHistory::AbortedDraft,
                None,
            )
            .await;
    }

    pub(in crate::api) async fn settle_cancelled_history_off_thread(
        &self,
        id: SessionId,
        keep_note: bool,
        disposition: CancelHistory,
        resources: Option<Arc<crate::voice_session::VoiceResourceHold>>,
    ) -> Result<(), BackendError> {
        let history = Arc::clone(&self.history);
        let revision = Arc::clone(&self.history_revision);
        let events = Arc::clone(&self.events);
        tokio::task::spawn_blocking(move || {
            let _resources = resources;
            if Self::settle_cancelled_row(&history, id, keep_note, disposition)? {
                let revision = revision.fetch_add(1, Ordering::AcqRel) + 1;
                events.publish(
                    None,
                    BackendEventKind::HistoryChanged(HistoryChange { revision }),
                );
            }
            Ok(())
        })
        .await
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "cancelled history task interrupted",
            )
        })?
    }

    fn settle_cancelled_row(
        history: &HistoryStore,
        session_id: SessionId,
        keep_note: bool,
        disposition: CancelHistory,
    ) -> Result<bool, BackendError> {
        let gate = history.recording_io(session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        let id = session_id.to_string();
        if !keep_note && disposition != CancelHistory::AbortedDraft {
            history.delete(&id)?;
            return Ok(true);
        }
        if let Some(mut entry) = history.read_entry(&id)? {
            if disposition != CancelHistory::AbortedDraft
                || entry.error_code.as_deref() == Some("recording")
            {
                if keep_note {
                    entry.error_code = Some("cancelled".into());
                    if disposition != CancelHistory::Submitted {
                        entry.has_audio_recording = Some(true);
                    }
                    return history.update_entry(entry);
                } else {
                    history.delete(&id)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn history_created_at(&self, session_id: &str) -> String {
        self.list_history()
            .ok()
            .and_then(|entries| entries.into_iter().find(|entry| entry.id == session_id))
            .map(|entry| entry.created_at)
            .unwrap_or_else(|| self.clock.now_utc().to_rfc3339())
    }

    pub(in crate::api) fn persist_completed_dictation(
        &self,
        context: &DictationContext,
        result: &DictationResult,
        insert_outcome: Option<InsertOutcome>,
        engine_result: &crate::ports::EngineResult,
        references: &[crate::dictation_references::Reference],
    ) {
        let gate = self.history.recording_io(result.session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        if context.output_target == DictationOutputTarget::Qa
            || context.output_target == DictationOutputTarget::VoiceEdit
            || context.output_target == DictationOutputTarget::AskComposer
            || context.output_target == DictationOutputTarget::CloudNote
            || self.is_cloud_note(result.session_id)
        {
            self.remove_recording_draft_locked(result.session_id);
            self.trace_main_dictation_history(result.session_id, "destination_excluded");
            return;
        }
        let preferences = self.get_preferences();
        let dictionary_entry_count = match self.record_vocabulary_hits(&result.polished_text) {
            Ok(hits) => Some(hits.min(u32::MAX as u64) as u32),
            Err(error) => {
                log::warn!("failed to record vocabulary hits for completed dictation: {error}");
                None
            }
        };
        let front_app = context.captured_front_app();
        let insert_status = match insert_outcome {
            Some(InsertOutcome::Inserted) => HistoryInsertStatus::Inserted,
            Some(InsertOutcome::PasteSent) => HistoryInsertStatus::PasteSent,
            Some(InsertOutcome::CopiedFallback) => HistoryInsertStatus::CopiedFallback,
            None => HistoryInsertStatus::NotRequested,
        };
        let pipeline_mode = match context.pipeline_mode {
            crate::shared_types::PipelineMode::Traditional => "traditional",
            crate::shared_types::PipelineMode::Deepseek => "deepseek",
            crate::shared_types::PipelineMode::Multimodal => "multimodal",
        };
        let llm_used = context.uses_llm_polisher()
            && !context.skips_polish_for_short_text(&engine_result.raw_text);
        let attribution = HistoryProviderAttribution::from_context(
            context,
            llm_used,
            engine_result.asr_ms,
            engine_result.polish_ms,
            engine_result.asr_call_label.as_ref(),
            engine_result.llm_call_label.as_ref(),
        );
        let archived_references = crate::history::archive_history_references(
            &self.config.data_dir,
            &result.session_id.to_string(),
            references,
        );
        let session = DictationSession {
            id: result.session_id.to_string(),
            created_at: self.history_created_at(&result.session_id.to_string()),
            source: Self::history_source_for_context(context),
            raw_transcript: result.raw_text.clone(),
            asr_transcript: engine_result.asr_transcript.clone(),
            final_text: result.polished_text.clone(),
            mode: context.polish.mode,
            style_pack_id: Some(context.polish.style_pack_id.clone()),
            translation_active: context.polish.translation_active,
            polish_source: result.polish_source.clone(),
            app_bundle_id: front_app.bundle_id,
            app_name: front_app.name,
            provider_failure: engine_result.provider_failure,
            insert_status,
            error_code: if engine_result.polish_failed {
                Some("polishFailed".to_string())
            } else if context.unconfigured_llm_raw.is_some()
                && context.is_plain_dictation_output()
                && !context.polish.translation_active
                && !context.uses_llm_polisher()
            {
                Some("llmNotConfigured".to_string())
            } else {
                None
            },
            duration_ms: Some(result.duration_ms),
            dictionary_entry_count,
            has_audio_recording: engine_result.has_audio_recording,
            asr_provider: attribution.asr_provider,
            asr_model: attribution.asr_model,
            llm_provider: attribution.llm_provider,
            llm_model: attribution.llm_model,
            pipeline_mode: Some(pipeline_mode.to_string()),
            asr_ms: attribution.asr_ms,
            polish_ms: attribution.polish_ms,
            references: archived_references,
        };
        let activity_app = session.app_name.clone();
        if matches!(
            insert_outcome,
            Some(InsertOutcome::Inserted | InsertOutcome::PasteSent)
        ) {
            if let Some(app) = &context.input_app {
                if let Err(error) = self.app_styles.observe(app) {
                    log::warn!("failed to persist input application: {error}");
                }
            }
        }
        if let Err(error) = self.upsert_history(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        ) {
            log::warn!("failed to persist completed dictation history: {error}");
        }
        self.trace_main_dictation_history(result.session_id, "completed");
        if let Err(error) = self.activity.bump_app(
            &self.clock.today_local().format("%Y-%m-%d").to_string(),
            activity_app.as_deref(),
        ) {
            log::warn!("failed to persist application activity: {error}");
        }
        if let Err(error) = self.record_activity(
            &self.clock.today_local().format("%Y-%m-%d").to_string(),
            result.polished_text.chars().count() as u64,
            result.duration_ms,
        ) {
            log::warn!("failed to persist completed dictation activity: {error}");
        }
    }

    pub(in crate::api) fn persist_failed_dictation(
        &self,
        context: &DictationContext,
        session_id: SessionId,
        failure: FailedDictation<'_>,
    ) {
        let FailedDictation {
            error_code,
            raw_text,
            final_text,
            polish_source,
            duration_ms,
            asr_ms,
            polish_ms,
            has_audio_recording,
            llm_used,
            asr_call_label,
            llm_call_label,
            captured_references,
            provider_failure,
        } = failure;
        let gate = self.history.recording_io(session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        if matches!(
            context.output_target,
            DictationOutputTarget::CloudNote | DictationOutputTarget::AskComposer
        ) || self.is_cloud_note(session_id)
        {
            return;
        }
        let preferences = self.get_preferences();
        let front_app = context.captured_front_app();
        let pipeline_mode = match context.pipeline_mode {
            crate::shared_types::PipelineMode::Traditional => "traditional",
            crate::shared_types::PipelineMode::Deepseek => "deepseek",
            crate::shared_types::PipelineMode::Multimodal => "multimodal",
        };
        let attribution = HistoryProviderAttribution::from_context(
            context,
            llm_used,
            asr_ms,
            polish_ms,
            asr_call_label.as_ref(),
            llm_call_label.as_ref(),
        );
        let fallback_references;
        let refs_slice = match captured_references {
            Some(refs) => refs,
            None => {
                fallback_references = self.deps.text_inserter.dictation_references(session_id);
                &fallback_references
            }
        };
        let failed_references = crate::history::archive_history_references(
            &self.config.data_dir,
            &session_id.to_string(),
            refs_slice,
        );
        let session = DictationSession {
            id: session_id.to_string(),
            created_at: self.history_created_at(&session_id.to_string()),
            source: Self::history_source_for_context(context),
            raw_transcript: raw_text.clone(),
            asr_transcript: Some(raw_text),
            final_text,
            mode: context.polish.mode,
            style_pack_id: Some(context.polish.style_pack_id.clone()),
            translation_active: context.polish.translation_active,
            polish_source,
            app_bundle_id: front_app.bundle_id,
            app_name: front_app.name,
            provider_failure,
            insert_status: if context.insertion.enabled {
                HistoryInsertStatus::Failed
            } else {
                HistoryInsertStatus::NotRequested
            },
            error_code: Some(error_code.to_string()),
            duration_ms,
            dictionary_entry_count: None,
            has_audio_recording,
            asr_provider: attribution.asr_provider,
            asr_model: attribution.asr_model,
            llm_provider: attribution.llm_provider,
            llm_model: attribution.llm_model,
            pipeline_mode: Some(pipeline_mode.to_string()),
            asr_ms: attribution.asr_ms,
            polish_ms: attribution.polish_ms,
            references: failed_references,
        };
        if let Err(error) = self.upsert_history(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        ) {
            log::warn!("failed to persist dictation failure history: {error}");
        }
        self.trace_main_dictation_history(session_id, "failed");
    }
}
