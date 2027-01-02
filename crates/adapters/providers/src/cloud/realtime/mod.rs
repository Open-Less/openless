mod receive;
mod upload;
use super::*;
use futures_util::{SinkExt, StreamExt};
use openless_values::LanguageTag;
use serde_json::{Value, json};
use tokio::time::timeout;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};
use url::Url;

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Profile {
    Xfyun,
    Tencent,
    QwenAsr,
    OpenAi,
    Dash,
    DashLegacy,
}

impl Profile {
    pub(super) fn for_service(service: &str) -> Option<Self> {
        Some(match service {
            "iflytek" | "xfyun" => Self::Xfyun,
            "tencent-cloud" => Self::Tencent,
            "bailian-qwen3-realtime" => Self::QwenAsr,
            "openai-realtime" => Self::OpenAi,
            "dashscope-realtime" => Self::Dash,
            "dashscope-realtime-legacy" => Self::DashLegacy,
            _ => return None,
        })
    }

    async fn connect(
        self,
        session: &Session,
        instructions: &str,
        language: Option<&LanguageTag>,
    ) -> Result<Socket, ProviderError> {
        let mut url = Url::parse(&session.target.endpoint).map_err(|_| InvalidConfiguration)?;
        let model = session.model()?;
        if let Some(auth) = &session.signature {
            url = auth.signed(url, model)?;
        } else {
            url.query_pairs_mut().append_pair("model", model);
        }
        let mut request = url.as_str().into_client_request().map_err(socket_error)?;
        request.headers_mut().extend(session.headers.clone());
        let config = WebSocketConfig::default()
            .max_frame_size(Some(LIMIT))
            .max_message_size(Some(LIMIT));
        let (mut socket, _) = timeout(
            Duration::from_secs(12),
            connect_async_with_config(request, Some(config), true),
        )
        .await
        .map_err(|_| Timeout)?
        .map_err(socket_error)?;
        let hello = receive::packet(socket.next().await)?.ok_or(AudioInterrupted)?;
        let mut config = match self {
            Self::Xfyun if hello["action"] == "started" => return Ok(socket),
            Self::Tencent if hello["code"] == 0 => return Ok(socket),
            Self::Xfyun | Self::Tencent => return Err(Authentication),
            _ if hello["type"] != "session.created" => return Err(InvalidResponse),
            Self::OpenAi => json!({
                "type":"realtime","output_modalities":["text"],"instructions":instructions,
                "audio":{"input":{"format":{"type":"audio/pcm","rate":24000},"turn_detection":null}}
            }),
            Self::QwenAsr => {
                let mut config = json!({"modalities":["text"],"input_audio_format":"pcm","sample_rate":16000,"turn_detection":null});
                if let Some(tag) = language {
                    config["input_audio_transcription"] =
                        json!({"language":tag.0.split('-').next()});
                }
                config
            }
            Self::Dash | Self::DashLegacy => {
                let mut config = json!({"modalities":["text"],"instructions":instructions,"turn_detection":null,"input_audio_transcription":null});
                if self == Self::DashLegacy {
                    config["input_audio_format"] = json!("pcm");
                } else {
                    config["audio"] =
                        json!({"input":{"format":{"type":"pcm","sample_rate":16000}}});
                }
                config
            }
        };
        let profile = session.options.realtime;
        if self == Self::OpenAi
            && !matches!(
                profile.reasoning_effort,
                RealtimeEffort::Auto | RealtimeEffort::Omit
            )
        {
            config["reasoning"] = json!({"effort":profile.reasoning_effort});
        }
        if self == Self::QwenAsr
            && let Some(v) = &session.options.vocabulary_id
        {
            config["input_audio_transcription"]["vocabulary_id"] = v.clone().into();
        }
        loop {
            socket
                .send(message(json!({"type":"session.update","session":config})))
                .await
                .map_err(socket_error)?;
            let packet = socket
                .next()
                .await
                .ok_or(AudioInterrupted)?
                .map_err(socket_error)?;
            // Only renegotiate an explicitly rejected effort before any user
            // content has been sent. A failed response is never replayed.
            if profile.reasoning_fallback
                && config.get("reasoning").is_some()
                && let Ok(event) = serde_json::from_slice::<Value>(&packet.clone().into_data())
                && event["type"] == "error"
                && matches!(
                    event["error"]["param"].as_str(),
                    Some("session.reasoning" | "session.reasoning.effort")
                )
                && matches!(
                    event["error"]["code"].as_str(),
                    Some("unknown_parameter" | "unsupported_value" | "invalid_value")
                )
            {
                config
                    .as_object_mut()
                    .ok_or(InvalidConfiguration)?
                    .remove("reasoning");
                continue;
            }
            let ack = receive::packet(Some(Ok(packet)))?.ok_or(AudioInterrupted)?;
            return if ack["type"] == "session.updated" {
                Ok(socket)
            } else {
                Err(InvalidResponse)
            };
        }
    }

    pub(super) async fn probe(self, session: &Session) -> Result<(), ProviderError> {
        let mut socket = timeout(Duration::from_secs(15), self.connect(session, "", None))
            .await
            .map_err(|_| Timeout)??;
        let _ = socket.close(None).await;
        Ok(())
    }

    pub(super) async fn recognize(
        self,
        session: &Session,
        request: RecognitionRequest,
        events: &Events,
    ) -> Result<(), ProviderError> {
        let mut instruction =
            String::from("Transcribe the spoken words. Return only the transcript.");
        if let Some(language) = &request.language {
            instruction.push_str(&format!(" Language: {}.", language.0));
        }
        if !request.vocabulary.is_empty() {
            instruction.push_str(&format!(" Vocabulary: {}.", request.vocabulary.join(", ")));
        }
        self.run(
            session,
            instruction,
            request.language,
            Some(request.audio),
            Vec::new(),
            events,
        )
        .await
    }

    pub(super) async fn generate(
        self,
        session: &Session,
        messages: Vec<ProviderMessage>,
        language: Option<LanguageTag>,
        events: &Events,
    ) -> Result<(), ProviderError> {
        if matches!(self, Self::Xfyun | Self::Tencent | Self::QwenAsr) {
            return Err(Unsupported);
        }
        let mut instructions = vec![];
        let mut items = vec![];
        let mut audio = None;
        if let Some(tag) = language {
            instructions.push(format!("Respond in {}.", tag.0));
        }
        for message in messages {
            let mut blocks = Vec::new();
            for part in message.content {
                match part {
                    ProviderContent::Text(text) if message.role == MessageRole::System => {
                        instructions.push(text)
                    }
                    ProviderContent::Text(text)
                        if matches!(self, Self::Dash | Self::DashLegacy) =>
                    {
                        // DashScope accepts context only in session instructions.
                        let role = if message.role == MessageRole::Assistant {
                            "assistant"
                        } else {
                            "user"
                        };
                        instructions.push(format!(
                            "Conversation context: {}",
                            json!({"role":role,"text":text})
                        ));
                    }
                    ProviderContent::Text(text) => {
                        let ty = if message.role == MessageRole::Assistant {
                            "output_text"
                        } else {
                            "input_text"
                        };
                        blocks.push(json!({"type":ty,"text":text}));
                    }
                    ProviderContent::Audio(pcm)
                        if audio.is_none() && message.role == MessageRole::User =>
                    {
                        audio = Some(RecognitionAudio::Complete(pcm))
                    }
                    _ => return Err(Unsupported),
                }
            }
            if !blocks.is_empty() {
                let role = if message.role == MessageRole::Assistant {
                    "assistant"
                } else {
                    "user"
                };
                items.push(json!({"type":"conversation.item.create","item":{"type":"message","role":role,"content":blocks}}));
            }
        }
        if audio.is_none() && items.is_empty() {
            return Err(if matches!(self, Self::Dash | Self::DashLegacy) {
                Unsupported
            } else {
                InvalidConfiguration
            });
        }
        self.run(session, instructions.join("\n"), None, audio, items, events)
            .await
    }

    async fn run(
        self,
        session: &Session,
        instructions: String,
        language: Option<LanguageTag>,
        audio: Option<RecognitionAudio>,
        items: Vec<Value>,
        events: &Events,
    ) -> Result<(), ProviderError> {
        let socket = timeout(
            Duration::from_secs(15),
            self.connect(session, &instructions, language.as_ref()),
        )
        .await
        .map_err(|_| Timeout)??;
        let (writer, mut reader) = socket.split();
        let mut upload = std::pin::pin!(self.upload(writer, items, audio));
        let mut completed = None;
        let mut reply = receive::Transcript::default();
        loop {
            // Keep the receive side live while capturing audio and respect consumer backpressure.
            let packet = tokio::select! {
                biased;
                done=&mut upload, if completed.is_none() => { completed=Some(done?);continue; }
                next=timeout(Duration::from_secs(if completed.is_some(){45}else{1900}),reader.next()) => next.map_err(|_|Timeout)?,
            };
            if matches!(packet, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                continue;
            }
            let packet = receive::packet(packet)?;
            if reply.accept(self, packet, events).await? {
                let samples = completed.ok_or(AudioInterrupted)?;
                return reply.finish(events, samples).await;
            }
        }
    }
}

fn message(mut event: Value) -> Message {
    event["event_id"] = uuid::Uuid::new_v4().to_string().into();
    Message::text(event.to_string())
}
