use super::*;
use crate::media;
use base64::{Engine, engine::general_purpose::STANDARD};
use openless_values::LanguageTag;
use serde_json::{Value, json};
mod formats;
use formats::Format;

fn encode(part: ProviderContent, dashscope: bool) -> Result<Value, ProviderError> {
    Ok(match part {
        ProviderContent::Text(text) => json!({"type":"text","text":text}),
        ProviderContent::Audio(pcm) => {
            let mut data = if dashscope {
                String::from("data:;base64,")
            } else {
                String::new()
            };
            STANDARD.encode_string(media::wav(&pcm.0), &mut data);
            json!({"type":"input_audio","input_audio":{"format":"wav","data":data}})
        }
        ProviderContent::Attachment {
            name,
            media_type,
            bytes,
        } => {
            if !media_type
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/.+-_".contains(&b))
            {
                return Err(InvalidConfiguration);
            }
            let data = format!("data:{media_type};base64,{}", STANDARD.encode(bytes));
            if media_type.starts_with("image/") {
                json!({"type":"image_url","image_url":{"url":data}})
            } else {
                json!({"type":"file","file":{"filename":name,"file_data":data}})
            }
        }
    })
}
fn encode_message(message: ProviderMessage, dashscope: bool) -> Result<Value, ProviderError> {
    let role = match message.role {
        MessageRole::System => "system",
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
    };
    if let [ProviderContent::Text(text)] = message.content.as_slice() {
        return Ok(json!({"role":role,"content":text}));
    }
    let parts = message
        .content
        .into_iter()
        .map(|part| encode(part, dashscope))
        .collect::<Result<Vec<_>, _>>()?;
    if parts.is_empty() {
        return Err(InvalidConfiguration);
    }
    Ok(json!({"role":role,"content":parts}))
}

impl Session {
    pub(super) async fn generate(
        &self,
        messages: Vec<ProviderMessage>,
        language: Option<LanguageTag>,
        events: &Events,
    ) -> Result<(), ProviderError> {
        if messages.is_empty() {
            return Err(InvalidConfiguration);
        }
        if let Some(profile) = super::realtime::Profile::for_service(&self.service) {
            return profile.generate(self, messages, language, events).await;
        }
        let format = match self.options.format {
            RequestFormat::Automatic => Format::for_service(&self.service),
            RequestFormat::Messages => Format::Messages,
            RequestFormat::Responses => Format::Responses,
            RequestFormat::ChatCompletions => Format::Chat,
        };
        let mut history = Vec::new();
        if let Some(tag) = language {
            history.push(ProviderMessage {
                role: MessageRole::System,
                content: vec![ProviderContent::Text(format!("Respond in {}.", tag.0))],
            });
        }
        history.extend(messages);
        let mut payload = format.request(&self.service, self.model()?, history)?;
        format.apply_options(&self.service, &self.options, &mut payload)?;
        let mut response = self
            .json(self.url(format.path()), payload)
            .header("accept", "text/event-stream")
            .send()
            .await
            .map_err(network)?;
        if !response.status().is_success() {
            body(response).await?;
            return Err(InvalidResponse);
        }
        let mut line = Vec::new();
        let mut reply = Reply {
            format,
            ..Reply::default()
        };
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            for part in chunk.split_inclusive(|b| *b == b'\n') {
                if line.len() + part.len() > LIMIT {
                    return Err(InvalidResponse);
                }
                line.extend_from_slice(part);
                if part.ends_with(b"\n") {
                    if reply.accept(&line, events).await? {
                        return reply.finish(events).await;
                    }
                    line.clear();
                }
            }
        }
        if !line.is_empty() {
            reply.accept(&line, events).await?;
        }
        reply.finish(events).await
    }
}

#[derive(Default)]
struct Reply {
    format: Format,
    text: String,
    finished: bool,
    usage: Option<ProviderUsage>,
}
impl Reply {
    async fn accept(&mut self, line: &[u8], events: &Events) -> Result<bool, ProviderError> {
        let line = std::str::from_utf8(line)
            .map_err(|_| InvalidResponse)?
            .trim();
        if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
            return Ok(false);
        }
        let raw = line.strip_prefix("data:").unwrap_or(line).trim();
        if raw == "[DONE]" {
            if matches!(self.format, Format::Chat) {
                self.finished = true;
            }
            return Ok(true);
        }
        evaluate(200, raw.as_bytes(), None)?;
        let doc: Value = serde_json::from_str(raw).map_err(|_| InvalidResponse)?;
        if !matches!(self.format, Format::Chat) {
            return self.native(doc, events).await;
        }
        let choice = &doc["choices"][0];
        if let Some(text) = choice["message"]["content"].as_str() {
            self.text = text.into();
            self.finished = true;
        }
        if let Some(delta) = choice["delta"]["content"].as_str() {
            if self.text.len() + delta.len() > LIMIT {
                return Err(InvalidResponse);
            }
            self.text.push_str(delta);
            if !delta.is_empty() {
                self.send(events, TextStatus::Provisional).await?;
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            if !matches!(reason, "stop" | "length") {
                return Err(InvalidResponse);
            }
            self.finished = true;
        }
        if let Some(usage) = doc.get("usage").filter(|v| v.is_object()) {
            self.usage = Some(ProviderUsage {
                cached_input_tokens: usage["prompt_tokens_details"]["cached_tokens"]
                    .as_u64()
                    .or_else(|| usage["prompt_cache_hit_tokens"].as_u64()),
                cache_write_tokens: usage["cache_creation_input_tokens"].as_u64(),
                input_tokens: usage["prompt_tokens"].as_u64(),
                output_tokens: usage["completion_tokens"].as_u64(),
                input_audio: None,
                output_audio: None,
            });
        }
        Ok(false)
    }
    async fn send(&self, events: &Events, status: TextStatus) -> Result<(), ProviderError> {
        events
            .send(ProviderEvent::Text(TextUpdate {
                segment: 0,
                text: self.text.clone(),
                status,
            }))
            .await
            .map_err(|_| Cancelled)
    }
    async fn finish(self, events: &Events) -> Result<(), ProviderError> {
        if self.text.trim().is_empty() || !self.finished {
            return Err(InvalidResponse);
        }
        self.send(events, TextStatus::Final).await?;
        if let Some(usage) = self.usage {
            events
                .send(ProviderEvent::Usage(usage))
                .await
                .map_err(|_| Cancelled)?;
        }
        Ok(())
    }
}
