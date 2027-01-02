//! A loopback speech endpoint exercises the production client, transport,
//! credential store and profile. Only the device and frontmost field are synthetic.
use super::{super::*, Items};
use openless_desktop_ui_kit::Client;
use openless_dictation_contract::*;
use openless_history_contract::{DeliveryStatus, HistoryQuery};
use openless_providers_contract::*;
use openless_values::AudioFrame;
use std::{
    pin::Pin,
    sync::Mutex,
    task::{Context, Poll},
    time::Duration,
};
use tokio_tungstenite::tungstenite::{
    Message, accept_hdr,
    handshake::server::{Request, Response},
};

struct Device(Mutex<Vec<String>>, Arc<dyn CaptureEffects>);

struct Feed<T>(std::vec::IntoIter<T>);
impl<T: Unpin> Stream for Feed<T> {
    type Item = T;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<T>> {
        self.0
            .next()
            .map_or(Poll::Pending, |v| Poll::Ready(Some(v)))
    }
}
fn feed<T: Send + Unpin + 'static>(v: Vec<T>) -> BoxStream<'static, T> {
    Box::pin(Feed(v.into_iter()))
}
type ResponseOf<T, E> = std::result::Result<T, E>;
impl PermissionManager for Device {
    fn status(&self, _: Permission) -> BoxFuture<'_, ResponseOf<PermissionStatus, PlatformError>> {
        Box::pin(async { Ok(PermissionStatus::Granted) })
    }
    fn request(&self, _: Permission) -> BoxFuture<'_, ResponseOf<PermissionStatus, PlatformError>> {
        panic!("no OS prompts")
    }
}
impl HotkeySource for Device {
    fn listen(&self, _: Vec<Shortcut>) -> BoxStream<'static, ResponseOf<KeyEvent, HostError>> {
        feed(vec![])
    }
}
impl AudioCapture for Device {
    fn microphones(&self) -> ResponseOf<Vec<Microphone>, AudioError> {
        Ok(vec![])
    }
    fn select(&self, id: Option<&str>) -> ResponseOf<(), AudioError> {
        assert!(id.is_none());
        Ok(())
    }
    fn meter(&self) -> BoxStream<'static, ResponseOf<u16, AudioError>> {
        feed(vec![])
    }
    fn capture(&self, _: SessionId) -> BoxStream<'static, ResponseOf<AudioFrame, AudioError>> {
        feed(
            (0..30)
                .map(|i| {
                    Ok(AudioFrame {
                        sequence: SequenceNo(i),
                        timestamp: MonotonicTick(i * 100_000_000),
                        sample_rate: 16000.try_into().unwrap(),
                        channels: 1.try_into().unwrap(),
                        samples: (0..1600).map(|j| (j as f32 / 10.).sin() * 0.4).collect(),
                        discontinuity: false,
                    })
                })
                .collect(),
        )
    }
}
impl CaptureEffects for Device {
    fn cancel_echo(&self, _: SessionId, _: &[i16], _: &mut [i16]) -> ResponseOf<(), AudioError> {
        panic!("no reference source")
    }
    fn filter(
        &self,
        session: SessionId,
        algorithm: NoiseAlgorithm,
        strength: u8,
        pcm: &mut [i16],
    ) -> ResponseOf<(), AudioError> {
        self.1.filter(session, algorithm, strength, pcm)
    }
    fn archive(&self, _: SessionId, _: bool, _: AudioFrame) -> ResponseOf<(), AudioError> {
        panic!("no debugging")
    }
    fn apply(&self, effect: HostEffect) -> BoxFuture<'_, ResponseOf<(), AudioError>> {
        assert!(!matches!(effect, HostEffect::AutoEnter { .. }));
        Box::pin(async { Ok(()) })
    }
}
impl HostDocument for Device {
    fn selection(&self) -> BoxFuture<'_, ResponseOf<SelectionSnapshot, HostError>> {
        Box::pin(async {
            Ok(SelectionSnapshot {
                target: TargetReceipt(20),
                text: String::new(),
            })
        })
    }
    fn observe(
        &self,
        _: EditReceipt,
    ) -> BoxStream<'static, ResponseOf<EditObservation, HostError>> {
        feed(vec![])
    }
}
impl ForegroundContext for Device {
    fn scene(
        &self,
        target: TargetReceipt,
    ) -> BoxFuture<'_, ResponseOf<ForegroundScene, HostError>> {
        assert_eq!(target, TargetReceipt(20));
        Box::pin(async {
            Ok(ForegroundScene {
                application: "fixture".into(),
                browser_domain: None,
                terminal: false,
            })
        })
    }
}
impl TextDelivery for Device {
    fn apply(
        &self,
        _: OperationId,
        target: TargetReceipt,
        text: String,
    ) -> BoxFuture<'_, ResponseOf<DeliveryOutcome, HostError>> {
        assert_eq!(target, TargetReceipt(20));
        self.0.lock().unwrap().push(text);
        Box::pin(async { Ok(DeliveryOutcome::Applied(EditReceipt(21))) })
    }
    fn restore(
        &self,
        _: OperationId,
        _: EditReceipt,
    ) -> BoxFuture<'_, ResponseOf<DeliveryOutcome, HostError>> {
        panic!("no restore")
    }
}
impl Clipboard for Device {
    fn copy(&self, _: String) -> BoxFuture<'_, ResponseOf<(), HostError>> {
        panic!("confirmed edits must not copy")
    }
}
#[allow(clippy::result_large_err)]
fn speech_server() -> (String, std::thread::JoinHandle<()>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/sauc", l.local_addr().unwrap());
    (
        endpoint,
        std::thread::spawn(move || {
            let (stream, _) = l.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(6)))
                .unwrap();
            let mut socket = accept_hdr(stream, |request: &Request, response: Response| {
                assert_eq!(request.headers()["x-api-key"], "live");
                assert_eq!(request.headers()["x-api-resource-id"], "custom-resource");
                Ok(response)
            })
            .unwrap();
            let config = socket.read().unwrap().into_data();
            let doc: serde_json::Value = serde_json::from_slice(&config[12..]).unwrap();
            assert_eq!(doc["request"]["enable_ddc"], true);
            let reply = |seq: i32, raw: &[u8]| {
                let mut b = vec![0x11, if seq < 0 { 0x93 } else { 0x91 }, 0x10, 0];
                b.extend(seq.to_be_bytes());
                b.extend((raw.len() as u32).to_be_bytes());
                b.extend(raw);
                Message::Binary(b.into())
            };
            let mut total = 0;
            loop {
                let data = socket.read().unwrap().into_data();
                if data[1] == 0x23 {
                    break;
                }
                assert_eq!(data[1], 0x21);
                total += (data.len() - 12) / 2;
                if total == 3200 {
                    println!("server received first 200ms, publishing before stop");
                    socket
                        .send(reply(1, br#"{"result":{"text":"Before"}}"#))
                        .unwrap();
                }
            }
            assert_eq!(total, 48000);
            println!("server received 48000 samples and EOF, publishing terminal response");
            socket
                .send(reply(-2, br#"{"result":{"text":"Before and after"}}"#))
                .unwrap();
        }),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_startup_binding_and_live_speech_use_the_installed_vault_and_profile() {
    use futures::StreamExt;
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let identity = format!("com.openless.synthetic.{}", getrandom::u64().unwrap());
    let profile = Profile {
        locations: Arc::new(std::sync::RwLock::new([(1, data.join("models"))].into())),
        data: data.clone(),
        cache: root.path().join("cache"),
        legacy: root.path().join("legacy"),
        isolated: true,
        defaults: os::Defaults::suite(&identity).unwrap(),
        identity,
    };
    let instance = Arc::new(os::Instance::under(&data));
    let shell = Arc::new(os::Shell::new());
    let mut requests = shell.events().unwrap();
    let (mut ports, mut options, _host) =
        assemble(profile, instance, shell, Arc::new(Items::default())).unwrap();
    let device = Arc::new(Device(Default::default(), ports.dictation.effects.clone()));
    ports.lifecycle.permissions = device.clone();
    ports.dictation.hotkeys = device.clone();
    ports.dictation.microphone = device.clone();
    ports.dictation.effects = device.clone();
    ports.dictation.document = device.clone();
    ports.dictation.foreground = device.clone();
    ports.dictation.delivery = device.clone();
    ports.dictation.clipboard = device.clone();
    let channels = ports.storage.channels.clone();
    let history = ports.storage.history.clone();
    let vault = ports.storage.credentials.clone();
    options.defaults.capture.polish_skip_chars = 2048;
    options.defaults.capture.echo_cancellation = false;
    // Upgraded users can have enhancement enabled with a missing optional model.
    options.defaults.capture.noise_reduction = true;
    options.defaults.capture.dsp.noise_reduction = NoiseAlgorithm::Rnnoise;
    options.defaults.onboarding = Onboarding::Complete;
    options.defaults.desktop.automatic_updates = false;
    tokio::spawn(async move {
        while let Some(request) = requests.next().await {
            request.finish(Ok(()));
        }
    });
    let core = openless_application::launch(ports, options, CliIntent::OpenSettings)
        .await
        .unwrap()
        .unwrap();
    let client = Client::new(core.clone());
    let dispatch = async |id, command| {
        client
            .dispatch(RequestId(id), command)
            .await
            .unwrap()
            .result
            .await
    };
    let binding = client.bind(|| SnapshotRequest::Startup).await.unwrap();
    let Projection::Startup(initial) = &binding.snapshot().projection else {
        panic!()
    };
    assert!(initial.open_settings);
    dispatch(
        1,
        Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(initial.generation)),
    )
    .await
    .unwrap();
    assert!(
        matches!(core.snapshot(SnapshotRequest::Startup).await.unwrap().projection,Projection::Startup(state) if !state.open_settings)
    );
    let (endpoint, server) = speech_server();
    let mut cloud = CloudChannel {
        service: ServiceId("volcengine".into()),
        endpoint: Some(endpoint),
        credential: None,
        model: None,
        advanced: Default::default(),
    };
    cloud.advanced.enable_ddc = true;
    cloud.advanced.volc_resource_id = Some("custom-resource".into());
    let channel = Channel {
        id: ChannelId(6),
        name: String::new(),
        enabled: true,
        priority: 1,
        role: ProviderRole::Asr,
        target: ChannelTarget::Cloud(cloud),
    };
    let draft = |revision, channel, secret: &str| Command::ChannelDraft {
        action: DraftAction::Save,
        expected_revision: Revision(revision),
        channel,
        secret: Some(ProviderSecret::ApiKey(credentials::ProtectedInput(
            secret.as_bytes().into(),
        ))),
    };
    dispatch(2, draft(0, channel.clone(), "live"))
        .await
        .unwrap();
    let cfg = channels.load().await.unwrap();
    let ChannelTarget::Cloud(saved) = &cfg.channels[0].target else {
        panic!()
    };
    let key = saved.credential.clone().unwrap();
    assert!(matches!(
        dispatch(3, draft(0, channel, "stale")).await,
        Err(OperationError::Conflict {
            current: Revision(1)
        })
    ));
    assert!(vault.resolve(key).await.unwrap().0.as_ref() == b"live");
    let mut events = core
        .subscribe(
            core.snapshot(SnapshotRequest::Lifecycle)
                .await
                .unwrap()
                .cursor,
        )
        .await
        .unwrap();
    dispatch(
        4,
        Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::StartDictation)),
    )
    .await
    .unwrap();
    let session = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let event = std::future::poll_fn(|cx| events.as_mut().poll_next(cx))
                .await
                .unwrap()
                .unwrap();
            if let EventPayload::Transcript(update) = event.payload {
                assert!(!update.is_final);
                assert_eq!(update.text, "Before");
                break update.session;
            }
        }
    })
    .await
    .unwrap();
    assert!(device.0.lock().unwrap().is_empty());
    dispatch(5, Command::Dictation(DictationCommand::Stop(session)))
        .await
        .unwrap();
    server.join().unwrap();
    assert_eq!(&*device.0.lock().unwrap(), &["Before and after"]);
    let rows = history
        .search(HistoryQuery {
            source: None,
            text: None,
            time: None,
            channel: None,
            page: PageRequest {
                after: None,
                limit: 10.try_into().unwrap(),
            },
        })
        .await
        .unwrap();
    assert_eq!(rows.items.len(), 1);
    assert_eq!(rows.items[0].original_text, "Before and after");
    assert_eq!(rows.items[0].duration, Duration::from_secs(3));
    assert_eq!(rows.items[0].delivery, Some(DeliveryStatus::Inserted));
    dispatch(
        6,
        Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)),
    )
    .await
    .unwrap();
}
