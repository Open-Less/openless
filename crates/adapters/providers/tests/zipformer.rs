//! Runs the same verified catalog and in-process recognizer used by standby.
use openless_adapter_providers::{Downloads, LocalModels, Package, SherpaEngine};
use openless_providers_contract::*;
use openless_values::*;
use std::{
    fs::File,
    future::poll_fn,
    io::Read,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

struct Fixture(PathBuf);
struct Blocks(File);
impl Downloads for Fixture {
    fn fetch(&self, url: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
        let name = url.rsplit('/').next().unwrap();
        Box::pin(Blocks(File::open(self.0.join(name)).unwrap()))
    }
}
impl Stream for Blocks {
    type Item = Result<Vec<u8>, LocalModelError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut data = vec![0; 256 * 1024];
        let n = self.0.read(&mut data).unwrap();
        data.truncate(n);
        Poll::Ready((n > 0).then_some(Ok(data)))
    }
}
fn models(root: &Path, source: PathBuf) -> LocalModels {
    LocalModels::open(
        root.join("index"),
        vec![(LocationId(1), root.join("models"))],
        vec![Package::sherpa_zipformer()],
        Arc::new(Fixture(source)),
        Arc::new(SherpaEngine::new(None)),
    )
    .unwrap()
}
async fn install(catalog: &LocalModels) -> Result<(), LocalModelError> {
    let mut stream = catalog.change(LocalModelChange::Install {
        model: LocalModelId(WAKE_MODEL_ID.into()),
        mirror: None,
    });
    while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        if event? == LocalModelEvent::Complete {
            return Ok(());
        }
    }
    Err(LocalModelError::Cancelled)
}
#[tokio::test]
async fn standby_rejects_missing_or_invalid_local_weights_without_triggering_a_download() {
    let root = tempfile::tempdir().unwrap();
    for name in [
        "tokens.txt",
        "encoder-epoch-99-avg-1.int8.onnx",
        "decoder-epoch-99-avg-1.onnx",
        "joiner-epoch-99-avg-1.int8.onnx",
    ] {
        std::fs::write(root.path().join(name), b"not a speech model").unwrap();
    }
    let store = models(root.path(), root.path().to_owned());
    assert!(matches!(
        store.acquire_wake().await,
        Err(LocalModelError::NotFound)
    ));
    assert_eq!(
        install(&store).await,
        Err(LocalModelError::IntegrityFailure)
    );
    assert!(matches!(
        store.acquire_wake().await,
        Err(LocalModelError::NotFound)
    ));
}
#[tokio::test]
#[ignore = "Needs the pinned bilingual Zipformer files and a synthetic 16 kHz mono utterance"]
async fn offline_bilingual_wake_uses_real_endpoints_and_pins_its_verified_generation() {
    let files =
        PathBuf::from(std::env::var_os("OPENLESS_ZIPFORMER").expect("published model files"));
    let root = tempfile::tempdir_in(files.parent().unwrap()).unwrap();
    let bytes =
        std::fs::read(std::env::var_os("OPENLESS_SYNTHETIC_PCM").expect("synthetic sentence"))
            .unwrap();
    let store = models(root.path(), files.clone());
    install(&store).await.unwrap();
    drop(store);
    let store = models(root.path(), files);
    let mut wake = store.acquire_wake().await.unwrap();
    let installed = store
        .browse(PageRequest {
            limit: 1.try_into().unwrap(),
            after: None,
        })
        .await
        .unwrap()
        .models
        .items[0]
        .installed
        .clone()
        .unwrap();
    let mut removal = store.change(LocalModelChange::Remove(installed.clone()));
    assert_eq!(
        poll_fn(|cx| removal.as_mut().poll_next(cx)).await,
        Some(Err(LocalModelError::InUse))
    );
    for _ in 0..35 {
        assert!(
            wake.accept(NormalizedPcm(vec![0; 1600]))
                .await
                .unwrap()
                .is_none()
        );
    }
    let mut pcm = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect::<Vec<_>>();
    pcm.resize(pcm.len() + 48000, 0);
    let mut heard = Vec::new();
    for block in pcm.chunks(1600) {
        if let Some(utterance) = wake.accept(NormalizedPcm(block.into())).await.unwrap() {
            heard.push(utterance.to_lowercase());
        }
    }
    eprintln!("Synthetic endpoint results {heard:?}");
    assert_eq!(heard.len(), 1);
    assert!(heard[0].contains("brown fox") && heard[0].contains("lazy dog"));
    drop(wake);
    let result = store.test(installed.clone()).await.unwrap();
    eprintln!("Released local sample {result:?}");
    assert_eq!(result.model, installed);
    assert_eq!(result.audio_ms, 3641);
    assert!(result.load_ms > 0 && result.transcribe_ms > 0);
    let sentence = result
        .transcribed_text
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(sentence.contains("this is a test") && sentence.contains("speech to text system"));
    let mut removal = store.change(LocalModelChange::Remove(installed));
    assert_eq!(
        poll_fn(|cx| removal.as_mut().poll_next(cx)).await,
        Some(Ok(LocalModelEvent::Complete))
    );
}
