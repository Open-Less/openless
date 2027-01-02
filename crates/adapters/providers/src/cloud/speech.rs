use super::*;
use crate::media;
use base64::{Engine, engine::general_purpose::STANDARD};
use openless_values::LanguageTag;
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Probe,
    Recording,
}

impl Session {
    pub(super) async fn transcribe(
        &self,
        pcm: &[i16],
        language: Option<&LanguageTag>,
        vocabulary: &[String],
        purpose: Purpose,
    ) -> Result<String, ProviderError> {
        let wav = media::wav(pcm);
        let provider = self.service.as_str();
        if self.options.bailian_protocol == BailianProtocol::AsyncTranscription {
            return self.file_transcription(wav, purpose).await;
        }
        if matches!(provider, "bailian" | "bailian-fun-asr-flash") {
            return self.dashscope(wav, purpose).await;
        }
        let path = match provider {
            "deepseek" => "/tools/asr",
            "xiaomi-mimo-asr" | "orcarouter" => "/chat/completions",
            "minimax" => "/speech_to_text",
            "elevenlabs" => "/speech-to-text",
            _ => "/audio/transcriptions",
        };
        let url = self.url(path);
        let audio_chat = matches!(provider, "xiaomi-mimo-asr" | "orcarouter");
        let mut prompt = false;
        let request = if audio_chat {
            let mut content = Vec::new();
            let mut data = STANDARD.encode(wav);
            if provider == "xiaomi-mimo-asr" {
                data.insert_str(0, "data:audio/wav;base64,");
            } else {
                content.push(json!({"type":"text","text":"Transcribe this audio and return only the transcript."}));
            }
            content.push(json!({"type":"input_audio","input_audio":{"format":"wav","data":data}}));
            self.json(url,json!({"model":self.model()?,"stream":false,"messages":[{"role":"user","content":content}]}))
        } else if matches!(provider, "openrouter" | "zenmux") {
            let mut data = json!({"model":self.model()?,"input_audio":{"data":STANDARD.encode(wav),"format":"wav"}});
            if provider == "zenmux" {
                data["enable_itn"] = self.options.enable_itn.unwrap_or(true).into();
                if let Some(tag) = language {
                    data["language"] = tag.0.clone().into();
                }
            }
            self.json(url, data)
        } else {
            let audio = Part::bytes(wav)
                .file_name("audio.wav")
                .mime_str("audio/wav")
                .map_err(network)?;
            let mut form = Form::new().part("file", audio);
            if self.options.verbose_json {
                form = form.text("response_format", "verbose_json");
            }
            if provider != "deepseek" {
                let eleven = provider == "elevenlabs";
                form = form.text(
                    if eleven { "model_id" } else { "model" },
                    self.model()?.to_owned(),
                );
                if let Some(tag) = language {
                    form = form.text(
                        if eleven { "language_code" } else { "language" },
                        tag.0.clone(),
                    );
                }
                if !eleven && !vocabulary.is_empty() {
                    prompt = true;
                    form = form.text("prompt", vocabulary.join(", "));
                }
            }
            self.authorize(self.client.post(url).multipart(form))
        };
        let generation = self.trace.current();
        let response = request.send().await.map_err(network)?;
        if prompt {
            self.trace
                .record(generation, provider, vocabulary.len(), vocabulary);
        }
        if purpose == Purpose::Probe {
            if response.status() == reqwest::StatusCode::NO_CONTENT {
                return Ok(String::new());
            }
            if provider == "stepfun" && response.status() == reqwest::StatusCode::BAD_REQUEST {
                let bytes = bounded_body(response).await?;
                let error = evaluate(400, &bytes, None).err().unwrap_or(InvalidResponse);
                if error == InvalidConfiguration
                    && String::from_utf8_lossy(&bytes)
                        .to_ascii_lowercase()
                        .contains("no speech")
                {
                    return Ok(String::new());
                }
                return Err(error);
            }
        }
        let bytes = body(response).await?;
        let response: Value = serde_json::from_slice(&bytes).map_err(|_| InvalidResponse)?;
        if purpose == Purpose::Probe && response["segments"].as_array().is_some_and(Vec::is_empty) {
            return Ok(String::new());
        }
        let text = if audio_chat {
            &response["choices"][0]["message"]["content"]
        } else {
            &response["text"]
        };
        text.as_str().map(String::from).ok_or(InvalidResponse)
    }
    async fn dashscope(&self, wav: Vec<u8>, purpose: Purpose) -> Result<String, ProviderError> {
        let model = self.model()?;
        let audio = format!("data:audio/wav;base64,{}", STANDARD.encode(wav));
        let qwen = self.options.bailian_protocol == BailianProtocol::QwenMultimodal;
        let item = if qwen {
            json!({"audio":audio})
        } else {
            json!({"type":"input_audio","input_audio":{"data":audio}})
        };
        let mut payload =
            json!({"model":model,"input":{"messages":[{"role":"user","content":[item]}]}});
        if !qwen {
            payload["parameters"] = json!({"format":"wav","sample_rate":"16000"});
        }
        if let Some(v) = &self.options.vocabulary_id {
            payload["parameters"]["vocabulary_id"] = v.clone().into();
        }
        let request = self.json(self.target.endpoint.clone(), payload);
        let response = body(request.send().await.map_err(network)?).await?;
        let doc: Value = serde_json::from_slice(&response).map_err(|_| InvalidResponse)?;
        let output = &doc["output"];
        let content = &output["choices"][0]["message"]["content"];
        if purpose == Purpose::Probe && content.as_array().is_some_and(Vec::is_empty) {
            return Ok(String::new());
        }
        [
            content,
            &content[0]["text"],
            &output["text"],
            &output["sentence"]["text"],
            &output["output"]["sentence"]["text"],
        ]
        .into_iter()
        .find_map(Value::as_str)
        .map(String::from)
        .ok_or(InvalidResponse)
    }
    pub(super) async fn recognize(
        &self,
        request: RecognitionRequest,
        events: &Events,
    ) -> Result<(), ProviderError> {
        if self.options.bailian_protocol == BailianProtocol::DashscopeRealtime {
            return self.paraformer(Some((request, events))).await;
        }
        if let Some(profile) = self.realtime_profile() {
            return profile.recognize(self, request, events).await;
        }
        if self.service == "volcengine" {
            return self.volcengine(request, Some(events)).await;
        }
        let pcm = media::collect(request.audio).await?;
        if self.role == Omni || self.service == "gemini" {
            let mut instruction =
                String::from("Transcribe this audio. Return only the transcript.");
            if let Some(tag) = request.language {
                instruction.push_str(&format!(" Language: {}.", tag.0));
            }
            if !request.vocabulary.is_empty() {
                instruction.push_str(&format!(" Vocabulary: {}.", request.vocabulary.join(", ")));
            }
            let message = ProviderMessage {
                role: MessageRole::User,
                content: vec![
                    ProviderContent::Text(instruction),
                    ProviderContent::Audio(pcm),
                ],
            };
            return self.generate(vec![message], None, events).await;
        }
        let chunk = 16_000
            * match self.service.as_str() {
                "deepseek" => 120,
                "xiaomi-mimo-asr" | "orcarouter" | "bailian" | "bailian-fun-asr-flash" => 180,
                _ => 600,
            };
        let chunk = self
            .options
            .chunk_ms
            .map(|ms| ms as usize * 16)
            .unwrap_or(chunk)
            .min(chunk);
        for (segment, data) in pcm.0.chunks(chunk).enumerate() {
            let text = self
                .transcribe(
                    data,
                    request.language.as_ref(),
                    &request.vocabulary,
                    Purpose::Recording,
                )
                .await?;
            events
                .send(ProviderEvent::Text(TextUpdate {
                    segment: segment as u32,
                    text,
                    status: TextStatus::Final,
                }))
                .await
                .map_err(|_| Cancelled)?;
        }
        events
            .send(ProviderEvent::Usage(ProviderUsage {
                cached_input_tokens: None,
                cache_write_tokens: None,
                input_tokens: None,
                output_tokens: None,
                input_audio: Some(Duration::from_secs_f64(pcm.0.len() as f64 / 16000.)),
                output_audio: None,
            }))
            .await
            .map_err(|_| Cancelled)
    }
}
