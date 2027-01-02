use super::*;
use std::collections::{BTreeMap, HashSet};

pub(super) fn packet(
    message: Option<Result<Message, tokio_tungstenite::tungstenite::Error>>,
) -> Result<Option<Value>, ProviderError> {
    let packet = message.ok_or(AudioInterrupted)?.map_err(socket_error)?;
    if packet.is_close() {
        return Ok(None);
    }
    let data = packet.into_data();
    let event: Value = serde_json::from_slice(&data).map_err(|_| InvalidResponse)?;
    let code = event["code"]
        .as_i64()
        .or_else(|| event["code"].as_str()?.parse().ok())
        .unwrap_or_default();
    if code != 0
        || event["action"] == "error"
        || event["type"] == "error"
        || event["error"].is_object()
    {
        let error = match code {
            10110 => ServiceNotActivated,
            10105 | 10106 | 4001 | 4002 | 4003 => Authentication,
            _ => evaluate(400, &data, None).err().unwrap_or(InvalidResponse),
        };
        return Err(error);
    }
    Ok(Some(event))
}

#[derive(Default)]
pub(super) struct Transcript {
    segments: BTreeMap<u64, String>,
    pending: HashSet<u64>,
    items: HashSet<String>,
    text: String,
    input: Option<u64>,
    cached: Option<u64>,
    output: Option<u64>,
}

impl Transcript {
    fn revise(&mut self, index: u64, text: &str, stable: bool) -> Result<(), ProviderError> {
        if self.segments.contains_key(&index) && !self.pending.contains(&index) {
            return Ok(());
        }
        if !stable {
            self.pending.insert(index);
        } else {
            self.pending.remove(&index);
        }
        self.segments.insert(index, text.into());
        if self.segments.len() > 10_000
            || self.segments.values().map(String::len).sum::<usize>() > LIMIT
        {
            return Err(InvalidResponse);
        }
        self.text = self.segments.values().map(String::as_str).collect();
        Ok(())
    }

    pub(super) async fn accept(
        &mut self,
        profile: Profile,
        packet: Option<Value>,
        events: &Events,
    ) -> Result<bool, ProviderError> {
        let Some(doc) = packet else {
            return if profile == Profile::Xfyun {
                Ok(true)
            } else {
                Err(AudioInterrupted)
            };
        };
        let mut done = false;
        match profile {
            Profile::Xfyun => {
                if doc["action"] != "result" {
                    return Ok(false);
                }
                let data: Value =
                    serde_json::from_str(doc["data"].as_str().ok_or(InvalidResponse)?)
                        .map_err(|_| InvalidResponse)?;
                let status = &data["cn"]["st"];
                let mut text = String::new();
                for block in status["rt"].as_array().ok_or(InvalidResponse)? {
                    for word in block["ws"].as_array().ok_or(InvalidResponse)? {
                        text.push_str(word["cw"][0]["w"].as_str().ok_or(InvalidResponse)?);
                    }
                }
                self.revise(
                    data["seg_id"].as_u64().ok_or(InvalidResponse)?,
                    &text,
                    status["type"] == "0" || status["type"] == 0,
                )?;
            }
            Profile::Tencent => {
                if let Some(result) = doc.get("result").filter(|x| x.is_object()) {
                    self.revise(
                        result["index"].as_u64().unwrap_or_default(),
                        result["voice_text_str"].as_str().unwrap_or_default(),
                        result["slice_type"] == 2,
                    )?;
                }
                done = doc["final"] == 1;
            }
            Profile::QwenAsr => match doc["type"].as_str() {
                Some("conversation.item.input_audio_transcription.text") => {
                    self.revise(
                        self.items.len() as u64,
                        &format!(
                            "{}{}",
                            doc["text"].as_str().unwrap_or_default(),
                            doc["stash"].as_str().unwrap_or_default()
                        ),
                        false,
                    )?;
                }
                Some("conversation.item.input_audio_transcription.completed") => {
                    let id = doc["item_id"].as_str().ok_or(InvalidResponse)?;
                    let index = self.items.len() as u64;
                    if self.items.insert(id.into()) {
                        self.revise(
                            index,
                            doc["transcript"].as_str().ok_or(InvalidResponse)?,
                            true,
                        )?;
                    }
                }
                Some("conversation.item.input_audio_transcription.failed") => {
                    return Err(InvalidResponse);
                }
                Some("session.finished") => done = true,
                _ => return Ok(false),
            },
            _ => match doc["type"].as_str() {
                Some("response.output_text.delta" | "response.text.delta") => {
                    let delta = doc["delta"].as_str().ok_or(InvalidResponse)?;
                    if self.text.len() + delta.len() > LIMIT {
                        return Err(InvalidResponse);
                    }
                    self.text.push_str(delta);
                }
                Some("response.output_text.done" | "response.text.done") => {
                    if let Some(text) = doc["text"].as_str() {
                        self.text = text.into();
                    }
                }
                Some("response.done") => {
                    let response = &doc["response"];
                    if response["status"] != "completed" {
                        return Err(InvalidResponse);
                    }
                    self.input = response["usage"]["input_tokens"].as_u64();
                    self.cached = response["usage"]["input_token_details"]["cached_tokens"]
                        .as_u64()
                        .or_else(|| {
                            response["usage"]["input_tokens_details"]["cached_tokens"].as_u64()
                        });
                    self.output = response["usage"]["output_tokens"].as_u64();
                    if self.text.is_empty() {
                        for item in response["output"].as_array().into_iter().flatten() {
                            for part in item["content"].as_array().into_iter().flatten() {
                                if let Some(text) = part["text"].as_str() {
                                    self.text.push_str(text);
                                }
                            }
                        }
                    }
                    done = true;
                }
                Some(
                    "response.audio.delta" | "response.output_audio.delta" | "response.failed",
                ) => return Err(InvalidResponse),
                _ => return Ok(false),
            },
        }
        if !done && !self.text.is_empty() {
            events
                .send(ProviderEvent::Text(TextUpdate {
                    segment: 0,
                    text: self.text.clone(),
                    status: TextStatus::Provisional,
                }))
                .await
                .map_err(|_| Cancelled)?;
        }
        Ok(done)
    }

    pub(super) async fn finish(self, events: &Events, samples: usize) -> Result<(), ProviderError> {
        // A clean terminal event can arrive before the last segment is marked stable.
        if self.text.trim().is_empty() {
            return Err(InvalidResponse);
        }
        events
            .send(ProviderEvent::Text(TextUpdate {
                segment: 0,
                text: self.text,
                status: TextStatus::Final,
            }))
            .await
            .map_err(|_| Cancelled)?;
        events
            .send(ProviderEvent::Usage(ProviderUsage {
                cached_input_tokens: self.cached,
                cache_write_tokens: None,
                input_tokens: self.input,
                output_tokens: self.output,
                input_audio: (samples > 0)
                    .then(|| Duration::from_secs_f64(samples as f64 / 16000.)),
                output_audio: None,
            }))
            .await
            .map_err(|_| Cancelled)
    }
}
