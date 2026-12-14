//! Windows sherpa-onnx backend binding onto the shared `openless_core::asr::sherpa` runtime.

use std::path::Path;

use anyhow::Result;
pub use openless_core::asr::sherpa::SherpaTokenEmission;
use openless_core::asr::sherpa::{PrepareEngineFuture, SherpaNativeBackend};
use openless_core::SherpaModelFamily;
use openless_sherpa_engine::native::{OfflineRecognizer, OnlineRecognizer};

#[derive(Default)]
pub struct WindowsSherpaBackend;

impl SherpaNativeBackend for WindowsSherpaBackend {
    type Offline = OfflineRecognizer;
    type Online = OnlineRecognizer;

    fn is_available(&self) -> bool {
        true
    }

    fn prepare_engine(&self) -> PrepareEngineFuture {
        Box::pin(async { super::sherpa_engine::prepare().await })
    }

    fn create_offline(
        &self,
        _alias: &str,
        family: SherpaModelFamily,
        dir: &Path,
    ) -> Result<Self::Offline> {
        openless_sherpa_engine::backend::create_offline_recognizer(family, dir)
    }

    fn create_online(
        &self,
        _alias: &str,
        family: SherpaModelFamily,
        dir: &Path,
    ) -> Result<Self::Online> {
        openless_sherpa_engine::backend::create_online_recognizer(family, dir)
    }
}

pub type SherpaOnnxRuntime = openless_core::asr::sherpa::SherpaOnnxRuntime<WindowsSherpaBackend>;
#[allow(dead_code)]
pub type SherpaOnlineSession = openless_core::asr::sherpa::SherpaOnlineSession<OnlineRecognizer>;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn windows_runtime_reports_available_status() {
        let runtime = SherpaOnnxRuntime::new();
        let status = runtime.status_snapshot("sense-voice-small-zh").await;
        assert_eq!(status.provider_id, openless_core::asr::sherpa::PROVIDER_ID);
        assert_eq!(status.available, cfg!(local_asr_sherpa));
        assert!(!status.runtime_ready);
    }

    #[tokio::test]
    #[ignore = "requires explicit OPENLESS_SHERPA_TEST_MODEL_DIR and OPENLESS_SHERPA_TEST_WAV; never downloads"]
    async fn voice_activation_decodes_a_second_segment_after_eof() {
        super::super::sherpa_engine::prepare_in(crate::persistence::data_dir().unwrap(), false)
            .await
            .unwrap();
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
