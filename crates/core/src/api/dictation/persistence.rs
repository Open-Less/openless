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
    } else if error.code == BackendErrorCode::PermissionDenied {
        "insertAccessRequired"
    } else if error.code == BackendErrorCode::Platform
        && error.message == "insert_clipboard_protected"
    {
        "insertClipboardProtected"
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::api) enum ArchiveOutcome {
    Excluded,
    Saved,
    Unconfirmed,
}

fn excludes_dictation_history(target: DictationOutputTarget) -> bool {
    matches!(
        target,
        DictationOutputTarget::CloudNote
            | DictationOutputTarget::AskComposer
            | DictationOutputTarget::VoiceEdit
            | DictationOutputTarget::Qa
    )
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
        let inputs = Arc::clone(&self.input_history);
        let marker = self.cloud_note_marker(session_id);
        let prefs = self.get_preferences();
        let now = self.clock.now_utc();
        let checkpoint = tokio::task::spawn_blocking(move || {
            // Keep restore/admission fenced even if the async caller is dropped.
            let _resources = resources;
            let gate = inputs.entries.recording_io(session_id);
            let _io = gate.lock().expect("recording IO poisoned");
            {
                let state = state.read().expect("backend state lock poisoned");
                if state.dictation.session_id != Some(session_id)
                    || state.dictation.phase != DictationPhase::Starting
                {
                    return Err(VoiceCaptureLifecycle::cancelled_error());
                }
            }
            let checkpoint = if !excludes_dictation_history(context.output_target)
                && !crate::fs_ops::is_file(&marker)
            {
                let row =
                    recording_history_entry(&context, session_id, crate::timestamps::utc_text(now));
                match inputs.write_session(row, &prefs) {
                    Ok(()) => {
                        inputs.publish_changed();
                        "draft"
                    }
                    Err(_) => {
                        log::warn!("recording draft write unconfirmed");
                        "draft_unconfirmed"
                    }
                }
            } else {
                "destination_excluded"
            };
            ensure_capture_session(
                &state.read().expect("backend state lock poisoned"),
                session_id,
            )?;
            Ok(checkpoint)
        })
        .await
        .map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "recording draft task interrupted",
            )
        })??;
        self.trace_main_dictation_history(session_id, checkpoint);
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
            .read_history_entry(&id)
            .ok()
            .flatten()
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
        let inputs = Arc::clone(&self.input_history);
        tokio::task::spawn_blocking(move || {
            let _resources = resources;
            if Self::settle_cancelled_row(&inputs.entries, id, keep_note, disposition)? {
                inputs.publish_changed();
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
        self.history
            .read_entry(session_id)
            .ok()
            .flatten()
            .map(|entry| entry.created_at)
            .unwrap_or_else(|| crate::timestamps::utc_text(self.clock.now_utc()))
    }

    pub(super) fn offer_unsaved_foreground_text(
        &self,
        context: &DictationContext,
        session_id: SessionId,
        original: String,
        output: String,
    ) {
        if context.output_target != DictationOutputTarget::ForegroundApp
            || self.backend_shutdown_requested.load(Ordering::Acquire)
            || !self
                .input_history
                .recovery
                .keep(session_id, original, output)
        {
            return;
        }
        self.events.publish(
            Some(session_id),
            BackendEventKind::InsertFallback(crate::types::InsertFallbackPayload {
                reason: crate::history::UNSAVED_DICTATION.into(),
                copied_text: None,
            }),
        );
        let inputs = Arc::downgrade(&self.input_history);
        self.deps.task_spawner.spawn(Box::pin(async move {
            tokio::time::sleep(crate::history::recovery::LIFETIME).await;
            if let Some(inputs) = inputs.upgrade() {
                inputs.recovery.discard(Some(session_id));
            }
        }));
    }

    pub(in crate::api) fn persist_completed_dictation(
        &self,
        context: &DictationContext,
        result: &DictationResult,
        insert_outcome: Option<InsertOutcome>,
        engine_result: &crate::ports::EngineResult,
        references: &[crate::dictation_references::Reference],
    ) -> ArchiveOutcome {
        let gate = self.history.recording_io(result.session_id);
        let _io = gate.lock().expect("recording IO poisoned");
        if excludes_dictation_history(context.output_target)
            || self.is_cloud_note(result.session_id)
        {
            self.remove_recording_draft_locked(result.session_id);
            self.trace_main_dictation_history(result.session_id, "destination_excluded");
            return ArchiveOutcome::Excluded;
        }
        let preferences = self.get_preferences();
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
            dictionary_entry_count: None,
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
        let saved = self.input_history.complete(session, &preferences);
        self.trace_main_dictation_history(
            result.session_id,
            if saved {
                "completed"
            } else {
                "archive_unconfirmed"
            },
        );
        if saved {
            ArchiveOutcome::Saved
        } else {
            // A sent shortcut has no text receipt. A missing archive can
            // otherwise leave the user with no copy after clipboard restore.
            if insert_outcome == Some(InsertOutcome::PasteSent) {
                self.offer_unsaved_foreground_text(
                    context,
                    result.session_id,
                    result.raw_text.clone(),
                    result.polished_text.clone(),
                );
            }
            ArchiveOutcome::Unconfirmed
        }
    }

    pub(in crate::api) fn persist_failed_dictation(
        &self,
        context: &DictationContext,
        session_id: SessionId,
        failure: FailedDictation<'_>,
    ) -> ArchiveOutcome {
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
        if excludes_dictation_history(context.output_target) || self.is_cloud_note(session_id) {
            self.remove_recording_draft_locked(session_id);
            return ArchiveOutcome::Excluded;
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
        if self.input_history.archive(session, &preferences) {
            self.input_history.publish_changed();
            self.trace_main_dictation_history(session_id, "failed");
            ArchiveOutcome::Saved
        } else {
            self.trace_main_dictation_history(session_id, "archive_unconfirmed");
            ArchiveOutcome::Unconfirmed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_without_dictation_history_skip_drafts_and_terminal_writes() {
        use DictationOutputTarget::*;
        for target in [CloudNote, AskComposer, Qa, VoiceEdit] {
            assert!(excludes_dictation_history(target));
        }
        for target in [ForegroundApp, QuickNote, Undecided] {
            assert!(!excludes_dictation_history(target));
        }
    }
}
