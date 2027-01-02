use super::*;
use crate::media;
use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::process::Command;

struct Lease {
    store: Arc<Store>,
    pin: Arc<()>,
    folder: PathBuf,
}
impl LocalAsrRuntime for LocalModels {
    fn acquire(
        &self,
        model: InstalledModel,
    ) -> BoxFuture<'_, Result<Box<dyn RuntimeLease>, LocalModelError>> {
        Box::pin(async move {
            let writer = self.0.writer.try_lock().map_err(|_| InUse)?;
            let receipt = self
                .0
                .state
                .lock()
                .map_err(|_| StorageUnavailable)?
                .check(&model)?
                .clone();
            if receipt.archive != self.0.package(&model.id)?.sha256 {
                return Err(StaleGeneration);
            }
            let folder = self.0.folder(model.location.0, receipt.generation)?;
            drop(writer);
            let folder = tokio::task::spawn_blocking(move || {
                package::verify(&folder, &receipt.files, None)?;
                Ok::<_, LocalModelError>(folder)
            })
            .await
            .map_err(|_| RuntimeUnavailable)??;
            Ok(Box::new(Lease {
                store: self.0.clone(),
                pin: receipt.pin,
                folder,
            }) as Box<dyn RuntimeLease>)
        })
    }
}

struct Recognition {
    _pin: Arc<()>,
    _store: Arc<Store>,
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
impl RuntimeLease for Lease {
    fn recognize(
        &self,
        request: RecognitionRequest,
    ) -> BoxStream<'static, Result<TextUpdate, ProviderError>> {
        let engine = self.store.engine.clone();
        let folder = self.folder.clone();
        Box::pin(Recognition {
            _store: self.store.clone(),
            _pin: self.pin.clone(),
            work: Some(Box::pin(async move {
                let audio = media::collect(request.audio).await?;
                let text = engine
                    .transcribe(folder, audio, request.language, request.vocabulary)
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
        model: PathBuf,
        pcm: NormalizedPcm,
        language: Option<LanguageTag>,
        vocabulary: Vec<String>,
    ) -> BoxFuture<'_, Result<String, ProviderError>> {
        use ProviderError::*;
        Box::pin(async move {
            let tmp = TempDir::new_in(&self.scratch).map_err(|_| ServiceUnavailable)?;
            let audio = tmp.path().join("audio.wav");
            tokio::fs::write(&audio, media::wav(&pcm.0))
                .await
                .map_err(|_| ServiceUnavailable)?;
            let mut child = Command::new(&self.executable);
            child
                .kill_on_drop(true)
                .arg("-m")
                .arg(model.join("model.bin"))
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
