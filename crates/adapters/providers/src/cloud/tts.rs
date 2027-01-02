use super::*;
use futures_util::{SinkExt, StreamExt};
use openless_values::{AudioFrame, MonotonicTick, SequenceNo};
use serde_json::{Value, json};
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const SAMPLE_RATE: u32 = 24_000;

impl Session {
    pub(super) async fn synthesize(
        &self,
        text: String,
        voice: Option<String>,
        events: &Events,
    ) -> Result<(), ProviderError> {
        let voice = voice.as_deref().unwrap_or("stella");
        let base = self
            .target
            .endpoint
            .strip_prefix("https://")
            .ok_or(InvalidConfiguration)?;
        let mut request = format!("wss://{base}/tools/tts?voice_id={voice}&format=pcm")
            .into_client_request()
            .map_err(socket_error)?;
        request.headers_mut().insert(
            AUTHORIZATION,
            self.headers
                .get(AUTHORIZATION)
                .cloned()
                .ok_or(Authentication)?,
        );
        let (mut socket, _) = timeout(Duration::from_secs(15), connect_async(request))
            .await
            .map_err(|_| Timeout)?
            .map_err(socket_error)?;
        for data in [
            json!({"event":"text","text":text}),
            json!({"event":"finish_text"}),
        ] {
            timeout(
                Duration::from_secs(15),
                socket.send(Message::Text(data.to_string().into())),
            )
            .await
            .map_err(|_| Timeout)?
            .map_err(socket_error)?;
        }
        let mut sequence = 0;
        let mut count = 0u64;
        loop {
            let packet = timeout(Duration::from_secs(60), socket.next())
                .await
                .map_err(|_| Timeout)?
                .ok_or(AudioInterrupted)?
                .map_err(socket_error)?;
            match packet {
                Message::Binary(bytes) => {
                    if bytes.is_empty()
                        || !bytes.len().is_multiple_of(2)
                        || count + bytes.len() as u64 / 2 > 43_200_000
                    {
                        return Err(InvalidResponse);
                    }
                    let frame = AudioFrame {
                        sequence: SequenceNo(sequence),
                        timestamp: MonotonicTick(count * 1_000_000_000 / SAMPLE_RATE as u64),
                        channels: 1.try_into().unwrap(),
                        sample_rate: SAMPLE_RATE.try_into().unwrap(),
                        discontinuity: false,
                        samples: bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|s| i16::from_le_bytes(*s) as f32 / 32768.)
                            .collect(),
                    };
                    sequence += 1;
                    count += frame.samples.len() as u64;
                    events
                        .send(ProviderEvent::Audio(frame))
                        .await
                        .map_err(|_| Cancelled)?;
                }
                Message::Text(data) => {
                    evaluate(200, data.as_bytes(), None)?;
                    let event: Value = serde_json::from_str(&data).map_err(|_| InvalidResponse)?;
                    if event["event"] == "finish" {
                        if event["code"] != "success" || count == 0 {
                            return Err(InvalidResponse);
                        }
                        let duration = Duration::from_secs_f64(count as f64 / SAMPLE_RATE as f64);
                        return events
                            .send(ProviderEvent::Usage(ProviderUsage {
                                cached_input_tokens: None,
                                cache_write_tokens: None,
                                input_tokens: None,
                                output_tokens: None,
                                input_audio: None,
                                output_audio: Some(duration),
                            }))
                            .await
                            .map_err(|_| Cancelled);
                    }
                }
                Message::Close(_) => return Err(AudioInterrupted),
                _ => {}
            }
        }
    }
}
