//! The wake recognizer consumes 16 kHz mono PCM in process. Each standby
//! period owns a fresh stream and an immutable installation generation.
use super::*;
use sherpa_onnx::{OnlineRecognizer, OnlineRecognizerConfig, OnlineStream};
use zeroize::Zeroizing;

struct Decoder {
    stream: OnlineStream,
    recognizer: OnlineRecognizer,
    _pin: SpeechModel,
}
impl Decoder {
    fn load(model: SpeechModel, endpoints: bool) -> Result<Self, LocalModelError> {
        if !model.zipformer_release() {
            return Err(IntegrityFailure);
        }
        let path = |name: &str| {
            model
                .path()
                .join(name)
                .to_str()
                .map(String::from)
                .ok_or(InvalidPackage)
        };
        let mut config = OnlineRecognizerConfig {
            enable_endpoint: endpoints,
            decoding_method: Some("greedy_search".into()),
            rule1_min_trailing_silence: 2.4,
            rule2_min_trailing_silence: 0.8,
            rule3_min_utterance_length: 20.0,
            ..Default::default()
        };
        let m = &mut config.model_config;
        m.num_threads = sherpa::inference_threads();
        m.provider = Some("cpu".into());
        m.tokens = Some(path("tokens.txt")?);
        m.transducer.encoder = Some(path("encoder-epoch-99-avg-1.int8.onnx")?);
        m.transducer.decoder = Some(path("decoder-epoch-99-avg-1.onnx")?);
        m.transducer.joiner = Some(path("joiner-epoch-99-avg-1.int8.onnx")?);
        let recognizer = OnlineRecognizer::create(&config).ok_or(RuntimeUnavailable)?;
        let stream = recognizer.create_stream();
        Ok(Self {
            recognizer,
            stream,
            _pin: model,
        })
    }
    fn decode_ready(&self) {
        while self.recognizer.is_ready(&self.stream) {
            self.recognizer.decode(&self.stream)
        }
    }
    fn push(&self, pcm: &[i16]) {
        let samples = Zeroizing::new(
            pcm.iter()
                .map(|s| f32::from(*s) / 32768.)
                .collect::<Vec<_>>(),
        );
        self.stream.accept_waveform(16000, &samples);
        self.decode_ready();
    }
    fn text(&self) -> Result<String, LocalModelError> {
        let result = self
            .recognizer
            .get_result(&self.stream)
            .ok_or(RuntimeUnavailable)?;
        Ok(result.text.trim().to_owned())
    }
}

struct Detector(Option<Decoder>);
impl WakeDetector for Detector {
    fn accept(
        &mut self,
        pcm: NormalizedPcm,
    ) -> BoxFuture<'_, Result<Option<String>, LocalModelError>> {
        let input = Zeroizing::new(pcm.0);
        Box::pin(async move {
            // Moving the stream into the one decode task makes cancellation
            // terminal for this detector and keeps inference off the UI thread.
            let decoder = self.0.take().ok_or(RuntimeUnavailable)?;
            let (decoder, result) = tokio::task::spawn_blocking(move || {
                let mut utterance = None;
                for block in input.chunks(1600) {
                    decoder.push(block);
                    if decoder.recognizer.is_endpoint(&decoder.stream) {
                        let text = decoder.text()?;
                        decoder.recognizer.reset(&decoder.stream);
                        if !text.is_empty() {
                            utterance = Some(text);
                            break;
                        }
                    }
                }
                Ok::<_, LocalModelError>((decoder, utterance))
            })
            .await
            .map_err(|_| RuntimeUnavailable)??;
            self.0 = Some(decoder);
            Ok(result)
        })
    }
}

pub(super) async fn wake(model: SpeechModel) -> Result<Box<dyn WakeDetector>, LocalModelError> {
    let decoder = tokio::task::spawn_blocking(move || Decoder::load(model, true))
        .await
        .map_err(|_| RuntimeUnavailable)??;
    Ok(Box::new(Detector(Some(decoder))))
}

pub(super) async fn transcribe(
    model: SpeechModel,
    pcm: NormalizedPcm,
) -> Result<String, ProviderError> {
    tokio::task::spawn_blocking(move || {
        let decoder = Decoder::load(model, false)?;
        for frame in pcm.0.chunks(1600) {
            decoder.push(frame)
        }
        decoder.stream.accept_waveform(16000, &[0f32; 8000]);
        decoder.stream.input_finished();
        decoder.decode_ready();
        decoder.text()
    })
    .await
    .map_err(|_| ProviderError::ServiceUnavailable)?
    .map_err(|_| ProviderError::ServiceUnavailable)
}
