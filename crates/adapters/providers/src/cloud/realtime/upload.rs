use super::*;
use crate::media::Input;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::stream::SplitSink;

type Writer = SplitSink<Socket, Message>;

async fn send(writer: &mut Writer, item: Message) -> Result<(), ProviderError> {
    timeout(Duration::from_secs(10), writer.send(item))
        .await
        .map_err(|_| Timeout)?
        .map_err(socket_error)
}

impl Profile {
    pub(super) async fn upload(
        self,
        mut writer: Writer,
        items: Vec<Value>,
        source: Option<RecognitionAudio>,
    ) -> Result<usize, ProviderError> {
        for item in items {
            send(&mut writer, message(item)).await?;
        }
        let mut total = 0;
        if let Some(source) = source {
            let mut input = Input::new(source);
            let size = match self {
                Self::Xfyun => 640,
                Self::Tencent => 3200,
                _ => 1600,
            };
            let mut frame = Vec::with_capacity(size);
            let mut due = tokio::time::Instant::now();
            while let Some(samples) = input.next().await? {
                let mut rest = samples.as_slice();
                total += rest.len();
                while !rest.is_empty() {
                    let (part, tail) = rest.split_at(rest.len().min(size - frame.len()));
                    frame.extend_from_slice(part);
                    rest = tail;
                    if frame.len() == size {
                        self.send_frame(&mut writer, &frame, &mut due).await?;
                        frame.clear();
                    }
                }
            }
            if !frame.is_empty() {
                self.send_frame(&mut writer, &frame, &mut due).await?;
            }
            match self {
                Self::Xfyun => {
                    return send(
                        &mut writer,
                        Message::Binary(br#"{"end":true}"#.to_vec().into()),
                    )
                    .await
                    .map(|_| total);
                }
                Self::Tencent => {
                    return send(&mut writer, Message::text(r#"{"type":"end"}"#))
                        .await
                        .map(|_| total);
                }
                _ => {
                    send(
                        &mut writer,
                        message(json!({"type":"input_audio_buffer.commit"})),
                    )
                    .await?
                }
            }
        }
        let finish = if self == Self::QwenAsr {
            "session.finish"
        } else {
            "response.create"
        };
        send(&mut writer, message(json!({"type":finish}))).await?;
        Ok(total)
    }

    async fn send_frame(
        self,
        writer: &mut Writer,
        frame: &[i16],
        due: &mut tokio::time::Instant,
    ) -> Result<(), ProviderError> {
        // The two binary speech endpoints reject uploads faster than wall-clock audio.
        if matches!(self, Self::Xfyun | Self::Tencent) {
            tokio::time::sleep_until(*due).await;
            *due =
                tokio::time::Instant::now() + Duration::from_secs_f64(frame.len() as f64 / 16000.);
            let bytes: Vec<u8> = frame
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect();
            return send(writer, Message::Binary(bytes.into())).await;
        }
        let bytes = if self == Self::OpenAi {
            // OpenAI expects 24 kHz. Each full 16 kHz packet spans an integral
            // number of output intervals. Interpolate at the 2/3 sample positions.
            let mut bytes = Vec::with_capacity(frame.len() * 3);
            for i in 0..(frame.len() * 3).div_ceil(2) {
                let position = i * 2;
                let (index, fraction) = (position / 3, (position % 3) as i32);
                let a = i32::from(frame[index]);
                let b = i32::from(*frame.get(index + 1).unwrap_or(&frame[index]));
                let value = ((a * (3 - fraction) + b * fraction) / 3) as i16;
                bytes.extend(value.to_le_bytes());
            }
            bytes
        } else {
            frame
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect()
        };
        send(
            writer,
            message(json!({"type":"input_audio_buffer.append","audio":STANDARD.encode(bytes)})),
        )
        .await
    }
}
