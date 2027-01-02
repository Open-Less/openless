use super::*;
use crate::media;
use base64::{Engine, engine::general_purpose::STANDARD};
use openless_values::LanguageTag;
use serde_json::{Value, json};

fn encode(part: ProviderContent) -> Result<Value, ProviderError> {
    Ok(match part {
        ProviderContent::Text(text) => json!({"type":"text","text":text}),
        ProviderContent::Audio(pcm) => {
            json!({"type":"input_audio","input_audio":{"format":"wav","data":STANDARD.encode(media::wav(&pcm.0))}})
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
fn encode_message(message: ProviderMessage) -> Result<Value, ProviderError> {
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
        .map(encode)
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
        let mut history = Vec::new();
        if let Some(tag) = language {
            history.push(json!({"role":"system","content":format!("Respond in {}.",tag.0)}));
        }
        for message in messages {
            history.push(encode_message(message)?);
        }
        let payload = json!({"model":self.model()?,"messages":history,"stream":true,"stream_options":{"include_usage":true}});
        let mut response = self
            .json(self.url("/chat/completions"), payload)
            .send()
            .await
            .map_err(network)?;
        if !response.status().is_success() {
            body(response).await?;
            return Err(InvalidResponse);
        }
        let mut line = Vec::new();
        let mut reply = Reply::default();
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
            self.finished = true;
            return Ok(true);
        }
        evaluate(200, raw.as_bytes(), None)?;
        let doc: Value = serde_json::from_str(raw).map_err(|_| InvalidResponse)?;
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
            if reason != "stop" {
                return Err(InvalidResponse);
            }
            self.finished = true;
        }
        if let Some(usage) = doc.get("usage").filter(|v| v.is_object()) {
            self.usage = Some(ProviderUsage {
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
