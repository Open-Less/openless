//! Tiny release-shaped fixtures exercise installation and lease admission.
//! The separate native smoke test uses the published model.
use bzip2::{Compression, write::BzEncoder};
use openless_adapter_providers::{Downloads, LocalModels, Package, SpeechEngine, SpeechModel};
use openless_providers_contract::*;
use openless_values::*;
use sha2::{Digest, Sha256};
use std::{
    future::poll_fn,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

struct Bytes(Option<Vec<u8>>);
impl Stream for Bytes {
    type Item = Result<Vec<u8>, LocalModelError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.take().map(Ok))
    }
}
struct Archive(Vec<u8>);
impl Downloads for Archive {
    fn fetch(&self, _: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
        Box::pin(Bytes(Some(self.0.clone())))
    }
}
impl SpeechEngine for Archive {
    fn transcribe(
        &self,
        _: SpeechModel,
        _: NormalizedPcm,
        _: Option<LanguageTag>,
        _: Vec<String>,
    ) -> BoxFuture<'_, Result<String, ProviderError>> {
        panic!("installation must not run inference")
    }
}

fn fixture(config: bool, merges: bool) -> Vec<u8> {
    let mut tar = tar::Builder::new(BzEncoder::new(vec![], Compression::fast()));
    let root = "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25";
    let mut files = vec![
        "conv_frontend.onnx",
        "decoder.int8.onnx",
        "encoder.int8.onnx",
        "tokenizer/vocab.json",
        "tokenizer/tokenizer.json",
    ];
    if config {
        files.push("tokenizer/tokenizer_config.json");
    }
    if merges {
        files.push("tokenizer/merges.txt");
    }
    for file in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(2);
        h.set_mode(0o600);
        h.set_cksum();
        tar.append_data(&mut h, format!("{root}/{file}"), b"{}".as_slice())
            .unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}
#[tokio::test]
async fn verify_complete_decoder_and_tokenizer_before_publishing_the_model() {
    let root = tempfile::tempdir().unwrap();
    for (index, (config, merges)) in [(false, true), (true, false), (true, true)]
        .into_iter()
        .enumerate()
    {
        let fixture = fixture(config, merges);
        let mut package = Package::sherpa_qwen();
        package.sha256 = Sha256::digest(&fixture).into();
        package.model.download_size = Some(fixture.len() as u64);
        let model = package.model.id.clone();
        let download = Arc::new(Archive(fixture));
        let folder = root.path().join(index.to_string());
        let store = LocalModels::open(
            folder.join("index"),
            vec![(LocationId(1), folder.join("catalog"))],
            vec![package],
            download.clone(),
            download,
        )
        .unwrap();
        let mut progress = store.change(LocalModelChange::Install {
            model,
            mirror: None,
        });
        let mut outcome = None;
        while let Some(event) = poll_fn(|cx| progress.as_mut().poll_next(cx)).await {
            outcome = Some(event)
        }
        let result = store
            .browse(PageRequest {
                after: None,
                limit: 1.try_into().unwrap(),
            })
            .await
            .unwrap();
        let saved = result.models.items[0].installed.clone();
        if config && merges {
            assert_eq!(outcome, Some(Ok(LocalModelEvent::Complete)));
            assert!(store.acquire(saved.unwrap()).await.is_ok());
        } else {
            assert_eq!(outcome, Some(Err(LocalModelError::InvalidPackage)));
            assert!(saved.is_none());
        }
    }
}

#[tokio::test]
async fn native_probe_rejects_repacked_qwen_or_a_missing_whisper_runtime() {
    use openless_adapter_providers::{Payload, SherpaEngine};
    let root = tempfile::tempdir().unwrap();
    for whisper in [false, true] {
        let bytes = if whisper {
            b"mock whisper".to_vec()
        } else {
            fixture(true, true)
        };
        let mut package = Package::sherpa_qwen();
        package.sha256 = Sha256::digest(&bytes).into();
        package.model.download_size = Some(bytes.len() as u64);
        if whisper {
            package.model.id = LocalModelId("whisper-base".into());
            package.payload = Payload::Whisper;
        }
        let model = package.model.id.clone();
        let folder = root.path().join(&model.0);
        let store = LocalModels::open(
            folder.join("index"),
            vec![(LocationId(7), folder.join("weights"))],
            vec![package],
            Arc::new(Archive(bytes)),
            Arc::new(SherpaEngine::new(None)),
        )
        .unwrap();
        let mut progress = store.change(LocalModelChange::Install {
            model,
            mirror: None,
        });
        while let Some(event) = poll_fn(|cx| progress.as_mut().poll_next(cx)).await {
            event.unwrap();
        }
        let page = store
            .browse(PageRequest {
                after: None,
                limit: 1.try_into().unwrap(),
            })
            .await
            .unwrap();
        let id = page.models.items[0].installed.clone().unwrap();
        let expected = if whisper {
            LocalModelError::RuntimeUnavailable
        } else {
            LocalModelError::IntegrityFailure
        };
        assert_eq!(store.acquire(id).await.err(), Some(expected));
    }
}
