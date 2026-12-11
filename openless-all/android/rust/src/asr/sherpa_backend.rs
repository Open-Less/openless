//! Android Sherpa-ONNX backend binding onto `openless_core::asr::sherpa`.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use openless_core::asr::sherpa::{
    SherpaNativeBackend, SherpaOfflineRecognizer, SherpaOnlineRecognizer, SherpaOnlineStream,
};
pub use openless_core::asr::sherpa::SherpaTokenEmission;
use openless_core::SherpaModelFamily;

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
mod native {
    use super::*;
    use sherpa_onnx::{
        OfflineParaformerModelConfig, OfflineQwen3ASRModelConfig, OfflineRecognizer,
        OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, OfflineWhisperModelConfig,
        OnlineRecognizer, OnlineRecognizerConfig, OnlineStream,
    };

    const QWEN3_ASR_MAX_NEW_TOKENS: i32 = 256;

    pub struct AndroidOfflineRecognizer(OfflineRecognizer);
    pub struct AndroidOnlineStream(OnlineStream);
    pub struct AndroidOnlineRecognizer(OnlineRecognizer);

    #[derive(Default)]
    pub struct AndroidSherpaBackend;

    impl SherpaOfflineRecognizer for AndroidOfflineRecognizer {
        fn decode_samples(&self, samples: &[f32], language_hint: Option<&str>) -> Result<String> {
            let stream = self.0.create_stream();
            if let Some(language) = language_hint.filter(|value| !value.is_empty()) {
                if stream.has_option("language") {
                    stream.set_option("language", language);
                }
            }
            stream.accept_waveform(16_000, samples);
            self.0.decode(&stream);
            let result = stream
                .get_result()
                .ok_or_else(|| anyhow::anyhow!("sherpa-onnx returned no result"))?;
            Ok(result.text)
        }
    }

    impl SherpaOnlineStream for AndroidOnlineStream {
        fn accept_waveform(&self, sample_rate: i32, samples: &[f32]) {
            self.0.accept_waveform(sample_rate, samples);
        }

        fn input_finished(&self) {
            self.0.input_finished();
        }

        fn has_option(&self, key: &str) -> bool {
            self.0.has_option(key)
        }

        fn set_option(&self, key: &str, value: &str) {
            self.0.set_option(key, value);
        }
    }

    impl SherpaOnlineRecognizer for AndroidOnlineRecognizer {
        type Stream = AndroidOnlineStream;

        fn create_stream(self: &Arc<Self>) -> Result<Self::Stream> {
            Ok(AndroidOnlineStream(self.0.create_stream()))
        }

        fn is_ready(&self, stream: &Self::Stream) -> bool {
            self.0.is_ready(&stream.0)
        }

        fn decode(&self, stream: &Self::Stream) {
            self.0.decode(&stream.0);
        }

        fn get_result_text(&self, stream: &Self::Stream) -> Option<String> {
            self.0.get_result(&stream.0).map(|result| result.text)
        }

        fn is_endpoint(&self, stream: &Self::Stream) -> bool {
            self.0.is_endpoint(&stream.0)
        }

        fn reset(&self, stream: &Self::Stream) {
            self.0.reset(&stream.0);
        }
    }

    fn path_to_string(path: &Path) -> Result<String> {
        Ok(path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("path is not valid UTF-8: {}", path.display()))?
            .to_string())
    }

    impl SherpaNativeBackend for AndroidSherpaBackend {
        type Offline = AndroidOfflineRecognizer;
        type Online = AndroidOnlineRecognizer;

        fn is_available(&self) -> bool {
            true
        }

        fn create_offline(
            &self,
            alias: &str,
            family: SherpaModelFamily,
            dir: &Path,
        ) -> Result<Self::Offline> {
            let mut config = OfflineRecognizerConfig::default();
            config.model_config.num_threads = std::thread::available_parallelism()
                .map(|n| n.get().clamp(1, 4) as i32)
                .unwrap_or(2);
            config.model_config.provider = Some("cpu".into());
            match family {
                SherpaModelFamily::SenseVoice => {
                    config.model_config.tokens = Some(path_to_string(&dir.join("tokens.txt"))?);
                    config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
                        model: Some(path_to_string(&dir.join("model.int8.onnx"))?),
                        language: Some("auto".into()),
                        use_itn: true,
                    };
                }
                SherpaModelFamily::Paraformer => {
                    config.model_config.tokens = Some(path_to_string(&dir.join("tokens.txt"))?);
                    config.model_config.paraformer = OfflineParaformerModelConfig {
                        model: Some(path_to_string(&dir.join("model.int8.onnx"))?),
                    };
                }
                SherpaModelFamily::Whisper => {
                    config.model_config.tokens = Some(path_to_string(&dir.join("tokens.txt"))?);
                    config.model_config.whisper = OfflineWhisperModelConfig {
                        encoder: Some(path_to_string(&dir.join("encoder.int8.onnx"))?),
                        decoder: Some(path_to_string(&dir.join("decoder.int8.onnx"))?),
                        language: Some("auto".into()),
                        task: Some("transcribe".into()),
                        tail_paddings: 0,
                        enable_token_timestamps: false,
                        enable_segment_timestamps: false,
                    };
                }
                SherpaModelFamily::Qwen3Asr => {
                    config.model_config.qwen3_asr = OfflineQwen3ASRModelConfig {
                        conv_frontend: Some(path_to_string(&dir.join("conv_frontend.onnx"))?),
                        encoder: Some(path_to_string(&dir.join("encoder.int8.onnx"))?),
                        decoder: Some(path_to_string(&dir.join("decoder.int8.onnx"))?),
                        tokenizer: Some(path_to_string(&dir.join("tokenizer"))?),
                        max_new_tokens: QWEN3_ASR_MAX_NEW_TOKENS,
                        ..Default::default()
                    };
                    config.model_config.num_threads = 3;
                }
                SherpaModelFamily::Zipformer => {
                    anyhow::bail!("zipformer is not supported by offline batch M2")
                }
            }
            log::info!(
                "[sherpa-asr] create offline recognizer model={} threads={}",
                alias,
                config.model_config.num_threads
            );
            OfflineRecognizer::create(&config)
                .map(AndroidOfflineRecognizer)
                .ok_or_else(|| anyhow::anyhow!("create sherpa-onnx offline recognizer failed"))
        }

        fn create_online(
            &self,
            _alias: &str,
            family: SherpaModelFamily,
            dir: &Path,
        ) -> Result<Self::Online> {
            let mut config = OnlineRecognizerConfig::default();
            config.model_config.num_threads = std::thread::available_parallelism()
                .map(|n| n.get().clamp(1, 4) as i32)
                .unwrap_or(2);
            config.model_config.provider = Some("cpu".into());
            config.enable_endpoint = true;
            config.rule1_min_trailing_silence = 2.4;
            config.rule2_min_trailing_silence = 1.2;
            config.rule3_min_utterance_length = 20.0;
            config.decoding_method = Some("greedy_search".into());
            match family {
                SherpaModelFamily::Zipformer => {
                    config.model_config.tokens = Some(path_to_string(&dir.join("tokens.txt"))?);
                    config.model_config.transducer.encoder = Some(path_to_string(
                        &dir.join("encoder-epoch-99-avg-1.int8.onnx"),
                    )?);
                    config.model_config.transducer.decoder =
                        Some(path_to_string(&dir.join("decoder-epoch-99-avg-1.onnx"))?);
                    config.model_config.transducer.joiner = Some(path_to_string(
                        &dir.join("joiner-epoch-99-avg-1.int8.onnx"),
                    )?);
                }
                other => {
                    anyhow::bail!("sherpa-onnx family {other:?} is not supported by online ASR")
                }
            }
            OnlineRecognizer::create(&config)
                .map(AndroidOnlineRecognizer)
                .ok_or_else(|| anyhow::anyhow!("create sherpa-onnx online recognizer failed"))
        }
    }
}

#[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
mod native {
    use super::*;

    pub struct AndroidOfflineRecognizer;
    pub struct AndroidOnlineStream;
    pub struct AndroidOnlineRecognizer;

    #[derive(Default)]
    pub struct AndroidSherpaBackend;

    impl SherpaOfflineRecognizer for AndroidOfflineRecognizer {
        fn decode_samples(&self, _samples: &[f32], _language_hint: Option<&str>) -> Result<String> {
            anyhow::bail!("Sherpa inference requires arm64 Android")
        }
    }

    impl SherpaOnlineStream for AndroidOnlineStream {
        fn accept_waveform(&self, _sample_rate: i32, _samples: &[f32]) {}
        fn input_finished(&self) {}
    }

    impl SherpaOnlineRecognizer for AndroidOnlineRecognizer {
        type Stream = AndroidOnlineStream;

        fn create_stream(self: &Arc<Self>) -> Result<Self::Stream> {
            anyhow::bail!("Sherpa inference requires arm64 Android")
        }

        fn is_ready(&self, _stream: &Self::Stream) -> bool {
            false
        }

        fn decode(&self, _stream: &Self::Stream) {}

        fn get_result_text(&self, _stream: &Self::Stream) -> Option<String> {
            None
        }

        fn is_endpoint(&self, _stream: &Self::Stream) -> bool {
            false
        }

        fn reset(&self, _stream: &Self::Stream) {}
    }

    impl SherpaNativeBackend for AndroidSherpaBackend {
        type Offline = AndroidOfflineRecognizer;
        type Online = AndroidOnlineRecognizer;

        fn is_available(&self) -> bool {
            false
        }

        fn create_offline(
            &self,
            _alias: &str,
            _family: SherpaModelFamily,
            _dir: &Path,
        ) -> Result<Self::Offline> {
            anyhow::bail!("Sherpa inference requires arm64 Android")
        }

        fn create_online(
            &self,
            _alias: &str,
            _family: SherpaModelFamily,
            _dir: &Path,
        ) -> Result<Self::Online> {
            anyhow::bail!("Sherpa inference requires arm64 Android")
        }
    }
}

pub use native::AndroidSherpaBackend;

pub type SherpaOnnxRuntime = openless_core::asr::sherpa::SherpaOnnxRuntime<AndroidSherpaBackend>;
pub type SherpaOnnxAsr = openless_core::asr::sherpa::SherpaOnnxAsr<AndroidSherpaBackend>;

#[cfg(all(test, target_os = "android", target_arch = "aarch64"))]
mod tests {
    use super::*;

    #[test]
    fn sherpa_onnx_crate_exposes_online_recognizer_api_for_streaming_phase() {
        let mut config = sherpa_onnx::OnlineRecognizerConfig::default();
        config.model_config.transducer.encoder = Some("encoder.onnx".into());
        config.model_config.transducer.decoder = Some("decoder.onnx".into());
        config.model_config.transducer.joiner = Some("joiner.onnx".into());
        config.model_config.tokens = Some("tokens.txt".into());
        config.enable_endpoint = true;
        config.decoding_method = Some("greedy_search".into());

        assert_eq!(
            config.model_config.transducer.encoder.as_deref(),
            Some("encoder.onnx")
        );
        assert!(config.enable_endpoint);
        assert_eq!(config.decoding_method.as_deref(), Some("greedy_search"));
    }

    #[tokio::test]
    #[ignore = "requires explicit OPENLESS_SHERPA_TEST_MODEL_DIR and OPENLESS_SHERPA_TEST_WAV; never downloads"]
    async fn voice_activation_decodes_a_second_segment_after_eof() {
        let model_dir = std::env::var_os("OPENLESS_SHERPA_TEST_MODEL_DIR")
            .expect("explicit Zipformer test model directory");
        let wav_path = std::env::var_os("OPENLESS_SHERPA_TEST_WAV")
            .expect("explicit 16 kHz mono speech fixture");
        let wav = std::fs::read(wav_path).unwrap();
        let pcm = openless_core::audio::decode_dictation_wav(&wav).unwrap();
        assert!(!pcm.is_empty());
        let runtime = SherpaOnnxRuntime::new();
        let mut session = runtime
            .create_online_session("zipformer-bilingual-zh-en-streaming", Path::new(&model_dir))
            .await
            .unwrap();
        session
            .stream()
            .set_option("openless-test-segment", "first");
        for chunk in pcm.chunks(640) {
            session.accept_pcm_chunk(chunk, &|_| {}).unwrap();
        }
        session.flush_segment(&|_| {}).unwrap();
        let first = session.final_text();
        assert!(
            !first.is_empty(),
            "the fixture must contain recognizable speech"
        );
        assert!(
            !session.stream().has_option("openless-test-segment"),
            "EOF must replace the feature stream"
        );
        for chunk in pcm.chunks(640) {
            session.accept_pcm_chunk(chunk, &|_| {}).unwrap();
        }
        let result = session.finish(&|_| {}).unwrap();
        assert_eq!(result, format!("{first} {first}"));
    }
}
