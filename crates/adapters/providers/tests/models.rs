use bzip2::{Compression, write::BzEncoder};
use openless_adapter_providers::*;
use openless_providers_contract::{LocalModelError::*, *};
use openless_values::*;
use sha2::{Digest, Sha256};
use std::{
    future::poll_fn,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
struct Chunks(std::vec::IntoIter<Vec<u8>>);
impl Stream for Chunks {
    type Item = Result<Vec<u8>, LocalModelError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.next().map(Ok))
    }
}
struct Source {
    data: Vec<u8>,
    seen: Mutex<Vec<String>>,
}
impl Downloads for Source {
    fn fetch(&self, url: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
        self.seen.lock().unwrap().push(url);
        Box::pin(Chunks(
            self.data
                .chunks(40)
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
                .into_iter(),
        ))
    }
}
struct Engine;
impl SpeechEngine for Engine {
    fn transcribe(
        &self,
        model: SpeechModel,
        pcm: NormalizedPcm,
        language: Option<LanguageTag>,
        vocabulary: Vec<String>,
    ) -> BoxFuture<'_, Result<String, ProviderError>> {
        Box::pin(async move {
            assert_eq!(
                std::fs::read(model.path().join("model.bin")).unwrap(),
                b"weights"
            );
            if language.is_none() && vocabulary.is_empty() {
                assert!(pcm.0.iter().any(|x| x.unsigned_abs() > 2048));
                return Ok("heard the local sample".to_owned());
            }
            assert_eq!(pcm.0, [2, 3]);
            Ok(format!("{}: {}", language.unwrap().0, vocabulary[0]))
        })
    }
}
fn archive(path: &str, link: bool) -> Vec<u8> {
    let mut archive = tar::Builder::new(BzEncoder::new(Vec::new(), Compression::fast()));
    if link || (path != "model.bin" && path != "other.bin") {
        let mut valid = tar::Header::new_gnu();
        valid.set_size(7);
        valid.set_mode(0o644);
        archive
            .append_data(&mut valid, "model.bin", b"weights".as_slice())
            .unwrap();
    }
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
    let bytes = if link {
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_link_name("../target").unwrap();
        b"".as_slice()
    } else {
        b"weights"
    };
    header.set_size(bytes.len() as u64);
    header.set_cksum();
    archive.append(&header, bytes).unwrap();
    archive.into_inner().unwrap().finish().unwrap()
}
struct Fixture {
    root: tempfile::TempDir,
    source: Arc<Source>,
    package: Package,
}
impl Fixture {
    fn new(data: Vec<u8>) -> Self {
        let package = Package {
            model: LocalModel {
                family: "Tiny".into(),
                id: LocalModelId("tiny".into()),
                name: "Tiny".into(),
                version: "1".into(),
                languages: vec![LanguageTag("en".into())],
                download_size: Some(data.len() as u64),
                mirrors: vec!["origin", "mirror"]
                    .into_iter()
                    .map(|id| ModelMirror {
                        id: ModelMirrorId(id.into()),
                        label: id.into(),
                    })
                    .collect(),
                installed: None,
            },
            urls: vec![
                "https://origin.example/tiny".into(),
                "https://mirror.example/tiny".into(),
            ],
            sha256: Sha256::digest(&data).into(),
            payload: Payload::TarBz2 {
                required: vec!["model.bin".into()],
            },
        };
        Self {
            root: tempfile::tempdir().unwrap(),
            source: Arc::new(Source {
                data,
                seen: Mutex::new(vec![]),
            }),
            package,
        }
    }
    fn open(&self) -> LocalModels {
        let root = self.root.path();
        LocalModels::open(
            root.join("index"),
            vec![
                (LocationId(1), root.join("one")),
                (LocationId(2), root.join("two")),
            ],
            vec![self.package.clone()],
            self.source.clone(),
            Arc::new(Engine),
        )
        .unwrap()
    }
}
async fn installed(store: &dyn LocalModelCatalog) -> Option<InstalledModel> {
    let page = store
        .browse(PageRequest {
            limit: 1.try_into().unwrap(),
            after: None,
        })
        .await
        .unwrap();
    let model = &page.models.items[0];
    assert_eq!(model.languages, [LanguageTag("en".into())]);
    model.installed.clone()
}
fn install() -> LocalModelChange {
    LocalModelChange::Install {
        model: LocalModelId("tiny".into()),
        mirror: Some(ModelMirrorId("mirror".into())),
    }
}
async fn apply(
    store: &dyn LocalModelCatalog,
    change: LocalModelChange,
) -> Result<Vec<LocalModelEvent>, LocalModelError> {
    let mut stream = store.change(change);
    let mut events = Vec::new();
    while let Some(event) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        events.push(event?);
    }
    assert_eq!(events.last(), Some(&LocalModelEvent::Complete));
    Ok(events)
}
#[tokio::test]
async fn mirror_progress_relocation_and_lease_survive_handle_drop_and_restart() {
    let fixture = Fixture::new(archive("model.bin", false));
    let store = fixture.open();
    let mut events = apply(&store, install()).await.unwrap();
    assert_eq!(
        fixture.source.seen.lock().unwrap().as_slice(),
        ["https://mirror.example/tiny"]
    );
    events.pop();
    assert_eq!(events.pop(), Some(LocalModelEvent::Verifying));
    let mut previous = 0;
    assert!(events.len() > 1);
    for event in events {
        let LocalModelEvent::Downloading {
            received_bytes,
            total_bytes,
        } = event
        else {
            panic!()
        };
        assert_eq!(total_bytes, fixture.package.model.download_size);
        assert!(received_bytes > previous);
        previous = received_bytes;
    }
    assert_eq!(previous as usize, fixture.source.data.len());
    let old = installed(&store).await.unwrap();
    let details = store.inspect(old.id.clone()).await.unwrap();
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].size_bytes, 7);
    assert_eq!(details.files[0].path, "model.bin");
    assert_eq!(fixture.source.seen.lock().unwrap().len(), 1);
    let test = store.test(old.clone()).await.unwrap();
    assert_eq!(test.model, old);
    assert_eq!(test.transcribed_text, "heard the local sample");
    assert_eq!(
        test.expected_text,
        "Hello. This is a test of the Voxtrail speech-to-text system."
    );
    assert!((3500..3800).contains(&test.audio_ms));
    let lease = store.acquire(old.clone()).await.unwrap();
    let mut stream = lease.recognize(RecognitionRequest {
        audio: RecognitionAudio::Complete(NormalizedPcm(vec![2, 3])),
        language: Some(LanguageTag("en".into())),
        vocabulary: vec!["hello".into()],
    });
    drop(lease);
    assert_eq!(
        apply(&store, LocalModelChange::Remove(old.clone())).await,
        Err(InUse)
    );
    let relocate = LocalModelChange::Relocate {
        destination: LocationId(2),
    };
    assert_eq!(apply(&store, relocate.clone()).await, Err(InUse));
    assert_eq!(
        poll_fn(|cx| stream.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap()
            .text,
        "en: hello"
    );
    drop(stream);
    assert!(
        apply(
            &store,
            LocalModelChange::Relocate {
                destination: LocationId(7)
            }
        )
        .await
        .is_err()
    );
    assert_eq!(installed(&store).await, Some(old.clone()));
    let picked = fixture.root.path().join("picked");
    std::fs::create_dir(&picked).unwrap();
    store.grant(LocationId(7), picked).unwrap();
    assert!(
        store
            .grant(LocationId(7), fixture.root.path().to_owned())
            .is_err()
    );
    apply(
        &store,
        LocalModelChange::Relocate {
            destination: LocationId(7),
        },
    )
    .await
    .unwrap();
    assert_eq!(installed(&store).await.unwrap().location, LocationId(7));
    apply(&store, relocate).await.unwrap();
    drop(store);
    let store = fixture.open();
    let new = installed(&store).await.unwrap();
    assert_eq!(new.location, LocationId(2));
    let restored = store
        .browse(PageRequest {
            limit: 1.try_into().unwrap(),
            after: None,
        })
        .await
        .unwrap();
    assert_eq!(restored.default_location, LocationId(1));
    assert_eq!(store.test(old.clone()).await.err(), Some(StaleGeneration));
    assert!(matches!(
        store.acquire(old.clone()).await,
        Err(StaleGeneration)
    ));
    assert_eq!(
        apply(&store, LocalModelChange::Remove(old)).await,
        Err(StaleGeneration)
    );
    drop(store.acquire(new.clone()).await.unwrap());
    apply(&store, LocalModelChange::Remove(new.clone()))
        .await
        .unwrap();
    assert!(installed(&store).await.is_none());
    apply(&store, install()).await.unwrap();
    assert_ne!(installed(&store).await.unwrap().generation, new.generation);
}
#[tokio::test]
async fn checksum_missing_weight_and_unsafe_archives_never_publish() {
    for (path, link, bad_digest) in [
        ("model.bin", false, true),
        ("other.bin", false, false),
        ("../model.bin", false, false),
        ("/model.bin", false, false),
        ("..\\model.bin", false, false),
        ("C:/model.bin", false, false),
        ("extra.bin", true, false),
    ] {
        let mut fixture = Fixture::new(archive(path, link));
        if bad_digest {
            fixture.package.sha256 = [0; 32];
        }
        let store = fixture.open();
        assert_eq!(
            apply(&store, install()).await,
            Err(if bad_digest {
                IntegrityFailure
            } else {
                InvalidPackage
            })
        );
        assert_eq!(installed(&store).await, None);
    }
}

#[tokio::test]
async fn release_catalog_pages_use_only_known_models_and_pin_mirror_downloads() {
    let fixture = Fixture::new(b"weights".to_vec());
    let manifest = format!(
        r#"[{{"type":"file","path":"ggml-small.bin","lfs":{{"oid":"sha256:{:x}","size":7}}}},{{"type":"file","path":"unrelated.bin"}}]"#,
        Sha256::digest(b"weights")
    );
    let mut packages = Package::whisper_releases(manifest.as_bytes()).unwrap();
    assert_eq!(packages.len(), 1);
    assert!(matches!(
        Package::whisper_releases(
            br#"[{"path":"ggml-small.bin","type":"file","lfs":{"oid":"invalid","size":7}}]"#
        ),
        Err(InvalidPackage)
    ));
    packages.push(Package::sherpa_qwen());
    let root = fixture.root.path();
    let store = LocalModels::open(
        root.join("index"),
        vec![(LocationId(1), root.join("one"))],
        packages,
        fixture.source.clone(),
        Arc::new(Engine),
    )
    .unwrap();
    let mut page = PageRequest {
        after: None,
        limit: 1.try_into().unwrap(),
    };
    let first = store.browse(page.clone()).await.unwrap();
    let model = first.models.items[0].id.clone();
    assert_eq!(model, LocalModelId("whisper-small".into()));
    page.after = first.models.next;
    let second = store.browse(page.clone()).await.unwrap();
    assert_eq!(
        second.models.items[0].id,
        LocalModelId("qwen3-asr-0.6b-int8".into())
    );
    assert!(second.models.next.is_none());
    let install = LocalModelChange::Install {
        model,
        mirror: Some(ModelMirrorId("hf-mirror".into())),
    };
    let mut interrupted = store.change(install.clone());
    assert!(matches!(
        poll_fn(|cx| interrupted.as_mut().poll_next(cx)).await,
        Some(Ok(LocalModelEvent::Downloading { .. }))
    ));
    drop(interrupted);
    page.after = None;
    assert!(
        store.browse(page.clone()).await.unwrap().models.items[0]
            .installed
            .is_none()
    );
    apply(&store, install).await.unwrap();
    let current = store.browse(page).await.unwrap().models.items[0]
        .installed
        .clone()
        .unwrap();
    assert!(store.acquire(current).await.is_ok());
    assert!(
        fixture
            .source
            .seen
            .lock()
            .unwrap()
            .iter()
            .all(|url| url.starts_with("https://hf-mirror.com/"))
    );
    drop(store);
}

#[tokio::test]
async fn unavailable_legacy_engine_is_distinct_from_an_uninstalled_model() {
    let fixture = Fixture::new(archive("model.bin", false));
    let store = fixture.open();
    let id = LocalModelId("sense-voice-small-zh".into());
    assert_eq!(store.inspect(id.clone()).await, Err(RuntimeUnavailable));
    assert_eq!(
        apply(
            &store,
            LocalModelChange::Install {
                model: id.clone(),
                mirror: None
            }
        )
        .await,
        Err(RuntimeUnavailable)
    );
    let handle = InstalledModel {
        id,
        location: LocationId(1),
        generation: Generation(1),
    };
    assert_eq!(
        store.acquire(handle.clone()).await.err(),
        Some(RuntimeUnavailable)
    );
    assert_eq!(
        store
            .acquire(InstalledModel {
                id: fixture.package.model.id.clone(),
                ..handle
            })
            .await
            .err(),
        Some(NotFound)
    );
    assert!(fixture.source.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn pinned_zipformer_can_be_requested_from_the_china_mirror() {
    let fixture = Fixture::new(b"corrupt".to_vec());
    let model = Package::sherpa_zipformer();
    let root = fixture.root.path();
    let store = LocalModels::open(
        root.join("index"),
        vec![(LocationId(1), root.join("one"))],
        vec![model.clone()],
        fixture.source.clone(),
        Arc::new(Engine),
    )
    .unwrap();
    assert_eq!(
        apply(
            &store,
            LocalModelChange::Install {
                model: model.model.id,
                mirror: Some(ModelMirrorId("hf-mirror".into()))
            }
        )
        .await,
        Err(IntegrityFailure)
    );
    let urls = fixture.source.seen.lock().unwrap();
    assert_eq!(urls.len(), 1);
    assert!(
        urls[0].starts_with("https://hf-mirror.com/") && urls[0].contains(&model.model.version)
    );
}

#[tokio::test]
async fn interrupted_install_resumes_after_reopen_and_verifies_the_entire_file() {
    struct Interrupted(std::array::IntoIter<Result<Vec<u8>, LocalModelError>, 2>);
    impl Stream for Interrupted {
        type Item = Result<Vec<u8>, LocalModelError>;
        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(self.0.next())
        }
    }
    struct BrokenLink {
        data: Vec<u8>,
        requested: Mutex<Vec<u64>>,
        ignore_range: bool,
    }
    impl Downloads for BrokenLink {
        fn fetch(&self, _: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
            self.requested.lock().unwrap().push(0);
            Box::pin(Interrupted(
                [Ok(self.data[..17].to_vec()), Err(SourceUnavailable)].into_iter(),
            ))
        }
        fn fetch_from(
            &self,
            url: String,
            offset: u64,
        ) -> BoxFuture<'_, Result<Download, LocalModelError>> {
            Box::pin(async move {
                if offset == 0 {
                    return Ok(Download {
                        offset,
                        chunks: self.fetch(url),
                    });
                }
                self.requested.lock().unwrap().push(offset);
                let offset = if self.ignore_range { 0 } else { offset };
                Ok(Download {
                    offset,
                    chunks: Box::pin(Chunks(
                        vec![self.data[offset as usize..].to_vec()].into_iter(),
                    )),
                })
            })
        }
    }
    for ignore_range in [false, true] {
        let fixture = Fixture::new(archive("model.bin", false));
        let source = Arc::new(BrokenLink {
            data: fixture.source.data.clone(),
            requested: Mutex::new(vec![]),
            ignore_range,
        });
        let root = fixture.root.path();
        let open = || {
            LocalModels::open(
                root.join("index"),
                vec![(LocationId(1), root.join("one"))],
                vec![fixture.package.clone()],
                source.clone(),
                Arc::new(Engine),
            )
            .unwrap()
        };
        let store = open();
        assert_eq!(apply(&store, install()).await, Err(SourceUnavailable));
        assert!(installed(&store).await.is_none());
        drop(store);
        let store = open();
        apply(&store, install()).await.unwrap();
        assert_eq!(*source.requested.lock().unwrap(), [0, 17]);
        store
            .acquire(installed(&store).await.unwrap())
            .await
            .unwrap();
    }
}
