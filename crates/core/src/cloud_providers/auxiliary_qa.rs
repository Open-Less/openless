use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use parking_lot::Mutex;

use crate::credentials::CredentialStore;
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{PolishOutput, TextPolisher, TextStreamSink};
use crate::types::SessionId;

use super::omni::{
    attach_omni_usage_for_context, build_omni_provider, cancelled_omni_error, guarded_omni_text,
    omni_usage_purpose,
};
use super::polish::{
    attach_polisher_usage_observer, build_cloud_polisher_provider, CloudPolisherProvider,
};
use super::{PolishRegistration, ProviderCancellation};

pub struct SharedAuxiliaryTextPolisher {
    credentials: Arc<dyn CredentialStore>,
    traditional: Arc<dyn TextPolisher>,
    omni_active: Arc<Mutex<HashMap<SessionId, Arc<ProviderCancellation>>>>,
    usage_recorder: Option<Arc<crate::usage_ledger::UsageRecorder>>,
}

impl SharedAuxiliaryTextPolisher {
    pub fn new(credentials: Arc<dyn CredentialStore>, traditional: Arc<dyn TextPolisher>) -> Self {
        Self {
            credentials,
            traditional,
            omni_active: Arc::new(Mutex::new(HashMap::new())),
            usage_recorder: None,
        }
    }

    pub fn with_usage_recorder(
        mut self,
        recorder: Arc<crate::usage_ledger::UsageRecorder>,
    ) -> Self {
        self.usage_recorder = Some(recorder);
        self
    }
}

impl TextPolisher for SharedAuxiliaryTextPolisher {
    fn polish(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        raw_text: String,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        if context.pipeline_mode != crate::shared_types::PipelineMode::Multimodal
            || crate::provider_rules::omni_uses_text_provider_for_auxiliary(
                &context.omni.provider_type,
            )
        {
            return self
                .traditional
                .polish(session_id, context, raw_text, _partials);
        }
        let cancellation = Arc::new(ProviderCancellation::default());
        {
            let mut active = self.omni_active.lock();
            match active.entry(session_id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(Arc::clone(&cancellation));
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    return Box::pin(async {
                        Err(BackendError::new(
                            BackendErrorCode::Busy,
                            "auxiliary Omni polish request already exists for this session",
                        ))
                    });
                }
            }
        }
        let registration = PolishRegistration {
            session_id,
            cancellation: Arc::clone(&cancellation),
            active: Arc::clone(&self.omni_active),
        };
        let credentials = Arc::clone(&self.credentials);
        let usage_recorder = self
            .usage_recorder
            .clone()
            .or_else(|| context.usage_recorder());
        Box::pin(async move {
            let _registration = registration;
            if raw_text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "polish input must not be empty",
                ));
            }
            let mut provider = build_omni_provider(credentials.as_ref(), &context).await?;
            if let Some(recorder) = usage_recorder {
                attach_omni_usage_for_context(
                    &mut provider,
                    recorder,
                    &context,
                    omni_usage_purpose(&context),
                );
            }
            let result = tokio::select! {
                _ = cancellation.cancelled() => Err(cancelled_omni_error()),
                result = guarded_omni_text(&provider, &context, &raw_text) => result,
            }?;
            let cleaned = crate::output_cleaning::clean_polish_output(&result);
            let text = if context.polish.translation_active {
                crate::split_polish_translate_output(&cleaned)
                    .map(|(_, translation)| translation)
                    .unwrap_or(cleaned)
            } else {
                cleaned
            };
            if text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "Omni provider returned empty polish output",
                ));
            }
            Ok(PolishOutput::text(text))
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let cancellation = self.omni_active.lock().get(&session_id).cloned();
        let traditional = Arc::clone(&self.traditional);
        Box::pin(async move {
            if let Some(cancellation) = cancellation {
                cancellation.cancel();
            }
            traditional.cancel(session_id).await
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn answer_qa_with_context(
    credentials: Arc<dyn CredentialStore>,
    context: Arc<DictationContext>,
    messages: Vec<crate::QaMessage>,
    audio_wav: Option<Vec<u8>>,
    session_id: SessionId,
    progress: Arc<dyn crate::QaProgressSink>,
    cancelled: Arc<AtomicBool>,
) -> Result<String, BackendError> {
    let mut messages = messages
        .into_iter()
        .map(|message| crate::shared_types::QaChatMessage {
            role: message.role,
            content: message.content,
            selection_text: message.selection_text,
        })
        .collect::<Vec<_>>();
    let publish_error: Arc<Mutex<Option<BackendError>>> = Arc::new(Mutex::new(None));
    let progress_for_delta = Arc::clone(&progress);
    let publish_error_for_delta = Arc::clone(&publish_error);
    let on_delta = move |chunk: &str| {
        if publish_error_for_delta.lock().is_some() {
            return;
        }
        if let Err(error) = progress_for_delta.publish(
            session_id,
            crate::QaProgress::AnswerDelta(chunk.to_string()),
        ) {
            *publish_error_for_delta.lock() = Some(error);
        }
    };
    let publish_error_for_cancel = Arc::clone(&publish_error);
    let should_cancel =
        move || cancelled.load(Ordering::Acquire) || publish_error_for_cancel.lock().is_some();

    let suite_mode = context.pipeline_mode == crate::shared_types::PipelineMode::Deepseek;
    let search_config = if suite_mode {
        crate::web_search::WebSearchConfig::default()
    } else {
        crate::web_search::WebSearchConfig::load(credentials.as_ref()).await?
    };
    messages.insert(
        0,
        crate::shared_types::QaChatMessage {
            role: "system".into(),
            content: crate::web_search::backend_prompt(&search_config, suite_mode),
            selection_text: None,
        },
    );
    let use_text_provider =
        crate::provider_rules::omni_uses_text_provider_for_auxiliary(&context.omni.provider_type);
    if use_text_provider && audio_wav.is_some() {
        return Err(BackendError::new(BackendErrorCode::Unsupported,
            "This Realtime protocol supports dictation, not audio-attachment Q&A; use text Q&A or an audio-Q&A provider"));
    }
    let result = if (audio_wav.is_some() && !suite_mode)
        || (context.pipeline_mode == crate::shared_types::PipelineMode::Multimodal
            && !use_text_provider)
    {
        let mut provider = build_omni_provider(credentials.as_ref(), &context).await?;
        if let Some(recorder) = context.usage_recorder() {
            attach_omni_usage_for_context(
                &mut provider,
                recorder,
                &context,
                crate::usage_ledger::ServicePurpose::Question,
            );
        }
        let mut system_prompt = crate::compose_qa_system_prompt(
            &context.polish.working_languages,
            context.polish.chinese_script_preference,
            context.polish.output_language_preference,
            context.polish.front_app.as_deref(),
        );
        system_prompt.push_str(&crate::web_search::backend_prompt(&search_config, false));
        let mut user_text = messages
            .iter()
            .map(|message| format!("{}: {}", message.role, message.content))
            .collect::<Vec<_>>()
            .join("\n\n");
        if search_config.provider != crate::web_search::SearchProvider::Off {
            let plan = provider
                .complete_streaming(
                    &crate::web_search::planner_prompt(),
                    &user_text,
                    audio_wav.as_deref(),
                    |_| {},
                    &should_cancel,
                )
                .await
                .map_err(crate::polish::LLMError::into_backend)?;
            if let Some(query) = crate::web_search::planned_query(&plan) {
                user_text
                    .push_str(&qa_search_context(&search_config, &query, &should_cancel).await?);
            }
        }
        provider
            .complete_streaming(
                &system_prompt,
                &user_text,
                audio_wav.as_deref(),
                on_delta,
                should_cancel,
            )
            .await
            .map_err(crate::polish::LLMError::into_backend)
    } else {
        let mut provider = build_cloud_polisher_provider(credentials.as_ref(), &context).await?;
        if let Some(recorder) = context.usage_recorder() {
            attach_polisher_usage_observer(
                &mut provider,
                recorder,
                &context,
                crate::usage_ledger::ServicePurpose::Question,
            );
        }
        let native = configure_qa_search(&mut provider, context.pipeline_mode);
        if suite_mode && !native {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "DeepSeek native search is unavailable",
            ));
        }
        let mut messages = messages;
        if !suite_mode && search_config.provider != crate::web_search::SearchProvider::Off {
            let mut planning = messages.clone();
            planning.push(crate::shared_types::QaChatMessage {
                role: "user".into(),
                content: crate::web_search::planner_prompt(),
                selection_text: None,
            });
            let plan =
                answer_cloud_qa(&provider, &context, &planning, |_| {}, &should_cancel).await?;
            if let Some(query) = crate::web_search::planned_query(&plan) {
                let search_context =
                    qa_search_context(&search_config, &query, &should_cancel).await?;
                if let Some(last) = messages.last_mut() {
                    last.content.push_str(&search_context);
                }
            }
        }
        answer_cloud_qa(&provider, &context, &messages, on_delta, should_cancel).await
    };
    if let Some(error) = publish_error.lock().take() {
        return Err(error);
    }
    result
}

fn configure_qa_search(
    provider: &mut CloudPolisherProvider,
    mode: crate::shared_types::PipelineMode,
) -> bool {
    match provider {
        CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::OpenAI(provider)) => {
            provider.configure_qa_web_search(mode == crate::shared_types::PipelineMode::Deepseek)
        }
        _ => false,
    }
}

async fn qa_search_context<C>(
    config: &crate::web_search::WebSearchConfig,
    query: &str,
    should_cancel: C,
) -> Result<String, BackendError>
where
    C: Fn() -> bool + Send + Sync,
{
    let cancelled = || BackendError::new(BackendErrorCode::Cancelled, "cancelled");
    if should_cancel() {
        return Err(cancelled());
    }
    let cancellation = async {
        while !should_cancel() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    tokio::select! {
        biased;
        _ = cancellation => Err(cancelled()),
        result = crate::web_search::search(config, query) => Ok(crate::web_search::context(result)),
    }
}

async fn answer_cloud_qa<F, C>(
    provider: &CloudPolisherProvider,
    context: &DictationContext,
    messages: &[crate::shared_types::QaChatMessage],
    on_delta: F,
    should_cancel: C,
) -> Result<String, BackendError>
where
    F: Fn(&str) + Send + Sync,
    C: Fn() -> bool + Send + Sync,
{
    match provider {
        CloudPolisherProvider::OpenAi(provider) => provider
            .answer_chat_streaming(
                messages,
                &context.polish.working_languages,
                context.polish.chinese_script_preference,
                context.polish.output_language_preference,
                context.polish.front_app.as_deref(),
                on_delta,
                should_cancel,
            )
            .await
            .map_err(crate::polish::LLMError::into_backend),
        CloudPolisherProvider::Gemini(provider) => provider
            .answer_chat_streaming(
                messages,
                &context.polish.working_languages,
                context.polish.chinese_script_preference,
                context.polish.output_language_preference,
                context.polish.front_app.as_deref(),
                on_delta,
                should_cancel,
            )
            .await
            .map_err(crate::polish::LLMError::into_backend),
    }
}

#[cfg(test)]
mod tests;
