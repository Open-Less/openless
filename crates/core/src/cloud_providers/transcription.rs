use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;

use crate::asr::tencent_cloud::TencentCloudASRError;
use crate::asr::{
    BailianCredentials, BailianRealtimeASR, DashScopeMultimodalASR, DictionaryHotword,
    ElevenLabsBatchASR, GeminiBatchASR, MimoBatchASR, Qwen3RealtimeASR, Qwen3RealtimeCredentials,
    StepfunRealtimeASR, StepfunRealtimeCredentials, TencentCloudCredentials,
    TencentCloudStreamingASR, VolcengineCredentials, VolcengineStreamingASR, WhisperBatchASR,
    XfyunCredentials, XfyunStreamingASR,
};
use crate::config::{TaskSpawner, TokioTaskSpawner};
use crate::credentials::{
    CredentialNamespace, CredentialStore, ASR_ADVANCED_CONFIG_ACCOUNT, ASR_API_KEY_ACCOUNT,
    ASR_ENDPOINT_ACCOUNT, ASR_MODEL_ACCOUNT, ASR_VOCABULARY_ID_ACCOUNT,
    TENCENT_CLOUD_APP_ID_ACCOUNT, TENCENT_CLOUD_SECRET_ID_ACCOUNT,
    TENCENT_CLOUD_SECRET_KEY_ACCOUNT, VOLCENGINE_ACCESS_KEY_ACCOUNT, VOLCENGINE_API_KEY_ACCOUNT,
    VOLCENGINE_APP_KEY_ACCOUNT, VOLCENGINE_AUTH_MODE_ACCOUNT, VOLCENGINE_RESOURCE_ID_ACCOUNT,
    XFYUN_API_KEY_ACCOUNT, XFYUN_APP_ID_ACCOUNT,
};
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{
    AudioConsumer, PreparedTranscription, TextStreamSink, TranscriptOutput, TranscriptionEngine,
    TranscriptionSession,
};
use crate::provider_rules::{
    default_asr_endpoint, default_asr_model, provider_descriptor, ValidationProbe,
};
use crate::types::SessionId;

use super::{
    credential_missing, map_asr_error, non_blank_owned, read_channel_credential, require_configured,
};

#[derive(Clone)]
pub struct SharedCloudTranscriptionEngine {
    credentials: Arc<dyn CredentialStore>,
    task_spawner: Arc<dyn TaskSpawner>,
}

impl SharedCloudTranscriptionEngine {
    pub fn new(credentials: Arc<dyn CredentialStore>) -> Self {
        Self::with_task_spawner(credentials, Arc::new(TokioTaskSpawner))
    }

    pub fn with_task_spawner(
        credentials: Arc<dyn CredentialStore>,
        task_spawner: Arc<dyn TaskSpawner>,
    ) -> Self {
        Self {
            credentials,
            task_spawner,
        }
    }
}

const ASR_SNAPSHOT_ACCOUNTS: &[&str] = &[
    ASR_MODEL_ACCOUNT,
    ASR_API_KEY_ACCOUNT,
    ASR_ENDPOINT_ACCOUNT,
    ASR_ADVANCED_CONFIG_ACCOUNT,
    ASR_VOCABULARY_ID_ACCOUNT,
    crate::credentials::VOLCENGINE_SERVICE_ACCOUNT,
    VOLCENGINE_AUTH_MODE_ACCOUNT,
    VOLCENGINE_APP_KEY_ACCOUNT,
    VOLCENGINE_ACCESS_KEY_ACCOUNT,
    VOLCENGINE_API_KEY_ACCOUNT,
    VOLCENGINE_RESOURCE_ID_ACCOUNT,
    XFYUN_APP_ID_ACCOUNT,
    XFYUN_API_KEY_ACCOUNT,
    TENCENT_CLOUD_APP_ID_ACCOUNT,
    TENCENT_CLOUD_SECRET_ID_ACCOUNT,
    TENCENT_CLOUD_SECRET_KEY_ACCOUNT,
];

#[derive(Clone)]
struct CloudTranscriptionPreparation {
    context: Arc<DictationContext>,
    provider_type: String,
    effective_provider: String,
    bailian_protocol: crate::provider_rules::BailianProtocol,
    kind: crate::provider_rules::ActiveAsrProviderKind,
    model: String,
    api_key: String,
    endpoint: String,
    advanced_config: crate::provider_rules::AdvancedAsrConfig,
    credentials: HashMap<&'static str, Option<String>>,
}

impl CloudTranscriptionPreparation {
    fn value(&self, account: &str) -> Option<String> {
        self.credentials.get(account).cloned().flatten()
    }
}

struct PreparedCloudTranscription {
    preparation: CloudTranscriptionPreparation,
    task_spawner: Arc<dyn TaskSpawner>,
}

impl PreparedTranscription for PreparedCloudTranscription {
    fn start(
        &self,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let preparation = self.preparation.clone();
        let task_spawner = Arc::clone(&self.task_spawner);
        Box::pin(async move {
            let (kind, asr_call_label) = build_cloud_transcription_session(
                &preparation,
                Arc::clone(&task_spawner),
                partials,
            )
            .await?;
            Ok(Arc::new(CloudTranscriptionSession {
                kind,
                asr_call_label,
                language: preparation.context.asr.language.clone(),
                finished: AtomicBool::new(false),
                pcm_bytes: AtomicU64::new(0),
                task_spawner,
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}

#[derive(Clone)]
enum CloudTranscriptionSessionKind {
    Volcengine(Arc<VolcengineStreamingASR>),
    Whisper(Arc<WhisperBatchASR>),
    Mimo(Arc<MimoBatchASR>),
    DashScope(Arc<DashScopeMultimodalASR>),
    ElevenLabs(Arc<ElevenLabsBatchASR>),
    Gemini(Arc<GeminiBatchASR>),
    GeminiLive(Arc<crate::asr::gemini_live::GeminiLiveASR>),
    Bailian(Arc<BailianRealtimeASR>),
    QwenRealtime(Arc<Qwen3RealtimeASR>),
    StepfunRealtime(Arc<StepfunRealtimeASR>),
    Xfyun(Arc<XfyunStreamingASR>),
    TencentCloud(Arc<TencentCloudStreamingASR>),
}

struct CloudTranscriptionSession {
    kind: CloudTranscriptionSessionKind,
    asr_call_label: crate::AsrCallLabel,
    language: Option<String>,
    finished: AtomicBool,
    pcm_bytes: AtomicU64,
    task_spawner: Arc<dyn TaskSpawner>,
}

impl TranscriptionEngine for SharedCloudTranscriptionEngine {
    fn prepare(
        self: Arc<Self>,
        _session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
        let credentials = Arc::clone(&self.credentials);
        Box::pin(async move {
            let preparation =
                prepare_cloud_transcription(credentials.as_ref(), Arc::clone(&context)).await?;
            Ok(Arc::new(PreparedCloudTranscription {
                preparation,
                task_spawner: Arc::clone(&self.task_spawner),
            }) as Arc<dyn PreparedTranscription>)
        })
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let engine = Arc::new(self.clone());
        Box::pin(async move {
            let prepared = engine.prepare(session_id, context).await?;
            prepared.start(partials).await
        })
    }
}

const STREAM_INCOMPLETE_TOLERANCE_BYTES: u64 = 32_000;

struct StreamCoverage {
    long_recording: bool,
    stream_complete: bool,
    bytes: (u64, u64),
}

async fn finalize_streaming_transcript<E, F>(
    provider_name: &str,
    coverage: StreamCoverage,
    sender_result: Result<(), E>,
    cancel_fn: impl FnOnce(),
    await_final: F,
    map_error: impl FnOnce(E) -> BackendError,
) -> Result<crate::asr::RawTranscript, BackendError>
where
    F: std::future::Future<Output = Result<crate::asr::RawTranscript, E>>,
{
    let StreamCoverage {
        long_recording,
        stream_complete,
        bytes: (sent_bytes, received_bytes),
    } = coverage;
    let unsent_bytes = received_bytes.saturating_sub(sent_bytes);

    if let Err(error) = sender_result {
        cancel_fn();
        let mapped = map_error(error);
        if !mapped.retryable || long_recording || unsent_bytes > STREAM_INCOMPLETE_TOLERANCE_BYTES {
            log::warn!(
                "[{provider_name}] stream rejected (sent={sent_bytes}, received={received_bytes}, long={long_recording}, retryable={})",
                mapped.retryable
            );
            return Err(mapped);
        }
        let salvaged = match tokio::time::timeout(Duration::from_secs(120), await_final).await {
            Ok(Ok(value)) if !value.text.trim().is_empty() => value,
            _ => return Err(mapped),
        };
        return Ok(salvaged);
    }

    if !stream_complete && (long_recording || unsent_bytes > STREAM_INCOMPLETE_TOLERANCE_BYTES) {
        cancel_fn();
        log::warn!(
            "[{provider_name}] rejecting unverified audio coverage (sent={sent_bytes}, received={received_bytes}, long={long_recording})"
        );
        return Err(BackendError::new(
            BackendErrorCode::Provider,
            format!("ASR stream audio incomplete ({sent_bytes}/{received_bytes} bytes written)"),
        )
        .retryable(true));
    }

    let result = match tokio::time::timeout(Duration::from_secs(120), await_final).await {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => return Err(map_error(error)),
        Err(_) => {
            return Err(
                BackendError::new(BackendErrorCode::Provider, "ASR provider timed out")
                    .retryable(true),
            );
        }
    };
    if result.text.trim().is_empty() && !stream_complete {
        return Err(BackendError::new(
            BackendErrorCode::Provider,
            format!(
                "ASR stream produced empty text with incomplete coverage ({sent_bytes}/{received_bytes} bytes)"
            ),
        )
        .retryable(true));
    }
    Ok(result)
}

impl AudioConsumer for CloudTranscriptionSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.pcm_bytes
            .fetch_add(pcm.len() as u64, Ordering::Relaxed);
        match &self.kind {
            CloudTranscriptionSessionKind::Volcengine(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::Whisper(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::Mimo(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::DashScope(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::ElevenLabs(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::Gemini(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::GeminiLive(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::Bailian(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::QwenRealtime(provider) => {
                provider.consume_pcm_chunk(pcm)
            }
            CloudTranscriptionSessionKind::StepfunRealtime(provider) => {
                provider.consume_pcm_chunk(pcm)
            }
            CloudTranscriptionSessionKind::Xfyun(provider) => provider.consume_pcm_chunk(pcm),
            CloudTranscriptionSessionKind::TencentCloud(provider) => {
                provider.consume_pcm_chunk(pcm)
            }
        }
    }
}

impl TranscriptionSession for CloudTranscriptionSession {
    fn asr_call_label(&self) -> Option<crate::AsrCallLabel> {
        Some(self.asr_call_label.clone())
    }

    fn transcript_metadata(&self) -> crate::ports::TranscriptMetadata {
        crate::ports::TranscriptMetadata {
            language: self.language.clone(),
            confidence: None,
        }
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        if self.finished.swap(true, Ordering::AcqRel) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "cloud transcription session has already been finalized",
                ))
            });
        }
        let kind = self.kind.clone();
        let task_spawner = Arc::clone(&self.task_spawner);
        let long_recording = crate::long_recording::is_long(self.pcm_bytes.load(Ordering::Acquire));
        Box::pin(async move {
            let transcript = match kind {
                CloudTranscriptionSessionKind::Volcengine(provider) => {
                    let sender_result = provider.send_last_frame().await;
                    finalize_streaming_transcript(
                        "volcengine-asr",
                        StreamCoverage {
                            long_recording,
                            stream_complete: provider.is_stream_complete(),
                            bytes: provider.audio_coverage(),
                        },
                        sender_result,
                        || provider.cancel(),
                        provider.await_final_result(),
                        map_volcengine_asr_error,
                    )
                    .await?
                }
                CloudTranscriptionSessionKind::Whisper(provider) => {
                    let timeout = crate::provider_rules::whisper_transcribe_timeout(
                        provider.buffer_duration_ms() as f64 / 1000.0,
                    );
                    timeout_transcription(timeout, provider.transcribe()).await?
                }
                CloudTranscriptionSessionKind::Mimo(provider) => {
                    timeout_transcription(Duration::from_secs(120), provider.transcribe()).await?
                }
                CloudTranscriptionSessionKind::DashScope(provider) => {
                    let timeout =
                        provider.transcribe_timeout(provider.buffer_duration_ms() as f64 / 1000.0);
                    timeout_transcription(timeout, provider.transcribe()).await?
                }
                CloudTranscriptionSessionKind::ElevenLabs(provider) => {
                    let timeout = crate::asr::elevenlabs::transcribe_timeout(
                        provider.buffer_duration_ms() as f64 / 1000.0,
                    );
                    timeout_transcription(timeout, provider.transcribe()).await?
                }
                CloudTranscriptionSessionKind::Gemini(provider) => {
                    let worker = Arc::clone(&provider);
                    let (result_sender, result_receiver) = tokio::sync::oneshot::channel();
                    task_spawner.spawn(Box::pin(async move {
                        let _ = result_sender.send(worker.transcribe().await);
                    }));
                    let mut cleanup = crate::asr::gemini::CancelOnDrop {
                        provider: Some(provider),
                        task_spawner,
                    };
                    let result = result_receiver.await;
                    cleanup.provider = None;
                    result
                        .map_err(|_| {
                            BackendError::new(
                                BackendErrorCode::Internal,
                                "Gemini transcription task failed",
                            )
                        })?
                        .map_err(map_asr_error)?
                }
                CloudTranscriptionSessionKind::GeminiLive(provider) => {
                    provider.finish().await.map_err(map_asr_error)?
                }
                CloudTranscriptionSessionKind::Bailian(provider) => {
                    let sender_result = provider.send_last_frame().await;
                    finalize_streaming_transcript(
                        "bailian-asr",
                        StreamCoverage {
                            long_recording,
                            stream_complete: provider.is_stream_complete(),
                            bytes: provider.audio_coverage(),
                        },
                        sender_result,
                        || provider.cancel(),
                        provider.await_final_result(),
                        map_realtime_asr_error,
                    )
                    .await?
                }
                CloudTranscriptionSessionKind::QwenRealtime(provider) => {
                    let sender_result = provider.send_last_frame().await;
                    finalize_streaming_transcript(
                        "qwen3-asr",
                        StreamCoverage {
                            long_recording,
                            stream_complete: provider.is_stream_complete(),
                            bytes: provider.audio_coverage(),
                        },
                        sender_result,
                        || provider.cancel(),
                        provider.await_final_result(),
                        map_realtime_asr_error,
                    )
                    .await?
                }
                CloudTranscriptionSessionKind::StepfunRealtime(provider) => {
                    let sender_result = provider.send_last_frame().await;
                    finalize_streaming_transcript(
                        "stepfun-asr",
                        StreamCoverage {
                            long_recording,
                            stream_complete: provider.is_stream_complete(),
                            bytes: provider.audio_coverage(),
                        },
                        sender_result,
                        || provider.cancel(),
                        provider.await_final_result(),
                        map_realtime_asr_error,
                    )
                    .await?
                }
                CloudTranscriptionSessionKind::Xfyun(provider) => {
                    let sender_result = provider.send_last_frame().await;
                    finalize_streaming_transcript(
                        "xfyun-asr",
                        StreamCoverage {
                            long_recording,
                            stream_complete: provider.is_stream_complete(),
                            bytes: provider.audio_coverage(),
                        },
                        sender_result,
                        || provider.cancel(),
                        provider.await_final_result(),
                        map_xfyun_asr_error,
                    )
                    .await?
                }
                CloudTranscriptionSessionKind::TencentCloud(provider) => {
                    provider
                        .send_last_frame()
                        .await
                        .map_err(map_tencent_asr_error)?;
                    provider
                        .await_final_result()
                        .await
                        .map_err(map_tencent_asr_error)?
                }
            };
            Ok(TranscriptOutput {
                text: transcript.text,
                duration_ms: transcript.duration_ms,
            })
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        if let CloudTranscriptionSessionKind::Gemini(provider) = &self.kind {
            let provider = Arc::clone(provider);
            return Box::pin(async move {
                provider.cancel().await;
                Ok(())
            });
        }
        match &self.kind {
            CloudTranscriptionSessionKind::Volcengine(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::Whisper(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::Mimo(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::DashScope(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::ElevenLabs(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::GeminiLive(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::Bailian(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::QwenRealtime(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::StepfunRealtime(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::Xfyun(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::TencentCloud(provider) => provider.cancel(),
            CloudTranscriptionSessionKind::Gemini(_) => unreachable!(),
        }
        Box::pin(async { Ok(()) })
    }
}

async fn timeout_transcription<T, E>(
    timeout: Duration,
    operation: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, BackendError>
where
    E: std::fmt::Display,
{
    match tokio::time::timeout(timeout, operation).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(BackendError::new(
            BackendErrorCode::Provider,
            format!("ASR provider failed: {error}"),
        )),
        Err(_) => Err(
            BackendError::new(BackendErrorCode::Provider, "ASR provider timed out").retryable(true),
        ),
    }
}

async fn read_asr_channel_credentials(
    credentials: &dyn CredentialStore,
    channel_id: &str,
) -> Result<HashMap<&'static str, Option<String>>, BackendError> {
    if channel_id == crate::deepseek_suite::CHANNEL_ID {
        let config = crate::deepseek_suite::DeepSeekSuiteConfig::load(credentials).await?;
        return Ok(HashMap::from([
            (ASR_API_KEY_ACCOUNT, Some(config.api_key)),
            (
                ASR_ENDPOINT_ACCOUNT,
                Some(crate::deepseek_suite::ENDPOINT.into()),
            ),
            (ASR_MODEL_ACCOUNT, Some("deepseek-asr".into())),
        ]));
    }
    let entries = futures_util::future::try_join_all(ASR_SNAPSHOT_ACCOUNTS.iter().map(
        |account| async move {
            let value =
                read_channel_credential(credentials, CredentialNamespace::Asr, channel_id, account)
                    .await?;
            Ok::<_, BackendError>((*account, value))
        },
    ))
    .await?;
    Ok(entries.into_iter().collect())
}

pub(crate) async fn asr_channel_configured(
    credentials: &dyn CredentialStore,
    asr: &crate::dictation_context::ProviderInvocation,
) -> Result<bool, BackendError> {
    let values = read_asr_channel_credentials(credentials, &asr.provider_id).await?;
    let value = |account: &str| {
        values
            .get(account)
            .and_then(|value| value.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let configuration = crate::provider_rules::CredentialConfiguration {
        asr_api_key: value(ASR_API_KEY_ACCOUNT).is_some(),
        asr_endpoint: value(ASR_ENDPOINT_ACCOUNT).is_some(),
        asr_model: asr
            .model
            .as_deref()
            .is_some_and(|model| !model.trim().is_empty())
            || value(ASR_MODEL_ACCOUNT).is_some(),
        volcengine_service: value(crate::credentials::VOLCENGINE_SERVICE_ACCOUNT)
            .map(str::to_string),
        volcengine_auth_mode: value(VOLCENGINE_AUTH_MODE_ACCOUNT).map(str::to_string),
        volcengine_app_key: value(VOLCENGINE_APP_KEY_ACCOUNT).is_some(),
        volcengine_access_key: value(VOLCENGINE_ACCESS_KEY_ACCOUNT).is_some(),
        volcengine_api_key: value(VOLCENGINE_API_KEY_ACCOUNT).is_some(),
        xfyun_app_id: value(XFYUN_APP_ID_ACCOUNT).is_some(),
        xfyun_api_key: value(XFYUN_API_KEY_ACCOUNT).is_some(),
        tencent_cloud_app_id: value(TENCENT_CLOUD_APP_ID_ACCOUNT).is_some(),
        tencent_cloud_secret_id: value(TENCENT_CLOUD_SECRET_ID_ACCOUNT).is_some(),
        tencent_cloud_secret_key: value(TENCENT_CLOUD_SECRET_KEY_ACCOUNT).is_some(),
        ..Default::default()
    };
    Ok(crate::provider_rules::asr_configured(
        &asr.provider_type,
        &configuration,
        None,
    ))
}

async fn prepare_cloud_transcription(
    credentials: &dyn CredentialStore,
    context: Arc<DictationContext>,
) -> Result<CloudTranscriptionPreparation, BackendError> {
    let channel_id = context.asr.provider_id.trim().to_string();
    let provider_type = context.asr.provider_type.trim().to_string();
    if channel_id.is_empty() || provider_type.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "ASR channel id and provider type must not be empty",
        ));
    }
    if provider_descriptor(crate::ProviderKind::Asr, &provider_type)
        .is_none_or(|descriptor| descriptor.validation_probe == ValidationProbe::Unsupported)
    {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "shared cloud ASR provider is not supported",
        ));
    }
    let values = read_asr_channel_credentials(credentials, &channel_id).await?;
    let value = |account: &str| values.get(account).cloned().flatten();
    let model = context
        .asr
        .model
        .clone()
        .or_else(|| value(ASR_MODEL_ACCOUNT))
        .unwrap_or_default();
    let bailian_protocol = crate::provider_rules::BailianProtocol::from_config(
        &provider_type,
        value(ASR_ADVANCED_CONFIG_ACCOUNT).as_deref(),
    )
    .map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
    let effective_provider = bailian_protocol
        .resolve_provider(&provider_type, &model)
        .map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
    let advanced_config = crate::provider_rules::advanced_asr_config_for(
        &provider_type,
        value(ASR_ADVANCED_CONFIG_ACCOUNT).as_deref(),
    );
    let preparation = CloudTranscriptionPreparation {
        context,
        provider_type,
        kind: crate::provider_rules::active_asr_provider_kind(&effective_provider),
        effective_provider,
        bailian_protocol,
        api_key: value(ASR_API_KEY_ACCOUNT).unwrap_or_default(),
        endpoint: value(ASR_ENDPOINT_ACCOUNT).unwrap_or_default(),
        advanced_config,
        model,
        credentials: values,
    };
    validate_cloud_transcription_preparation(&preparation)?;
    Ok(preparation)
}

fn validate_cloud_transcription_preparation(
    preparation: &CloudTranscriptionPreparation,
) -> Result<(), BackendError> {
    use crate::asr::volcengine::VolcengineAuthMode;
    use crate::provider_rules::ActiveAsrProviderKind;

    match preparation.kind {
        ActiveAsrProviderKind::Bailian
        | ActiveAsrProviderKind::Qwen3Realtime
        | ActiveAsrProviderKind::StepfunRealtime
        | ActiveAsrProviderKind::Mimo
        | ActiveAsrProviderKind::DashScopeMultimodal
        | ActiveAsrProviderKind::ElevenLabs
        | ActiveAsrProviderKind::Gemini => {
            require_configured(&preparation.api_key, "ASR API key")?;
        }
        ActiveAsrProviderKind::WhisperCompatible => {
            if crate::provider_rules::api_key_required(
                crate::ProviderKind::Asr,
                &preparation.provider_type,
                Some(&preparation.endpoint),
            ) {
                require_configured(&preparation.api_key, "ASR API key")?;
            }
        }
        ActiveAsrProviderKind::Volcengine => {
            let service = crate::asr::volcengine::VolcengineService::parse(
                preparation
                    .value(crate::credentials::VOLCENGINE_SERVICE_ACCOUNT)
                    .as_deref()
                    .unwrap_or_default(),
            )
            .map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
            let configured = preparation
                .value(VOLCENGINE_AUTH_MODE_ACCOUNT)
                .map(|value| VolcengineAuthMode::parse(&value))
                .unwrap_or(VolcengineAuthMode::AppIdToken);
            let auth_mode = service.auth_mode(configured);
            let app_id = preparation
                .value(VOLCENGINE_APP_KEY_ACCOUNT)
                .unwrap_or_default();
            let secret_account = match auth_mode {
                VolcengineAuthMode::AppIdToken => VOLCENGINE_ACCESS_KEY_ACCOUNT,
                VolcengineAuthMode::ApiKey => VOLCENGINE_API_KEY_ACCOUNT,
            };
            let secret = preparation.value(secret_account).unwrap_or_default();
            if !auth_mode.auth_ok(&app_id, &secret) {
                return Err(credential_missing("Volcengine credentials"));
            }
        }
        ActiveAsrProviderKind::Xfyun => {
            require_configured(
                &preparation.value(XFYUN_APP_ID_ACCOUNT).unwrap_or_default(),
                "Xfyun application id",
            )?;
            require_configured(
                &preparation.value(XFYUN_API_KEY_ACCOUNT).unwrap_or_default(),
                "Xfyun API key",
            )?;
        }
        ActiveAsrProviderKind::TencentCloud => {
            require_configured(
                &preparation
                    .value(TENCENT_CLOUD_APP_ID_ACCOUNT)
                    .unwrap_or_default(),
                "Tencent Cloud AppID",
            )?;
            require_configured(
                &preparation
                    .value(TENCENT_CLOUD_SECRET_ID_ACCOUNT)
                    .unwrap_or_default(),
                "Tencent Cloud SecretID",
            )?;
            require_configured(
                &preparation
                    .value(TENCENT_CLOUD_SECRET_KEY_ACCOUNT)
                    .unwrap_or_default(),
                "Tencent Cloud SecretKey",
            )?;
        }
    }
    Ok(())
}

async fn build_cloud_transcription_session(
    preparation: &CloudTranscriptionPreparation,
    task_spawner: Arc<dyn TaskSpawner>,
    partials: Arc<dyn TextStreamSink>,
) -> Result<(CloudTranscriptionSessionKind, crate::AsrCallLabel), BackendError> {
    use crate::asr::volcengine::VolcengineAuthMode;
    use crate::provider_rules::{ActiveAsrProviderKind, BailianEndpointProtocol};

    let provider_type = preparation.provider_type.as_str();
    let model = preparation.model.clone();
    let api_key = preparation.api_key.clone();
    let endpoint = preparation.endpoint.clone();
    let context = &preparation.context;
    let (kind, label_model) = match preparation.kind {
        ActiveAsrProviderKind::Bailian => {
            let stored_endpoint = non_blank_owned(endpoint)
                .unwrap_or_else(|| crate::asr::bailian::DEFAULT_ENDPOINT.to_string());
            let endpoint = if provider_type == crate::asr::bailian::PROVIDER_ID {
                crate::provider_rules::derive_bailian_endpoint(
                    &stored_endpoint,
                    BailianEndpointProtocol::ClassicRealtime,
                )
                .unwrap_or(stored_endpoint)
            } else {
                stored_endpoint
            };
            let effective_model = non_blank_owned(model)
                .unwrap_or_else(|| crate::asr::bailian::DEFAULT_MODEL.to_string());
            let vocabulary_id = preparation
                .value(ASR_VOCABULARY_ID_ACCOUNT)
                .and_then(non_blank_owned);
            let provider = Arc::new(BailianRealtimeASR::with_task_spawner(
                BailianCredentials {
                    api_key,
                    endpoint,
                    model: effective_model.clone(),
                    vocabulary_id,
                },
                Arc::clone(&task_spawner),
            ));
            provider.set_partial_sink(Arc::clone(&partials));
            provider
                .open_session()
                .await
                .map_err(map_realtime_asr_error)?;
            (
                CloudTranscriptionSessionKind::Bailian(provider),
                Some(effective_model),
            )
        }
        ActiveAsrProviderKind::Qwen3Realtime => {
            let stored_endpoint = non_blank_owned(endpoint)
                .unwrap_or_else(|| crate::asr::qwen_realtime::DEFAULT_ENDPOINT.to_string());
            let endpoint = if provider_type == crate::asr::bailian::PROVIDER_ID {
                crate::provider_rules::derive_bailian_endpoint(
                    &stored_endpoint,
                    BailianEndpointProtocol::QwenRealtime,
                )
                .unwrap_or(stored_endpoint)
            } else {
                stored_endpoint
            };
            let effective_model = non_blank_owned(model)
                .unwrap_or_else(|| crate::asr::qwen_realtime::DEFAULT_MODEL.to_string());
            let provider = Arc::new(Qwen3RealtimeASR::with_task_spawner(
                Qwen3RealtimeCredentials {
                    api_key,
                    endpoint,
                    model: effective_model.clone(),
                },
                Arc::clone(&task_spawner),
            ));
            provider.set_partial_sink(Arc::clone(&partials));
            provider
                .open_session()
                .await
                .map_err(map_realtime_asr_error)?;
            (
                CloudTranscriptionSessionKind::QwenRealtime(provider),
                Some(effective_model),
            )
        }
        ActiveAsrProviderKind::StepfunRealtime => {
            let effective_model = non_blank_owned(model)
                .unwrap_or_else(|| crate::asr::stepfun_realtime::DEFAULT_MODEL.to_string());
            let provider = Arc::new(StepfunRealtimeASR::with_task_spawner(
                StepfunRealtimeCredentials {
                    api_key,
                    endpoint,
                    model: effective_model.clone(),
                    prompt: context.asr.prompt.clone(),
                },
                Arc::clone(&task_spawner),
            ));
            provider.set_partial_sink(Arc::clone(&partials));
            provider
                .open_session()
                .await
                .map_err(map_realtime_asr_error)?;
            (
                CloudTranscriptionSessionKind::StepfunRealtime(provider),
                Some(effective_model),
            )
        }
        ActiveAsrProviderKind::Mimo => {
            let effective_model = non_blank_owned(model)
                .unwrap_or_else(|| default_asr_model(provider_type).unwrap().to_string());
            let endpoint = non_blank_owned(endpoint)
                .unwrap_or_else(|| default_asr_endpoint(provider_type).unwrap().to_string());
            let provider = if provider_type == crate::asr::mimo::ORCAROUTER_PROVIDER_ID {
                MimoBatchASR::new_orcarouter(api_key, endpoint, effective_model.clone())
            } else {
                MimoBatchASR::new(api_key, endpoint, effective_model.clone())
            };
            (
                CloudTranscriptionSessionKind::Mimo(Arc::new(provider)),
                Some(effective_model),
            )
        }
        ActiveAsrProviderKind::DashScopeMultimodal => {
            let model = non_blank_owned(model)
                .unwrap_or_else(|| crate::asr::dashscope_multimodal::DEFAULT_MODEL.to_string());
            let stored_endpoint = non_blank_owned(endpoint)
                .unwrap_or_else(|| crate::asr::dashscope_multimodal::DEFAULT_ENDPOINT.to_string());
            let endpoint = if provider_type == crate::asr::bailian::PROVIDER_ID {
                let protocol = match preparation.bailian_protocol.batch_protocol(&model) {
                    Some(crate::provider_rules::DashScopeBatchProtocol::AsyncTranscription) => {
                        BailianEndpointProtocol::AsyncTranscription
                    }
                    _ => BailianEndpointProtocol::Multimodal,
                };
                crate::provider_rules::derive_bailian_endpoint(&stored_endpoint, protocol)
                    .unwrap_or(stored_endpoint)
            } else {
                stored_endpoint
            };
            (
                CloudTranscriptionSessionKind::DashScope(Arc::new(
                    DashScopeMultimodalASR::new(api_key, endpoint, model.clone())
                        .with_protocol(preparation.bailian_protocol),
                )),
                Some(model),
            )
        }
        ActiveAsrProviderKind::ElevenLabs => {
            let effective_model = non_blank_owned(model)
                .unwrap_or_else(|| crate::asr::elevenlabs::DEFAULT_MODEL.to_string());
            (
                CloudTranscriptionSessionKind::ElevenLabs(Arc::new(ElevenLabsBatchASR::new(
                    api_key,
                    non_blank_owned(endpoint)
                        .unwrap_or_else(|| crate::asr::elevenlabs::DEFAULT_ENDPOINT.to_string()),
                    effective_model.clone(),
                ))),
                Some(effective_model),
            )
        }
        ActiveAsrProviderKind::Gemini => {
            let effective_model = non_blank_owned(model)
                .unwrap_or_else(|| crate::asr::gemini::DEFAULT_MODEL.to_string());
            crate::provider_rules::validate_gemini_asr_model(&effective_model)
                .map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
            let endpoint = non_blank_owned(endpoint)
                .unwrap_or_else(|| crate::asr::gemini::DEFAULT_ENDPOINT.to_string());
            let hotwords = context.polish.hotwords.clone();
            let kind = if crate::asr::gemini_live::is_live_model(&effective_model) {
                let config = crate::asr::gemini_live::GeminiLiveConfig {
                    api_key,
                    base_url: endpoint,
                    model: effective_model.clone(),
                    languages: context.asr.language.clone().into_iter().collect(),
                    hotwords,
                    mode: crate::asr::gemini::TranscriptionMode::Verbatim,
                    extra_headers: HashMap::new(),
                };
                CloudTranscriptionSessionKind::GeminiLive(
                    crate::asr::gemini_live::GeminiLiveASR::connect(config, partials, task_spawner)
                        .await
                        .map_err(map_asr_error)?,
                )
            } else {
                CloudTranscriptionSessionKind::Gemini(Arc::new(GeminiBatchASR::new(
                    api_key,
                    endpoint,
                    effective_model.clone(),
                    context.asr.language.clone(),
                    hotwords,
                )))
            };
            (kind, Some(effective_model))
        }
        ActiveAsrProviderKind::WhisperCompatible => {
            let default_endpoint = default_asr_endpoint(provider_type).unwrap_or("");
            let default_model = default_asr_model(provider_type).unwrap_or("whisper-1");
            let effective_model =
                non_blank_owned(model).unwrap_or_else(|| default_model.to_string());
            let uses_keywords = crate::provider_rules::openai_transcribe_uses_keywords(
                provider_type,
                &effective_model,
            );
            let mut provider = WhisperBatchASR::new(
                api_key,
                non_blank_owned(endpoint).unwrap_or_else(|| default_endpoint.to_string()),
                effective_model.clone(),
                // The dictionary goes through `keywords[]`; repeating it as a prompt
                // only risks the prompt length limit that rejects the whole request.
                if uses_keywords {
                    None
                } else {
                    context.asr.prompt.clone()
                },
                crate::provider_rules::batch_asr_chunk_limit_ms(
                    provider_type,
                    preparation.advanced_config,
                ),
                crate::provider_rules::whisper_supports_verbose_json(
                    provider_type,
                    &effective_model,
                    preparation.advanced_config,
                ),
            )
            .with_request_format(crate::provider_rules::whisper_request_format(provider_type));
            provider.trace_dictionary(provider_type, &context.polish.hotwords);
            if provider_type == "deepseek" {
                provider = provider.with_endpoint_path("/tools/asr");
            }
            if provider_type == "minimax" {
                provider = provider.with_endpoint_path("/speech_to_text");
            }
            if crate::provider_rules::whisper_uses_hotwords(provider_type) {
                provider = provider.with_hotwords(context.polish.hotwords.clone());
            }
            if uses_keywords {
                provider = provider
                    .with_keywords(context.polish.hotwords.clone())
                    .with_languages(crate::provider_rules::openai_transcribe_languages(
                        context.asr.language.as_deref(),
                        &context.polish.working_languages,
                    ));
            }
            if provider_type == "zenmux" {
                let language = context.asr.language.clone().or_else(|| {
                    context
                        .polish
                        .working_languages
                        .first()
                        .and_then(|language| crate::provider_rules::zenmux_language_code(language))
                });
                provider = provider
                    .with_language(language)
                    .with_enable_itn(preparation.advanced_config.enable_itn);
            }
            (
                CloudTranscriptionSessionKind::Whisper(Arc::new(provider)),
                Some(effective_model),
            )
        }
        ActiveAsrProviderKind::Volcengine => {
            let service = crate::asr::volcengine::VolcengineService::parse(
                preparation
                    .value(crate::credentials::VOLCENGINE_SERVICE_ACCOUNT)
                    .as_deref()
                    .unwrap_or_default(),
            )
            .map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
            let auth_mode = preparation
                .value(VOLCENGINE_AUTH_MODE_ACCOUNT)
                .map(|value| VolcengineAuthMode::parse(&value))
                .unwrap_or(VolcengineAuthMode::AppIdToken);
            let auth_mode = service.auth_mode(auth_mode);
            let app_id = preparation
                .value(VOLCENGINE_APP_KEY_ACCOUNT)
                .unwrap_or_default();
            let secret_account = match auth_mode {
                VolcengineAuthMode::AppIdToken => VOLCENGINE_ACCESS_KEY_ACCOUNT,
                VolcengineAuthMode::ApiKey => VOLCENGINE_API_KEY_ACCOUNT,
            };
            let access_token = preparation.value(secret_account).unwrap_or_default();
            let resource_id = preparation.value(VOLCENGINE_RESOURCE_ID_ACCOUNT);
            let credentials = VolcengineCredentials {
                service,
                auth_mode,
                app_id,
                access_token,
                resource_id: VolcengineCredentials::resolve_resource_id(resource_id),
            };
            let hotwords = context
                .polish
                .hotwords
                .iter()
                .cloned()
                .map(|phrase| DictionaryHotword {
                    phrase,
                    enabled: true,
                })
                .collect();
            let label =
                crate::provider_rules::volc_resource_history_label(&credentials.resource_id);
            let mut provider = VolcengineStreamingASR::with_task_spawner(
                credentials,
                hotwords,
                Arc::clone(&task_spawner),
            )
            .with_enable_ddc(preparation.advanced_config.enable_ddc)
            .with_enable_nonstream(preparation.advanced_config.enable_nonstream);
            provider.hotword_report = crate::asr::hotword_trace::Reporter::new(
                provider_type,
                context.polish.hotwords.len(),
            );
            let provider = Arc::new(provider);
            provider.set_partial_sink(Arc::clone(&partials));
            provider
                .open_session()
                .await
                .map_err(map_volcengine_asr_error)?;
            (CloudTranscriptionSessionKind::Volcengine(provider), label)
        }
        ActiveAsrProviderKind::Xfyun => {
            let app_id = preparation.value(XFYUN_APP_ID_ACCOUNT).unwrap_or_default();
            let api_key = preparation.value(XFYUN_API_KEY_ACCOUNT).unwrap_or_default();
            let provider = Arc::new(XfyunStreamingASR::with_task_spawner(
                XfyunCredentials { app_id, api_key },
                Arc::clone(&task_spawner),
            ));
            provider.set_partial_sink(Arc::clone(&partials));
            provider.open_session().await.map_err(map_xfyun_asr_error)?;
            (CloudTranscriptionSessionKind::Xfyun(provider), None)
        }
        ActiveAsrProviderKind::TencentCloud => {
            let app_id = preparation
                .value(TENCENT_CLOUD_APP_ID_ACCOUNT)
                .unwrap_or_default();
            let secret_id = preparation
                .value(TENCENT_CLOUD_SECRET_ID_ACCOUNT)
                .unwrap_or_default();
            let secret_key = preparation
                .value(TENCENT_CLOUD_SECRET_KEY_ACCOUNT)
                .unwrap_or_default();
            let model = non_blank_owned(preparation.model.clone())
                .unwrap_or_else(|| crate::asr::tencent_cloud::DEFAULT_MODEL.to_string());
            let provider = Arc::new(TencentCloudStreamingASR::with_task_spawner(
                TencentCloudCredentials {
                    app_id,
                    secret_id,
                    secret_key,
                    model: model.clone(),
                },
                Arc::clone(&task_spawner),
            ));
            provider.set_partial_sink(Arc::clone(&partials));
            provider
                .open_session()
                .await
                .map_err(map_tencent_asr_error)?;
            (
                CloudTranscriptionSessionKind::TencentCloud(provider),
                Some(model),
            )
        }
    };
    Ok((
        kind,
        crate::AsrCallLabel::new(preparation.effective_provider.clone(), label_model),
    ))
}

fn stream_error(reason: &'static str, retryable: bool) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, "ASR stream failed")
        .with_provider_reason(reason)
        .retryable(retryable)
}

fn map_realtime_asr_error(error: crate::asr::RealtimeAsrError) -> BackendError {
    use crate::asr::RealtimeAsrError::*;
    match error {
        CredentialsMissing => stream_error("auth_failed", false),
        ConnectionFailed(_) | SendFailed(_) => stream_error("network", true),
        FinalResultTimeout => stream_error("timeout", true),
        NoFinalResult => stream_error("no_final_result", true),
        TaskFailed(_) => stream_error("server_error", false),
    }
}

fn map_xfyun_asr_error(error: crate::asr::xfyun::XfyunASRError) -> BackendError {
    use crate::asr::xfyun::XfyunASRError::*;
    match error {
        CredentialsMissing | AuthRejected(_) => stream_error("auth_failed", false),
        RateLimited(_) => stream_error("rate_limited", false),
        ConnectionFailed(_) => stream_error("network", true),
        FinalResultTimeout => stream_error("timeout", true),
        NoFinalResult => stream_error("no_final_result", true),
        TaskFailed(_) => stream_error("server_error", false),
    }
}

fn map_volcengine_asr_error(error: crate::asr::volcengine::VolcengineASRError) -> BackendError {
    use crate::asr::volcengine::VolcengineASRError::*;
    let retryable = error.is_retryable();
    match error {
        CredentialsMissing => stream_error("api_key_missing", retryable),
        AuthRejected(status) | RateLimited(status) => BackendError::provider_http(status, None),
        ConnectionFailed(_) => stream_error("network", retryable),
        NoFinalResult => stream_error("no_final_result", retryable),
        FinalResultTimeout => stream_error("timeout", retryable),
        DecodeFailed(_) => stream_error("response_incomplete", retryable),
        ServerError { code } => BackendError::new(
            BackendErrorCode::Provider,
            format!("Volcengine ASR error {code}"),
        )
        .with_provider_reason(if retryable {
            "server_error"
        } else {
            "bad_request"
        })
        .retryable(retryable),
    }
}

fn map_tencent_asr_error(error: TencentCloudASRError) -> BackendError {
    let retryable = matches!(
        &error,
        TencentCloudASRError::ConnectionFailed
            | TencentCloudASRError::RateLimited
            | TencentCloudASRError::ServiceUnavailable(_)
            | TencentCloudASRError::NoFinalResult
            | TencentCloudASRError::FinalResultTimeout
    );
    BackendError::new(
        BackendErrorCode::Provider,
        format!("Tencent Cloud ASR failed: {error}"),
    )
    .retryable(retryable)
}

#[cfg(test)]
mod tests;
