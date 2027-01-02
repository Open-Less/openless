//! Route a frozen request. An attempt owns its own segment revisions. Only
//! complete output can enter the dictation engine or an assist session.
use super::*;
use crate::document::Grant;
use openless_domain_dictation::Normalizer;
use openless_domain_providers::{Route, Stage, validate_work};
use openless_history_contract::{UsageEntry, UsagePurpose};
use openless_values::NormalizedPcm;
use std::collections::BTreeMap;

pub(crate) struct Reply {
    pub channel: ChannelId,
    pub stage: openless_history_contract::PipelineStage,
    pub mode: &'static str,
    pub text: String,
    pub audio: Vec<NormalizedPcm>,
    pub usage: Vec<UsageEntry>,
}

// Only replay fully buffered inputs. A live microphone cannot be rewound.
fn repeat(work: &ProviderWork) -> Result<ProviderWork, ProviderError> {
    Ok(match work {
        ProviderWork::Recognize(RecognitionRequest {
            audio: RecognitionAudio::Complete(pcm),
            language,
            vocabulary,
        }) => ProviderWork::Recognize(RecognitionRequest {
            audio: RecognitionAudio::Complete(pcm.clone()),
            language: language.clone(),
            vocabulary: vocabulary.clone(),
        }),
        ProviderWork::Recognize(_) => return Err(ProviderError::AudioInterrupted),
        ProviderWork::Generate {
            messages,
            output_language,
        } => ProviderWork::Generate {
            messages: messages
                .iter()
                .map(|m| ProviderMessage {
                    role: m.role,
                    content: m
                        .content
                        .iter()
                        .map(|c| match c {
                            ProviderContent::Text(t) => ProviderContent::Text(t.clone()),
                            ProviderContent::Audio(a) => ProviderContent::Audio(a.clone()),
                            ProviderContent::Attachment {
                                name,
                                media_type,
                                bytes,
                            } => ProviderContent::Attachment {
                                name: name.clone(),
                                media_type: media_type.clone(),
                                bytes: bytes.clone(),
                            },
                        })
                        .collect(),
                })
                .collect(),
            output_language: output_language.clone(),
        },
        ProviderWork::Synthesize {
            text,
            voice,
            language,
        } => ProviderWork::Synthesize {
            text: text.clone(),
            voice: voice.clone(),
            language: language.clone(),
        },
    })
}

impl Core {
    pub async fn infer(
        &self,
        cfg: &ProviderConfiguration,
        work: ProviderWork,
        progress: impl FnMut(String),
    ) -> Result<Reply, ProviderError> {
        self.infer_context(cfg, work, None, None, progress).await
    }
    pub async fn infer_context(
        &self,
        cfg: &ProviderConfiguration,
        work: ProviderWork,
        application: Option<&str>,
        grant: Option<&Grant>,
        progress: impl FnMut(String),
    ) -> Result<Reply, ProviderError> {
        let stage = match &work {
            ProviderWork::Recognize(_) => Stage::Recognize,
            ProviderWork::Generate { .. } => Stage::Generate,
            ProviderWork::Synthesize { .. } => Stage::Synthesize,
        };
        let operation = self.run_route(Route::new(cfg, stage)?, work, application, grant, progress);
        match grant {
            Some(permit) => permit
                .watch(operation)
                .await
                .map_err(|_| ProviderError::Cancelled)?,
            None => operation.await,
        }
    }
    pub(crate) async fn run_route(
        &self,
        mut route: Route<'_>,
        work: ProviderWork,
        application: Option<&str>,
        grant: Option<&Grant>,
        mut progress: impl FnMut(String),
    ) -> Result<Reply, ProviderError> {
        loop {
            let channel = route.current();
            let mut attempt = repeat(&work)?;
            if let Some(app) = application
                && let ChannelTarget::Cloud(cloud) = &channel.target
                && let ProviderWork::Generate { messages, .. } = &mut attempt
            {
                let global = self
                    .preferences
                    .borrow()
                    .as_ref()
                    .map_or(0, |p| p.capture.polish_context_minutes);
                let minutes = global.min(cloud.advanced.context_minutes.unwrap_or(global));
                if let Some(guard) = crate::knowledge::runtime::history(minutes)
                    && let Some(context) = self.polish_context(app, minutes).await
                {
                    messages.insert(
                        1,
                        ProviderMessage {
                            role: MessageRole::User,
                            content: vec![ProviderContent::Text(format!(
                                "{guard}\n{}",
                                openless_domain_dictation::prompt::history(&context)
                            ))],
                        },
                    );
                }
            }
            let result = self.attempt(channel, attempt, grant, &mut progress).await;
            if let Some(permit) = grant {
                permit
                    .check(self)
                    .await
                    .map_err(|_| ProviderError::Cancelled)?;
            }
            match result {
                Ok(reply) => return Ok(reply),
                Err(error) => {
                    let current = self
                        .ports
                        .storage
                        .channels
                        .load()
                        .await
                        .map_err(|_| error)?;
                    route = route.retry(error, current.revision).ok_or(error)?;
                }
            }
        }
    }

    pub(crate) async fn attempt(
        &self,
        c: &Channel,
        work: ProviderWork,
        grant: Option<&Grant>,
        progress: &mut impl FnMut(String),
    ) -> Result<Reply, ProviderError> {
        validate_work(c.role, &work)?;
        let purpose = match &work {
            ProviderWork::Recognize(_) => UsagePurpose::Recognition,
            ProviderWork::Synthesize { .. } => UsagePurpose::Speech,
            ProviderWork::Generate {
                output_language: Some(_),
                ..
            } => UsagePurpose::Translation,
            _ => UsagePurpose::Polish,
        };
        let synthesis = matches!(&work, ProviderWork::Synthesize { .. });
        let generated = matches!(&work, ProviderWork::Generate { .. });
        let started = self.ports.lifecycle.clock.monotonic();
        let mut speech_chars = match &work {
            ProviderWork::Synthesize { text, .. } => Some(text.chars().count() as u64),
            _ => None,
        };
        let role = Some(openless_domain_history::usage_role(c.role, purpose));
        let mut output = Reply {
            channel: c.id,
            mode: match c.role {
                ProviderRole::Omni => "multimodal",
                ProviderRole::DeepSeekUnified => "deepseekUnified",
                _ => "traditional",
            },
            stage: openless_domain_history::pipeline_stage(c),
            text: String::new(),
            audio: vec![],
            usage: vec![],
        };
        let mut segments = BTreeMap::<u32, TextUpdate>::new();
        let mut text = |update: TextUpdate| -> Result<(), ProviderError> {
            if segments
                .get(&update.segment)
                .is_some_and(|old| old.status == TextStatus::Final)
            {
                return Err(ProviderError::InvalidResponse);
            }
            segments.insert(update.segment, update);
            let draft: String = segments.values().map(|v| v.text.as_str()).collect();
            progress(if generated {
                openless_domain_dictation::prompt::without_reasoning(&draft)
            } else {
                draft
            });
            Ok(())
        };
        match &c.target {
            ChannelTarget::LocalAsr { model } => {
                let ProviderWork::Recognize(req) = work else {
                    return Err(ProviderError::InvalidConfiguration);
                };
                let lease = self.lease(model).await.map_err(|e| match e {
                    LocalModelError::RuntimeUnavailable => ProviderError::Unsupported,
                    _ => ProviderError::ServiceUnavailable,
                })?;
                let input_audio = match &req.audio {
                    RecognitionAudio::Complete(pcm) => {
                        Some(std::time::Duration::from_nanos(pcm.0.len() as u64 * 62_500))
                    }
                    RecognitionAudio::Live(_) => None,
                };
                output.usage.push(UsageEntry {
                    provenance: openless_history_contract::UsageProvenance::normalized(&c.name),
                    role,
                    speech_chars: speech_chars.take(),
                    purpose,
                    cached_input_tokens: None,
                    cache_write_tokens: None,
                    occurred_at: self.ports.lifecycle.clock.wall_time(),
                    channel: c.id,
                    service: "local".into(),
                    model: Some(model.0.clone()),
                    input_audio,
                    input_tokens: None,
                    output_tokens: None,
                    output_audio: None,
                    record: None,
                });
                let mut stream = lease.recognize(req);
                while let Some(event) = next(&mut stream).await {
                    text(event?)?
                }
            }
            ChannelTarget::Cloud(cloud) => {
                let connection = connection(c.role, cloud);
                let resolved = resolve(&connection)?;
                output.stage.model = resolved.model.clone();
                // Some transports perform authorization in start, others on
                // the first stream poll. Keep both inside the same grant.
                let start = async {
                    self.ports
                        .inference
                        .transport
                        .start(ProviderRequest { connection, work })
                        .await
                };
                let mut stream = match grant {
                    Some(permit) => permit
                        .prepare(self, start)
                        .await
                        .map_err(|_| ProviderError::Cancelled)??,
                    None => start.await?,
                };
                let mut item = match grant {
                    Some(permit) => permit
                        .prepare(self, next(&mut stream))
                        .await
                        .map_err(|_| ProviderError::Cancelled)?,
                    None => next(&mut stream).await,
                };
                let mut normalize = Normalizer::default();
                while let Some(event) = item {
                    match event? {
                        ProviderEvent::Text(v) if !synthesis => text(v)?,
                        ProviderEvent::Audio(frame) if synthesis => {
                            let pcm = normalize
                                .push(frame)
                                .map_err(|_| ProviderError::AudioInterrupted)?;
                            if !pcm.0.is_empty() {
                                output.audio.push(pcm)
                            }
                        }
                        ProviderEvent::Usage(u) => output.usage.push(UsageEntry {
                            provenance: openless_history_contract::UsageProvenance::normalized(
                                &c.name,
                            ),
                            role,
                            speech_chars: speech_chars.take(),
                            purpose,
                            cached_input_tokens: u.cached_input_tokens,
                            cache_write_tokens: u.cache_write_tokens,
                            channel: c.id,
                            service: cloud.service.0.clone(),
                            model: resolved.model.clone(),
                            occurred_at: self.ports.lifecycle.clock.wall_time(),
                            record: None,
                            input_tokens: u.input_tokens,
                            output_tokens: u.output_tokens,
                            input_audio: u.input_audio,
                            output_audio: u.output_audio,
                        }),
                        _ => return Err(ProviderError::InvalidResponse),
                    }
                    item = next(&mut stream).await;
                }
                let tail = normalize.finish();
                if !tail.0.is_empty() {
                    output.audio.push(tail)
                }
            }
        }
        output.text = segments.values().map(|v| v.text.as_str()).collect();
        if (synthesis && output.audio.is_empty())
            || (!synthesis && output.text.trim().is_empty())
            || segments.values().any(|u| u.status != TextStatus::Final)
        {
            return Err(ProviderError::InvalidResponse);
        }
        output.stage.latency_ms = self
            .ports
            .lifecycle
            .clock
            .monotonic()
            .0
            .checked_sub(started.0)
            .map(|n| n / 1_000_000);
        if output.usage.is_empty()
            && let Some(call) = openless_domain_history::unreported_call(
                c,
                purpose,
                self.ports.lifecycle.clock.wall_time(),
                output.stage.model.clone(),
                None,
            )
        {
            output.usage.push(call);
        }
        if let Some(chars) = speech_chars {
            // The transport can return playable audio without a token ledger.
            let samples = output
                .audio
                .iter()
                .map(|pcm| pcm.0.len() as u64)
                .sum::<u64>();
            output.usage.push(UsageEntry {
                provenance: openless_history_contract::UsageProvenance::normalized(&c.name),
                role,
                purpose,
                speech_chars: Some(chars),
                channel: c.id,
                occurred_at: self.ports.lifecycle.clock.wall_time(),
                service: output.stage.service.clone().unwrap_or_default(),
                model: output.stage.model.clone(),
                record: None,
                input_tokens: None,
                output_tokens: None,
                cached_input_tokens: None,
                cache_write_tokens: None,
                input_audio: None,
                output_audio: Some(std::time::Duration::from_nanos(
                    samples.saturating_mul(62_500),
                )),
            })
        }
        Ok(output)
    }
}

impl Core {
    async fn polish_context(&self, app: &str, minutes: u32) -> Option<String> {
        use openless_history_contract::{HistoryQuery, RecordSource, TimeRange};
        let now = self.ports.lifecycle.clock.wall_time().0;
        let query = HistoryQuery {
            source: Some(RecordSource::Dictation),
            text: None,
            channel: None,
            time: Some(TimeRange {
                start_inclusive: WallTimestamp(now.saturating_sub(i64::from(minutes) * 60000)),
                end_exclusive: WallTimestamp(now.saturating_add(1)),
            }),
            page: PageRequest {
                after: None,
                limit: 32.try_into().unwrap(),
            },
        };
        let rows = self.ports.storage.history.search(query).await.ok()?.items;
        let mut excerpts = vec![];
        for row in rows
            .into_iter()
            .filter(|r| r.application.as_deref() == Some(app))
            .take(4)
        {
            let safe = self.ports.storage.history.for_inference(row).await.ok()?;
            excerpts.push(safe.final_text.chars().take(1024).collect::<String>());
        }
        excerpts.reverse();
        (!excerpts.is_empty()).then(|| excerpts.join("\n"))
    }
}
