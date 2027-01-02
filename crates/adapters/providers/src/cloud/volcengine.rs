use super::*;
use crate::media::Input;
use futures_util::{Sink, SinkExt, StreamExt};
use reqwest::header::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error, Message, client::IntoClientRequest},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pair {
    app_key: String,
    access_key: String,
    resource_id: Option<String>,
}
pub(super) fn credentials(raw: &[u8]) -> Result<HeaderMap, ProviderError> {
    let mut headers = HeaderMap::new();
    let mut resource = HeaderValue::from_static("volc.seedasr.sauc.duration");
    let raw = raw.trim_ascii();
    if raw.starts_with(b"{") {
        let pair: Pair = serde_json::from_slice(raw).map_err(|_| Authentication)?;
        headers.insert("x-api-app-key", sensitive(pair.app_key.as_bytes())?);
        headers.insert("x-api-access-key", sensitive(pair.access_key.as_bytes())?);
        if let Some(id) = pair.resource_id.filter(|s| !s.trim().is_empty()) {
            resource = sensitive(id.as_bytes())?;
        }
    } else {
        headers.insert("x-api-key", sensitive(raw)?);
    }
    headers.insert("x-api-resource-id", resource);
    headers.insert("x-api-sequence", HeaderValue::from_static("-1"));
    Ok(headers)
}

fn configuration(uid: &str, words: &[String], options: &ProviderOptions) -> (Value, Vec<String>) {
    let mut settings = json!({"model_name":"bigmodel","enable_itn":true,"enable_punc":true,"show_utterances":true});
    if options.enable_ddc {
        settings["enable_ddc"] = true.into();
    }
    if options.enable_nonstream {
        settings["enable_nonstream"] = true.into();
    }
    if let Some(itn) = options.enable_itn {
        settings["enable_itn"] = itn.into();
    }
    let mut unique = std::collections::HashSet::new();
    let hints: Vec<_> = words
        .iter()
        .map(|w| w.trim())
        .filter(|w| !w.is_empty() && unique.insert(w.to_ascii_lowercase()))
        .take(80)
        .map(str::to_owned)
        .collect();
    if !hints.is_empty() {
        let words = hints
            .iter()
            .map(|word| json!({"word":word}))
            .collect::<Vec<_>>();
        settings["context"] = Value::String(json!({"hotwords":words}).to_string());
    }
    (
        json!({"user":{"uid":uid},"audio":{"format":"pcm","rate":16000,"bits":16,"channel":1,"codec":"raw"},"request":settings}),
        hints,
    )
}

/// SAUC v1 uses big-endian metadata and little-endian PCM. The client
/// requests uncompressed replies. A negative sequence closes the input.
async fn send(
    out: &mut (impl Sink<Message, Error = Error> + Unpin),
    seq: i32,
    data: &[u8],
) -> Result<(), ProviderError> {
    let mut packet = match seq {
        1 => vec![0x11, 0x11, 0x10, 0],
        n if n < 0 => vec![0x11, 0x23, 0, 0],
        _ => vec![0x11, 0x21, 0, 0],
    };
    packet.extend_from_slice(&seq.to_be_bytes());
    packet.extend_from_slice(
        &u32::try_from(data.len())
            .map_err(|_| InvalidConfiguration)?
            .to_be_bytes(),
    );
    packet.extend_from_slice(data);
    timeout(
        Duration::from_secs(5),
        out.send(Message::Binary(packet.into())),
    )
    .await
    .map_err(|_| Timeout)?
    .map_err(socket_error)
}

async fn upload(
    mut out: impl Sink<Message, Error = Error> + Unpin,
    audio: RecognitionAudio,
) -> Result<usize, ProviderError> {
    let mut input = Input::new(audio);
    let mut seq = 2;
    let mut count = 0;
    let mut packet = Vec::with_capacity(6400);
    while let Some(chunk) = input.next().await? {
        count += chunk.len();
        for sample in chunk {
            packet.extend_from_slice(&sample.to_le_bytes());
            if packet.len() == 6400 {
                send(&mut out, seq, &packet).await?;
                seq += 1;
                packet.clear();
            }
        }
    }
    if !packet.is_empty() {
        send(&mut out, seq, &packet).await?;
        seq += 1;
    }
    send(&mut out, -seq, &[]).await?;
    Ok(count)
}

fn number(data: &mut &[u8]) -> Result<u32, ProviderError> {
    let (value, rest) = data.split_first_chunk::<4>().ok_or(InvalidResponse)?;
    *data = rest;
    Ok(u32::from_be_bytes(*value))
}

fn decode(bytes: &[u8]) -> Result<(Option<String>, bool), ProviderError> {
    let [version, kind, format, _, ..] = *bytes else {
        return Err(InvalidResponse);
    };
    if version >> 4 != 1 || version & 15 == 0 || format & 15 != 0 {
        return Err(InvalidResponse);
    }
    let mut payload = bytes
        .get(usize::from(version & 15) * 4..)
        .ok_or(InvalidResponse)?;
    if kind == 0x94 {
        return Ok((None, number(&mut payload)? == 152));
    }
    let flags = kind & 15;
    if flags > 3 {
        return Err(InvalidResponse);
    }
    let seq = if flags & 1 != 0 {
        number(&mut payload)? as i32
    } else {
        0
    };
    let error = match kind >> 4 {
        0x9 => None,
        0xf => Some(number(&mut payload)?),
        _ => return Err(InvalidResponse),
    };
    let size = number(&mut payload)? as usize;
    if size > LIMIT || size != payload.len() {
        return Err(InvalidResponse);
    }
    if let Some(code) = error {
        if code == 45000081 {
            return Err(Timeout);
        }
        return Err(evaluate(500, payload, None)
            .err()
            .unwrap_or(ServiceUnavailable));
    }
    let doc: Value = serde_json::from_slice(payload).map_err(|_| InvalidResponse)?;
    let result = doc.get("result").unwrap_or(&doc);
    let result = result.get(0).unwrap_or(result);
    let text = result
        .get("text")
        .map(|value| value.as_str().map(String::from).ok_or(InvalidResponse))
        .transpose()?;
    Ok((text, flags & 2 != 0 || seq < 0))
}

impl Session {
    pub(super) async fn volcengine(
        &self,
        request: RecognitionRequest,
        events: Option<&Events>,
    ) -> Result<(), ProviderError> {
        let mut handshake = self
            .target
            .endpoint
            .as_str()
            .into_client_request()
            .map_err(socket_error)?;
        let id = Uuid::new_v4().to_string();
        let headers = handshake.headers_mut();
        headers.extend(self.headers.clone());
        headers.insert("x-api-connect-id", sensitive(id.as_bytes())?);
        headers.insert(
            "x-api-request-id",
            sensitive(Uuid::new_v4().to_string().as_bytes())?,
        );
        let (mut socket, _) = timeout(Duration::from_secs(5), connect_async(handshake))
            .await
            .map_err(|_| Timeout)?
            .map_err(socket_error)?;
        let (settings, sent) = configuration(&id, &request.vocabulary, &self.options);
        let generation = self.trace.current();
        send(&mut socket, 1, settings.to_string().as_bytes()).await?;
        if events.is_some() {
            self.trace
                .record(generation, &self.service, request.vocabulary.len(), &sent)
        }
        let (out, mut replies) = socket.split();
        let mut writing = std::pin::pin!(upload(out, request.audio));
        let mut samples = None;
        let mut last = None;
        loop {
            // Keep reading provisional results while live PCM is pending.
            let packet = tokio::select! {
                biased;
                sent = &mut writing, if samples.is_none() => {
                    samples = Some(sent?);
                    continue;
                }
                read = timeout(Duration::from_secs(12), replies.next()) => {
                    read.map_err(|_| Timeout)?.ok_or(AudioInterrupted)?.map_err(socket_error)?
                }
            };
            let data = match packet {
                Message::Binary(bytes) => bytes,
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(_) => return Err(AudioInterrupted),
                _ => return Err(InvalidResponse),
            };
            let (text, done) = decode(&data)?;
            if let Some(text) = text {
                last = Some(text);
            } else if !done {
                continue;
            }
            if done && samples.is_none() {
                return Err(AudioInterrupted);
            }
            if let Some(events) = events {
                let status = if done {
                    TextStatus::Final
                } else {
                    TextStatus::Provisional
                };
                let text = last.clone().ok_or(InvalidResponse)?;
                events
                    .send(ProviderEvent::Text(TextUpdate {
                        segment: 0,
                        text,
                        status,
                    }))
                    .await
                    .map_err(|_| Cancelled)?;
            }
            if done {
                if let (Some(events), Some(samples)) = (events, samples) {
                    let usage = ProviderUsage {
                        cached_input_tokens: None,
                        cache_write_tokens: None,
                        input_audio: Some(Duration::from_secs_f64(samples as f64 / 16000.)),
                        input_tokens: None,
                        output_tokens: None,
                        output_audio: None,
                    };
                    events
                        .send(ProviderEvent::Usage(usage))
                        .await
                        .map_err(|_| Cancelled)?;
                }
                return Ok(());
            }
        }
    }
}
