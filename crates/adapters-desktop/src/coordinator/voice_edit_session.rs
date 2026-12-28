use openless_core::{
    DictationOutputTarget, DictationSession, DictationStartOptions, HistoryInsertStatus,
    HistorySource, PolishMode, SessionId, TextSelection, VoiceEditPhase, VoiceEditSession,
    VoiceEditSnapshot,
};
use parking_lot::Mutex;
use std::sync::Arc;

pub struct VoiceEditHostState<T> {
    session: Option<VoiceEditSession>,
    pending_start_id: Option<SessionId>,
    pub dictation_session_id: Option<SessionId>,
    finishing_initial_dictation: bool,
    target: Option<T>,
    original_text: String,
    duration_ms: u64,
}

impl<T> Default for VoiceEditHostState<T> {
    fn default() -> Self {
        Self {
            session: None,
            pending_start_id: None,
            dictation_session_id: None,
            finishing_initial_dictation: false,
            target: None,
            original_text: String::new(),
            duration_ms: 0,
        }
    }
}

pub trait VoiceEditHost: Send + Sync + 'static {
    type Target: Clone + Send + 'static;
    fn backend(&self) -> &openless_core::OpenLessBackend;
    fn state(&self) -> &Mutex<VoiceEditHostState<Self::Target>>;
    fn capture_target(&self) -> Result<(String, Option<TextSelection>, Self::Target), String>;
    fn apply_target(
        &self,
        target: &Self::Target,
        text: &str,
    ) -> Result<HistoryInsertStatus, String>;
}

fn current_session<T>(
    host: &mut VoiceEditHostState<T>,
    id: SessionId,
) -> Result<&mut VoiceEditSession, String> {
    let session = host
        .session
        .as_mut()
        .ok_or_else(|| "voiceEditSessionUnavailable".to_string())?;
    if session.session_id() != id {
        return Err("voiceEditSessionChanged".into());
    }
    Ok(session)
}

pub async fn start(inner: &Arc<impl VoiceEditHost>) -> Result<VoiceEditSnapshot, String> {
    start_with_recording(inner, None, true).await
}

pub async fn from_overlay(inner: &Arc<impl VoiceEditHost>) -> Result<VoiceEditSnapshot, String> {
    let recording = inner.backend().snapshot().dictation;
    if !matches!(
        recording.phase,
        openless_core::DictationPhase::Starting | openless_core::DictationPhase::Recording
    ) || inner.backend().dictation_output_target() != Some(DictationOutputTarget::Undecided)
    {
        return Err("voiceEditInitialDictationUnavailable".into());
    }
    let recording_id = recording
        .session_id
        .ok_or_else(|| "voiceEditDictationUnavailable".to_string())?;
    let snapshot = start_with_recording(inner, Some(recording_id), true).await?;
    finish_dictation(inner, snapshot.session_id).await
}

pub async fn capture(inner: &Arc<impl VoiceEditHost>) -> Result<VoiceEditSnapshot, String> {
    start_with_recording(inner, None, false).await
}

async fn start_with_recording(
    inner: &Arc<impl VoiceEditHost>,
    existing_recording: Option<SessionId>,
    record: bool,
) -> Result<VoiceEditSnapshot, String> {
    if !inner.backend().get_preferences().voice_edit_enabled {
        return Err("voiceEditDisabled".into());
    }
    let start_id = SessionId::new();
    {
        let mut host = inner.state().lock();
        if host.pending_start_id.is_some()
            || host.dictation_session_id.is_some()
            || host.session.as_ref().is_some_and(|s| {
                !matches!(
                    s.snapshot().phase,
                    VoiceEditPhase::Completed
                        | VoiceEditPhase::Cancelled
                        | VoiceEditPhase::OutcomeUnknown
                )
            })
        {
            return Err("voiceEditSessionBusy".into());
        }
        host.pending_start_id = Some(start_id);
    }
    let reader = Arc::clone(inner);
    let capture = tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        tokio::task::spawn_blocking(move || reader.capture_target()),
    )
    .await
    .map_err(|_| "voiceEditTargetUnavailable".to_string())
    .and_then(|result| result.map_err(|error| format!("voiceEditTargetCaptureFailed:{error}")))
    .and_then(|result| result);
    let session_id = {
        let mut host = inner.state().lock();
        if host.pending_start_id != Some(start_id) {
            return Err("voiceEditSessionChanged".into());
        }
        host.pending_start_id = None;
        let (text, selection, target) = capture?;
        let session = VoiceEditSession::start(text, selection).map_err(|e| e.to_string())?;
        let id = session.session_id();
        let original = original_body(&session.snapshot());
        host.session = Some(session);
        host.target = Some(target);
        host.dictation_session_id = None;
        host.finishing_initial_dictation = false;
        host.original_text = original;
        host.duration_ms = 0;
        id
    };
    if !record {
        let mut host = inner.state().lock();
        let session = current_session(&mut host, session_id)?;
        if session.finish_dictation("").is_err() {
            host.session = None;
            host.target = None;
            return Err("voiceEditTargetUnavailable".into());
        }
        return Ok(session.snapshot());
    }
    if let Err(error) = inner.backend().start().await {
        let _ = cancel(inner, Some(session_id)).await;
        return Err(error.to_string());
    }
    {
        let mut host = inner.state().lock();
        if current_session(&mut host, session_id)?.snapshot().phase != VoiceEditPhase::Dictating {
            return Err("voiceEditSessionChanged".into());
        }
    }
    let persisted = {
        let host = inner.state().lock();
        persist_history(
            inner.backend(),
            session_id,
            &host.original_text,
            "",
            0,
            HistoryInsertStatus::NotRequested,
        )
    };
    if let Err(error) = persisted {
        let _ = cancel(inner, Some(session_id)).await;
        return Err(error);
    }
    let recording = match existing_recording {
        Some(id) => Ok(id),
        None => {
            inner
                .backend()
                .start_dictation_with_options(DictationStartOptions {
                    insert_text: false,
                    output_target: DictationOutputTarget::VoiceEdit,
                    ..DictationStartOptions::default()
                })
                .await
        }
    };
    let recording_id = match recording {
        Ok(id) => id,
        Err(error) => {
            let _ = cancel(inner, Some(session_id)).await;
            return Err(error.to_string());
        }
    };
    let snapshot = {
        let mut host = inner.state().lock();
        match current_session(&mut host, session_id) {
            Ok(session) if session.snapshot().phase == VoiceEditPhase::Dictating => {
                let snapshot = session.snapshot();
                host.dictation_session_id = Some(recording_id);
                Some(snapshot)
            }
            _ => None,
        }
    };
    let Some(snapshot) = snapshot else {
        let _ = inner.backend().cancel_dictation(Some(recording_id)).await;
        return Err("voiceEditSessionChanged".into());
    };
    Ok(snapshot)
}

pub async fn finish_dictation(
    inner: &Arc<impl VoiceEditHost>,
    id: SessionId,
) -> Result<VoiceEditSnapshot, String> {
    let recording_id = {
        let mut host = inner.state().lock();
        if current_session(&mut host, id)?.snapshot().phase != VoiceEditPhase::Dictating {
            return Err("voiceEditInitialDictationUnavailable".into());
        }
        if host.finishing_initial_dictation {
            return Err("voiceEditSessionBusy".into());
        }
        let recording_id = host
            .dictation_session_id
            .ok_or_else(|| "voiceEditDictationUnavailable".to_string())?;
        host.finishing_initial_dictation = true;
        recording_id
    };
    let result = inner
        .backend()
        .stop_dictation_session_with_options(
            Some(recording_id),
            openless_core::DictationStopOptions::default(),
            Some(DictationOutputTarget::VoiceEdit),
        )
        .await;
    release_recording(inner, id, recording_id);
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            let _ = cancel(inner, Some(id)).await;
            return Err(error.to_string());
        }
    };
    let draft = {
        let mut host = inner.state().lock();
        let session = current_session(&mut host, id)?;
        match session.finish_dictation(non_empty_or_fallback(
            &result.polished_text,
            &result.raw_text,
        )) {
            Ok(()) => {
                let snapshot = session.snapshot();
                host.original_text = original_body(&snapshot);
                persist_history(
                    inner.backend(),
                    id,
                    &host.original_text,
                    snapshot
                        .context
                        .as_ref()
                        .map(|c| c.preview.as_str())
                        .unwrap_or_default(),
                    result.duration_ms,
                    HistoryInsertStatus::NotRequested,
                )?;
                host.duration_ms = result.duration_ms;
                Ok(snapshot)
            }
            Err(error) => Err(error.to_string()),
        }
    };
    if draft.is_err() {
        let _ = cancel(inner, Some(id)).await;
    }
    draft
}

pub async fn start_instruction(
    inner: &Arc<impl VoiceEditHost>,
    id: SessionId,
) -> Result<VoiceEditSnapshot, String> {
    {
        let mut host = inner.state().lock();
        current_session(&mut host, id)?
            .enter_editing()
            .map_err(|e| e.to_string())?;
    }
    let recording_id = match inner
        .backend()
        .start_dictation_with_options(DictationStartOptions {
            insert_text: false,
            output_target: DictationOutputTarget::VoiceEdit,
            ..DictationStartOptions::default()
        })
        .await
    {
        Ok(id) => id,
        Err(error) => {
            recover_after_instruction_error(inner, id);
            return Err(error.to_string());
        }
    };
    let snapshot = {
        let mut host = inner.state().lock();
        match current_session(&mut host, id) {
            Ok(session) if session.snapshot().phase == VoiceEditPhase::Editing => {
                let snapshot = session.snapshot();
                host.dictation_session_id = Some(recording_id);
                Some(snapshot)
            }
            _ => None,
        }
    };
    match snapshot {
        Some(snapshot) => Ok(snapshot),
        None => {
            let _ = inner.backend().cancel_dictation(Some(recording_id)).await;
            Err("voiceEditSessionChanged".into())
        }
    }
}

pub async fn finish_instruction(
    inner: &Arc<impl VoiceEditHost>,
    id: SessionId,
) -> Result<VoiceEditSnapshot, String> {
    let recording_id = {
        let mut host = inner.state().lock();
        let recording_id = host
            .dictation_session_id
            .ok_or_else(|| "voiceEditInstructionUnavailable".to_string())?;
        current_session(&mut host, id)?
            .begin_applying()
            .map_err(|e| e.to_string())?;
        recording_id
    };
    let result = inner.backend().stop_dictation_session(recording_id).await;
    release_recording(inner, id, recording_id);
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            recover_after_instruction_error(inner, id);
            return Err(error.to_string());
        }
    };
    let (field_context, draft) = {
        let mut host = inner.state().lock();
        let session = current_session(&mut host, id)?;
        if session.snapshot().phase != VoiceEditPhase::Applying {
            return Err("voiceEditSessionChanged".into());
        }
        let context = session
            .snapshot()
            .context
            .ok_or_else(|| "voiceEditDraftUnavailable".to_string())?;
        (context.field_text, context.preview)
    };
    let raw = non_empty_or_fallback(&result.raw_text, &result.polished_text);
    let polished = non_empty_or_fallback(&result.polished_text, &result.raw_text);
    let generated = match inner
        .backend()
        .services()
        .selection_voice
        .voice_edit_plan(openless_core::domains::VoiceEditPlanRequest {
            session_id: id,
            field_context,
            draft,
            instruction_raw: raw.clone(),
            instruction_polished: polished,
        })
        .await
    {
        Ok(generated) => generated,
        Err(error) => {
            recover_after_instruction_error(inner, id);
            return Err(error.to_string());
        }
    };
    let mut host = inner.state().lock();
    let session = current_session(&mut host, id)?;
    if let Err(error) =
        session.apply_instruction(raw, generated.instruction_polished, generated.plan)
    {
        let _ = session.recover_instruction();
        return Err(error.to_string());
    }
    let snapshot = session.snapshot();
    persist_history(
        inner.backend(),
        id,
        &host.original_text,
        snapshot
            .context
            .as_ref()
            .map(|c| c.preview.as_str())
            .unwrap_or_default(),
        host.duration_ms,
        HistoryInsertStatus::NotRequested,
    )?;
    Ok(snapshot)
}

fn recover_after_instruction_error(inner: &Arc<impl VoiceEditHost>, id: SessionId) {
    let mut host = inner.state().lock();
    if let Ok(session) = current_session(&mut host, id) {
        let _ = session.recover_instruction();
    }
}

fn release_recording(inner: &Arc<impl VoiceEditHost>, id: SessionId, recording_id: SessionId) {
    let mut host = inner.state().lock();
    if host.session.as_ref().map(VoiceEditSession::session_id) == Some(id)
        && host.dictation_session_id == Some(recording_id)
    {
        host.dictation_session_id = None;
        host.finishing_initial_dictation = false;
    }
}

pub async fn commit(
    inner: &Arc<impl VoiceEditHost>,
    id: SessionId,
) -> Result<VoiceEditSnapshot, String> {
    let (ticket, target, raw, duration) = {
        let mut host = inner.state().lock();
        let target = host
            .target
            .clone()
            .ok_or_else(|| "voiceEditTargetUnavailable".to_string())?;
        let ticket = current_session(&mut host, id)?
            .begin_commit()
            .map_err(|e| e.to_string())?;
        (ticket, target, host.original_text.clone(), host.duration_ms)
    };
    if let Err(error) = persist_history(
        inner.backend(),
        id,
        &raw,
        &ticket.text,
        duration,
        HistoryInsertStatus::NotRequested,
    ) {
        let mut host = inner.state().lock();
        let _ = current_session(&mut host, id)?.recover_commit();
        return Err(error);
    }
    let writer = Arc::clone(inner);
    let text = ticket.text.clone();
    let outcome = tokio::task::spawn_blocking(move || writer.apply_target(&target, &text))
        .await
        .map_err(|_| "voiceEditOutcomeUnknown".to_owned())
        .and_then(|result| result);
    let mut host = inner.state().lock();
    let session = current_session(&mut host, id)?;
    let insert_status = match outcome {
        Ok(status) => status,
        Err(error) => {
            if error == "voiceEditOutcomeUnknown" {
                let _ = session.mark_commit_outcome_unknown();
                host.target = None;
            } else {
                let _ = session.recover_commit();
            }
            return Err(error);
        }
    };
    session.complete_commit().map_err(|e| e.to_string())?;
    let snapshot = session.snapshot();
    host.target = None;
    drop(host);
    persist_history(
        inner.backend(),
        ticket.session_id,
        &raw,
        &ticket.text,
        duration,
        insert_status,
    )?;
    Ok(snapshot)
}

pub async fn cancel(
    inner: &Arc<impl VoiceEditHost>,
    id: Option<SessionId>,
) -> Result<Option<VoiceEditSnapshot>, String> {
    let (recording_id, snapshot) = {
        let mut host = inner.state().lock();
        if let Some(id) = id {
            let _ = current_session(&mut host, id)?;
        }
        if let Some(session) = host.session.as_mut() {
            if !matches!(
                session.snapshot().phase,
                VoiceEditPhase::Completed
                    | VoiceEditPhase::Cancelled
                    | VoiceEditPhase::OutcomeUnknown
            ) {
                session.cancel().map_err(|e| e.to_string())?;
            }
        }
        host.pending_start_id = None;
        let snapshot = host.session.as_ref().map(VoiceEditSession::snapshot);
        host.target = None;
        (host.dictation_session_id, snapshot)
    };
    if let Some(recording_id) = recording_id {
        let result = inner.backend().cancel_dictation(Some(recording_id)).await;
        let still_owned = inner.backend().snapshot().dictation.session_id == Some(recording_id);
        let mut host = inner.state().lock();
        if !still_owned && host.dictation_session_id == Some(recording_id) {
            host.dictation_session_id = None;
            host.finishing_initial_dictation = false;
        }
        result.map_err(|e| e.to_string())?;
    }
    Ok(snapshot)
}

pub fn can_close(inner: &Arc<impl VoiceEditHost>, id: Option<SessionId>) -> Result<(), String> {
    let mut host = inner.state().lock();
    if let Some(id) = id {
        let _ = current_session(&mut host, id)?;
    }
    if host.pending_start_id.is_some()
        || host.dictation_session_id.is_some()
        || host.session.as_ref().is_some_and(|s| {
            !matches!(
                s.snapshot().phase,
                VoiceEditPhase::Completed
                    | VoiceEditPhase::Cancelled
                    | VoiceEditPhase::OutcomeUnknown
            )
        })
    {
        return Err("voiceEditSessionBusy".into());
    }
    Ok(())
}

pub fn snapshot(inner: &Arc<impl VoiceEditHost>) -> Option<VoiceEditSnapshot> {
    inner
        .state()
        .lock()
        .session
        .as_ref()
        .map(VoiceEditSession::snapshot)
}

fn original_body(snapshot: &VoiceEditSnapshot) -> String {
    let Some(context) = snapshot.context.as_ref() else {
        return String::new();
    };
    if let Some(selection) = context.selection {
        let (start, end) = selection.normalized();
        context
            .field_text
            .chars()
            .skip(start)
            .take(end - start)
            .collect()
    } else if context.draft.is_empty() {
        context.field_text.clone()
    } else {
        context.draft.clone()
    }
}

fn persist_history(
    backend: &openless_core::OpenLessBackend,
    id: SessionId,
    original: &str,
    result: &str,
    duration_ms: u64,
    insert_status: HistoryInsertStatus,
) -> Result<(), String> {
    let preferences = backend.get_preferences();
    let session = DictationSession {
        id: id.to_string(),
        created_at: openless_core::timestamps::now_utc_text(),
        source: HistorySource::VoiceEdit,
        raw_transcript: original.to_string(),
        asr_transcript: None,
        final_text: result.to_string(),
        mode: PolishMode::Light,
        style_pack_id: None,
        translation_active: false,
        polish_source: Some("voice_edit_session".to_string()),
        app_bundle_id: None,
        app_name: None,
        provider_failure: None,
        insert_status,
        error_code: if insert_status == HistoryInsertStatus::NotRequested {
            Some("selectionProcessing".into())
        } else {
            None
        },
        duration_ms: Some(duration_ms),
        dictionary_entry_count: None,
        has_audio_recording: None,
        asr_provider: None,
        asr_model: None,
        llm_provider: None,
        llm_model: None,
        pipeline_mode: None,
        asr_ms: None,
        polish_ms: None,
        references: Vec::new(),
    };
    backend
        .upsert_history(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        )
        .map_err(|error| error.to_string())
}

fn non_empty_or_fallback(primary: &str, fallback: &str) -> String {
    if primary.trim().is_empty() {
        fallback.trim().to_string()
    } else {
        primary.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::non_empty_or_fallback;

    #[test]
    fn dictation_text_falls_back_to_raw_when_polish_is_empty() {
        assert_eq!(non_empty_or_fallback("  ", " raw "), "raw");
        assert_eq!(non_empty_or_fallback(" polished ", "raw"), "polished");
    }
}
