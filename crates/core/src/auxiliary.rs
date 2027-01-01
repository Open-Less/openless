//! Shared use-cases for operating on previously captured text or audio.
//!
//! Hosts own file selection and optional foreground-application capture. The
//! core owns style selection, immutable provider snapshots, cancellation and
//! attribution so the desktop host and the Linux host cannot drift in their business behaviour.

use std::sync::Arc;

use futures_util::future::BoxFuture;

use crate::config::TaskSpawner;
use crate::credentials::{CredentialStore, ProviderSlot};
use crate::dictation_context::{
    DictationContext, DictationProviderInvocations, DictationStartOptions, ProviderInvocation,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{TextPolisher, TextStreamChunk, TextStreamSink, TranscriptionEngine};
use crate::style_pack_store::StylePackStore;
use crate::types::SessionId;
use crate::{DictionaryStore, PreferencesStore, UserPreferences};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepolishRequest {
    pub raw_text: String,
    pub style_pack_id: Option<String>,
    pub front_app: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsrCallLabel {
    pub provider: String,
    pub model: Option<String>,
}

impl AsrCallLabel {
    pub fn new(provider: impl Into<String>, model: Option<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.filter(|model| !model.trim().is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetranscriptionResult {
    pub text: String,
    pub source_text: Option<String>,
    pub duration_ms: u64,
    pub channel: RetranscriptionChannel,
    pub asr: AsrCallLabel,
}

/// Which provider slot re-ran the archived audio.
///
/// Multimodal entries never populated the ASR slot — the omni model recognised and
/// polished in one call — so replaying them through ASR returns nothing. The channel is
/// carried back to the history layer because it decides which attribution columns to
/// rewrite (asr_* vs llm_*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetranscriptionChannel {
    Asr,
    Omni,
}

impl RetranscriptionChannel {
    pub fn is_omni(self) -> bool {
        matches!(self, Self::Omni)
    }
}

/// An archived recording plus the pipeline facts the history row recorded, so the retry
/// replays the same channel instead of assuming the current active provider.
#[derive(Clone)]
pub struct RetranscriptionRequest {
    pub archive: Arc<dyn crate::ports::RecordingArchive>,
    /// `DictationSession.pipeline_mode`; `None` for legacy rows (treated as traditional).
    pub pipeline_mode: Option<String>,
    /// `DictationSession.style_pack_id`; replays the style the original run used.
    pub style_pack_id: Option<String>,
    /// `DictationSession.llm_provider`; for multimodal rows this is the omni channel id.
    pub omni_provider_id: Option<String>,
    /// `DictationSession.translation_active`; replays translation mode when set.
    pub translation_active: bool,
    /// `DictationSession.app_name`, part of the polish prompt.
    pub front_app: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RetranscriptionFailure {
    pub error: Box<BackendError>,
    pub attempted_asr: Option<AsrCallLabel>,
}

impl RetranscriptionFailure {
    pub fn new(error: BackendError, attempted_asr: Option<AsrCallLabel>) -> Self {
        Self {
            error: Box::new(error),
            attempted_asr,
        }
    }

    pub fn without_asr(error: BackendError) -> Self {
        Self::new(error, None)
    }

    pub fn with_asr(error: BackendError, attempted_asr: AsrCallLabel) -> Self {
        Self::new(error, Some(attempted_asr))
    }

    pub fn is_terminal(&self) -> bool {
        is_terminal_foundry_error(&self.error)
    }

    pub fn into_error(self) -> BackendError {
        *self.error
    }

    pub fn into_message(self) -> String {
        self.error.message
    }
}

pub(crate) fn retranscription_channel(pipeline_mode: Option<&str>) -> RetranscriptionChannel {
    match pipeline_mode.map(str::trim) {
        Some("multimodal") => RetranscriptionChannel::Omni,
        _ => RetranscriptionChannel::Asr,
    }
}

pub trait AuxiliaryApi: Send + Sync {
    fn repolish(
        &self,
        request: RepolishRequest,
    ) -> BoxFuture<'static, Result<String, BackendError>>;

    fn retranscribe_pcm(
        &self,
        pcm: Vec<u8>,
    ) -> BoxFuture<'static, Result<RetranscriptionResult, RetranscriptionFailure>>;

    fn retranscribe_archive(
        &self,
        _request: RetranscriptionRequest,
    ) -> BoxFuture<'static, Result<RetranscriptionResult, RetranscriptionFailure>> {
        Box::pin(async {
            Err(RetranscriptionFailure::without_asr(BackendError::new(
                BackendErrorCode::Unsupported,
                "archive retranscription is not supported",
            )))
        })
    }
}

pub(crate) struct AuxiliaryService {
    config: Arc<crate::BackendConfig>,
    preferences: Arc<PreferencesStore>,
    style_packs: Arc<StylePackStore>,
    vocabulary: Arc<DictionaryStore>,
    credential_store: Arc<dyn CredentialStore>,
    polisher: Arc<dyn TextPolisher>,
    transcription: Arc<dyn TranscriptionEngine>,
    task_spawner: Arc<dyn TaskSpawner>,
    usage_recorder: Option<Arc<crate::usage_ledger::UsageRecorder>>,
    #[cfg(test)]
    replay_pacing: bool,
}

impl AuxiliaryService {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        config: Arc<crate::BackendConfig>,
        preferences: Arc<PreferencesStore>,
        style_packs: Arc<StylePackStore>,
        vocabulary: Arc<DictionaryStore>,
        credential_store: Arc<dyn CredentialStore>,
        polisher: Arc<dyn TextPolisher>,
        transcription: Arc<dyn TranscriptionEngine>,
        task_spawner: Arc<dyn TaskSpawner>,
    ) -> Self {
        Self {
            config,
            preferences,
            style_packs,
            vocabulary,
            credential_store,
            polisher,
            transcription,
            task_spawner,
            usage_recorder: None,
            #[cfg(test)]
            replay_pacing: true,
        }
    }

    pub(crate) fn with_usage_recorder(
        mut self,
        recorder: Arc<crate::usage_ledger::UsageRecorder>,
    ) -> Self {
        self.usage_recorder = Some(recorder);
        self
    }

    #[cfg(test)]
    fn without_replay_pacing(mut self) -> Self {
        self.replay_pacing = false;
        self
    }

    fn replay_pacing_enabled(&self) -> bool {
        #[cfg(test)]
        {
            self.replay_pacing
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    async fn capture_repolish_context(
        &self,
        style_pack_id: Option<&str>,
        front_app: Option<String>,
    ) -> Result<Arc<DictationContext>, BackendError> {
        let preferences = self.preferences.get();
        let mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let llm = match crate::provider_resolution::resolve_session_provider(
            &self.credential_store,
            ProviderSlot::Llm,
            &preferences.active_llm_provider,
        )
        .await
        {
            Ok(invocation) => invocation,
            Err(_) if mode == crate::shared_types::PipelineMode::Multimodal => {
                ProviderInvocation::for_provider("auxiliary-unused-llm")
            }
            Err(error) => return Err(error),
        };
        let omni = match crate::provider_resolution::resolve_session_provider(
            &self.credential_store,
            ProviderSlot::Omni,
            &preferences.active_omni_provider,
        )
        .await
        {
            Ok(invocation) => invocation,
            Err(_) if mode != crate::shared_types::PipelineMode::Multimodal => {
                ProviderInvocation::for_provider("auxiliary-unused-omni")
            }
            Err(error) => return Err(error),
        };
        self.capture_context(
            preferences,
            style_pack_id,
            false,
            false,
            front_app,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider("auxiliary-unused-asr"),
                llm,
                omni,
            ),
        )
    }

    async fn capture_retranscription_context_with(
        &self,
        style_pack_id: Option<&str>,
        front_app: Option<String>,
    ) -> Result<Arc<DictationContext>, BackendError> {
        let preferences = self.preferences.get();
        let asr = crate::provider_resolution::resolve_session_provider(
            &self.credential_store,
            ProviderSlot::Asr,
            &preferences.active_asr_provider,
        )
        .await?;
        self.capture_context(
            preferences,
            style_pack_id,
            true,
            false,
            front_app,
            DictationProviderInvocations::new(
                asr,
                ProviderInvocation::for_provider("auxiliary-unused-llm"),
                ProviderInvocation::for_provider("auxiliary-unused-omni"),
            ),
        )
    }

    /// Build the context that replays a multimodal entry through the omni channel.
    ///
    /// The omni slot is resolved from the entry's recorded channel when it still exists, so
    /// the retry reproduces the original run instead of switching to whatever is active now.
    /// Style and front app are replayed from the entry too: the front app is part of the
    /// polish prompt, so dropping it would polish for a different context than the original.
    async fn capture_omni_retranscription_context(
        &self,
        style_pack_id: Option<&str>,
        recorded_omni_provider: Option<&str>,
        translation_active: bool,
        front_app: Option<String>,
    ) -> Result<Arc<DictationContext>, BackendError> {
        let preferences = self.preferences.get();
        let build_context = |omni: ProviderInvocation| -> Result<Arc<DictationContext>, BackendError> {
            let captured = self.capture_context(
                preferences.clone(),
                style_pack_id,
                true,
                translation_active,
                front_app.clone(),
                DictationProviderInvocations::new(
                    ProviderInvocation::for_provider("auxiliary-unused-asr"),
                    ProviderInvocation::for_provider("auxiliary-unused-llm"),
                    omni,
                ),
            )?;
            // History stores the mode, not the original target language. Never
            // overwrite a translation with plain dictation after settings change.
            if translation_active && !captured.polish.translation_active {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "Omni translation replay requires an effective translation target",
                ));
            }
            let mut context = (*captured).clone();
            context.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
            Ok(Arc::new(context))
        };
        let active_context = || async {
            let active = crate::provider_resolution::resolve_active_omni_provider_invocation(
                &self.credential_store,
                &preferences.active_omni_provider,
            )
            .await?;
            build_context(active)
        };
        let recorded = recorded_omni_provider
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let Some(provider_id) = recorded else {
            return active_context().await;
        };
        if crate::provider_rules::provider_descriptor(
            crate::ProviderKind::Omni,
            provider_id,
        )
        .is_none()
        {
            log::warn!(
                "retranscription: recorded omni channel {provider_id:?} is \
                 unknown; falling back to the active channel"
            );
            return active_context().await;
        }
        let recorded_invocation = crate::provider_resolution::resolve_omni_provider_invocation(
            &self.credential_store,
            provider_id,
        )
        .await?;
        let recorded_context = build_context(recorded_invocation)?;
        if crate::cloud_providers::is_omni_provider_configured(
            self.credential_store.as_ref(),
            recorded_context.as_ref(),
            Arc::clone(&self.task_spawner),
        )
        .await
        {
            return Ok(recorded_context);
        }
        let active = active_context().await?;
        if crate::cloud_providers::is_omni_provider_configured(
            self.credential_store.as_ref(),
            active.as_ref(),
            Arc::clone(&self.task_spawner),
        )
        .await
        {
            log::warn!(
                "retranscription: recorded omni channel {provider_id:?} is \
                 unavailable; falling back to the active channel"
            );
            return Ok(active);
        }
        Ok(recorded_context)
    }

    fn capture_context(
        &self,
        preferences: UserPreferences,
        style_pack_id: Option<&str>,
        allow_missing_style: bool,
        translation_requested: bool,
        front_app: Option<String>,
        providers: DictationProviderInvocations,
    ) -> Result<Arc<DictationContext>, BackendError> {
        let style_pack = match style_pack_id.filter(|id| !id.trim().is_empty()) {
            Some(id) if allow_missing_style => self
                .style_packs
                .get_or_fallback_active(id, &preferences.active_style_pack_id)?,
            Some(id) => self.style_packs.get(id)?,
            None => self
                .style_packs
                .get_or_default_active(&preferences.active_style_pack_id)?,
        };
        let hotwords = self.vocabulary.effective_phrases()?;
        let options = DictationStartOptions {
            style_pack_id: Some(style_pack.id.clone()),
            translation_requested,
            front_app,
            ..DictationStartOptions::default()
        };
        let mut context = DictationContext::capture_with_policy(
            &preferences,
            &style_pack,
            providers,
            hotwords,
            Vec::new(),
            &options,
            crate::dictation_context::DictationCapturePolicy::without_inserter(
                &self.config.platform_profile,
                &preferences,
            ),
        );
        context.pipeline_mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        if let Some(recorder) = &self.usage_recorder {
            context.attach_usage_recorder(Arc::clone(recorder));
        }
        Ok(Arc::new(context))
    }

    fn clone_for_future(&self) -> Self {
        Self {
            config: Arc::clone(&self.config),
            preferences: Arc::clone(&self.preferences),
            style_packs: Arc::clone(&self.style_packs),
            vocabulary: Arc::clone(&self.vocabulary),
            credential_store: Arc::clone(&self.credential_store),
            polisher: Arc::clone(&self.polisher),
            transcription: Arc::clone(&self.transcription),
            task_spawner: Arc::clone(&self.task_spawner),
            usage_recorder: self.usage_recorder.clone(),
            #[cfg(test)]
            replay_pacing: self.replay_pacing,
        }
    }
}

impl AuxiliaryApi for AuxiliaryService {
    fn repolish(
        &self,
        request: RepolishRequest,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let service = self.clone_for_future();
        Box::pin(async move {
            let context = service
                .capture_repolish_context(request.style_pack_id.as_deref(), request.front_app)
                .await?;
            if !context.uses_llm_polisher() {
                return Ok(request.raw_text);
            }
            if request.raw_text.chars().count() > crate::long_recording::POLISH_CHUNK_CHARS {
                let output = crate::dictation_engine::polish_long_recording(
                    Arc::clone(&service.polisher),
                    SessionId::new(),
                    context,
                    request.raw_text,
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .await?;
                return Ok(output.text);
            }
            let output = service
                .polisher
                .polish(
                    SessionId::new(),
                    context,
                    request.raw_text,
                    Arc::new(DiscardTextStream),
                )
                .await?;
            Ok(output.text)
        })
    }

    fn retranscribe_pcm(
        &self,
        pcm: Vec<u8>,
    ) -> BoxFuture<'static, Result<RetranscriptionResult, RetranscriptionFailure>> {
        let service = self.clone_for_future();
        Box::pin(async move {
            if pcm.is_empty() || !pcm.len().is_multiple_of(2) {
                return Err(RetranscriptionFailure::without_asr(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "PCM must contain 16-bit little-endian samples",
                )));
            }
            let total_bytes = pcm.len() as u64;
            service
                .retranscribe_asr_segments(None, None, total_bytes, AsrAudioSource::Memory(pcm))
                .await
        })
    }

    fn retranscribe_archive(
        &self,
        request: RetranscriptionRequest,
    ) -> BoxFuture<'static, Result<RetranscriptionResult, RetranscriptionFailure>> {
        let service = self.clone_for_future();
        Box::pin(async move {
            let archive = &request.archive;
            if let Some(error) = archive.write_error() {
                return Err(RetranscriptionFailure::without_asr(BackendError::new(
                    BackendErrorCode::Persistence,
                    error,
                )));
            }
            let total_bytes = archive
                .pcm_byte_len()
                .await
                .map_err(RetranscriptionFailure::without_asr)?;
            if total_bytes == 0 || !total_bytes.is_multiple_of(2) {
                return Err(RetranscriptionFailure::without_asr(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "PCM must contain 16-bit little-endian samples",
                )));
            }
            match retranscription_channel(request.pipeline_mode.as_deref()) {
                RetranscriptionChannel::Asr => {
                    service
                        .retranscribe_asr_segments(
                            request.style_pack_id.as_deref(),
                            request.front_app,
                            total_bytes,
                            AsrAudioSource::Archive(request.archive),
                        )
                        .await
                }
                RetranscriptionChannel::Omni => {
                    let segments = crate::long_recording::replay_segments("", total_bytes);
                    service
                        .retranscribe_with_omni_from_archive(request, total_bytes, segments)
                        .await
                }
            }
        })
    }

}

impl AuxiliaryService {
    async fn retranscribe_asr_segments(
        &self,
        style_pack_id: Option<&str>,
        front_app: Option<String>,
        total_bytes: u64,
        source: AsrAudioSource,
    ) -> Result<RetranscriptionResult, RetranscriptionFailure> {
        let context = self
            .capture_retranscription_context_with(style_pack_id, front_app)
            .await
            .map_err(RetranscriptionFailure::without_asr)?;
        let fallback_label =
            AsrCallLabel::new(context.asr.provider_type.clone(), context.asr.model.clone());
        let segments =
            crate::long_recording::replay_segments(&context.asr.provider_type, total_bytes);
        let chunked = segments.has_multiple();
        let mut combined = RetranscriptionResult {
            text: String::new(),
            source_text: None,
            duration_ms: 0,
            channel: RetranscriptionChannel::Asr,
            asr: fallback_label.clone(),
        };
        for (offset, seg_len) in segments {
            let output = match &source {
                AsrAudioSource::Memory(pcm) => {
                    let start = offset as usize;
                    retranscribe_segment(
                        self,
                        &context,
                        &fallback_label,
                        &pcm[start..start + seg_len as usize],
                    )
                    .await?
                }
                AsrAudioSource::Archive(archive) => {
                    let pcm = read_archive_segment(archive, offset, seg_len)
                        .await
                        .map_err(|error| {
                            RetranscriptionFailure::with_asr(error, fallback_label.clone())
                        })?;
                    retranscribe_segment(self, &context, &fallback_label, &pcm).await?
                }
            };
            if !combined.text.is_empty() && !output.text.is_empty() {
                combined.text.push('\n');
            }
            combined.text.push_str(&output.text);
            combined.duration_ms += output.duration_ms;
            combined.asr = output.asr;
        }
        if chunked {
            combined.duration_ms = crate::long_recording::duration_ms(total_bytes);
        }
        Ok(combined)
    }

    async fn retranscribe_with_omni_from_archive(
        &self,
        request: RetranscriptionRequest,
        total_bytes: u64,
        segments: crate::long_recording::ReplaySegments,
    ) -> Result<RetranscriptionResult, RetranscriptionFailure> {
        let context = self
            .capture_omni_retranscription_context(
                request.style_pack_id.as_deref(),
                request.omni_provider_id.as_deref(),
                request.translation_active,
                request.front_app,
            )
            .await
            .map_err(RetranscriptionFailure::without_asr)?;
        // Freeze credentials and routing once so a settings change cannot split a
        // recording across providers. Each long-recording segment gets its own WAV.
        let mut provider = crate::cloud_providers::build_omni_provider_with_task_spawner(
            self.credential_store.as_ref(),
            &context,
            Arc::clone(&self.task_spawner),
        )
        .await
        .map_err(|error| {
            RetranscriptionFailure::with_asr(
                error,
                AsrCallLabel::new(context.omni.provider_id.clone(), context.omni.model.clone()),
            )
        })?;
        if let Some(recorder) = context.usage_recorder() {
            let purpose = if context.polish.translation_active {
                crate::usage_ledger::ServicePurpose::Translation
            } else {
                crate::usage_ledger::ServicePurpose::Dictation
            };
            crate::cloud_providers::attach_omni_usage_for_context(
                &mut provider,
                recorder,
                &context,
                purpose,
            );
        }
        let label = provider.call_label();
        let provider_label = AsrCallLabel::new(label.provider, Some(label.model));
        let mut texts = Vec::new();
        let mut sources = Vec::new();
        for (offset, seg_len) in segments {
            let chunk = read_archive_segment(&request.archive, offset, seg_len)
                .await
                .map_err(RetranscriptionFailure::without_asr)?;
            let wav = crate::audio::encode_dictation_wav(&chunk)
                .map_err(RetranscriptionFailure::without_asr)?;
            let (text, source) = crate::cloud_providers::retranscribe_omni_dictation_from_wav(
                &provider, &context, &wav,
            )
            .await
            .map_err(|error| RetranscriptionFailure::with_asr(error, provider_label.clone()))?;
            if !text.is_empty() {
                texts.push(text);
                sources.extend(source);
            }
        }
        // Never save a partial source as the transcript of the entire recording.
        let source_text =
            (!sources.is_empty() && sources.len() == texts.len()).then(|| sources.join("\n"));
        Ok(RetranscriptionResult {
            text: texts.join("\n"),
            source_text,
            duration_ms: crate::long_recording::duration_ms(total_bytes),
            channel: RetranscriptionChannel::Omni,
            asr: provider_label,
        })
    }
}

enum AsrAudioSource {
    Memory(Vec<u8>),
    Archive(Arc<dyn crate::ports::RecordingArchive>),
}

async fn read_archive_segment(
    archive: &Arc<dyn crate::ports::RecordingArchive>,
    offset: u64,
    seg_len: u64,
) -> Result<Vec<u8>, BackendError> {
    let seg_len = usize::try_from(seg_len).map_err(|_| {
        BackendError::new(
            BackendErrorCode::Persistence,
            "recording archive exceeds addressable size",
        )
    })?;
    let chunk = archive.read_pcm_range(offset, seg_len).await?;
    if chunk.len() != seg_len {
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "recording archive returned an incomplete segment",
        ));
    }
    Ok(chunk)
}

async fn retranscribe_segment(
    service: &AuxiliaryService,
    context: &Arc<DictationContext>,
    fallback_label: &AsrCallLabel,
    pcm: &[u8],
) -> Result<RetranscriptionResult, RetranscriptionFailure> {
    let session_id = SessionId::new();
    let session = service
        .transcription
        .start(session_id, Arc::clone(context), Arc::new(DiscardTextStream))
        .await
        .map_err(|mut error| {
            error.retryable = !is_terminal_foundry_error(&error);
            RetranscriptionFailure::with_asr(error, fallback_label.clone())
        })?;
    let attempted_asr = session
        .asr_call_label()
        .unwrap_or_else(|| fallback_label.clone());
    let mut guard =
        RetranscriptionCancelGuard::new(Arc::clone(&session), Arc::clone(&service.task_spawner));
    let pacing_provider = attempted_asr.provider.as_str();
    if service.replay_pacing_enabled()
        && crate::asr::stream_replay_rate_multiplier(pacing_provider).is_some()
    {
        // Match the realtime endpoint's pacing so replayed audio never floods
        // the provider send queue or trips upstream packet timeouts. Dropping
        // the future cancels the sleep immediately and `guard` reclaims it.
        let mut prev_len: Option<usize> = None;
        for chunk in pcm.chunks(crate::asr::volcengine::TARGET_AUDIO_CHUNK_BYTES) {
            if let Some(sent_len) = prev_len {
                if let Some(interval) =
                    crate::asr::stream_replay_interval(pacing_provider, sent_len)
                {
                    tokio::time::sleep(interval).await;
                }
            }
            session.consume_pcm_chunk(chunk);
            prev_len = Some(chunk.len());
        }
    } else {
        session.consume_pcm_chunk(pcm);
    }
    match session.finish().await {
        Ok(output) => {
            guard.disarm();
            Ok(RetranscriptionResult {
                text: output.text,
                source_text: None,
                duration_ms: output.duration_ms,
                channel: RetranscriptionChannel::Asr,
                asr: attempted_asr,
            })
        }
        Err(mut error) => {
            // Reclaim stateful/native transcription sessions when finish fails
            // (for example on timeout or bridge error). Keep `guard` armed until
            // cancellation finishes so dropping mid-cancel still spawns cleanup.
            let _ = session.cancel().await;
            guard.disarm();
            error.retryable = !is_terminal_foundry_error(&error);
            Err(RetranscriptionFailure::with_asr(error, attempted_asr))
        }
    }
}

fn is_terminal_foundry_error(error: &BackendError) -> bool {
    error.details.as_ref().is_some_and(|details| {
        details.get("terminal").and_then(serde_json::Value::as_str) == Some("foundry_fallback")
    })
}

struct DiscardTextStream;

impl TextStreamSink for DiscardTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

struct RetranscriptionCancelGuard {
    session: Option<Arc<dyn crate::ports::TranscriptionSession>>,
    task_spawner: Arc<dyn TaskSpawner>,
}

impl RetranscriptionCancelGuard {
    fn new(
        session: Arc<dyn crate::ports::TranscriptionSession>,
        task_spawner: Arc<dyn TaskSpawner>,
    ) -> Self {
        Self {
            session: Some(session),
            task_spawner,
        }
    }

    fn disarm(&mut self) {
        self.session.take();
    }
}

impl Drop for RetranscriptionCancelGuard {
    fn drop(&mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        self.task_spawner.spawn(Box::pin(async move {
            let _ = session.cancel().await;
        }));
    }
}

pub(crate) struct UnsupportedAuxiliaryApi;

impl AuxiliaryApi for UnsupportedAuxiliaryApi {
    fn repolish(
        &self,
        _request: RepolishRequest,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "auxiliary text processing is not configured",
            ))
        })
    }

    fn retranscribe_pcm(
        &self,
        _pcm: Vec<u8>,
    ) -> BoxFuture<'static, Result<RetranscriptionResult, RetranscriptionFailure>> {
        Box::pin(async {
            Err(RetranscriptionFailure::without_asr(BackendError::new(
                BackendErrorCode::Unsupported,
                "auxiliary transcription is not configured",
            )))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{CredentialKey, InMemoryCredentialStore, SecretValue};
    use crate::style_packs::{
        BUILTIN_STYLE_PACK_FORMAL_ID, BUILTIN_STYLE_PACK_LIGHT_ID, BUILTIN_STYLE_PACK_RAW_ID,
    };
    use crate::testing::{FixtureTextPolisher, FixtureTranscriptionEngine, TestDataDir};
    use crate::CredentialsStatus;
    use crate::TokioTaskSpawner;

    fn service_with_credentials(
        polisher: Arc<dyn TextPolisher>,
        transcription: Arc<dyn TranscriptionEngine>,
        credential_store: Arc<dyn CredentialStore>,
    ) -> (TestDataDir, AuxiliaryService) {
        let dir = TestDataDir::new("auxiliary");
        let dictionary_path = dir.path().join("dictionary.json");
        (
            dir,
            AuxiliaryService::new(
                Arc::new(crate::BackendConfig::default()),
                Arc::new(PreferencesStore::in_memory(
                    &crate::PlatformProfile::portable(),
                )),
                Arc::new(StylePackStore::in_memory()),
                Arc::new(DictionaryStore::at_path(dictionary_path)),
                credential_store,
                polisher,
                transcription,
                Arc::new(TokioTaskSpawner),
            ),
        )
    }

    fn service(
        polisher: Arc<dyn TextPolisher>,
        transcription: Arc<dyn TranscriptionEngine>,
    ) -> (TestDataDir, AuxiliaryService) {
        service_with_credentials(
            polisher,
            transcription,
            Arc::new(InMemoryCredentialStore::default()),
        )
    }

    struct AsrOnlyCredentialStore;

    impl AsrOnlyCredentialStore {
        fn unsupported<T>() -> BoxFuture<'static, Result<T, BackendError>> {
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "test credential operation is unsupported",
                ))
            })
        }
    }

    impl CredentialStore for AsrOnlyCredentialStore {
        fn status(
            &self,
            _preferences: UserPreferences,
        ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
            Self::unsupported()
        }

        fn read(
            &self,
            _key: CredentialKey,
        ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
            Self::unsupported()
        }

        fn write(
            &self,
            _key: CredentialKey,
            _value: SecretValue,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            Self::unsupported()
        }

        fn remove(&self, _key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
            Self::unsupported()
        }

        fn active_provider(
            &self,
            slot: ProviderSlot,
        ) -> BoxFuture<'static, Result<String, BackendError>> {
            assert_eq!(
                slot,
                ProviderSlot::Asr,
                "retranscription queried a non-ASR slot"
            );
            Self::unsupported()
        }
    }

    #[tokio::test]
    async fn untouched_builtin_raw_repolish_is_a_true_passthrough() {
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("must not be used")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
        );

        let result = service
            .repolish(RepolishRequest {
                raw_text: "原样输出".into(),
                style_pack_id: Some(BUILTIN_STYLE_PACK_RAW_ID.into()),
                front_app: Some("Editor".into()),
            })
            .await
            .unwrap();

        assert_eq!(result, "原样输出");
    }

    #[tokio::test]
    async fn repolish_uses_the_explicit_style_without_changing_active_preferences() {
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("指定风格结果")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
        );
        let before = service.preferences.get().active_style_pack_id;

        let result = service
            .repolish(RepolishRequest {
                raw_text: "原文".into(),
                style_pack_id: Some(BUILTIN_STYLE_PACK_FORMAL_ID.into()),
                front_app: None,
            })
            .await
            .unwrap();

        assert_eq!(result, "指定风格结果");
        assert_eq!(service.preferences.get().active_style_pack_id, before);
    }

    #[tokio::test]
    async fn long_recording_history_retranscription_uses_all_pcm_and_canonical_duration() {
        let transcription = Arc::new(FixtureTranscriptionEngine::successful("recovered", 125));
        let (dir, mut service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            transcription.clone(),
        );
        service.preferences = Arc::new(
            PreferencesStore::open(
                dir.path().join("preferences.json"),
                &crate::PlatformProfile::portable(),
            )
            .unwrap(),
        );
        service
            .preferences
            .update(|prefs| prefs.active_asr_provider = "groq".into())
            .unwrap();
        let mut pcm = vec![1; 301 * crate::DICTATION_SAMPLE_RATE as usize * 2];
        let len = pcm.len();
        pcm[len - 4..].copy_from_slice(&[8, 0, 9, 0]);
        let result = service.retranscribe_pcm(pcm.clone()).await.unwrap();
        assert_eq!(transcription.pcm(), pcm);
        assert_eq!(result.duration_ms, 301_000);
        assert_eq!(result.text, ["recovered"; 6].join("\n"));
    }

    #[tokio::test]
    async fn long_recording_history_repolish_sends_every_character_without_envelope_truncation() {
        let polisher = Arc::new(FixtureTextPolisher::successful("completed part"));
        let (_dir, service) = service(
            polisher.clone(),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
        );
        let raw = format!("{}last detail", "完整原文。\n".repeat(4_000));
        let result = service
            .repolish(RepolishRequest {
                raw_text: raw.clone(),
                style_pack_id: Some(BUILTIN_STYLE_PACK_FORMAL_ID.into()),
                front_app: None,
            })
            .await
            .unwrap();
        assert_eq!(polisher.inputs().concat(), raw);
        assert!(polisher
            .inputs()
            .iter()
            .all(|input| input.chars().count() <= 4_000));
        assert!(!result.is_empty());
    }

    #[test]
    fn retranscription_channel_follows_the_entry_pipeline() {
        // Multimodal rows: the model recognised and polished in one call, so the ASR slot
        // was never populated. Replaying them through ASR returns empty — the omni channel
        // is the only path back to text.
        assert_eq!(
            retranscription_channel(Some("multimodal")),
            RetranscriptionChannel::Omni
        );
        assert_eq!(
            retranscription_channel(Some("traditional")),
            RetranscriptionChannel::Asr
        );
        // Legacy rows predate the column; ASR is the historical default.
        assert_eq!(retranscription_channel(None), RetranscriptionChannel::Asr);
        // Defensive: stray whitespace must not silently route away from omni.
        assert_eq!(
            retranscription_channel(Some(" multimodal ")),
            RetranscriptionChannel::Omni
        );
        assert_eq!(
            retranscription_channel(Some("Multimodal")),
            RetranscriptionChannel::Asr
        );
    }

    /// The front app is part of the polish prompt, so a multimodal replay must carry it.
    /// Dropping it would polish the retried text for a different context than the original
    /// dictation, silently changing what the user gets back.
    #[tokio::test]
    async fn omni_retranscription_replays_the_recorded_front_app_in_the_prompt() {
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
        );

        let without = service
            .capture_omni_retranscription_context(
                Some(BUILTIN_STYLE_PACK_LIGHT_ID),
                None,
                false,
                None,
            )
            .await
            .unwrap();
        let with = service
            .capture_omni_retranscription_context(
                Some(BUILTIN_STYLE_PACK_LIGHT_ID),
                None,
                false,
                Some("Safari".to_string()),
            )
            .await
            .unwrap();

        let crate::CompiledPrompt {
            system: without_sys,
            user: without_user,
            ..
        } = without.compile_omni(false);
        let crate::CompiledPrompt {
            system: with_sys,
            user: with_user,
            ..
        } = with.compile_omni(false);
        assert!(
            !without_sys.contains("Safari") && !without_user.contains("Safari"),
            "sanity: the front app only appears when it is supplied"
        );
        assert!(
            with_sys.contains("Safari") || with_user.contains("Safari"),
            "the replay must polish for the app the original dictation targeted"
        );
    }

    #[tokio::test]
    async fn retranscription_feeds_pcm_and_returns_the_frozen_provider_label() {
        let transcription = Arc::new(FixtureTranscriptionEngine::successful("重转文本", 125));
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            transcription.clone(),
        );
        let expected_provider = service.preferences.get().active_asr_provider;
        let pcm = vec![1; 2 * crate::asr::volcengine::TARGET_AUDIO_CHUNK_BYTES + 2];
        let started = std::time::Instant::now();
        let result = service.retranscribe_pcm(pcm.clone()).await.unwrap();

        if expected_provider == "volcengine" {
            assert!(started.elapsed() >= std::time::Duration::from_millis(200));
        }
        assert_eq!(result.text, "重转文本");
        assert_eq!(result.duration_ms, 125);
        assert_eq!(result.asr.provider, expected_provider);
        assert_eq!(transcription.pcm(), pcm);
        assert_eq!(transcription.cancel_count(), 0);
    }

    #[tokio::test]
    async fn retranscription_does_not_resolve_llm_or_omni_credentials() {
        let (_dir, service) = service_with_credentials(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("仅 ASR", 80)),
            Arc::new(AsrOnlyCredentialStore),
        );

        let result = service.retranscribe_pcm(vec![1, 0]).await.unwrap();

        assert_eq!(result.text, "仅 ASR");
    }

    #[tokio::test]
    async fn malformed_pcm_is_rejected_before_starting_an_adapter() {
        let transcription = Arc::new(FixtureTranscriptionEngine::successful("unused", 0));
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            transcription.clone(),
        );

        let failure = service.retranscribe_pcm(vec![1]).await.unwrap_err();

        assert_eq!(failure.error.code, BackendErrorCode::InvalidArgument);
        assert!(transcription.pcm().is_empty());
    }

    #[tokio::test]
    async fn retranscribe_archive_reads_ranged_chunks_without_loading_whole_pcm() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct RangedArchive {
            pcm: Vec<u8>,
            read_pcm_calls: AtomicUsize,
            range_calls: std::sync::Mutex<Vec<(u64, usize)>>,
        }

        impl crate::ports::RecordingArchive for RangedArchive {
            fn is_available(&self) -> bool {
                true
            }

            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.pcm.len() as u64;
                Box::pin(async move { Ok(len) })
            }

            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.read_pcm_calls.fetch_add(1, Ordering::AcqRel);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "retranscribe_archive must use read_pcm_range instead of read_pcm",
                    ))
                })
            }

            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                let start = offset as usize;
                let end = start.saturating_add(len).min(self.pcm.len());
                let slice = self.pcm[start..end].to_vec();
                Box::pin(async move { Ok(slice) })
            }

            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        let transcription = Arc::new(FixtureTranscriptionEngine::successful("chunk text", 500));
        let (dir, mut service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            transcription.clone(),
        );
        service.preferences = Arc::new(
            PreferencesStore::open(
                dir.path().join("preferences.json"),
                &crate::PlatformProfile::portable(),
            )
            .unwrap(),
        );
        service
            .preferences
            .update(|prefs| prefs.active_asr_provider = "groq".into())
            .unwrap();

        let total_bytes = 301 * crate::DICTATION_SAMPLE_RATE as usize * 2;
        let mut pcm = vec![2u8; total_bytes];
        pcm[total_bytes - 4..].copy_from_slice(&[7, 0, 8, 0]);
        let archive = Arc::new(RangedArchive {
            pcm: pcm.clone(),
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: std::sync::Mutex::new(Vec::new()),
        });
        let result = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: archive.clone(),
                pipeline_mode: None,
                style_pack_id: None,
                omni_provider_id: None,
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap();

        assert_eq!(archive.read_pcm_calls.load(Ordering::Acquire), 0);
        let calls = archive.range_calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 6);
        assert_eq!(calls[0], (0, crate::long_recording::RECOVERY_CHUNK_BYTES));
        assert_eq!(transcription.pcm(), pcm);
        assert_eq!(result.duration_ms, 301_000);
        assert_eq!(result.text, ["chunk text"; 6].join("\n"));
    }

    struct InMemoryRecordingArchive {
        pcm: Vec<u8>,
    }

    impl crate::ports::RecordingArchive for InMemoryRecordingArchive {
        fn is_available(&self) -> bool {
            true
        }

        fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
            let len = self.pcm.len() as u64;
            Box::pin(async move { Ok(len) })
        }

        fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
            let pcm = self.pcm.clone();
            Box::pin(async move { Ok(pcm) })
        }

        fn read_pcm_range(
            &self,
            offset: u64,
            len: usize,
        ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
            let start = offset as usize;
            let end = start.saturating_add(len).min(self.pcm.len());
            let slice = self.pcm[start..end].to_vec();
            Box::pin(async move { Ok(slice) })
        }

        fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }

    async fn write_omni_secret(
        store: &InMemoryCredentialStore,
        provider_id: &str,
        account: &str,
        value: &str,
    ) {
        store
            .write(
                CredentialKey::new(
                    crate::credentials::CredentialNamespace::Omni,
                    Some(provider_id.to_string()),
                    account,
                )
                .unwrap(),
                SecretValue::new(value),
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn omni_retranscription_strips_protocol_markers_and_sends_front_app() {
        let (endpoint, server) = crate::testing::spawn_omni_stream_server(vec![
            "[[OPENLESS_TEXT]]整理后的口述内容[[/OPENLESS_TEXT]]".into(),
        ])
        .await;
        let credentials = Arc::new(InMemoryCredentialStore::default());
        write_omni_secret(
            &credentials,
            "openai",
            crate::credentials::OMNI_API_KEY_ACCOUNT,
            "omni-secret",
        )
        .await;
        write_omni_secret(
            &credentials,
            "openai",
            crate::credentials::OMNI_ENDPOINT_ACCOUNT,
            &endpoint,
        )
        .await;
        // Desktop unscoped reads return the active channel's model.
        credentials
            .set_active_provider(ProviderSlot::Omni, "gemini".into())
            .await
            .unwrap();
        credentials
            .write(
                CredentialKey::new(
                    crate::credentials::CredentialNamespace::Omni,
                    None,
                    crate::credentials::OMNI_MODEL_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("active-gemini-model"),
            )
            .await
            .unwrap();
        let (_dir, service) = service_with_credentials(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
            credentials,
        );

        let result = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: Arc::new(InMemoryRecordingArchive {
                    pcm: vec![12, 0, 24, 0],
                }),
                pipeline_mode: Some("multimodal".into()),
                style_pack_id: Some(BUILTIN_STYLE_PACK_LIGHT_ID.into()),
                omni_provider_id: Some("openai".into()),
                translation_active: false,
                front_app: Some("Safari".into()),
            })
            .await
            .unwrap();

        let request_body = server.await.unwrap().pop().unwrap();
        assert_eq!(
            request_body["model"].as_str(),
            crate::provider_rules::default_omni_model("openai")
        );
        assert_eq!(result.channel, RetranscriptionChannel::Omni);
        assert_eq!(result.asr.provider, "openai");
        assert_eq!(result.text, "整理后的口述内容");
        assert_eq!(result.source_text, None);
        assert!(
            request_body.to_string().contains("Safari"),
            "omni retranscription must include recorded front_app in request payload: {request_body}"
        );
    }

    #[tokio::test]
    async fn omni_retranscription_prefers_recorded_channel_over_switched_active_and_falls_back_when_unconfigured() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        write_omni_secret(
            &credentials,
            "openai",
            crate::credentials::OMNI_API_KEY_ACCOUNT,
            "openai-secret",
        )
        .await;
        write_omni_secret(
            &credentials,
            "openai",
            crate::credentials::OMNI_MODEL_ACCOUNT,
            "recorded-openai-model",
        )
        .await;
        write_omni_secret(
            &credentials,
            "gemini",
            crate::credentials::OMNI_API_KEY_ACCOUNT,
            "gemini-secret",
        )
        .await;
        write_omni_secret(
            &credentials,
            "gemini",
            crate::credentials::OMNI_MODEL_ACCOUNT,
            "active-gemini-model",
        )
        .await;
        credentials
            .set_active_provider(ProviderSlot::Omni, "gemini".into())
            .await
            .unwrap();

        let (dir, mut service) = service_with_credentials(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
            credentials.clone(),
        );
        service.preferences = Arc::new(
            PreferencesStore::open(
                dir.path().join("preferences.json"),
                &crate::PlatformProfile::portable(),
            )
            .unwrap(),
        );
        service
            .preferences
            .update(|prefs| {
                prefs.multimodal_pipeline_enabled = false;
                prefs.pipeline_mode = crate::shared_types::PipelineMode::Traditional;
                prefs.active_omni_provider = "gemini".into();
            })
            .unwrap();

        let recorded = service
            .capture_omni_retranscription_context(None, Some("openai"), false, None)
            .await
            .unwrap();
        assert_eq!(recorded.omni.provider_id, "openai");
        assert_eq!(recorded.omni.model.as_deref(), Some("recorded-openai-model"));
        assert_eq!(
            recorded.pipeline_mode,
            crate::shared_types::PipelineMode::Multimodal
        );

        credentials
            .remove(
                CredentialKey::new(
                    crate::credentials::CredentialNamespace::Omni,
                    Some("openai".into()),
                    crate::credentials::OMNI_API_KEY_ACCOUNT,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        let fallback_unconfigured = service
            .capture_omni_retranscription_context(None, Some("openai"), false, None)
            .await
            .unwrap();
        assert_eq!(fallback_unconfigured.omni.provider_id, "gemini");
        assert_eq!(
            fallback_unconfigured.omni.model.as_deref(),
            Some("active-gemini-model")
        );

        let fallback_removed = service
            .capture_omni_retranscription_context(None, Some("deleted-channel"), false, None)
            .await
            .unwrap();
        assert_eq!(fallback_removed.omni.provider_id, "gemini");
        assert_eq!(
            fallback_removed.omni.model.as_deref(),
            Some("active-gemini-model")
        );
    }

    #[tokio::test]
    async fn retranscription_falls_back_when_recorded_style_pack_was_deleted() {
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("recovered text", 50)),
        );

        let asr_result = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: Arc::new(InMemoryRecordingArchive { pcm: vec![5, 0] }),
                pipeline_mode: Some("traditional".into()),
                style_pack_id: Some("deleted-imported-style".into()),
                omni_provider_id: None,
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap();
        assert_eq!(asr_result.text, "recovered text");

        let omni_context = service
            .capture_omni_retranscription_context(Some("deleted-imported-style"), None, false, None)
            .await
            .unwrap();
        let expected_active = service.preferences.get().active_style_pack_id;
        assert_eq!(omni_context.polish.style_pack_id, expected_active);
    }

    #[tokio::test]
    async fn omni_translation_replay_rejects_a_cleared_target_instead_of_plain_dictation() {
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
        );
        assert!(service.preferences.get().translation_target_language.is_empty());
        let error = service
            .capture_omni_retranscription_context(None, None, true, None)
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::InvalidArgument);
    }

    #[tokio::test]
    async fn long_omni_retranscription_streams_bounded_wavs_and_joins_translation_sections() {
        use crate::prompt_compose::{POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER};
        use base64::Engine;

        let replies = (0..11)
            .map(|i| format!("{POLISH_TRANSLATE_SRC_MARKER}\n原文{i}\n{POLISH_TRANSLATE_TGT_MARKER}\nText {i}"))
            .collect();
        let (endpoint, server) = crate::testing::spawn_omni_stream_server(replies).await;
        let credentials = Arc::new(InMemoryCredentialStore::default());
        write_omni_secret(
            &credentials,
            "dashscope-omni",
            crate::credentials::OMNI_API_KEY_ACCOUNT,
            "omni-secret",
        )
        .await;
        write_omni_secret(
            &credentials,
            "dashscope-omni",
            crate::credentials::OMNI_ENDPOINT_ACCOUNT,
            &endpoint,
        )
        .await;
        let (dir, mut service) = service_with_credentials(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
            credentials,
        );
        service.preferences = Arc::new(
            PreferencesStore::open(
                dir.path().join("preferences.json"),
                &crate::PlatformProfile::portable(),
            )
            .unwrap(),
        );
        service
            .preferences
            .update(|prefs| {
                prefs.translation_target_language = "English".into();
                prefs.working_languages = vec!["zh".into()];
            })
            .unwrap();

        let minute = crate::long_recording::RECOVERY_CHUNK_BYTES;
        let mut pcm = vec![0; 10 * minute + minute / 60];
        for (i, chunk) in pcm.chunks_mut(minute).enumerate() {
            chunk.fill(i as u8 + 1);
        }
        let result = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: Arc::new(InMemoryRecordingArchive { pcm }),
                pipeline_mode: Some("multimodal".into()),
                style_pack_id: Some(BUILTIN_STYLE_PACK_LIGHT_ID.into()),
                omni_provider_id: Some("dashscope-omni".into()),
                translation_active: true,
                front_app: None,
            })
            .await
            .unwrap();

        let requests = server.await.unwrap();
        assert_eq!(requests.len(), 11);
        assert_eq!(result.asr.provider, "dashscope-omni");
        for (i, body) in requests.iter().enumerate() {
            assert_eq!(body["model"], "qwen3-omni-flash");
            let data = body["messages"][1]["content"][0]["input_audio"]["data"]
                .as_str()
                .unwrap();
            let wav = base64::engine::general_purpose::STANDARD
                .decode(data.rsplit(',').next().unwrap())
                .unwrap();
            let pcm = crate::audio::decode_dictation_wav(&wav).unwrap();
            assert_eq!(pcm.len(), if i == 10 { minute / 60 } else { minute });
            assert!(pcm.iter().all(|byte| *byte == i as u8 + 1));
        }
        assert_eq!(result.duration_ms, 601_000);
        let expected = |prefix: &str| {
            (0..11)
                .map(|i| format!("{prefix}{i}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(result.text, expected("Text "));
        assert_eq!(result.source_text, Some(expected("原文")));
    }

    #[test]
    fn retranscription_failure_stays_compact_and_preserves_fields_and_terminal_semantics() {
        assert!(std::mem::size_of::<RetranscriptionFailure>() < 128);
        let mut error = BackendError::new(BackendErrorCode::Provider, "foundry failed");
        error.details = Some(serde_json::json!({"terminal": "foundry_fallback"}));
        let label = AsrCallLabel::new("foundry", Some("whisper".into()));
        let failure = RetranscriptionFailure::with_asr(error.clone(), label.clone());
        assert!(failure.is_terminal());
        assert_eq!(failure.attempted_asr.as_ref(), Some(&label));
        assert_eq!(failure.error.as_ref(), &error);
        assert_eq!(failure.clone().into_error(), error);
        assert_eq!(failure.into_message(), "foundry failed");
    }

    #[tokio::test]
    async fn retranscription_finish_error_cancels_session_for_reclamation() {
        let transcription = Arc::new(FixtureTranscriptionEngine::failing(BackendError::new(
            BackendErrorCode::Platform,
            "native request timed out: nativeTranscribeFinish",
        )));
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            transcription.clone(),
        );

        let failure = service.retranscribe_pcm(vec![1, 0, 2, 0]).await.unwrap_err();
        assert_eq!(failure.error.code, BackendErrorCode::Platform);
        assert!(failure.error.retryable);
        assert_eq!(
            transcription.cancel_count(),
            1,
            "failed finish must cancel the transcription session before returning"
        );

        let archive_failure = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: Arc::new(InMemoryRecordingArchive {
                    pcm: vec![3, 0, 4, 0],
                }),
                pipeline_mode: Some("traditional".into()),
                style_pack_id: None,
                omni_provider_id: None,
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap_err();
        assert_eq!(archive_failure.error.code, BackendErrorCode::Platform);
        assert_eq!(transcription.cancel_count(), 2);
    }

    #[tokio::test]
    async fn dropped_retranscription_still_reclaims_session_via_cancel_guard() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct BlockingFinishEngine {
            entered: Arc<tokio::sync::Notify>,
            cancelled: Arc<tokio::sync::Notify>,
            cancels: Arc<AtomicUsize>,
        }

        struct BlockingFinishSession {
            entered: Arc<tokio::sync::Notify>,
            cancelled: Arc<tokio::sync::Notify>,
            cancels: Arc<AtomicUsize>,
        }

        impl crate::ports::AudioConsumer for BlockingFinishSession {
            fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
        }

        impl crate::ports::TranscriptionSession for BlockingFinishSession {
            fn finish(&self) -> BoxFuture<'static, Result<crate::ports::TranscriptOutput, BackendError>> {
                let entered = Arc::clone(&self.entered);
                Box::pin(async move {
                    entered.notify_one();
                    std::future::pending().await
                })
            }

            fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                let cancelled = Arc::clone(&self.cancelled);
                let cancels = Arc::clone(&self.cancels);
                Box::pin(async move {
                    cancels.fetch_add(1, Ordering::AcqRel);
                    cancelled.notify_one();
                    Ok(())
                })
            }
        }

        impl TranscriptionEngine for BlockingFinishEngine {
            fn start(
                &self,
                _session_id: SessionId,
                _context: Arc<DictationContext>,
                _partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::TranscriptionSession>, BackendError>> {
                let session = Arc::new(BlockingFinishSession {
                    entered: Arc::clone(&self.entered),
                    cancelled: Arc::clone(&self.cancelled),
                    cancels: Arc::clone(&self.cancels),
                });
                Box::pin(async move { Ok(session as Arc<dyn crate::ports::TranscriptionSession>) })
            }
        }

        let entered = Arc::new(tokio::sync::Notify::new());
        let cancelled = Arc::new(tokio::sync::Notify::new());
        let cancels = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(BlockingFinishEngine {
            entered: Arc::clone(&entered),
            cancelled: Arc::clone(&cancelled),
            cancels: Arc::clone(&cancels),
        });
        let (_dir, service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            engine,
        );

        let handle = tokio::spawn(service.retranscribe_pcm(vec![1, 0, 2, 0]));
        tokio::time::timeout(std::time::Duration::from_secs(2), entered.notified())
            .await
            .unwrap();
        handle.abort();
        let _ = handle.await;

        tokio::time::timeout(std::time::Duration::from_secs(2), cancelled.notified())
            .await
            .unwrap();
        assert_eq!(cancels.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn volcengine_history_retranscription_segments_above_one_minute_in_pcm_and_archive() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct SegmentRecordingEngine {
            segments: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        }

        struct SegmentRecordingSession {
            buf: std::sync::Mutex<Vec<u8>>,
            segments: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        }

        impl crate::ports::AudioConsumer for SegmentRecordingSession {
            fn consume_pcm_chunk(&self, pcm: &[u8]) {
                self.buf.lock().unwrap().extend_from_slice(pcm);
            }
        }

        impl crate::ports::TranscriptionSession for SegmentRecordingSession {
            fn finish(
                &self,
            ) -> BoxFuture<'static, Result<crate::ports::TranscriptOutput, BackendError>>
            {
                let bytes = std::mem::take(&mut *self.buf.lock().unwrap());
                let duration_ms = crate::long_recording::duration_ms(bytes.len() as u64);
                self.segments.lock().unwrap().push(bytes);
                Box::pin(async move {
                    Ok(crate::ports::TranscriptOutput {
                        text: "part".into(),
                        duration_ms,
                    })
                })
            }

            fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        impl TranscriptionEngine for SegmentRecordingEngine {
            fn start(
                &self,
                _session_id: SessionId,
                _context: Arc<DictationContext>,
                _partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::TranscriptionSession>, BackendError>>
            {
                let session = Arc::new(SegmentRecordingSession {
                    buf: std::sync::Mutex::new(Vec::new()),
                    segments: Arc::clone(&self.segments),
                });
                Box::pin(async move { Ok(session as Arc<dyn crate::ports::TranscriptionSession>) })
            }
        }

        struct NoWholeReadArchive {
            pcm: Vec<u8>,
            read_pcm_calls: AtomicUsize,
            range_calls: std::sync::Mutex<Vec<(u64, usize)>>,
        }

        impl crate::ports::RecordingArchive for NoWholeReadArchive {
            fn is_available(&self) -> bool {
                true
            }

            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.pcm.len() as u64;
                Box::pin(async move { Ok(len) })
            }

            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.read_pcm_calls.fetch_add(1, Ordering::AcqRel);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "retranscribe_archive must use read_pcm_range instead of read_pcm",
                    ))
                })
            }

            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                let start = offset as usize;
                let end = start.saturating_add(len).min(self.pcm.len());
                let slice = self.pcm[start..end].to_vec();
                Box::pin(async move { Ok(slice) })
            }

            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        let segments = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (dir, mut service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(SegmentRecordingEngine {
                segments: Arc::clone(&segments),
            }),
        );
        service = service.without_replay_pacing();
        service.preferences = Arc::new(
            PreferencesStore::open(
                dir.path().join("preferences.json"),
                &crate::PlatformProfile::portable(),
            )
            .unwrap(),
        );
        service
            .preferences
            .update(|prefs| prefs.active_asr_provider = "volcengine".into())
            .unwrap();

        let minute = crate::long_recording::RECOVERY_CHUNK_BYTES;
        let total_bytes = 4_047_872; // ~126.5s matching Issue #1439 repro
        let mut pcm = vec![1u8; total_bytes];
        pcm[total_bytes - 4..].copy_from_slice(&[6, 0, 7, 0]);

        let pcm_result = service.retranscribe_pcm(pcm.clone()).await.unwrap();
        {
            let recorded = segments.lock().unwrap();
            assert_eq!(recorded.len(), 3);
            assert_eq!(recorded[0].len(), minute);
            assert_eq!(recorded[1].len(), minute);
            assert_eq!(recorded[2].len(), total_bytes - 2 * minute);
            assert_eq!(recorded.concat(), pcm);
        }
        assert_eq!(
            pcm_result.duration_ms,
            crate::long_recording::duration_ms(total_bytes as u64)
        );
        assert_eq!(pcm_result.text, "part\npart\npart");

        segments.lock().unwrap().clear();
        let archive = Arc::new(NoWholeReadArchive {
            pcm: pcm.clone(),
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: std::sync::Mutex::new(Vec::new()),
        });
        let archive_result = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: archive.clone(),
                pipeline_mode: None,
                style_pack_id: None,
                omni_provider_id: None,
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap();
        assert_eq!(archive.read_pcm_calls.load(Ordering::Acquire), 0);
        assert_eq!(
            *archive.range_calls.lock().unwrap(),
            vec![
                (0, minute),
                (minute as u64, minute),
                ((2 * minute) as u64, total_bytes - 2 * minute)
            ]
        );
        assert_eq!(segments.lock().unwrap().concat(), pcm);
        assert_eq!(
            archive_result.duration_ms,
            crate::long_recording::duration_ms(total_bytes as u64)
        );

        // 60s + 2 bytes must rebalance into two balanced ~30s segments on both PCM and archive paths.
        let boundary_pcm = vec![2u8; minute + 2];
        segments.lock().unwrap().clear();
        service
            .retranscribe_pcm(boundary_pcm.clone())
            .await
            .unwrap();
        {
            let recorded = segments.lock().unwrap();
            assert_eq!(recorded.len(), 2);
            assert_eq!(recorded[0].len(), 960_002);
            assert_eq!(recorded[1].len(), 960_000);
            assert_eq!(recorded.concat(), boundary_pcm);
        }
        segments.lock().unwrap().clear();
        let boundary_archive = Arc::new(NoWholeReadArchive {
            pcm: boundary_pcm.clone(),
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: std::sync::Mutex::new(Vec::new()),
        });
        service
            .retranscribe_archive(RetranscriptionRequest {
                archive: boundary_archive.clone(),
                pipeline_mode: None,
                style_pack_id: None,
                omni_provider_id: None,
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap();
        assert_eq!(boundary_archive.read_pcm_calls.load(Ordering::Acquire), 0);
        assert_eq!(
            *boundary_archive.range_calls.lock().unwrap(),
            vec![(0, 960_002), (960_002, 960_000)]
        );
        assert_eq!(segments.lock().unwrap().concat(), boundary_pcm);
        assert_eq!(archive_result.text, "part\npart\npart");

        segments.lock().unwrap().clear();
        let exact_minute = Arc::new(NoWholeReadArchive {
            pcm: vec![2u8; minute],
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: std::sync::Mutex::new(Vec::new()),
        });
        service
            .retranscribe_archive(RetranscriptionRequest {
                archive: exact_minute.clone(),
                pipeline_mode: None,
                style_pack_id: None,
                omni_provider_id: None,
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap();
        assert_eq!(exact_minute.range_calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn retranscription_paces_using_session_provider_interval_and_cancels_promptly() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct LabeledPacedEngine {
            label: &'static str,
            chunks_received: Arc<AtomicUsize>,
            first_chunk: Arc<tokio::sync::Notify>,
            cancelled: Arc<tokio::sync::Notify>,
            cancels: Arc<AtomicUsize>,
        }

        struct LabeledPacedSession {
            label: &'static str,
            chunks_received: Arc<AtomicUsize>,
            first_chunk: Arc<tokio::sync::Notify>,
            cancelled: Arc<tokio::sync::Notify>,
            cancels: Arc<AtomicUsize>,
        }

        impl crate::ports::AudioConsumer for LabeledPacedSession {
            fn consume_pcm_chunk(&self, _pcm: &[u8]) {
                if self.chunks_received.fetch_add(1, Ordering::AcqRel) == 0 {
                    self.first_chunk.notify_one();
                }
            }
        }

        impl crate::ports::TranscriptionSession for LabeledPacedSession {
            fn asr_call_label(&self) -> Option<AsrCallLabel> {
                Some(AsrCallLabel::new(self.label, None))
            }

            fn finish(
                &self,
            ) -> BoxFuture<'static, Result<crate::ports::TranscriptOutput, BackendError>>
            {
                Box::pin(async {
                    Ok(crate::ports::TranscriptOutput {
                        text: "paced".into(),
                        duration_ms: 100,
                    })
                })
            }

            fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                self.cancels.fetch_add(1, Ordering::AcqRel);
                self.cancelled.notify_one();
                Box::pin(async { Ok(()) })
            }
        }

        impl TranscriptionEngine for LabeledPacedEngine {
            fn start(
                &self,
                _session_id: SessionId,
                _context: Arc<DictationContext>,
                _partials: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::TranscriptionSession>, BackendError>>
            {
                let session = Arc::new(LabeledPacedSession {
                    label: self.label,
                    chunks_received: Arc::clone(&self.chunks_received),
                    first_chunk: Arc::clone(&self.first_chunk),
                    cancelled: Arc::clone(&self.cancelled),
                    cancels: Arc::clone(&self.cancels),
                });
                Box::pin(async move { Ok(session as Arc<dyn crate::ports::TranscriptionSession>) })
            }
        }

        // Active provider is batch (`groq`), while the session reports `iflytek` (1x = 200ms/chunk).
        let iflytek_chunks = Arc::new(AtomicUsize::new(0));
        let (dir, mut iflytek_service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(LabeledPacedEngine {
                label: "iflytek",
                chunks_received: Arc::clone(&iflytek_chunks),
                first_chunk: Arc::new(tokio::sync::Notify::new()),
                cancelled: Arc::new(tokio::sync::Notify::new()),
                cancels: Arc::new(AtomicUsize::new(0)),
            }),
        );
        iflytek_service.preferences = Arc::new(
            PreferencesStore::open(
                dir.path().join("preferences.json"),
                &crate::PlatformProfile::portable(),
            )
            .unwrap(),
        );
        iflytek_service
            .preferences
            .update(|prefs| prefs.active_asr_provider = "groq".into())
            .unwrap();
        let started = std::time::Instant::now();
        let result = iflytek_service
            .retranscribe_pcm(vec![
                1;
                crate::asr::volcengine::TARGET_AUDIO_CHUNK_BYTES + 2
            ])
            .await
            .unwrap();
        assert!(started.elapsed() >= std::time::Duration::from_millis(180));
        assert_eq!(result.asr.provider, "iflytek");
        assert_eq!(iflytek_chunks.load(Ordering::Acquire), 2);

        // Aborting during replay pacing must stop before the next chunk and cancel promptly.
        let chunks_received = Arc::new(AtomicUsize::new(0));
        let first_chunk = Arc::new(tokio::sync::Notify::new());
        let cancelled = Arc::new(tokio::sync::Notify::new());
        let cancels = Arc::new(AtomicUsize::new(0));
        let (_cancel_dir, cancel_service) = service(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(LabeledPacedEngine {
                label: "volcengine",
                chunks_received: Arc::clone(&chunks_received),
                first_chunk: Arc::clone(&first_chunk),
                cancelled: Arc::clone(&cancelled),
                cancels: Arc::clone(&cancels),
            }),
        );
        let handle = tokio::spawn(cancel_service.retranscribe_pcm(vec![
            2;
            10 * crate::asr::volcengine::TARGET_AUDIO_CHUNK_BYTES
        ]));
        tokio::time::timeout(std::time::Duration::from_secs(2), first_chunk.notified())
            .await
            .unwrap();
        handle.abort();
        let _ = handle.await;
        tokio::time::timeout(std::time::Duration::from_millis(250), cancelled.notified())
            .await
            .unwrap();
        assert_eq!(chunks_received.load(Ordering::Acquire), 1);
        assert_eq!(cancels.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn retranscribe_archive_handles_extreme_u64_lazily_on_asr_and_omni_channels() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct FailingHugeArchive {
            total_bytes: u64,
            read_pcm_calls: AtomicUsize,
            range_calls: std::sync::Mutex<Vec<(u64, usize)>>,
        }
        impl crate::ports::RecordingArchive for FailingHugeArchive {
            fn is_available(&self) -> bool {
                true
            }
            fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
                let len = self.total_bytes;
                Box::pin(async move { Ok(len) })
            }
            fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.read_pcm_calls.fetch_add(1, Ordering::AcqRel);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Internal,
                        "retranscribe_archive must use read_pcm_range",
                    ))
                })
            }
            fn read_pcm_range(
                &self,
                offset: u64,
                len: usize,
            ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
                self.range_calls.lock().unwrap().push((offset, len));
                Box::pin(async {
                    Err(BackendError::new(BackendErrorCode::Persistence, "boom-range"))
                })
            }
            fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
                Box::pin(async { Ok(()) })
            }
        }

        let chunk = crate::long_recording::RECOVERY_CHUNK_BYTES;
        for provider in ["volcengine", "groq"] {
            let (dir, mut service) = service(
                Arc::new(FixtureTextPolisher::successful("unused")),
                Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
            );
            service.preferences = Arc::new(
                PreferencesStore::open(
                    dir.path().join("preferences.json"),
                    &crate::PlatformProfile::portable(),
                )
                .unwrap(),
            );
            service
                .preferences
                .update(|prefs| prefs.active_asr_provider = provider.into())
                .unwrap();

            let archive = Arc::new(FailingHugeArchive {
                total_bytes: u64::MAX - 1,
                read_pcm_calls: AtomicUsize::new(0),
                range_calls: std::sync::Mutex::new(Vec::new()),
            });
            let failure = service
                .retranscribe_archive(RetranscriptionRequest {
                    archive: archive.clone(),
                    pipeline_mode: None,
                    style_pack_id: None,
                    omni_provider_id: None,
                    translation_active: false,
                    front_app: None,
                })
                .await
                .unwrap_err();
            assert_eq!(failure.error.code, BackendErrorCode::Persistence);
            assert_eq!(failure.error.message, "boom-range");
            assert_eq!(
                failure.attempted_asr.as_ref().map(|label| label.provider.as_str()),
                Some(provider)
            );
            assert_eq!(archive.read_pcm_calls.load(Ordering::Acquire), 0);
            assert_eq!(*archive.range_calls.lock().unwrap(), vec![(0, chunk)]);
        }

        let credentials = Arc::new(InMemoryCredentialStore::default());
        write_omni_secret(
            &credentials,
            "dashscope-omni",
            crate::credentials::OMNI_API_KEY_ACCOUNT,
            "omni-secret",
        )
        .await;
        write_omni_secret(
            &credentials,
            "dashscope-omni",
            crate::credentials::OMNI_ENDPOINT_ACCOUNT,
            "http://127.0.0.1:9",
        )
        .await;
        let (_dir, service) = service_with_credentials(
            Arc::new(FixtureTextPolisher::successful("unused")),
            Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
            credentials,
        );
        let omni_archive = Arc::new(FailingHugeArchive {
            total_bytes: u64::MAX - 1,
            read_pcm_calls: AtomicUsize::new(0),
            range_calls: std::sync::Mutex::new(Vec::new()),
        });
        let failure = service
            .retranscribe_archive(RetranscriptionRequest {
                archive: omni_archive.clone(),
                pipeline_mode: Some("multimodal".into()),
                style_pack_id: Some(BUILTIN_STYLE_PACK_LIGHT_ID.into()),
                omni_provider_id: Some("dashscope-omni".into()),
                translation_active: false,
                front_app: None,
            })
            .await
            .unwrap_err();
        assert_eq!(failure.error.code, BackendErrorCode::Persistence);
        assert_eq!(failure.error.message, "boom-range");
        assert_eq!(omni_archive.read_pcm_calls.load(Ordering::Acquire), 0);
        assert_eq!(*omni_archive.range_calls.lock().unwrap(), vec![(0, chunk)]);
    }
}
