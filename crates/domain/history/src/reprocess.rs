use super::*;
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

impl History<'_> {
    /// Reprocessing applies final segments and their usage together under the original revision.
    pub async fn reprocess(
        &self,
        operation: OperationId,
        command: HistoryCommand,
        channel: &Channel,
        inference: Inference<'_>,
        occurred_at: WallTimestamp,
    ) -> Result<(), Error> {
        let HistoryCommand::Reprocess {
            record: id,
            expected_revision,
            mode,
        } = command
        else {
            return Err(HistoryError::InvalidChange.into());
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
        if !channel.enabled
            || channel.id != selected
            || !(channel.role == role
                || matches!(
                    channel.role,
                    ProviderRole::Omni | ProviderRole::DeepSeekUnified
                ))
        {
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
                    language: None,
                    vocabulary: vec![],
                })
            }
            ReprocessMode::Repolish { .. } => {
                let instruction = "Polish this transcript without changing its meaning. Return only the edited text.";
                ProviderWork::Generate {
                    messages: vec![
                        ProviderMessage {
                            role: MessageRole::System,
                            content: vec![ProviderContent::Text(instruction.into())],
                        },
                        ProviderMessage {
                            role: MessageRole::User,
                            content: vec![ProviderContent::Text(record.original_text.clone())],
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
        if text.trim().is_empty() {
            return Err(ProviderError::InvalidResponse.into());
        }
        match mode {
            ReprocessMode::Retranscribe { .. } => {
                record.original_text = text.clone();
                record.recognition_channel = Some(selected);
                record.polish_channel = None;
            }
            ReprocessMode::Repolish { .. } => record.polish_channel = Some(selected),
        }
        record.word_count = word_count(&text);
        record.final_text = text;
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
}

fn word_count(text: &str) -> u64 {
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
