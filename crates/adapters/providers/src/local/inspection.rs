use super::*;
use std::{
    future::poll_fn,
    time::{Duration, Instant},
};

const SAMPLE: &[u8] = include_bytes!("../../../../../shared/assets/local-asr-test.wav");
const EXPECTED: &str = "Hello. This is a test of the Voxtrail speech-to-text system.";

impl LocalModels {
    pub(super) async fn test_sample(
        &self,
        model: InstalledModel,
    ) -> Result<LocalModelTest, LocalModelError> {
        let mut sample = hound::WavReader::new(SAMPLE).map_err(|_| InvalidPackage)?;
        let spec = sample.spec();
        if spec.channels != 1 || spec.sample_rate != 16_000 || spec.bits_per_sample != 16 {
            return Err(InvalidPackage);
        }
        let pcm = sample
            .samples::<i16>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| InvalidPackage)?;
        let audio_ms = pcm.len() as u64 / 16;
        let started = Instant::now();
        let verified = self.verified(model.clone()).await?;
        self.0.engine.check(&verified)?;
        let backend = match verified.payload() {
            Payload::SherpaZipformer | Payload::SherpaQwen => "sherpa-onnx",
            Payload::Whisper => "whisper.cpp",
            Payload::TarBz2 { .. } => &self.0.package(&model.id)?.model.family,
        }
        .to_owned();
        let load_ms = started.elapsed().as_millis() as u64;
        let started = Instant::now();
        let transcribed_text = self
            .0
            .engine
            .transcribe(verified, NormalizedPcm(pcm), None, Vec::new())
            .await
            .map_err(|_| RuntimeUnavailable)?;
        let transcribe_ms = started.elapsed().as_millis() as u64;
        Ok(LocalModelTest {
            model,
            audio_ms,
            load_ms,
            transcribe_ms,
            backend,
            expected_text: EXPECTED.into(),
            transcribed_text,
        })
    }

    pub(super) async fn inspect_model(
        &self,
        model: LocalModelId,
    ) -> Result<LocalModelDetails, LocalModelError> {
        let package = self.0.package(&model)?;
        let repository = match package.payload {
            Payload::SherpaZipformer => {
                Some("csukuangfj/sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20")
            }
            Payload::Whisper => Some("ggerganov/whisper.cpp"),
            Payload::SherpaQwen => Some("k2-fsa/sherpa-onnx"),
            Payload::TarBz2 { .. } => None,
        };
        let installed = {
            let state = self.0.state.lock().map_err(|_| StorageUnavailable)?;
            state.installed.get(&model.0).map(|r| InstalledModel {
                id: model.clone(),
                generation: Generation(r.generation),
                location: LocationId(state.location),
            })
        };
        let mut files = Vec::new();
        if let Some(model) = installed {
            // Pin and verify every component before disclosing its relative name.
            let verified = self.verified(model).await?;
            for name in verified.files() {
                let meta = tokio::fs::symlink_metadata(verified.path().join(name))
                    .await
                    .map_err(storage)?;
                if !meta.is_file() {
                    return Err(IntegrityFailure);
                }
                files.push(LocalModelFile {
                    path: name.clone(),
                    size_bytes: meta.len(),
                });
            }
            files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        // Public metadata is optional. Its origin is fixed by the catalog, never
        // derived from a user-supplied mirror, directory, or downloaded manifest.
        let card = match (&package.payload, repository) {
            (Payload::Whisper | Payload::SherpaZipformer, Some(id)) => {
                tokio::time::timeout(Duration::from_secs(5), self.card(id))
                    .await
                    .ok()
                    .flatten()
            }
            _ => None,
        };
        Ok(LocalModelDetails {
            model,
            repository: repository.map(str::to_owned),
            card,
            files,
        })
    }
    async fn card(&self, repository: &str) -> Option<ModelCard> {
        #[derive(Deserialize)]
        struct Statistics {
            id: String,
            downloads: u64,
            likes: u64,
        }
        let info = self
            .public_file(format!("https://huggingface.co/api/models/{repository}"))
            .await?;
        let info: Statistics = serde_json::from_slice(&info).ok()?;
        if info.id != repository {
            return None;
        }
        let body = self
            .public_file(format!(
                "https://huggingface.co/{repository}/raw/main/README.md"
            ))
            .await?;
        let text = std::str::from_utf8(&body).ok()?;
        let content = text
            .strip_prefix("---\n")
            .and_then(|s| s.split_once("\n---\n"))
            .map_or(text, |(_, t)| t)
            .trim();
        if content.is_empty() {
            return None;
        }
        Some(ModelCard {
            description: content.chars().take(3600).collect(),
            downloads: info.downloads,
            likes: info.likes,
        })
    }
    async fn public_file(&self, url: String) -> Option<Vec<u8>> {
        let mut stream = self.0.downloads.fetch(url);
        let mut bytes = Vec::new();
        while let Some(chunk) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            let chunk = chunk.ok()?;
            if chunk.len() > 512 * 1024 - bytes.len() {
                return None;
            }
            bytes.extend(chunk);
        }
        Some(bytes)
    }
}
