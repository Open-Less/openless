//! Offline end-to-end smoke test. Provide the published Qwen3-ASR archive
//! and signed 16-bit little-endian mono PCM (16 kHz) of the synthetic sentence
//! "The quick brown fox jumps over the lazy dog." No microphone or network.
use openless_adapter_providers::{Downloads, LocalModels, Package, SherpaEngine};
use openless_providers_contract::*;
use openless_values::*;
use std::{
    fs::File,
    future::poll_fn,
    io::Read,
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

struct PinnedArchive(PathBuf);
struct FileChunks(File);
impl Downloads for PinnedArchive {
    fn fetch(&self, _: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
        Box::pin(FileChunks(File::open(&self.0).unwrap()))
    }
}
impl Stream for FileChunks {
    type Item = Result<Vec<u8>, LocalModelError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut chunk = vec![0; 256 * 1024];
        let n = self.0.read(&mut chunk).unwrap();
        chunk.truncate(n);
        Poll::Ready((n > 0).then_some(Ok(chunk)))
    }
}
#[tokio::test]
#[ignore = "Needs the 879 MB pinned Qwen archive and synthetic 16 kHz test PCM"]
async fn decode_with_pinned_native_qwen_and_release_the_generation() {
    let archive =
        PathBuf::from(std::env::var_os("OPENLESS_SHERPA_ARCHIVE").expect("pinned release"));
    let directory = tempfile::tempdir_in(archive.parent().unwrap()).unwrap();
    let file = std::env::var_os("OPENLESS_SYNTHETIC_PCM").expect("synthetic sentence");
    let bytes = std::fs::read(file).unwrap();
    let pcm = NormalizedPcm(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect(),
    );
    let package = Package::sherpa_qwen();
    let model = package.model.id.clone();
    let catalog = LocalModels::open(
        directory.path().join("index"),
        vec![(LocationId(1), directory.path().join("models"))],
        vec![package],
        Arc::new(PinnedArchive(archive)),
        Arc::new(SherpaEngine::new(None)),
    )
    .unwrap();
    let mut install = catalog.change(LocalModelChange::Install {
        model,
        mirror: None,
    });
    while let Some(event) = poll_fn(|cx| install.as_mut().poll_next(cx)).await {
        if event.unwrap() == LocalModelEvent::Complete {
            break;
        }
    }
    let page = catalog
        .browse(PageRequest {
            limit: 1.try_into().unwrap(),
            after: None,
        })
        .await
        .unwrap();
    let installed = page.models.items[0].installed.clone().unwrap();
    let lease = catalog.acquire(installed.clone()).await.unwrap();
    let mut stream = lease.recognize(RecognitionRequest {
        audio: RecognitionAudio::Complete(pcm),
        language: Some(LanguageTag("en-US".into())),
        vocabulary: vec!["fox".into()],
    });
    drop(lease);
    let result = poll_fn(|cx| stream.as_mut().poll_next(cx))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.status, TextStatus::Final);
    eprintln!("Qwen3-ASR synthetic transcript: {}", result.text);
    let transcript = result.text.to_lowercase();
    assert!(transcript.contains("brown fox") && transcript.contains("lazy dog"));
    drop(stream);
    let mut remove = catalog.change(LocalModelChange::Remove(installed));
    assert_eq!(
        poll_fn(|cx| remove.as_mut().poll_next(cx)).await,
        Some(Ok(LocalModelEvent::Complete))
    );
}
