//! Adapter implementing `openless_core::asr::sherpa` traits over `crate::native`.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use openless_core::asr::sherpa::{
    SherpaOfflineRecognizer, SherpaOnlineRecognizer, SherpaOnlineStream,
};
use openless_core::SherpaModelFamily;

use crate::native::{OfflineRecognizer, OnlineRecognizer, OnlineStream};

impl SherpaOfflineRecognizer for OfflineRecognizer {
    fn decode_samples(&self, samples: &[f32], language_hint: Option<&str>) -> Result<String> {
        let stream = self.create_stream()?;
        if let Some(language) = language_hint.filter(|value| !value.is_empty()) {
            if stream.has_option("language") {
                stream.set_option("language", language);
            }
        }
        stream.accept_waveform(16_000, samples);
        self.decode(&stream);
        let result = stream
            .get_result()
            .ok_or_else(|| anyhow::anyhow!("sherpa-onnx returned no result"))?;
        Ok(result.text)
    }
}

impl SherpaOnlineStream for OnlineStream {
    fn accept_waveform(&self, sample_rate: i32, samples: &[f32]) {
        OnlineStream::accept_waveform(self, sample_rate, samples);
    }

    fn input_finished(&self) {
        OnlineStream::input_finished(self);
    }

    fn has_option(&self, key: &str) -> bool {
        OnlineStream::has_option(self, key)
    }

    fn set_option(&self, key: &str, value: &str) {
        OnlineStream::set_option(self, key, value);
    }
}

impl SherpaOnlineRecognizer for OnlineRecognizer {
    type Stream = OnlineStream;

    fn create_stream(self: &Arc<Self>) -> Result<Self::Stream> {
        OnlineRecognizer::create_stream(self)
    }

    fn is_ready(&self, stream: &Self::Stream) -> bool {
        OnlineRecognizer::is_ready(self, stream)
    }

    fn decode(&self, stream: &Self::Stream) {
        OnlineRecognizer::decode(self, stream);
    }

    fn get_result_text(&self, stream: &Self::Stream) -> Option<String> {
        OnlineRecognizer::get_result(self, stream).map(|result| result.text)
    }

    fn is_endpoint(&self, stream: &Self::Stream) -> bool {
        OnlineRecognizer::is_endpoint(self, stream)
    }

    fn reset(&self, stream: &Self::Stream) {
        OnlineRecognizer::reset(self, stream);
    }
}

pub fn create_offline_recognizer(
    family: SherpaModelFamily,
    dir: &Path,
) -> Result<OfflineRecognizer> {
    OfflineRecognizer::create(family, dir)
}

pub fn create_online_recognizer(
    family: SherpaModelFamily,
    dir: &Path,
) -> Result<OnlineRecognizer> {
    anyhow::ensure!(
        family == SherpaModelFamily::Zipformer,
        "Unsupported online ASR family"
    );
    OnlineRecognizer::create(dir)
}
