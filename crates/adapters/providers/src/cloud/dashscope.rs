//! The DashScope task protocol is distinct from Qwen's realtime session API.
mod file;
use super::*;
use crate::media::Input;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};
use uuid::Uuid;

fn event(message: Message, id: &str) -> Result<Value, ProviderError> {
    let bytes = message.into_data();
    let event: Value = serde_json::from_slice(&bytes).map_err(|_| InvalidResponse)?;
    if event["header"]["task_id"] != id {
        return Err(InvalidResponse);
    }
    if event["header"]["event"] == "task-failed" {
        return Err(evaluate(400, &bytes, None).err().unwrap_or(InvalidResponse));
    }
    Ok(event)
}

impl Session {
    pub(super) async fn paraformer(
        &self,
        input: Option<(RecognitionRequest, &Events)>,
    ) -> Result<(), ProviderError> {
        let mut request = self
            .target
            .endpoint
            .as_str()
            .into_client_request()
            .map_err(socket_error)?;
        request.headers_mut().extend(self.headers.clone());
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
        let id = Uuid::new_v4().simple().to_string();
        let mut parameters = json!({"format":"pcm","sample_rate":16000});
        if let Some(v) = &self.options.vocabulary_id {
            parameters["vocabulary_id"] = v.clone().into();
        }
        if let Some(tag) = input.as_ref().and_then(|(req, _)| req.language.as_ref()) {
            parameters["language_hints"] = json!([tag.0.split('-').next().unwrap_or_default()]);
        }
        let command =
            |action: &str, payload: Value| {
                Message::text(json!({
            "header":{"action":action,"task_id":id,"streaming":"duplex"},"payload":payload,
        }).to_string())
            };
        let begin = command(
            "run-task",
            json!({"task_group":"audio","task":"asr","function":"recognition",
            "model":self.model()?,"parameters":parameters,"input":{}}),
        );
        socket.send(begin).await.map_err(socket_error)?;
        let ack = timeout(Duration::from_secs(12), socket.next())
            .await
            .map_err(|_| Timeout)?
            .ok_or(AudioInterrupted)?
            .map_err(socket_error)?;
        if event(ack, &id)?["header"]["event"] != "task-started" {
            return Err(InvalidResponse);
        }
        let finish = command("finish-task", json!({"input":{}}));
        let Some((request, events)) = input else {
            socket.send(finish).await.map_err(socket_error)?;
            return Ok(());
        };
        let (mut writer, mut reader) = socket.split();
        let mut source = Input::new(request.audio);
        let send = async {
            let mut samples = 0usize;
            while let Some(pcm) = source.next().await? {
                samples += pcm.len();
                for part in pcm.chunks(1600) {
                    let bytes: Vec<_> = part.iter().flat_map(|v| v.to_le_bytes()).collect();
                    timeout(
                        Duration::from_secs(8),
                        writer.send(Message::Binary(bytes.into())),
                    )
                    .await
                    .map_err(|_| Timeout)?
                    .map_err(socket_error)?;
                }
            }
            writer.send(finish).await.map_err(socket_error)?;
            Ok::<_, ProviderError>(samples)
        };
        tokio::pin!(send);
        let mut samples = None;
        let mut stable = String::new();
        let mut incomplete = false;
        loop {
            let next = tokio::select! {
                biased;
                count=&mut send, if samples.is_none()=>{samples=Some(count?);continue;}
                frame=timeout(Duration::from_secs(if samples.is_some(){45}else{1900}),reader.next())=>frame.map_err(|_|Timeout)?.ok_or(AudioInterrupted)?.map_err(socket_error)?,
            };
            if matches!(next, Message::Ping(_) | Message::Pong(_)) {
                continue;
            }
            let doc = event(next, &id)?;
            match doc["header"]["event"].as_str() {
                Some("result-generated") => {
                    let sentence = &doc["payload"]["output"]["sentence"];
                    if sentence["heartbeat"] == true {
                        continue;
                    }
                    let text = sentence["text"].as_str().ok_or(InvalidResponse)?;
                    if stable.len() + text.len() > LIMIT {
                        return Err(InvalidResponse);
                    }
                    let full = format!("{stable}{text}");
                    incomplete = sentence["sentence_end"] != true;
                    if !incomplete {
                        stable.push_str(text)
                    }
                    if !full.is_empty() {
                        events
                            .send(ProviderEvent::Text(TextUpdate {
                                segment: 0,
                                status: TextStatus::Provisional,
                                text: full,
                            }))
                            .await
                            .map_err(|_| Cancelled)?;
                    }
                }
                Some("task-finished") => {
                    let samples = samples.ok_or(AudioInterrupted)?;
                    if incomplete || stable.trim().is_empty() {
                        return Err(InvalidResponse);
                    }
                    events
                        .send(ProviderEvent::Text(TextUpdate {
                            segment: 0,
                            status: TextStatus::Final,
                            text: stable,
                        }))
                        .await
                        .map_err(|_| Cancelled)?;
                    return events
                        .send(ProviderEvent::Usage(ProviderUsage {
                            cached_input_tokens: None,
                            cache_write_tokens: None,
                            input_tokens: None,
                            output_tokens: None,
                            output_audio: None,
                            input_audio: Some(Duration::from_secs_f64(samples as f64 / 16000.)),
                        }))
                        .await
                        .map_err(|_| Cancelled);
                }
                _ => return Err(InvalidResponse),
            }
        }
    }
}
