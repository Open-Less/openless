use super::*;
use crate::media;
use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::process::Command;

/// A verified installation. Clones keep the catalog and generation alive
/// until the last native consumer has finished, even if its client detaches.
#[derive(Clone)]
pub struct SpeechModel(Arc<Installation>);

struct Installation {
    store: Arc<Store>,
    receipt: Receipt,
    payload: Payload,
    folder: PathBuf,
}
impl SpeechModel {
    pub fn path(&self) -> &Path {
        &self.0.folder
    }
    pub(super) fn files(&self) -> impl Iterator<Item = &String> {
        self.0.receipt.files.keys()
    }
    pub(super) fn payload(&self) -> &Payload {
        &self.0.payload
    }
    pub(super) fn zipformer_release(&self) -> bool {
        matches!(self.payload(), Payload::SherpaZipformer)
            && self.0.receipt.archive == Package::sherpa_zipformer().sha256
            && self.0.receipt.files == catalog::zipformer_checksums()
    }
    pub(super) fn qwen_release(&self) -> bool {
        self.0.receipt.archive == Package::sherpa_qwen().sha256
            && catalog::matches_qwen(&self.0.receipt.files)
    }
}

impl LocalModels {
    pub(super) async fn verified(
        &self,
        model: InstalledModel,
    ) -> Result<SpeechModel, LocalModelError> {
        let writer = self.0.writer.try_lock().map_err(|_| InUse)?;
        let receipt = self
            .0
            .state
            .lock()
            .map_err(|_| StorageUnavailable)?
            .check(&model)?
            .clone();
        let package = self.0.package(&model.id)?;
        if receipt.archive != package.sha256 {
            return Err(StaleGeneration);
        }
        let payload = package.payload.clone();
        if matches!(payload, Payload::SherpaQwen)
            && !catalog::QWEN_FILES
                .iter()
                .all(|(file, _)| receipt.files.contains_key(*file))
        {
            return Err(IntegrityFailure);
        }
        if matches!(payload, Payload::Whisper)
            && receipt.files.get("model.bin") != Some(&package.sha256)
        {
            return Err(IntegrityFailure);
        }
        let folder = self.0.folder(model.location.0, receipt.generation)?;
        drop(writer);
        let (folder, receipt) = tokio::task::spawn_blocking(move || {
            package::verify(&folder, &receipt.files, None)?;
            Ok::<_, LocalModelError>((folder, receipt))
        })
        .await
        .map_err(|_| RuntimeUnavailable)??;
        Ok(SpeechModel(Arc::new(Installation {
            store: self.0.clone(),
            receipt,
            payload,
            folder,
        })))
    }
}

impl LocalAsrRuntime for LocalModels {
    fn acquire_wake(&self) -> BoxFuture<'_, Result<Box<dyn WakeDetector>, LocalModelError>> {
        Box::pin(async move {
            let installed = {
                let index = self.0.state.lock().map_err(|_| StorageUnavailable)?;
                let receipt = index.installed.get(WAKE_MODEL_ID).ok_or(NotFound)?;
                InstalledModel {
                    id: LocalModelId(WAKE_MODEL_ID.into()),
                    generation: Generation(receipt.generation),
                    location: LocationId(index.location),
                }
            };
            let verified = self.verified(installed).await?;
            // Wake input never reaches the optional CLI or generic engine.
            zipformer::wake(verified).await
        })
    }
    fn acquire(
        &self,
        model: InstalledModel,
    ) -> BoxFuture<'_, Result<Box<dyn RuntimeLease>, LocalModelError>> {
        Box::pin(async move {
            let model = self.verified(model).await?;
            self.0.engine.check(&model)?;
            Ok(Box::new(model) as Box<dyn RuntimeLease>)
        })
    }
}

struct Recognition {
    _model: SpeechModel,
    work: Option<BoxFuture<'static, Result<TextUpdate, ProviderError>>>,
}
impl Stream for Recognition {
    type Item = Result<TextUpdate, ProviderError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(work) = self.work.as_mut() else {
            return Poll::Ready(None);
        };
        let result = std::task::ready!(work.as_mut().poll(cx));
        self.work = None;
        Poll::Ready(Some(result))
    }
}
impl RuntimeLease for SpeechModel {
    fn recognize(
        &self,
        request: RecognitionRequest,
    ) -> BoxStream<'static, Result<TextUpdate, ProviderError>> {
        let engine = self.0.store.engine.clone();
        let model = self.clone();
        Box::pin(Recognition {
            _model: self.clone(),
            work: Some(Box::pin(async move {
                let audio = media::collect(request.audio).await?;
                let text = engine
                    .transcribe(model, audio, request.language, request.vocabulary)
                    .await?;
                Ok(TextUpdate {
                    segment: 0,
                    text,
                    status: TextStatus::Final,
                })
            })),
        })
    }
}

/// A host-supplied whisper.cpp executable and a manifest containing model.bin.
/// Recognition uses a private temporary recording and no command shell.
pub struct WhisperCli {
    executable: PathBuf,
    scratch: PathBuf,
}
impl WhisperCli {
    pub fn new(executable: PathBuf, scratch: PathBuf) -> Result<Self, LocalModelError> {
        if !executable.is_absolute() || !executable.is_file() {
            return Err(RuntimeUnavailable);
        }
        Ok(Self {
            executable,
            scratch,
        })
    }
}
impl SpeechEngine for WhisperCli {
    fn transcribe(
        &self,
        model: SpeechModel,
        pcm: NormalizedPcm,
        language: Option<LanguageTag>,
        vocabulary: Vec<String>,
    ) -> BoxFuture<'_, Result<String, ProviderError>> {
        use ProviderError::*;
        Box::pin(async move {
            if !model.0.receipt.files.contains_key("model.bin") {
                return Err(InvalidConfiguration);
            }
            let tmp = TempDir::new_in(&self.scratch).map_err(|_| ServiceUnavailable)?;
            let audio = tmp.path().join("audio.wav");
            tokio::fs::write(&audio, media::wav(&pcm.0))
                .await
                .map_err(|_| ServiceUnavailable)?;
            let mut child = Command::new(&self.executable);
            child
                .kill_on_drop(true)
                .arg("-m")
                .arg(model.path().join("model.bin"))
                .arg("-f")
                .arg(audio)
                .args(["--no-timestamps", "--no-prints", "-t", "2", "-l"])
                .arg(
                    language
                        .as_ref()
                        .and_then(|l| l.0.split('-').next())
                        .unwrap_or("auto"),
                );
            if !vocabulary.is_empty() {
                child.arg("--prompt").arg(vocabulary.join(", "));
            }
            let output = tokio::time::timeout(Duration::from_secs(180), child.output())
                .await
                .map_err(|_| Timeout)?
                .map_err(|_| ServiceUnavailable)?;
            if !output.status.success() {
                return Err(ServiceUnavailable);
            }
            Ok(String::from_utf8(output.stdout)
                .map_err(|_| InvalidResponse)?
                .trim()
                .into())
        })
    }
}
