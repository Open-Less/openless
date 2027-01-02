use openless_providers_contract::{
    ProviderError::{self, *},
    RecognitionAudio,
};
use openless_values::NormalizedPcm;
use std::future::poll_fn;

const MAX_SAMPLES: usize = 16_000 * 60 * 30;
pub struct Input {
    source: RecognitionAudio,
    previous: Option<u64>,
    samples: usize,
}

impl Input {
    pub fn new(source: RecognitionAudio) -> Self {
        Self {
            source,
            previous: None,
            samples: 0,
        }
    }

    pub async fn next(&mut self) -> Result<Option<Vec<i16>>, ProviderError> {
        let chunk = match &mut self.source {
            RecognitionAudio::Complete(pcm) if !pcm.0.is_empty() => {
                Some(std::mem::take(&mut pcm.0))
            }
            RecognitionAudio::Complete(_) => None,
            RecognitionAudio::Live(stream) => match poll_fn(|cx| stream.as_mut().poll_next(cx))
                .await
                .transpose()?
            {
                None => None,
                Some(frame) => {
                    if frame.discontinuity
                        || frame.sample_rate.get() != 16_000
                        || frame.channels.get() != 1
                        || self
                            .previous
                            .is_some_and(|seq| seq.checked_add(1) != Some(frame.sequence.0))
                        || frame.samples.len() > MAX_SAMPLES - self.samples
                        || frame.samples.iter().any(|s| !s.is_finite())
                    {
                        return Err(AudioInterrupted);
                    }
                    self.previous = Some(frame.sequence.0);
                    Some(
                        frame
                            .samples
                            .into_iter()
                            .map(|s| (s.clamp(-1., 1.) * 32768.).round() as i16)
                            .collect(),
                    )
                }
            },
        };
        if let Some(samples) = &chunk {
            self.samples += samples.len();
            if self.samples > MAX_SAMPLES {
                return Err(AudioInterrupted);
            }
        } else if self.samples == 0 {
            return Err(AudioInterrupted);
        }
        Ok(chunk)
    }
}
pub async fn collect(audio: RecognitionAudio) -> Result<NormalizedPcm, ProviderError> {
    let mut input = Input::new(audio);
    let mut pcm = Vec::new();
    while let Some(chunk) = input.next().await? {
        if pcm.is_empty() {
            pcm = chunk;
        } else {
            pcm.extend(chunk);
        }
    }
    Ok(NormalizedPcm(pcm))
}

pub fn wav(samples: &[i16]) -> Vec<u8> {
    let bytes = (samples.len() * 2) as u32;
    let mut data = Vec::with_capacity(bytes as usize + 44);
    data.extend(b"RIFF");
    data.extend((bytes + 36).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(16000u32.to_le_bytes());
    data.extend(32000u32.to_le_bytes());
    data.extend(2u16.to_le_bytes());
    data.extend(16u16.to_le_bytes());
    data.extend(b"data");
    data.extend(bytes.to_le_bytes());
    data.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    data
}
