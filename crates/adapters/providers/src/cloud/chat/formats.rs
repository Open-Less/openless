use super::*;

#[derive(Default, Clone, Copy)]
pub(super) enum Format {
    #[default]
    Chat,
    Responses,
    Messages,
}

impl Format {
    pub(super) fn for_service(service: &str) -> Self {
        match service {
            "custom_messages" => Self::Messages,
            "custom_responses" | "codex_oauth" | "chatgpt_siwc" => Self::Responses,
            _ => Self::Chat,
        }
    }
    pub(super) fn apply_options(
        self,
        service: &str,
        options: &ProviderOptions,
        body: &mut Value,
    ) -> Result<(), ProviderError> {
        if let Some(max_tokens) = options.max_tokens {
            let key = match self {
                Self::Responses => "max_output_tokens",
                Self::Chat if service == "openai" => "max_completion_tokens",
                _ => "max_tokens",
            };
            body[key] = max_tokens.into();
        }
        if let Some(temperature) = &options.temperature {
            body["temperature"] = temperature
                .parse::<f64>()
                .map_err(|_| InvalidConfiguration)?
                .into();
        }
        if options.tier != ServiceTier::Standard {
            body["service_tier"] = match (options.tier, service) {
                (ServiceTier::Fast, "openai") => "priority".into(),
                _ => json!(options.tier),
            };
        }
        match (self, options.thinking) {
            (_, Thinking::Automatic) => (),
            (Self::Messages, Thinking::Budget(n)) => {
                body["thinking"] = json!({"type":"enabled","budget_tokens":n})
            }
            (Self::Messages, Thinking::Adaptive) => body["thinking"] = json!({"type":"adaptive"}),
            (Self::Messages, Thinking::Off) => body["thinking"] = json!({"type":"disabled"}),
            (Self::Messages, _) | (_, Thinking::Budget(_)) => return Err(InvalidConfiguration),
            (format, thinking) => {
                let effort = match thinking {
                    Thinking::Off => "none".into(),
                    Thinking::Adaptive => "medium".into(),
                    _ => json!(thinking),
                };
                if matches!(format, Self::Responses) {
                    body["reasoning"] = json!({"effort":effort});
                } else {
                    body["reasoning_effort"] = effort;
                }
            }
        }
        Ok(())
    }
    pub(super) fn path(self) -> &'static str {
        match self {
            Self::Chat => "/chat/completions",
            Self::Messages => "/messages",
            Self::Responses => "/responses",
        }
    }
    pub(super) fn request(
        self,
        service: &str,
        model: &str,
        messages: Vec<ProviderMessage>,
    ) -> Result<Value, ProviderError> {
        if matches!(self, Self::Chat) {
            let dashscope = service == "dashscope-omni";
            let messages = messages
                .into_iter()
                .map(|message| encode_message(message, dashscope))
                .collect::<Result<Vec<_>, _>>()?;
            let mut payload = json!({"model":model,"messages":messages,"stream":true,"stream_options":{"include_usage":true}});
            if dashscope {
                payload["modalities"] = json!(["text"]);
            }
            return Ok(payload);
        }
        let mut history = vec![];
        let mut instructions = vec![];
        for message in messages {
            let role = match message.role {
                MessageRole::System if matches!(self, Self::Messages) => {
                    for part in message.content {
                        let ProviderContent::Text(text) = part else {
                            return Err(Unsupported);
                        };
                        instructions.push(text);
                    }
                    continue;
                }
                MessageRole::System => "developer",
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
            };
            let mut content = vec![];
            for part in message.content {
                let block = match part {
                    ProviderContent::Text(text) => {
                        let kind = match self {
                            Self::Messages => "text",
                            _ if role == "assistant" => "output_text",
                            _ => "input_text",
                        };
                        json!({"type":kind,"text":text})
                    }
                    ProviderContent::Audio(_) => return Err(Unsupported),
                    ProviderContent::Attachment {
                        name,
                        media_type,
                        bytes,
                    } => {
                        if media_type.is_empty()
                            || !media_type
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"/.+-_".contains(&b))
                        {
                            return Err(InvalidConfiguration);
                        }
                        let data = STANDARD.encode(bytes);
                        let image = media_type.starts_with("image/");
                        if matches!(self, Self::Messages) {
                            let kind = if image {
                                "image"
                            } else if media_type == "application/pdf" {
                                "document"
                            } else {
                                return Err(Unsupported);
                            };
                            json!({"type":kind,"source":{"type":"base64","media_type":media_type,"data":data}})
                        } else if image {
                            json!({"type":"input_image","image_url":format!("data:{media_type};base64,{data}")})
                        } else {
                            json!({"type":"input_file","filename":name,"file_data":format!("data:{media_type};base64,{data}")})
                        }
                    }
                };
                content.push(block);
            }
            if content.is_empty() {
                return Err(InvalidConfiguration);
            }
            history.push(json!({"role":role,"content":content}));
        }
        if history.is_empty() {
            return Err(InvalidConfiguration);
        }
        Ok(if matches!(self, Self::Messages) {
            let mut payload =
                json!({"model":model,"stream":true,"messages":history,"max_tokens":4096});
            if !instructions.is_empty() {
                payload["system"] = instructions.join("\n").into();
            }
            payload
        } else {
            json!({"model":model,"stream":true,"store":false,"input":history})
        })
    }
}

impl Reply {
    fn account(&mut self, value: &Value) {
        if !value.is_object() {
            return;
        }
        let usage = self.usage.get_or_insert(ProviderUsage {
            cached_input_tokens: None,
            cache_write_tokens: None,
            input_tokens: None,
            output_tokens: None,
            input_audio: None,
            output_audio: None,
        });
        if let Some(n) = value["input_tokens_details"]["cached_tokens"]
            .as_u64()
            .or_else(|| value["cache_read_input_tokens"].as_u64())
        {
            usage.cached_input_tokens = Some(n);
        }
        if let Some(n) = value["cache_creation_input_tokens"].as_u64() {
            usage.cache_write_tokens = Some(n);
        }
        if let Some(n) = value["input_tokens"].as_u64() {
            // Messages reports non-cached tokens only. Other formats already
            // include cache hits in the total.
            usage.input_tokens = Some(if matches!(self.format, Format::Messages) {
                n.saturating_add(usage.cached_input_tokens.unwrap_or_default())
                    .saturating_add(usage.cache_write_tokens.unwrap_or_default())
            } else {
                n
            });
        }
        if let Some(n) = value["output_tokens"].as_u64() {
            usage.output_tokens = Some(n);
        }
    }

    pub(super) async fn native(
        &mut self,
        doc: Value,
        events: &Events,
    ) -> Result<bool, ProviderError> {
        let kind = doc["type"].as_str().unwrap_or("");
        let delta = match (self.format, kind) {
            (Format::Responses, "response.output_text.delta") => doc["delta"].as_str(),
            (Format::Messages, "content_block_delta") if doc["delta"]["type"] == "text_delta" => {
                doc["delta"]["text"].as_str()
            }
            (Format::Messages, "content_block_start") if doc["content_block"]["type"] == "text" => {
                doc["content_block"]["text"].as_str()
            }
            _ => None,
        };
        if let Some(delta) = delta.filter(|v| !v.is_empty()) {
            if self.text.len() + delta.len() > LIMIT {
                return Err(InvalidResponse);
            }
            self.text.push_str(delta);
            self.send(events, TextStatus::Provisional).await?;
        }
        match (self.format, kind) {
            (_, "error" | "response.failed" | "response.cancelled") => {
                return Err(InvalidResponse);
            }
            (Format::Responses, "response.completed" | "response.incomplete" | "response" | "") => {
                let response = doc.get("response").unwrap_or(&doc);
                let status = response["status"].as_str();
                let truncated = status == Some("incomplete")
                    || (kind == "response.incomplete" && status.is_none());
                if truncated {
                    // Some compatible providers omit details. Never publish filtered content.
                    let reason = &response["incomplete_details"]["reason"];
                    if !reason.is_null() && reason != "max_output_tokens" {
                        return Err(InvalidResponse);
                    }
                } else if status != Some("completed") {
                    return Err(InvalidResponse);
                }
                if self.text.is_empty() {
                    for message in response["output"].as_array().into_iter().flatten() {
                        for part in message["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|v| v["type"] == "output_text")
                        {
                            self.text
                                .push_str(part["text"].as_str().ok_or(InvalidResponse)?);
                        }
                    }
                }
                self.account(&response["usage"]);
                self.finished = true;
            }
            (Format::Messages, "message_start") => self.account(&doc["message"]["usage"]),
            (Format::Messages, "message_delta" | "message") => {
                self.account(&doc["usage"]);
                if let Some(reason) = doc["delta"]["stop_reason"]
                    .as_str()
                    .or_else(|| doc["stop_reason"].as_str())
                    && !matches!(reason, "end_turn" | "stop_sequence" | "max_tokens")
                {
                    return Err(InvalidResponse);
                }
                if kind == "message" {
                    for part in doc["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| v["type"] == "text")
                    {
                        self.text
                            .push_str(part["text"].as_str().ok_or(InvalidResponse)?);
                    }
                    self.finished = true;
                }
            }
            (Format::Messages, "message_stop") => self.finished = true,
            _ => (),
        }
        Ok(self.finished)
    }
}
