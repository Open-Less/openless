use super::*;
use openless_domain_dictation::prompt;
use openless_providers_contract::*;
use std::{
    collections::BTreeMap,
    future::poll_fn,
    pin::Pin,
    task::{Context, Poll},
};

struct Frames(BoxStream<'static, Result<AudioFrame, RecordingError>>);
impl Stream for Frames {
    type Item = Result<AudioFrame, ProviderError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0
            .as_mut()
            .poll_next(cx)
            .map(|frame| frame.map(|v| v.map_err(|_| ProviderError::AudioInterrupted)))
    }
}

pub enum Inference<'a> {
    Cloud(&'a dyn ProviderTransport),
    Local {
        model: LocalModelId,
        lease: &'a dyn RuntimeLease,
    },
}

pub fn usage_role(role: ProviderRole, purpose: UsagePurpose) -> UsageRole {
    match role {
        ProviderRole::Asr => UsageRole::Asr,
        ProviderRole::LanguageModel => UsageRole::LanguageModel,
        ProviderRole::Omni => UsageRole::Omni,
        ProviderRole::Tts => UsageRole::Tts,
        ProviderRole::DeepSeekUnified => match purpose {
            UsagePurpose::Recognition => UsageRole::Asr,
            UsagePurpose::Speech => UsageRole::Tts,
            _ => UsageRole::LanguageModel,
        },
    }
}

/// A completed language or multimodal call is an observed request even if
/// its response had no usage object. Never estimate its token counts.
pub fn unreported_call(
    channel: &Channel,
    purpose: UsagePurpose,
    at: WallTimestamp,
    model: Option<String>,
    record: Option<RecordId>,
) -> Option<UsageEntry> {
    let role = usage_role(channel.role, purpose);
    if !matches!(role, UsageRole::LanguageModel | UsageRole::Omni) {
        return None;
    }
    let ChannelTarget::Cloud(cloud) = &channel.target else {
        return None;
    };
    Some(UsageEntry {
        provenance: UsageProvenance {
            channel: UsageProvenance::identifier(&channel.name),
            ..Default::default()
        },
        role: Some(role),
        purpose,
        occurred_at: at,
        record,
        channel: channel.id,
        service: cloud.service.0.clone(),
        model,
        speech_chars: None,
        input_tokens: None,
        output_tokens: None,
        cached_input_tokens: None,
        cache_write_tokens: None,
        input_audio: None,
        output_audio: None,
    })
}
pub fn pipeline_stage(channel: &Channel) -> PipelineStage {
    let (service, model) = match &channel.target {
        ChannelTarget::Cloud(cloud) => (
            cloud.service.0.clone(),
            cloud.model.as_ref().map(|m| m.0.clone()),
        ),
        ChannelTarget::LocalAsr { model } => ("local".into(), Some(model.0.clone())),
    };
    PipelineStage {
        provider: Some(channel.name.clone()),
        service: Some(service),
        model,
        latency_ms: None,
    }
}

pub fn eligible(channel: &Channel, role: ProviderRole) -> bool {
    channel.enabled
        && (channel.role == role
            || matches!(
                channel.role,
                ProviderRole::Omni | ProviderRole::DeepSeekUnified
            ))
}
#[derive(Default)]
pub struct ReprocessContext {
    pub language: Option<LanguageTag>,
    pub vocabulary: Vec<String>,
    pub instruction: Option<String>,
}

/// A single inference with its ledger entries. Only the originating command
/// determines whether the revision may be replaced.
pub struct Reprocessing {
    pub record: DictationRecord,
    usage: Vec<UsageEntry>,
    preview: bool,
}

impl History<'_> {
    /// Commit only after the caller has finished enriching the draft and
    /// crossed its cancellation boundary. Previews incur usage just once.
    pub async fn reprocess(
        &self,
        operation: OperationId,
        pending: Reprocessing,
    ) -> Result<DictationRecord, Error> {
        let Reprocessing {
            mut record,
            usage,
            preview,
        } = pending;
        if record.final_text.trim().is_empty() {
            return Err(ProviderError::InvalidResponse.into());
        }
        record.word_count = word_count(&record.final_text);
        if !preview {
            self.save(operation, record.clone(), usage).await?;
        } else if !usage.is_empty() {
            self.store
                .commit(HistoryCommit {
                    operation,
                    change: HistoryChange::RecordUsage(usage),
                })
                .await?;
        }
        Ok(record)
    }

    pub async fn apply_preview(
        &self,
        operation: OperationId,
        record: DictationRecord,
    ) -> Result<(), Error> {
        self.save(operation, record, Vec::new()).await
    }

    async fn save(
        &self,
        operation: OperationId,
        record: DictationRecord,
        usage: Vec<UsageEntry>,
    ) -> Result<(), Error> {
        let expected_revision = Revision(
            record
                .revision
                .0
                .checked_sub(1)
                .ok_or(HistoryError::InvalidChange)?,
        );
        self.store
            .commit(HistoryCommit {
                operation,
                change: HistoryChange::Reprocess {
                    expected_revision,
                    record,
                    usage,
                },
            })
            .await?;
        Ok(())
    }

    pub async fn prepare(
        &self,
        command: HistoryCommand,
        channel: &Channel,
        inference: Inference<'_>,
        occurred_at: WallTimestamp,
        context: ReprocessContext,
    ) -> Result<Reprocessing, Error> {
        let preview = matches!(command, HistoryCommand::Preview { .. });
        let (id, expected_revision, mode, style) = match command {
            HistoryCommand::Reprocess {
                record,
                expected_revision,
                mode,
            } => (record, expected_revision, mode, None),
            HistoryCommand::Preview {
                record,
                expected_revision,
                mode,
                style,
            } => (record, expected_revision, mode, style),
            _ => return Err(HistoryError::InvalidChange.into()),
        };
        let mut record = self.store.read(id).await?.ok_or(HistoryError::NotFound)?;
        if expected_revision != record.revision {
            return Err(HistoryError::Conflict {
                current: record.revision,
            }
            .into());
        }
        let (selected, role) = match mode {
            ReprocessMode::Retranscribe { channel } => (channel, ProviderRole::Asr),
            ReprocessMode::Repolish { channel } => (channel, ProviderRole::LanguageModel),
        };
        if !eligible(channel, role) || channel.id != selected {
            return Err(ProviderError::InvalidConfiguration.into());
        }
        let work = match mode {
            ReprocessMode::Retranscribe { .. } => {
                let id = record
                    .recording
                    .ok_or(Error::Audio(RecordingError::NotFound))?;
                let audio = self.audio.read(id).await.map_err(Error::Audio)?;
                ProviderWork::Recognize(RecognitionRequest {
                    audio: RecognitionAudio::Live(Box::pin(Frames(audio))),
                    language: context.language,
                    vocabulary: context.vocabulary,
                })
            }
            ReprocessMode::Repolish { .. } => {
                if style.is_some() {
                    record.style = style;
                }
                let mut instruction = prompt::instruction();
                if let Some(style) = context.instruction {
                    instruction.push('\n');
                    instruction.push_str(&style);
                }
                let source = self
                    .store
                    .for_inference(record.clone())
                    .await?
                    .original_text;
                ProviderWork::Generate {
                    messages: vec![
                        ProviderMessage {
                            role: MessageRole::System,
                            content: vec![ProviderContent::Text(instruction)],
                        },
                        ProviderMessage {
                            role: MessageRole::User,
                            content: vec![ProviderContent::Text(prompt::speech(&source))],
                        },
                    ],
                    output_language: None,
                }
            }
        };
        let mut segments = BTreeMap::new();
        let mut usage = Vec::new();
        match (inference, &channel.target, work) {
            (
                Inference::Local { model, lease },
                ChannelTarget::LocalAsr { model: target },
                ProviderWork::Recognize(request),
            ) if &model == target && channel.role == ProviderRole::Asr => {
                let mut updates = lease.recognize(request);
                while let Some(update) = poll_fn(|cx| updates.as_mut().poll_next(cx)).await {
                    let update = update?;
                    segments.insert(update.segment, update);
                }
                usage.push(UsageEntry {
                    provenance: UsageProvenance::normalized(&channel.name),
                    role: Some(usage_role(
                        channel.role,
                        if role == ProviderRole::Asr {
                            UsagePurpose::Recognition
                        } else {
                            UsagePurpose::Polish
                        },
                    )),
                    speech_chars: None,
                    purpose: UsagePurpose::Recognition,
                    cached_input_tokens: None,
                    cache_write_tokens: None,
                    occurred_at,
                    channel: selected,
                    service: "local".into(),
                    model: Some(model.0),
                    record: Some(id),
                    input_tokens: None,
                    output_tokens: None,
                    input_audio: Some(record.duration),
                    output_audio: None,
                });
            }
            (Inference::Cloud(provider), ChannelTarget::Cloud(cloud), work) => {
                let mut events = provider
                    .start(ProviderRequest {
                        connection: ProviderConnection {
                            role: channel.role,
                            channel: cloud.clone(),
                        },
                        work,
                    })
                    .await?;
                while let Some(event) = poll_fn(|cx| events.as_mut().poll_next(cx)).await {
                    match event? {
                        ProviderEvent::Text(update) => {
                            segments.insert(update.segment, update);
                        }
                        ProviderEvent::Usage(u) => usage.push(UsageEntry {
                            provenance: UsageProvenance::normalized(&channel.name),
                            role: Some(usage_role(
                                channel.role,
                                if role == ProviderRole::Asr {
                                    UsagePurpose::Recognition
                                } else {
                                    UsagePurpose::Polish
                                },
                            )),
                            speech_chars: None,
                            purpose: if role == ProviderRole::Asr {
                                UsagePurpose::Recognition
                            } else {
                                UsagePurpose::Polish
                            },
                            cached_input_tokens: u.cached_input_tokens,
                            cache_write_tokens: u.cache_write_tokens,
                            occurred_at,
                            channel: selected,
                            service: cloud.service.0.clone(),
                            model: cloud.model.as_ref().map(|m| m.0.clone()),
                            record: Some(id),
                            input_tokens: u.input_tokens,
                            output_tokens: u.output_tokens,
                            input_audio: u.input_audio,
                            output_audio: u.output_audio,
                        }),
                        ProviderEvent::Audio(_) => {
                            return Err(ProviderError::InvalidResponse.into());
                        }
                    }
                }
            }
            _ => return Err(ProviderError::InvalidConfiguration.into()),
        }
        if segments.values().any(|t| t.status != TextStatus::Final) {
            return Err(ProviderError::InvalidResponse.into());
        }
        let mut text = String::new();
        for part in segments.into_values() {
            // Independent recognition segments may each be whitespace-trimmed.
            if matches!(mode, ReprocessMode::Retranscribe { .. })
                && text.ends_with(|c: char| c.is_ascii_alphanumeric() || ",.!?:;".contains(c))
                && part.text.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                text.push(' ');
            }
            text.push_str(&part.text);
        }
        if role == ProviderRole::LanguageModel {
            text = prompt::generated(&text);
        }
        if text.trim().is_empty() {
            return Err(ProviderError::InvalidResponse.into());
        }
        if usage.is_empty()
            && let Some(call) = unreported_call(
                channel,
                if role == ProviderRole::Asr {
                    UsagePurpose::Recognition
                } else {
                    UsagePurpose::Polish
                },
                occurred_at,
                pipeline_stage(channel).model,
                Some(id),
            )
        {
            usage.push(call)
        }
        match mode {
            ReprocessMode::Retranscribe { .. } => {
                record.pipeline.recognition = pipeline_stage(channel);
                record.pipeline.asr_transcript = Some(text.clone());
                record.pipeline.polish = PipelineStage::default();
                record.pipeline.polish_source = None;
                record.pipeline.translation_active = false;
                record.pipeline.style_name = None;
                record.pipeline.style_mode = None;
                record.style = None;
                record.original_text = text.clone();
                record.recognition_channel = Some(selected);
                record.polish_channel = None;
            }
            ReprocessMode::Repolish { .. } => {
                record.pipeline.polish = pipeline_stage(channel);
                record.pipeline.polish_source = None;
                record.pipeline.translation_active = false;
                record.polish_channel = Some(selected)
            }
        }
        record.pipeline.mode = Some(
            match channel.role {
                ProviderRole::Omni => "multimodal",
                ProviderRole::DeepSeekUnified => "deepseekUnified",
                _ => "traditional",
            }
            .into(),
        );
        if matches!(
            record.pipeline.error_code.as_deref(),
            Some("polishFailed" | "llmNotConfigured" | "transcribeFailed" | "emptyTranscript")
        ) {
            record.pipeline.error_code = None;
        }
        record.final_text = text;
        record.revision = Revision(
            expected_revision
                .0
                .checked_add(1)
                .ok_or(HistoryError::InvalidChange)?,
        );
        Ok(Reprocessing {
            record,
            usage,
            preview,
        })
    }
}

pub fn word_count(text: &str) -> u64 {
    let mut words = 0;
    let mut in_word = false;
    for c in text.chars() {
        if matches!(c,'\u{3400}'..='\u{9fff}'|'\u{3040}'..='\u{30ff}'|'\u{20000}'..='\u{323af}') {
            words += 1;
            in_word = false;
        } else if c.is_alphanumeric() {
            if !in_word {
                words += 1
            }
            in_word = true;
        } else if !matches!(c, '\'' | '’') {
            in_word = false;
        }
    }
    words
}
