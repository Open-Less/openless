use base64::{Engine as _, engine::general_purpose::STANDARD};
use openless_application::{facade::*, ports::*, *};
use openless_assist_contract::*;
use openless_credentials_contract::*;
use openless_dictation_contract::*;
use openless_history_contract::*;
use openless_knowledge_contract::*;
use openless_lifecycle_contract::*;
use openless_marketplace_contract::*;
use openless_providers_contract::*;
use openless_remote_contract::*;
use openless_sync_contract::*;
use openless_values::{AudioFrame, NormalizedPcm};
use std::{
    collections::{HashMap, VecDeque},
    future::ready,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::sync::mpsc::*;

mod exchange;
mod host;
mod inference;
mod storage;

fn answer<T: Send + 'static>(v: T) -> BoxFuture<'static, T> {
    Box::pin(ready(v))
}

struct Feed<T>(UnboundedReceiver<T>);
impl<T> Stream for Feed<T> {
    type Item = T;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.0.poll_recv(cx)
    }
}
fn feed<T: Send + 'static>(events: impl IntoIterator<Item = T>) -> BoxStream<'static, T> {
    let (sender, rx) = unbounded_channel();
    for v in events {
        sender.send(v).unwrap();
    }
    Box::pin(Feed(rx))
}

pub struct Pipe<T>(Mutex<Option<UnboundedSender<T>>>);
impl<T: Send + 'static> Pipe<T> {
    fn open(&self) -> BoxStream<'static, T> {
        let (sender, rx) = unbounded_channel();
        *self.0.lock().unwrap() = Some(sender);
        Box::pin(Feed(rx))
    }
    pub fn close(&self) {
        self.0.lock().unwrap().take();
    }
    pub fn active(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| !s.is_closed())
    }
    pub async fn send(&self, v: T) {
        settle(|| {
            self.0
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|s| !s.is_closed())
        })
        .await;
        self.0.lock().unwrap().as_ref().unwrap().send(v).unwrap();
        tokio::task::yield_now().await;
    }
}
impl<T> Default for Pipe<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

pub async fn settle(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("observable effect");
}

#[derive(Default)]
pub struct Stall {
    pub blocked: AtomicBool,
    pub entered: AtomicBool,
    pub resume: tokio::sync::Notify,
}
impl Stall {
    pub fn arm(&self) {
        self.blocked.store(true, SeqCst)
    }
    pub async fn wait(&self) {
        if self.blocked.swap(false, SeqCst) {
            self.entered.store(true, SeqCst);
            self.resume.notified().await;
        }
    }
}
pub struct Lab {
    pub wake_answers: inference::Endpoints,
    pub wake_input: Arc<Mutex<Vec<Vec<i16>>>>,
    pub wake_missing: AtomicBool,
    pub wake_delay: Arc<Stall>,
    pub recording_parts: AtomicU64,
    pub recording_aborts: AtomicU64,
    pub recording_delay: Stall,
    pub live_connections: AtomicU64,
    pub reconnect: Mutex<Option<ReconnectToken>>,
    pub pending_recovery: AtomicBool,
    pub provider_audio: Arc<Mutex<Vec<Vec<i16>>>>,
    pub enter: AtomicBool,
    pub receiver_calls: Mutex<Vec<bool>>,
    pub remembered: Mutex<Vec<RemoteDevice>>,
    pub document: AtomicBool,
    pub denied_app: Arc<AtomicU64>,
    pub selections: AtomicU64,
    pub commit_delay: Stall,
    pub reject_history_search: AtomicBool,
    pub reject_capture: AtomicBool,
    pub save_delay: Stall,
    pub read_delay: Stall,
    pub file_delay: Stall,
    pub tray_delay: Stall,
    pub status_failed: AtomicBool,
    pub search_delay: Stall,
    pub authorization_delay: Stall,
    pub prepare_delay: Stall,
    pub stream_delay: Arc<Stall>,
    pub sent_from_stream: Arc<Mutex<Vec<String>>>,
    pub channel_delay: Stall,
    pub selection_delay: Stall,
    pub entry_delay: Stall,
    pub history_delay: Stall,

    pub block_after: AtomicU64,
    pub migrated: AtomicBool,
    pub broken: AtomicBool,
    pub forwarded: AtomicBool,
    pub granted: AtomicBool,
    pub time: tokio::sync::watch::Sender<u64>,
    pub registered: AtomicBool,
    pub settings: Mutex<SavedPreferences>,
    pub guide: Mutex<Vec<u8>>,
    pub microphone: Mutex<Option<String>>,
    pub notices: Mutex<Vec<Notification>>,
    pub windows: Mutex<Vec<(Window, WindowAction)>>,
    pub key_capture: AtomicBool,
    pub watched: Mutex<Vec<Shortcut>>,
    pub keys: Pipe<Result<KeyEvent, HostError>>,
    pub tray: Pipe<Result<CliIntent, PlatformError>>,
    pub intents: Pipe<Result<CliIntent, PlatformError>>,
    pub capture: Pipe<Result<AudioFrame, AudioError>>,
    pub monitor: Pipe<Result<u16, AudioError>>,
    pub edits: Pipe<Result<EditObservation, HostError>>,
    pub incoming: Pipe<Result<RemoteInput, RemoteError>>,
    pub replies: Mutex<Vec<RemoteReply>>,
    pub delivered: Mutex<Vec<String>>,
    pub clipboard: Mutex<Vec<String>>,
    pub copies: Pipe<Result<UserCopy, HostError>>,
    pub released: Mutex<Vec<SessionId>>,
    pub material_writes: Mutex<Vec<(SessionId, Vec<DeliveryPart>)>>,
    pub content_opt_in: AtomicBool,
    pub outcome: Mutex<DeliveryOutcome>,
    pub target: AtomicU64,
    pub attest: Mutex<Option<bool>>,
    pub archives: Mutex<Vec<(bool, AudioFrame)>>,
    pub probe_delay: Stall,
    pub reject_save: AtomicBool,
    pub effects: Mutex<Vec<HostEffect>>,
    pub remote_config: Mutex<RemoteConfig>,
    pub pin_sequence: AtomicU64,
    pub observations: AtomicU64,
    pub scene: Mutex<String>,
    pub played: Mutex<Vec<NormalizedPcm>>,
    pub restored: Mutex<Vec<EditReceipt>>,
    pub channels: Mutex<ProviderConfiguration>,
    pub applied_options: Mutex<Vec<ProviderOptions>>,
    pub expression: Mutex<ExpressionProfile>,
    pub knowledge: Mutex<KnowledgeState>,
    pub records: Mutex<Vec<DictationRecord>>,
    pub visible_for_inference: Mutex<HashMap<RecordId, String>>,
    pub retained: Mutex<HashMap<RecordId, Vec<RetainedMaterial>>>,
    pub local_images: Mutex<HashMap<(SessionId, MaterialId), Vec<u8>>>,
    pub image_delay: Stall,
    pub usage: Mutex<Vec<UsageEntry>>,
    pub expired_activity: AtomicU64,
    pub retention: Mutex<HistoryState>,
    pub audio: Mutex<HashMap<RecordingId, Vec<AudioFrame>>>,
    pub removed: Mutex<Vec<RecordingId>>,
    pub secrets: Mutex<HashMap<CredentialRef, Box<[u8]>>>,
    pub paused: AtomicBool,
    pub blocked: Pipe<Result<ProviderEvent, ProviderError>>,
    pub provider_pending: Mutex<Option<ChannelId>>,
    pub staged_grants: Mutex<Vec<CredentialRef>>,
    pub saved_grants: Mutex<Vec<CredentialRef>>,
    pub authorizing: AtomicBool,
    pub probes: Mutex<Vec<String>>,
    pub models: Mutex<Vec<LocalModel>>,
    pub destination: Mutex<LocationId>,
    pub requests: Mutex<Vec<(ProviderRole, Vec<String>)>>,
    pub answers: Mutex<VecDeque<Result<String, ProviderError>>>,
    pub local_terms: Arc<Mutex<Vec<String>>>,
    pub healthy: AtomicBool,
    pub actions: Mutex<Vec<Action>>,
    pub searches: Mutex<Vec<String>>,
    pub usable_device: AtomicBool,
    pub enrollment_pending: AtomicBool,
    pub sync_locked: AtomicBool,
    pub pending_edits: AtomicU64,
    pub sync_faults: Mutex<VecDeque<SyncError>>,
    pub automatic_checks: AtomicU64,
    pub sync_attempts: AtomicU64,
    pub sync_confirm: Stall,
    pub sync: Mutex<(Revision, SyncSettings)>,
    pub sync_flow: Mutex<Option<SyncFlowId>>,
    pub official: AtomicBool,
    pub auth_delay: Stall,
    pub dav_delay: Stall,
    pub replica_delay: Stall,
    pub marketplace_reads: AtomicU64,
    pub syncing: Mutex<Vec<Consent>>,
    pub signed_in: AtomicBool,
    pub listing: Mutex<Option<PublishStyle>>,
    pub available: Mutex<Option<SignedUpdate>>,
    pub beta: Mutex<Option<SignedUpdate>>,
    pub checked_channels: Mutex<Vec<UpdateChannel>>,
    pub public_key: String,
    pub installed: Mutex<Vec<String>>,
    pub epoch: AtomicU64,
}
pub fn cloud(id: u64, role: ProviderRole) -> Channel {
    Channel {
        id: ChannelId(id),
        name: format!("Cloud {id}"),
        role,
        enabled: true,
        priority: id as u16,
        target: ChannelTarget::Cloud(CloudChannel {
            advanced: Default::default(),
            service: ServiceId(
                match role {
                    ProviderRole::DeepSeekUnified | ProviderRole::Tts => "deepseek",
                    _ => "openai",
                }
                .into(),
            ),
            endpoint: None,
            model: None,
            credential: Some(CredentialRef(format!("test-{id}"))),
        }),
    }
}
pub fn catalog() -> LibraryCatalog {
    LibraryCatalog {
        raw: StyleBundle {
            document: style("Raw"),
            metadata: Default::default(),
        },
        light: StyleBundle {
            document: style("Light"),
            metadata: Default::default(),
        },
        structured: StyleBundle {
            document: style("Structured"),
            metadata: Default::default(),
        },
        formal: StyleBundle {
            document: style("Formal"),
            metadata: Default::default(),
        },
        intent: StyleBundle {
            document: style("Intent"),
            metadata: Default::default(),
        },
        applications: vec![],
    }
}
pub fn style(name: &str) -> StyleDocument {
    StyleDocument {
        selection_prompt: None,
        name: name.into(),
        description: String::new(),
        instruction: format!("Write {name}"),
        examples: vec![],
        output_language: None,
    }
}
pub fn frame(seq: u64) -> AudioFrame {
    AudioFrame {
        sequence: SequenceNo(seq),
        timestamp: MonotonicTick(seq * 100_000_000),
        sample_rate: 16000.try_into().unwrap(),
        channels: 1.try_into().unwrap(),
        samples: (0..1600).map(|i| (i as f32 / 10.).sin() * 0.4).collect(),
        discontinuity: false,
    }
}
impl Lab {
    pub fn new() -> Arc<Self> {
        let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        Arc::new(Self {
            document: true.into(),
            denied_app: Default::default(),
            wake_answers: Default::default(),
            wake_input: Default::default(),
            wake_missing: false.into(),
            wake_delay: Default::default(),
            recording_parts: 0.into(),
            recording_aborts: 0.into(),
            recording_delay: Default::default(),
            live_connections: 0.into(),
            reconnect: Default::default(),
            pending_recovery: false.into(),
            provider_audio: Default::default(),
            enter: false.into(),
            receiver_calls: Default::default(),
            remembered: Default::default(),
            selections: 0.into(),
            commit_delay: Default::default(),
            reject_history_search: false.into(),
            reject_capture: false.into(),
            save_delay: Default::default(),
            read_delay: Default::default(),
            file_delay: Default::default(),
            tray_delay: Default::default(),
            status_failed: false.into(),
            search_delay: Default::default(),
            authorization_delay: Default::default(),
            prepare_delay: Default::default(),
            stream_delay: Default::default(),
            sent_from_stream: Default::default(),
            channel_delay: Default::default(),
            selection_delay: Default::default(),
            entry_delay: Default::default(),
            history_delay: Default::default(),

            block_after: u64::MAX.into(),
            migrated: false.into(),
            broken: false.into(),
            forwarded: false.into(),
            granted: true.into(),
            time: tokio::sync::watch::channel(10).0,
            registered: false.into(),
            settings: Mutex::new(SavedPreferences {
                revision: Revision(3),
                settings: Preferences {
                    desktop: DesktopSettings {
                        automatic_updates: false,
                        ..Default::default()
                    },
                    language: LanguageTag("en".into()),
                    launch_at_login: false,
                    voice_activation: false,
                    translation_language: Some(LanguageTag("fr".into())),
                    onboarding: Onboarding::Complete,
                    capture: CaptureSettings::default(),
                    appearance: Appearance::System,
                },
            }),
            guide: Default::default(),
            microphone: Default::default(),
            notices: Default::default(),
            windows: Default::default(),
            key_capture: false.into(),
            watched: Default::default(),
            keys: Default::default(),
            tray: Default::default(),
            intents: Default::default(),
            capture: Default::default(),
            monitor: Default::default(),
            edits: Default::default(),
            incoming: Default::default(),
            replies: Default::default(),
            delivered: Default::default(),
            clipboard: Default::default(),
            copies: Default::default(),
            released: Default::default(),
            material_writes: Default::default(),
            content_opt_in: false.into(),
            outcome: Mutex::new(DeliveryOutcome::Applied(EditReceipt(15))),
            target: 42.into(),
            attest: Default::default(),
            archives: Default::default(),
            probe_delay: Default::default(),
            reject_save: false.into(),
            effects: Default::default(),
            remote_config: Default::default(),
            pin_sequence: 123456.into(),
            observations: 0.into(),
            scene: Mutex::new("editor".into()),
            played: Default::default(),
            restored: Default::default(),
            channels: Mutex::new(ProviderConfiguration {
                revision: Revision(4),
                pipeline: Pipeline::Traditional,
                local_asr_backup: true,
                channels: vec![
                    cloud(1, ProviderRole::Asr),
                    cloud(2, ProviderRole::LanguageModel),
                    Channel {
                        id: ChannelId(3),
                        name: "Backup".into(),
                        role: ProviderRole::Asr,
                        target: ChannelTarget::LocalAsr {
                            model: LocalModelId("backup".into()),
                        },
                        enabled: true,
                        priority: 10,
                    },
                ],
            }),
            applied_options: Default::default(),
            expression: Mutex::new(ExpressionProfile {
                revision: Revision(0),
                samples: vec![],
            }),
            knowledge: Mutex::new(KnowledgeState {
                unassigned: vec![],
                categories: ["coding", "chat", "email", "writing", "office", "browser"]
                    .map(|key| RoutingCategory {
                        id: key.into(),
                        name: key.into(),
                        style: None,
                    })
                    .into(),
                memberships: vec![],
                selection_style: None,
                revision: Revision(2),
                active_style: Some(StyleId(1)),
                styles: vec![
                    StylePack {
                        metadata: Default::default(),
                        builtin: false,
                        id: StyleId(1),
                        document: style("casually"),
                    },
                    StylePack {
                        metadata: Default::default(),
                        builtin: false,
                        id: StyleId(2),
                        document: style("formally"),
                    },
                ],
                routing_rules: vec![StyleRoutingRule {
                    id: StyleRuleId(1),
                    destination: StyleDestination::Application(ApplicationId("editor".into())),
                    style: StyleId(2),
                    enabled: true,
                    priority: 0,
                }],
                vocabulary: vec![VocabularyEntry {
                    learned: false,
                    id: VocabularyId(1),
                    term: "Ferris".into(),
                    pronunciation: None,
                    language: None,
                    enabled: true,
                }],
                vocabulary_presets: vec![],
                corrections: vec![CorrectionRule {
                    learned: false,
                    is_regex: false,
                    id: CorrectionId(1),
                    original: "ferris".into(),
                    replacement: "Ferris".into(),
                    language: None,
                    enabled: true,
                }],
                suggestions: vec![],
            }),
            records: Default::default(),
            visible_for_inference: Default::default(),
            retained: Default::default(),
            local_images: Default::default(),
            image_delay: Default::default(),
            usage: Default::default(),
            expired_activity: 0.into(),
            retention: Mutex::new(HistoryState {
                retention: RecordingRetention::KeepIndefinitely,
                retention_revision: Revision(1),
            }),
            audio: Default::default(),
            removed: Default::default(),
            secrets: Default::default(),
            paused: false.into(),
            blocked: Default::default(),
            provider_pending: Default::default(),
            staged_grants: Default::default(),
            saved_grants: Default::default(),
            authorizing: false.into(),
            probes: Default::default(),
            models: Mutex::new(vec![LocalModel {
                family: "Synthetic ASR".into(),
                id: LocalModelId("backup".into()),
                name: "Offline".into(),
                version: "1".into(),
                languages: vec![],
                download_size: None,
                mirrors: vec![],
                installed: Some(InstalledModel {
                    id: LocalModelId("backup".into()),
                    generation: Generation(1),
                    location: LocationId(1),
                }),
            }]),
            destination: Mutex::new(LocationId(1)),
            requests: Default::default(),
            answers: Default::default(),
            local_terms: Default::default(),
            healthy: true.into(),
            actions: Default::default(),
            searches: Default::default(),
            usable_device: false.into(),
            enrollment_pending: false.into(),
            sync_locked: false.into(),
            pending_edits: 0.into(),
            sync_faults: Default::default(),
            automatic_checks: 0.into(),
            sync_attempts: 0.into(),
            sync_confirm: Default::default(),
            sync: Mutex::new((Revision(1), SyncSettings::Disconnected)),
            sync_flow: Default::default(),
            official: false.into(),
            auth_delay: Default::default(),
            dav_delay: Default::default(),
            replica_delay: Default::default(),
            marketplace_reads: 0.into(),
            syncing: Default::default(),
            signed_in: false.into(),
            listing: Default::default(),
            public_key: STANDARD.encode(keys.pk.to_box().unwrap().to_string()),
            checked_channels: Default::default(),
            beta: Mutex::new(Some(SignedUpdate {
                version: "2.0.0-beta.1".into(),
                artifact: LocationId(99),
                signature: minisign::sign(
                    Some(&keys.pk),
                    &keys.sk,
                    b"synthetic update".as_slice(),
                    Some("file:OpenLess\tversion:2.0.0-beta.1"),
                    None,
                )
                .unwrap()
                .to_string()
                .into_bytes(),
            })),
            available: Mutex::new(Some(SignedUpdate {
                version: "2.0.0".into(),
                artifact: LocationId(99),
                signature: minisign::sign(
                    Some(&keys.pk),
                    &keys.sk,
                    b"synthetic update".as_slice(),
                    Some("file:OpenLess\tversion:2.0.0"),
                    None,
                )
                .unwrap()
                .to_string()
                .into_bytes(),
            })),
            installed: Default::default(),
            epoch: 90.into(),
        })
    }
    pub fn ports(self: &Arc<Self>) -> CorePorts {
        CorePorts {
            storage: StoragePorts {
                migration: self.clone(),
                preferences: self.clone(),
                credentials: self.clone(),
                channels: self.clone(),
                knowledge: self.clone(),
                history: self.clone(),
                recordings: self.clone(),
            },
            inference: InferencePorts {
                transport: self.clone(),
                models: self.clone(),
                local: self.clone(),
            },
            dictation: DictationPorts {
                effects: self.clone(),
                microphone: self.clone(),
                reference: self.clone(),
                playback: self.clone(),
                hotkeys: self.clone(),
                document: self.clone(),
                delivery: self.clone(),
                clipboard: self.clone(),
                foreground: self.clone(),
            },
            assistance: AssistancePorts {
                attachments: self.clone(),
                search: self.clone(),
                execution: self.clone(),
                health: self.clone(),
                remote: self.clone(),
                pairing: self.clone(),
            },
            lifecycle: LifecyclePorts {
                diagnostics: self.clone(),
                clock: self.clone(),
                permissions: self.clone(),
                startup: self.clone(),
                windows: self.clone(),
                tray: self.clone(),
                notifications: self.clone(),
                instance: self.clone(),
                updates: self.clone(),
                installer: self.clone(),
            },
            exchange: ExchangePorts {
                sync_settings: self.clone(),
                sync: self.clone(),
                styles: Arc::new(openless_domain_knowledge::StyleArchive),
                marketplace: self.clone(),
                login: self.clone(),
            },
        }
    }
    pub async fn launch(self: &Arc<Self>) -> Result<Option<Arc<dyn CoreFacade>>, OperationError> {
        self.launch_with(CliIntent::ShowMain).await
    }
    pub async fn launch_with(
        self: &Arc<Self>,
        intent: CliIntent,
    ) -> Result<Option<Arc<dyn CoreFacade>>, OperationError> {
        self.launch_with_ports(intent, self.ports()).await
    }
    pub async fn launch_with_ports(
        self: &Arc<Self>,
        intent: CliIntent,
        p: CorePorts,
    ) -> Result<Option<Arc<dyn CoreFacade>>, OperationError> {
        let defaults = self.settings.lock().unwrap().settings.clone();

        let runtime = tokio::runtime::Handle::current();
        let options = LaunchOptions {
            catalog: catalog(),
            platform: Platform::MacOs,
            defaults,
            disclosure: Revision(7),
            version: "1.0.0".into(),
            releases: ReleasePolicy::new(
                "1.0.0",
                UpdateChannel::Stable,
                "OpenLess",
                &self.public_key,
            )
            .unwrap(),
            spawn: Arc::new(move |task| {
                runtime.spawn(task);
            }),
            epoch: self.epoch.fetch_add(1, SeqCst).try_into().unwrap(),
        };
        launch(p, options, intent).await
    }
    pub async fn client(self: &Arc<Self>) -> App {
        App(self.launch().await.unwrap().unwrap())
    }
}
pub struct App(pub Arc<dyn CoreFacade>);
impl App {
    pub async fn accept(&self, command: Command) -> Result<AcceptedOperation, CommandError> {
        static ID: AtomicU64 = AtomicU64::new(1);
        self.0
            .submit(CommandEnvelope {
                version: ContractVersion::V1,
                request: RequestId(ID.fetch_add(1, SeqCst)),
                command,
            })
            .await
    }
    pub async fn run(&self, command: Command) -> Result<OperationOutput, OperationError> {
        tokio::time::timeout(
            Duration::from_secs(2),
            self.accept(command).await.unwrap().result,
        )
        .await
        .unwrap()
    }
    pub async fn done(&self, command: Command) {
        let reply = self.run(command).await.unwrap();
        assert!(matches!(reply, OperationOutput::Completed));
    }
    pub async fn view(&self, q: SnapshotRequest) -> Projection {
        self.0.snapshot(q).await.unwrap().projection
    }
    pub async fn cursor(&self) -> EventCursor {
        self.0
            .snapshot(SnapshotRequest::Lifecycle)
            .await
            .unwrap()
            .cursor
    }
    pub async fn start(&self) -> SessionId {
        self.done(start()).await;
        let Projection::Dictation(DictationState::Listening { session, .. }) =
            self.view(SnapshotRequest::Dictation).await
        else {
            panic!()
        };
        session
    }
}
pub fn start() -> Command {
    Command::Dictation(DictationCommand::Start {
        activation: Activation::Manual,
        target: DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: None,
        },
    })
}
pub async fn next(e: &mut EventStream) -> Option<Result<CoreEvent, SubscriptionError>> {
    tokio::time::timeout(
        Duration::from_secs(2),
        std::future::poll_fn(|cx| e.as_mut().poll_next(cx)),
    )
    .await
    .unwrap()
}
pub fn page() -> PageRequest {
    PageRequest {
        after: None,
        limit: 16.try_into().unwrap(),
    }
}
pub fn input(s: &str) -> ProtectedInput {
    ProtectedInput(s.as_bytes().into())
}
