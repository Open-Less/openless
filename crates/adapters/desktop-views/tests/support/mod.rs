use openless_desktop_ui_kit::{
    Client, Control, Id, Input, Intent, Interface, Key, Kind, Role, Theme,
};
use openless_desktop_views::*;
use openless_facade::{
    assist::*, dictation::*, history::*, knowledge::*, lifecycle::*, marketplace::*, providers::*,
    remote::*, sync::*, *,
};
use std::{
    collections::VecDeque,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};

pub struct Slot<T>(Mutex<T>);
impl<T: Clone> Slot<T> {
    fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }
    pub fn get(&self) -> T {
        self.0.lock().unwrap().clone()
    }
    pub fn replace(&self, value: T) {
        *self.0.lock().unwrap() = value;
    }
}
async fn wait_for_release(gate: Option<Arc<Slot<bool>>>) {
    if let Some(gate) = gate {
        std::future::poll_fn(|_| {
            if gate.get() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

pub fn long_text() -> String {
    "第一段\n第二段\n".repeat(320) + "完整尾句"
}
fn record(id: u64, text: &str, original: String) -> DictationRecord {
    DictationRecord {
        pipeline: Box::new(RecordPipeline {
            style_name: Some("Saved style".into()),
            recognition: PipelineStage {
                provider: Some("Saved recognizer".into()),
                model: Some("asr-2025".into()),
                latency_ms: Some(318),
                ..Default::default()
            },
            ..Default::default()
        }),
        delivery: Some(DeliveryStatus::Inserted),
        source: RecordSource::Dictation,
        application: None,
        id: RecordId(id),
        revision: Revision(9),
        captured_at: WallTimestamp(128),
        duration: std::time::Duration::from_secs(65),
        original_text: original,
        final_text: text.into(),
        word_count: 84,
        style: None,
        recognition_channel: Some(ChannelId(32)),
        polish_channel: Some(ChannelId(33)),
        recording: Some(RecordingId(18)),
    }
}
fn channel(id: u64, name: &str, role: ProviderRole) -> Channel {
    Channel {
        id: ChannelId(id),
        name: name.into(),
        role,
        target: ChannelTarget::Cloud(CloudChannel {
            advanced: Default::default(),
            service: ServiceId("openai".into()),
            endpoint: None,
            model: None,
            credential: Some(credentials::CredentialRef(format!("synthetic/{id}"))),
        }),
        enabled: true,
        priority: 0,
    }
}
mod accounts;
pub struct Core {
    pub saved: Slot<SavedPreferences>,
    pub pipeline: Slot<Pipeline>,
    calls: Mutex<Vec<CommandEnvelope>>,
    pub queries: Mutex<Vec<SnapshotRequest>>,
    events: Arc<Mutex<VecDeque<CoreEvent>>>,
    sequence: Slot<u64>,
    pub gate: Slot<Option<Permission>>,
    pub remote: Slot<RemoteState>,
    pub builtin: Slot<bool>,
    pub packs: Arc<Slot<Vec<StylePack>>>,
    pub preview_gate: Mutex<Option<Arc<Slot<bool>>>>,
    pub routed: Slot<bool>,
    pub pin_number: Slot<u64>,
    pub startup: Arc<Slot<StartupNotice>>,
    pub accounts: Mutex<accounts::Accounts>,
    finish_gate: Mutex<Option<Arc<Slot<bool>>>>,
    pub saved_channel: Slot<Option<Channel>>,
    pub standby: Slot<StandbyState>,
    pub receiver_running: Slot<bool>,
    pub account: Slot<Option<MarketplaceAccount>>,
    delay: Mutex<Option<Arc<Slot<bool>>>>,
    pub retired_ask: Slot<Option<OperationError>>,
    pub login_expiry: Slot<WallTimestamp>,
    registration: Mutex<Option<Arc<Slot<bool>>>>,
    operations: Mutex<Vec<OperationId>>,
    pub reject: Mutex<Option<CommandError>>,
    pub dictation: Slot<DictationState>,
    pub activity: Slot<DictationActivity>,
    pub assist: Slot<AssistState>,
    pub unsaved: Slot<Vec<UnsavedDictation>>,
    pub materials: Slot<Vec<HistoryMaterial>>,
    pub sync: Slot<SyncState>,
    pub sync_details: Slot<SyncDetails>,
    pub guide: Slot<GuideState>,
    pub archive: Slot<(u64, u64)>,
    uptime: Arc<Slot<MonotonicTick>>,
    recovery_delivery: Mutex<Option<Arc<Slot<bool>>>>,
    pub expressions: Slot<Vec<ExpressionDirection>>,
}
impl Core {
    fn new() -> Self {
        Self {
            saved: Slot::new(SavedPreferences {
                revision: Revision(8),
                settings: Preferences {
                    desktop: DesktopSettings {
                        remote: RemoteConfig {
                            enabled: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    capture: CaptureSettings::default(),
                    appearance: Appearance::System,
                    language: LanguageTag("en".into()),
                    launch_at_login: false,
                    voice_activation: false,
                    translation_language: None,
                    onboarding: Onboarding::Complete,
                },
            }),
            pipeline: Slot::new(Pipeline::Traditional),
            gate: Slot::new(None),
            startup: Arc::new(Slot::new(StartupNotice::default())),
            accounts: Default::default(),
            finish_gate: Default::default(),
            saved_channel: Slot::new(None),
            standby: Slot::new(StandbyState::Disabled),
            receiver_running: Slot::new(true),
            remote: Slot::new(RemoteState::Offline),
            builtin: Slot::new(false),
            packs: Arc::new(Slot::new(vec![])),
            preview_gate: Mutex::new(None),
            routed: Slot::new(false),
            pin_number: Slot::new(100000),
            account: Slot::new(None),
            delay: Mutex::new(None),
            retired_ask: Slot::new(None),
            login_expiry: Slot::new(WallTimestamp(1_000_000)),
            registration: Mutex::new(None),
            operations: Mutex::new(vec![]),
            reject: Mutex::new(None),
            calls: Mutex::new(vec![]),
            queries: Mutex::new(vec![]),
            events: Arc::default(),
            sequence: Slot::new(0),
            dictation: Slot::new(DictationState::Idle),
            activity: Slot::new(DictationActivity::default()),
            assist: Slot::new(AssistState::Idle),
            unsaved: Slot::new(vec![]),
            materials: Slot::new(vec![]),
            sync: Slot::new(SyncState::Disconnected),
            sync_details: Slot::new(SyncDetails::default()),
            archive: Slot::new((241, 80)),
            uptime: Arc::new(Slot::new(MonotonicTick(1000))),
            recovery_delivery: Mutex::new(None),
            expressions: Slot::new(vec![]),
            guide: Slot::new(GuideState {
                dismissed: false,
                service_channel: None,
                steps: vec![],
                done: vec![],
                step: None,
                name: String::new(),
                pending: false,
                action: GuideAction::Finish,
            }),
        }
    }
    fn cursor(&self) -> EventCursor {
        EventCursor {
            epoch: 1,
            sequence: SequenceNo(self.sequence.get()),
        }
    }
}
struct Events {
    journal: Arc<Mutex<VecDeque<CoreEvent>>>,
    cursor: EventCursor,
}
impl Stream for Events {
    type Item = Result<CoreEvent, SubscriptionError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let event = self
            .journal
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.cursor.sequence > self.cursor.sequence)
            .cloned();
        if let Some(e) = event {
            self.cursor = e.cursor;
            Poll::Ready(Some(Ok(e)))
        } else {
            Poll::Pending
        }
    }
}
impl CoreFacade for Core {
    fn subscribe(
        &self,
        cursor: EventCursor,
    ) -> BoxFuture<'_, Result<EventStream, SubscriptionError>> {
        Box::pin(async move {
            if cursor.epoch != 1 || cursor.sequence > self.cursor().sequence {
                return Err(SubscriptionError::ResnapshotRequired);
            }
            Ok(Box::pin(Events {
                journal: self.events.clone(),
                cursor,
            }) as EventStream)
        })
    }
    fn submit(
        &self,
        env: CommandEnvelope,
    ) -> BoxFuture<'_, Result<AcceptedOperation, CommandError>> {
        Box::pin(async move {
            if let Some(error) = self.reject.lock().unwrap().take() {
                return Err(error);
            }
            let id = OperationId(90_000 + self.calls.lock().unwrap().len() as u64);
            self.operations.lock().unwrap().push(id);
            let gate = if matches!(
                env.command,
                Command::Providers(ProviderCommand::FinishSignIn(_))
            ) {
                self.finish_gate.lock().unwrap().take()
            } else {
                self.delay.lock().unwrap().take()
            };
            let style = if let Command::Knowledge(KnowledgeCommand::Update(commit)) = &env.command
                && let [KnowledgeChange::SaveStyle(pack)] = &commit.changes[..]
            {
                Some((self.packs.clone(), pack.clone()))
            } else {
                None
            };
            let ack = match &env.command {
                Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(id)) => {
                    Some((self.startup.clone(), *id))
                }
                _ => None,
            };
            let recovery = matches!(
                env.command,
                Command::Sync(SyncCommand::Perform(SyncOperation::CheckRecovery { .. }))
            )
            .then(|| {
                (
                    self.uptime.clone(),
                    self.recovery_delivery.lock().unwrap().take(),
                )
            });
            let result = match &env.command {
                Command::History(HistoryCommand::Export(_)) => {
                    Ok(OperationOutput::Recording(vec![9, 1, 4]))
                }
                Command::History(HistoryCommand::PreviewMaterial { .. }) => Ok(
                    OperationOutput::MaterialPreview(credentials::ProtectedValue(
                        b"synthetic-picture".to_vec().into_boxed_slice(),
                    )),
                ),
                Command::Providers(ProviderCommand::TestLocal(model)) => {
                    Ok(OperationOutput::LocalModelTest(LocalModelTest {
                        model: model.clone(),
                        audio_ms: 3456,
                        load_ms: 125,
                        transcribe_ms: 817,
                        backend: "Synthetic runtime".into(),
                        expected_text: "Expected fixture sentence".into(),
                        transcribed_text: "Actual fixture sentence".into(),
                    }))
                }
                Command::Providers(ProviderCommand::InspectLocal(model)) => {
                    Ok(OperationOutput::LocalModelDetails(LocalModelDetails {
                        model: model.clone(),
                        repository: Some("example/offline".into()),
                        card: None,
                        files: vec![LocalModelFile {
                            path: "model.onnx".into(),
                            size_bytes: 879,
                        }],
                    }))
                }
                Command::Providers(ProviderCommand::HotwordTrace(action)) => {
                    Ok(OperationOutput::HotwordTrace(match action {
                        TraceControl::Start => Some(HotwordTrace {
                            generation: Generation(5),
                            requests: vec![],
                        }),
                        TraceControl::Read(generation) => Some(HotwordTrace {
                            generation: *generation,
                            requests: vec![HotwordRequest {
                                candidate_count: 3,
                                service: ServiceId("volcengine".into()),
                                sent: vec!["Confirmed term".into()],
                            }],
                        }),
                        TraceControl::Stop(_) => None,
                    }))
                }
                Command::Lifecycle(LifecycleCommand::Diagnose(Diagnostic::Hotwords)) => {
                    Ok(OperationOutput::Diagnostic(DiagnosticResult::Hotwords(
                        vec!["candidate".into()],
                    )))
                }
                Command::GenerateRemotePin => {
                    let next = self.pin_number.get() + 1;
                    self.pin_number.replace(next);
                    self.remote.replace(RemoteState::Pairing {
                        generation: Generation(next),
                        expires_at: MonotonicTick(300_000_000_000),
                    });
                    Ok(OperationOutput::RemotePin(
                        credentials::ProtectedValue(
                            next.to_string().into_bytes().into_boxed_slice(),
                        ),
                        Generation(next),
                    ))
                }
                Command::Cancel(operation) => {
                    self.accounts.lock().unwrap().cancel(*operation);
                    self.retired_ask
                        .get()
                        .map_or(Ok(OperationOutput::Completed), Err)
                }
                Command::History(HistoryCommand::Preview {
                    record: id, mode, ..
                }) => {
                    let quick = *id == RecordId(12);
                    let mut r = record(
                        id.0,
                        if quick {
                            "Reviewed note"
                        } else {
                            "Reviewed result"
                        },
                        if quick {
                            "Original note".into()
                        } else {
                            long_text()
                        },
                    );
                    if quick {
                        r.source = RecordSource::QuickNote
                    }
                    if matches!(mode, ReprocessMode::Retranscribe { .. }) {
                        r.original_text = "New raw words".into();
                    }
                    Ok(OperationOutput::Reprocessed(r))
                }
                Command::Lifecycle(LifecycleCommand::Diagnose(Diagnostic::Startup)) => {
                    Ok(OperationOutput::Diagnostic(DiagnosticResult::Startup {
                        storage_ms: 9,
                        core_ms: 18,
                        window_ms: 44,
                        first_frame_ms: 72,
                    }))
                }
                Command::Sync(SyncCommand::TestWebDav { .. }) => {
                    Ok(OperationOutput::WebDavTested(WebDavTestId(id.0)))
                }
                Command::Sync(SyncCommand::SignIn(SyncSignIn::Begin)) => {
                    Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Verification(
                        SyncAuthorization {
                            flow: SyncFlowId(621),
                            user_code: "BVXT-2027".into(),
                            verification_uri: "https://example.invalid/auth".into(),
                            expires_at: self.login_expiry.get(),
                            poll_after: std::time::Duration::from_secs(1),
                        },
                    )))
                }
                Command::Sync(SyncCommand::SignIn(SyncSignIn::Poll(_))) => Ok(
                    OperationOutput::SyncSignIn(SyncSignInStatus::Authorized(SyncAccount {
                        username: "orchard".into(),
                    })),
                ),
                Command::Sync(SyncCommand::Perform(
                    SyncOperation::Pair { .. } | SyncOperation::RequestPairing,
                )) => Ok(OperationOutput::Pairing(credentials::ProtectedValue(
                    b"private pairing".to_vec().into_boxed_slice(),
                ))),
                Command::Sync(SyncCommand::Perform(
                    SyncOperation::Create | SyncOperation::ResumeRecovery,
                )) => Ok(OperationOutput::RecoveryPhrase(
                    credentials::ProtectedValue(b"private phrase".to_vec().into_boxed_slice()),
                    RecoveryReceipt([id.0 as u8; 16]),
                )),
                Command::StoreCredential {
                    purpose: credentials::SecretPurpose::SyncAccount,
                    ..
                } => Ok(OperationOutput::Credential(credentials::CredentialRef(
                    "dav-key".into(),
                ))),
                Command::Marketplace(MarketplaceCommand::DownloadZip(_)) => Ok(
                    OperationOutput::ExportedStyle(b"isolated-style-archive".to_vec()),
                ),
                Command::Marketplace(MarketplaceCommand::Detail(listing)) => {
                    let author = self.account.get().unwrap_or(MarketplaceAccount {
                        id: MarketplaceAccountId("public".into()),
                        username: "Public".into(),
                    });
                    Ok(OperationOutput::ListingDetail {
                        listing: MarketplaceListing {
                            download_count: Some(11),
                            id: listing.clone(),
                            version: Some("1.3.0".into()),
                            review: None,
                            installed: false,
                            name: format!("Pack {}", author.username),
                            author,
                            metadata: ListingMetadata {
                                summary: "Summary".into(),
                                tags: vec![],
                            },
                            updated_at: WallTimestamp(69),
                            liked_by_viewer: false,
                            like_count: 0,
                        },
                        prompt: "Sample prompt with complete instructions".into(),
                    })
                }
                Command::Marketplace(MarketplaceCommand::SetLiked { listing, liked }) => {
                    let author = self.account.get().unwrap();
                    Ok(OperationOutput::Listing(MarketplaceListing {
                        download_count: Some(11),
                        version: Some("1.3.0".into()),
                        review: None,
                        installed: false,
                        id: listing.clone(),
                        name: format!("Pack {}", author.username),
                        author,
                        metadata: ListingMetadata {
                            summary: "Summary".into(),
                            tags: vec![],
                        },
                        like_count: u64::from(*liked),
                        liked_by_viewer: *liked,
                        updated_at: WallTimestamp(69),
                    }))
                }
                Command::Marketplace(MarketplaceCommand::BeginSignIn) => {
                    Ok(OperationOutput::SignIn(DeviceAuthorization {
                        flow: DeviceFlowId(5),
                        user_code: "QX12".into(),
                        verification_uri: "https://example.invalid/device".into(),
                        expires_at: WallTimestamp(5000),
                        poll_after: std::time::Duration::from_secs(1),
                    }))
                }
                Command::Marketplace(MarketplaceCommand::Browse(_)) => {
                    Ok(OperationOutput::Listings(Page {
                        items: self
                            .account
                            .get()
                            .into_iter()
                            .map(|author| MarketplaceListing {
                                download_count: Some(11),
                                version: Some("1.3.0".into()),
                                review: None,
                                installed: false,
                                id: ListingId(author.id.0.clone()),
                                name: format!("Pack {}", author.username),
                                author,
                                metadata: ListingMetadata {
                                    summary: "Summary".into(),
                                    tags: vec![],
                                },
                                like_count: 0,
                                liked_by_viewer: false,
                                updated_at: WallTimestamp(66),
                            })
                            .collect(),
                        next: None,
                    }))
                }
                Command::Assist(AssistCommand::EditPreview {
                    session,
                    revision,
                    text,
                }) => match self.assist.get() {
                    AssistState::Reviewing {
                        session: active,
                        mut preview,
                    } if active == *session && preview.revision == *revision => {
                        preview.revision = Revision(904);
                        preview.changes = vec![Change::Inserted(text.clone())];
                        self.assist.replace(AssistState::Reviewing {
                            session: active,
                            preview,
                        });
                        Ok(OperationOutput::Completed)
                    }
                    _ => Err(OperationError::Unavailable),
                },
                Command::Providers(ProviderCommand::BeginSignIn(channel)) => {
                    Ok(self.accounts.lock().unwrap().begin(*channel, id))
                }
                Command::Providers(ProviderCommand::FinishSignIn(channel)) => {
                    self.accounts.lock().unwrap().finish(*channel, id)
                }
                Command::Providers(ProviderCommand::Account(channel)) => {
                    Ok(self.accounts.lock().unwrap().account(*channel))
                }
                Command::Providers(ProviderCommand::DiscardSignIn(key)) => {
                    self.accounts.lock().unwrap().discard(key);
                    Ok(OperationOutput::Completed)
                }
                Command::Providers(ProviderCommand::SignOut(channel)) => {
                    self.accounts.lock().unwrap().sign_out(*channel);
                    Ok(OperationOutput::ProviderAccount(AccountResult::SignedOut {
                        revoked: true,
                    }))
                }
                Command::ChannelDraft {
                    action: DraftAction::Save,
                    channel,
                    ..
                } => self.accounts.lock().unwrap().save(channel).map(|()| {
                    self.saved_channel.replace(Some(channel.clone()));
                    OperationOutput::Completed
                }),
                Command::Providers(ProviderCommand::Probe(_)) => {
                    Err(OperationError::Provider(ProviderError::Authentication))
                }
                Command::ChannelDraft {
                    action: DraftAction::ListModels,
                    ..
                } => Ok(OperationOutput::ProviderModels(vec![ProviderModel {
                    id: ProviderModelId("new".into()),
                    name: "New ASR".into(),
                    roles: vec![ProviderRole::Asr],
                }])),
                _ => Ok(OperationOutput::Completed),
            };
            let long = {
                let mut calls = self.calls.lock().unwrap();
                assert!(
                    calls.iter().all(|e| e.request != env.request),
                    "reused request id"
                );
                let long = matches!(
                    env.command,
                    Command::History(HistoryCommand::Play(_) | HistoryCommand::PlayFrom { .. })
                        | Command::Dictation(DictationCommand::MonitorMicrophone)
                );
                calls.push(env);
                long
            };
            let delayed_registration = self.registration.lock().unwrap().take();
            wait_for_release(delayed_registration).await;
            Ok(AcceptedOperation {
                id,
                result: if long {
                    Box::pin(std::future::pending())
                } else {
                    Box::pin(async move {
                        wait_for_release(gate).await;
                        if let Some((clock, delivery)) = recovery {
                            // Verification issues the capability. A delayed UI
                            // receipt must not change the original deadline.
                            let issued = clock.get();
                            let expires_at =
                                MonotonicTick(issued.0.saturating_add(600_000_000_000));
                            wait_for_release(delivery).await;
                            return Ok(OperationOutput::RecoveryChecked {
                                token: ReconnectToken([id.0 as u8; 16]),
                                expires_at,
                            });
                        }
                        if let Some((packs, pack)) = style {
                            let mut list = packs.get();
                            list.push(pack);
                            packs.replace(list);
                        }
                        if let Some((startup, id)) = ack {
                            let mut current = startup.get();
                            if current.generation == id {
                                current.open_settings = false
                            }
                            if current.error_generation == id {
                                current.errors.clear()
                            }
                            startup.replace(current);
                        }
                        result
                    })
                },
            })
        })
    }
    fn snapshot(&self, q: SnapshotRequest) -> BoxFuture<'_, Result<Snapshot, QueryError>> {
        Box::pin(async move {
            let projection = match &q {
                SnapshotRequest::StyleRuntime { instruction, .. } => {
                    let gate = self.preview_gate.lock().unwrap().take();
                    wait_for_release(gate).await;
                    Projection::StyleRuntime(StyleRuntimePreview {
                        context: Some(format!("Context for {instruction}")),
                        hotword: None,
                        history: Some("History instruction".into()),
                    })
                }
                SnapshotRequest::Standby => Projection::Standby(self.standby.get()),
                SnapshotRequest::Startup => Projection::Startup(self.startup.get()),
                SnapshotRequest::ProcessingChannels => Projection::ProcessingChannels {
                    recognition: vec![ChannelId(32)],
                    polish: vec![ChannelId(33)],
                },
                SnapshotRequest::Preferences => Projection::Preferences(self.saved.get()),
                SnapshotRequest::Lifecycle if self.gate.get().is_some() => {
                    Projection::Lifecycle(LifecycleState::AwaitingPermissions(vec![
                        self.gate.get().unwrap(),
                    ]))
                }
                SnapshotRequest::Lifecycle => Projection::Lifecycle(LifecycleState::Running {
                    preferences: self.saved.get(),
                    pending: None,
                    registration: RegistrationStatus::Disabled,
                    update: UpdateState::Idle,
                }),
                SnapshotRequest::Permissions => Projection::Permissions(vec![
                    (Permission::Microphone, PermissionStatus::Granted),
                    (Permission::DocumentAccess, PermissionStatus::Denied),
                ]),
                SnapshotRequest::Guide => Projection::Guide(self.guide.get()),
                SnapshotRequest::Microphones => Projection::Microphones(vec![Microphone {
                    is_default: true,
                    id: "input-2".into(),
                    name: "Studio".into(),
                }]),
                SnapshotRequest::ProviderCatalog => Projection::ProviderCatalog(vec![
                    Descriptor {
                        service: "volcengine",
                        role: ProviderRole::Asr,
                        auth: Auth::Volcengine,
                        endpoint: None,
                        model: None,
                    },
                    Descriptor {
                        service: "openai-realtime",
                        role: ProviderRole::Omni,
                        auth: Auth::ApiKey,
                        endpoint: None,
                        model: None,
                    },
                    Descriptor {
                        service: "bailian",
                        role: ProviderRole::Asr,
                        auth: Auth::ApiKey,
                        endpoint: None,
                        model: None,
                    },
                    Descriptor {
                        service: "openai",
                        role: ProviderRole::Asr,
                        auth: Auth::ApiKey,
                        endpoint: None,
                        model: None,
                    },
                    Descriptor {
                        service: "chatgpt_siwc",
                        role: ProviderRole::LanguageModel,
                        auth: Auth::OAuth,
                        endpoint: Some("https://example.invalid/v1"),
                        model: None,
                    },
                    Descriptor {
                        service: "openai",
                        role: ProviderRole::LanguageModel,
                        auth: Auth::ApiKey,
                        endpoint: None,
                        model: None,
                    },
                    Descriptor {
                        service: "lmstudio",
                        role: ProviderRole::LanguageModel,
                        auth: Auth::Optional,
                        endpoint: Some("http://localhost:1234/v1"),
                        model: None,
                    },
                    Descriptor {
                        service: "codex_oauth",
                        role: ProviderRole::LanguageModel,
                        auth: Auth::OAuth,
                        endpoint: Some("https://example.invalid/v1"),
                        model: None,
                    },
                ]),
                SnapshotRequest::History => Projection::History(HistoryState {
                    retention: RecordingRetention::KeepIndefinitely,
                    retention_revision: Revision(11),
                }),
                SnapshotRequest::Records(q) if q.source == Some(RecordSource::QuickNote) => {
                    Projection::Records(Page {
                        items: vec![DictationRecord {
                            source: RecordSource::QuickNote,
                            ..record(12, "Quick note", "Original note".into())
                        }],
                        next: None,
                    })
                }
                SnapshotRequest::Records(_) => Projection::Records(Page {
                    items: vec![
                        record(7, "语音记录", long_text()),
                        record(8, "记录二", "原始文本二".into()),
                        DictationRecord {
                            source: RecordSource::QuickNote,
                            ..record(12, "Quick note", "Original note".into())
                        },
                    ],
                    next: None,
                }),
                SnapshotRequest::Usage(_) => Projection::Usage(Page {
                    items: vec![UsageEntry {
                        provenance: Default::default(),
                        role: Some(UsageRole::Asr),
                        speech_chars: None,
                        purpose: UsagePurpose::Recognition,
                        cached_input_tokens: Some(18),
                        cache_write_tokens: Some(9),
                        occurred_at: WallTimestamp(128),
                        channel: ChannelId(32),
                        service: "Cloud ASR".into(),
                        model: None,
                        record: Some(RecordId(7)),
                        input_tokens: Some(78),
                        output_tokens: Some(163),
                        input_audio: None,
                        output_audio: None,
                    }],
                    next: None,
                }),
                SnapshotRequest::Report(time) | SnapshotRequest::UsageReport { time, .. } => {
                    let accounted = Usage {
                        cache_eligible_calls: 2,
                        cache_sample_calls: 1,
                        cache_read_calls: 1,
                        cache_write_calls: 1,
                        cache_sample_input: 60,
                        cache_sample_hits: 18,
                        cached_input_tokens: Some(18),
                        cache_write_tokens: Some(9),
                        requests: 2,
                        ..Default::default()
                    };
                    Projection::Report(Report {
                        by_model: [("Text · Revision".into(), accounted.clone())].into(),
                        by_purpose: [(
                            UsagePurpose::Recognition,
                            Usage {
                                requests: 5,
                                ..Default::default()
                            },
                        )]
                        .into(),
                        by_role: [
                            (UsageRole::LanguageModel, accounted),
                            (
                                UsageRole::Asr,
                                Usage {
                                    requests: 5,
                                    ..Default::default()
                                },
                            ),
                        ]
                        .into(),
                        service_roles: Default::default(),
                        activity: ActivityBucket {
                            time: time.clone(),
                            dictation_count: self.archive.get().1,
                            word_count: 145,
                            duration: std::time::Duration::from_secs(687),
                        },
                        applications: [(
                            "Notes".to_string(),
                            ActivityBucket {
                                time: time.clone(),
                                dictation_count: 44,
                                word_count: 143,
                                duration: std::time::Duration::from_secs(512),
                            },
                        )]
                        .into(),
                        providers: [(
                            "Cloud ASR".into(),
                            Usage {
                                speech_chars: None,
                                cache_sample_input: 60,
                                cache_sample_hits: 18,
                                cached_input_tokens: Some(18),
                                cache_write_tokens: Some(9),
                                requests: 1 + time.start_inclusive.0.unsigned_abs() / 86400000 % 9,
                                input_tokens: 78,
                                output_tokens: 163,
                                ..Default::default()
                            },
                        )]
                        .into(),
                    })
                }
                SnapshotRequest::Overview => Projection::Overview {
                    total: self.archive.get().0,
                    recognition_ready: true,
                    polish_ready: false,
                },
                SnapshotRequest::Activity(days) => Projection::Activity(
                    days.iter()
                        .cloned()
                        .map(|time| {
                            let day = time.start_inclusive.0.unsigned_abs() / 86_400_000;
                            let count = if day == 0 {
                                2
                            } else {
                                day.wrapping_mul(39).wrapping_add(day / 5) % 13
                            };
                            ActivityBucket {
                                time,
                                dictation_count: count,
                                word_count: count * 6,
                                duration: std::time::Duration::from_millis(count * 22_500),
                            }
                        })
                        .collect(),
                ),
                SnapshotRequest::Expression => Projection::Expression(self.expressions.get()),
                SnapshotRequest::Knowledge => Projection::Knowledge(KnowledgeState {
                    unassigned: vec![],
                    memberships: if self.routed.get() {
                        vec![(ApplicationId("org.example.editor".into()), "writing".into())]
                    } else {
                        vec![]
                    },
                    categories: vec![RoutingCategory {
                        id: "writing".into(),
                        name: "Writing".into(),
                        style: Some(StyleId(43)),
                    }],
                    selection_style: None,
                    revision: Revision(84 + self.packs.get().len() as u64),
                    active_style: None,
                    styles: {
                        let mut styles = vec![StylePack {
                            metadata: Default::default(),
                            builtin: self.builtin.get(),
                            id: StyleId(43),
                            document: StyleDocument {
                                selection_prompt: None,
                                name: "Scholar".into(),
                                description: "Academic".into(),
                                instruction: "Formal".into(),
                                examples: vec![],
                                output_language: None,
                            },
                        }];
                        for item in self.packs.get() {
                            styles.retain(|s| s.id != item.id);
                            styles.push(item)
                        }
                        styles
                    },
                    routing_rules: if self.routed.get() {
                        vec![StyleRoutingRule {
                            id: StyleRuleId(73),
                            destination: StyleDestination::Application(ApplicationId(
                                "org.example.editor".into(),
                            )),
                            style: StyleId(43),
                            enabled: true,
                            priority: 1,
                        }]
                    } else {
                        vec![]
                    },
                    vocabulary: vec![],
                    vocabulary_presets: vec![],
                    corrections: vec![],
                    suggestions: vec![
                        KnowledgeSuggestion {
                            id: SuggestionId(66),
                            record: Some(RecordId(7)),
                            change: SuggestedChange::Correction {
                                original: "Egress".into(),
                                replacement: "Ingress".into(),
                                language: None,
                            },
                        },
                        KnowledgeSuggestion {
                            id: SuggestionId(67),
                            record: Some(RecordId(8)),
                            change: SuggestedChange::Vocabulary {
                                term: "Quartz".into(),
                                language: None,
                            },
                        },
                        KnowledgeSuggestion {
                            record: None,
                            id: SuggestionId(6),
                            change: SuggestedChange::Vocabulary {
                                term: "学术".into(),
                                language: None,
                            },
                        },
                    ],
                }),
                SnapshotRequest::Providers => Projection::Providers(ProviderState {
                    configuration: ProviderConfiguration {
                        revision: Revision(14),
                        pipeline: self.pipeline.get(),
                        local_asr_backup: false,
                        channels: {
                            let mut channels = vec![
                                channel(32, "Cloud ASR", ProviderRole::Asr),
                                Channel {
                                    priority: 1,
                                    ..channel(34, "Backup ASR", ProviderRole::Asr)
                                },
                                channel(33, "Cloud LLM", ProviderRole::LanguageModel),
                            ];
                            if let Some(saved) = self.saved_channel.get() {
                                channels.retain(|c| c.id != saved.id);
                                channels.push(saved);
                            }
                            channels
                        },
                    },
                    model_location: None,
                }),
                SnapshotRequest::LocalModels(_) => Projection::LocalModels(LocalModelCatalogPage {
                    default_location: LocationId(11),
                    location: LocationId(10),
                    models: Page {
                        items: vec![
                            LocalModel {
                                family: "Whisper".into(),
                                id: LocalModelId("offline-a".into()),
                                name: "Offline model".into(),
                                version: "4.0".into(),
                                languages: vec![LanguageTag("zh".into())],
                                download_size: Some(900),
                                mirrors: vec![ModelMirror {
                                    id: ModelMirrorId("first".into()),
                                    label: "Mirror A".into(),
                                }],
                                installed: None,
                            },
                            LocalModel {
                                family: "Whisper".into(),
                                id: LocalModelId("local-b".into()),
                                name: "Installed".into(),
                                version: "4.1".into(),
                                languages: vec![],
                                download_size: None,
                                mirrors: vec![],
                                installed: Some(InstalledModel {
                                    id: LocalModelId("local-b".into()),
                                    generation: Generation(5),
                                    location: LocationId(10),
                                }),
                            },
                        ],
                        next: None,
                    },
                }),
                SnapshotRequest::Dictation => Projection::Dictation(self.dictation.get()),
                SnapshotRequest::DictationActivity => {
                    Projection::DictationActivity(self.activity.get())
                }
                SnapshotRequest::Marketplace => Projection::Marketplace(MarketplaceState {
                    account: self.account.get(),
                }),
                SnapshotRequest::Assist => Projection::Assist(self.assist.get()),
                SnapshotRequest::RemoteService => Projection::RemoteService(RemoteService {
                    running: self.receiver_running.get(),
                    urls: vec!["https://example.invalid:8765".into()],
                    fingerprint: Some("AB-CD".into()),
                    devices: vec![
                        RemoteDevice {
                            id: DeviceId(143),
                            name: "Tablet".into(),
                        },
                        RemoteDevice {
                            id: DeviceId(144),
                            name: "Phone".into(),
                        },
                    ],
                }),
                SnapshotRequest::Remote => Projection::Remote(self.remote.get()),
                SnapshotRequest::UnsavedDictations => {
                    Projection::UnsavedDictations(self.unsaved.get())
                }
                SnapshotRequest::RecordMaterials {
                    record,
                    expected_revision,
                } => Projection::RecordMaterials {
                    record: *record,
                    revision: *expected_revision,
                    items: self.materials.get(),
                },
                SnapshotRequest::SyncDetails => Projection::SyncDetails(self.sync_details.get()),
                SnapshotRequest::Sync => Projection::Sync(self.sync.get()),
            };
            self.queries.lock().unwrap().push(q);
            Ok(Snapshot {
                version: ContractVersion::V1,
                revision: Revision(8),
                cursor: self.cursor(),
                projection,
            })
        })
    }
}

struct Labels(bool);
impl Resources for Labels {
    fn noise_filter_available(&self, algorithm: NoiseAlgorithm) -> bool {
        matches!(algorithm, NoiseAlgorithm::Off | NoiseAlgorithm::Spectral)
    }
    fn scoped_app_access(&self) -> bool {
        self.0
    }
    fn message(&self, key: &str, args: &[(&str, String)]) -> String {
        std::iter::once(key.to_string())
            .chain(args.iter().map(|(_, v)| v.clone()))
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn timestamp(&self, value: WallTimestamp, _: DateFormat) -> String {
        value.0.to_string()
    }
}

pub struct Harness {
    pub core: Arc<Core>,
    desktop: Desktop,
    ui: Interface,
    surface: Surface,
    presentation: Presentation,
}
impl Harness {
    pub fn open() -> Self {
        Self::with_gate(None)
    }
    pub fn with_gate(gate: Option<Permission>) -> Self {
        Self::launch(gate, false)
    }
    pub fn launch(gate: Option<Permission>, startup: bool) -> Self {
        Self::on_platform(gate, startup, Platform::MacOS)
    }
    pub fn on_platform(gate: Option<Permission>, startup: bool, platform: Platform) -> Self {
        Self::with_version(gate, startup, platform, "1.0")
    }
    pub fn with_version(
        gate: Option<Permission>,
        startup: bool,
        platform: Platform,
        version: &str,
    ) -> Self {
        let core = Arc::new(Core::new());
        core.startup.replace(StartupNotice {
            open_settings: startup,
            generation: Generation(1),
            ..Default::default()
        });
        core.gate.replace(gate);
        let env = Environment {
            resources: Arc::new(Labels(false)),
            now: WallTimestamp(400),
            uptime: core.uptime.get(),
            days: (-365..=0)
                .map(|d| TimeRange {
                    start_inclusive: WallTimestamp(d * 86400000),
                    end_exclusive: WallTimestamp((d + 1) * 86400000),
                })
                .collect(),
            languages: vec![
                (LanguageTag("en".into()), "English".into()),
                (LanguageTag("zh".into()), "中文".into()),
                (LanguageTag("ja".into()), "日本語".into()),
            ],
            applications: vec![(ApplicationId("org.example.editor".into()), "Editor".into())],
            platform,
            system_theme: Theme::Light,
            reduce_motion: false,
            width: 1280.,
            height: 800.,
            version: version.into(),
        };
        let mut desktop = Desktop::new(Client::new(core.clone()), env, 300);
        let presentation = desktop.render();
        let ui = Interface::new(presentation.main.clone());
        let mut h = Self {
            core,
            desktop,
            presentation,
            ui,
            surface: Surface::Main,
        };
        h.update();
        h
    }
    fn update(&mut self) {
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..100 {
            if std::pin::pin!(self.desktop.next())
                .as_mut()
                .poll(&mut cx)
                .is_pending()
            {
                self.presentation = self.desktop.render();
                if let Some(scene) = self.presentation.scene(self.surface) {
                    self.ui.update(scene.clone());
                }
                return;
            }
        }
        panic!("view never became idle")
    }
    pub fn retain_settings(&self, id: Generation) {
        self.core.startup.replace(StartupNotice {
            open_settings: true,
            generation: id,
            ..self.core.startup.get()
        });
    }
    pub fn startup_error(&mut self, id: Generation, error: OperationError) {
        let mut notice = self.core.startup.get();
        notice.error_generation = id;
        notice.errors.push(error);
        self.core.startup.replace(notice);
        self.event(EventPayload::Changed(Feature::Lifecycle));
    }
    pub fn gap(&mut self) {
        self.core.sequence.replace(self.core.sequence.get() + 1);
        self.event(EventPayload::Changed(Feature::History));
    }
    pub fn defer_finish(&self) -> Arc<Slot<bool>> {
        let gate = Arc::new(Slot::new(false));
        *self.core.finish_gate.lock().unwrap() = Some(gate.clone());
        gate
    }
    pub fn event(&mut self, payload: EventPayload) {
        self.core.sequence.replace(self.core.sequence.get() + 1);
        self.core.events.lock().unwrap().push_back(CoreEvent {
            cursor: self.core.cursor(),
            revision: Revision(9),
            payload,
        });
        self.update();
    }
    pub fn has(&self, surface: Surface) -> bool {
        self.presentation.scene(surface).is_some()
    }
    pub fn native_dismiss(&mut self) {
        let dialog = self
            .presentation
            .main
            .dialog
            .as_ref()
            .expect("no visible modal");
        self.desktop
            .input(Surface::Main, Intent::Dismiss(dialog.id));
        self.update();
    }
    pub fn suggestion_position(&self) -> SuggestionPosition {
        self.presentation.suggestion_position
    }
    pub fn surface(&mut self, surface: Surface) {
        self.surface = surface;
        self.ui = Interface::new(
            self.presentation
                .scene(surface)
                .expect("missing surface")
                .clone(),
        );
    }
    pub fn menu(&self, name: &str) -> &[MenuItem] {
        &self
            .presentation
            .tray
            .iter()
            .find(|m| m.label == name)
            .unwrap()
            .children
    }
    pub fn tray(&mut self, label: &str) {
        let item = self
            .presentation
            .tray
            .iter()
            .find(|c| c.label == label)
            .expect("missing tray action");
        self.desktop.input(Surface::Tray, Intent::Activate(item.id));
        self.update();
    }
    fn id(&self, name: &str, role: Option<Role>) -> Id {
        self.ui
            .accessibility()
            .iter()
            .find(|c| c.name == name && role.is_none_or(|v| c.role == v))
            .unwrap_or_else(|| {
                panic!(
                    "missing {name} on {:?}",
                    self.ui
                        .accessibility()
                        .iter()
                        .map(|c| (c.name.chars().take(34).collect::<String>(), c.role))
                        .collect::<Vec<_>>()
                )
            })
            .id
    }
    pub fn disabled(&self, name: &str) -> bool {
        self.ui
            .accessibility()
            .iter()
            .any(|c| c.name == name && c.disabled)
    }
    pub fn visible(&self, name: &str) -> bool {
        self.ui.accessibility().iter().any(|c| c.name == name)
    }
    pub fn see(&self, name: &str) {
        self.id(name, None);
    }
    pub fn focused(&self, name: &str) -> bool {
        self.ui.focused() == Some(self.id(name, None))
    }
    pub fn focus_editor(&mut self, name: &str) {
        let id = self.id(name, Some(Role::TextField));
        for _ in 0..=self.ui.accessibility().len() {
            if self.ui.focused() == Some(id) {
                return;
            }
            self.input(Input::Key(Key::Tab));
        }
        panic!("unreachable field: {name}");
    }
    pub fn tab_to(&mut self, name: &str) {
        for _ in 0..=self.ui.accessibility().len() {
            if self.focused(name) {
                return;
            }
            self.input(Input::Key(Key::Tab));
        }
        panic!("unreachable tab stop: {name}");
    }
    pub fn route(&mut self, group: &str, nav: &str) {
        if !self.visible(nav) {
            self.click(group)
        }
        self.click(nav)
    }
    pub fn drag(&mut self, from: &str, to: &str) {
        self.input(Input::Move(self.id(from, None), self.id(to, None)));
    }
    pub fn click_nth(&mut self, name: &str, index: usize) {
        let id = self
            .ui
            .accessibility()
            .iter()
            .filter(|c| c.name == name && c.role == Role::Button)
            .nth(index)
            .expect("missing row action")
            .id;
        self.input(Input::Press(id));
    }
    pub fn click(&mut self, name: &str) {
        let id = self
            .ui
            .accessibility()
            .iter()
            .find(|c| {
                c.name == name
                    && !c.disabled
                    && matches!(
                        c.role,
                        Role::Button
                            | Role::Switch
                            | Role::Checkbox
                            | Role::Disclosure
                            | Role::Playback
                            | Role::Status
                    )
            })
            .map(|c| c.id)
            .unwrap_or_else(|| self.id(name, None));
        self.input(Input::Press(id));
    }
    pub fn edit(&mut self, name: &str, text: &str) {
        self.input(Input::Edit(
            self.id(name, Some(Role::TextField)),
            text.into(),
        ));
    }
    pub fn choose(&mut self, name: &str, option: &str) {
        let id = self.id(name, Some(Role::ComboBox));
        self.input(Input::Press(id));
        let index = self
            .ui
            .options()
            .into_iter()
            .find(|(_, label)| *label == option)
            .unwrap_or_else(|| panic!("missing option {option}"))
            .0;
        self.input(Input::Choose(id, index));
    }
    pub fn input(&mut self, input: Input) {
        if let Some(intent) = self.ui.input(input) {
            self.desktop.input(self.surface, intent);
            self.update();
        }
    }
    pub fn trigger_before_poll(&mut self, label: &str) {
        let id = self.id(label, Some(Role::Button));
        self.desktop.input(self.surface, Intent::Activate(id))
    }
    pub fn last_request(&self) -> RequestId {
        self.core.calls.lock().unwrap().last().unwrap().request
    }
    pub fn revealed(&self, name: &str) -> bool {
        self.presentation.main.reveal == Some(self.id(name, Some(Role::Button)))
    }
    pub fn delay_preview(&self) -> Arc<Slot<bool>> {
        let gate = Arc::new(Slot::new(false));
        *self.core.preview_gate.lock().unwrap() = Some(gate.clone());
        gate
    }
    pub fn defer_registration(&self) -> Arc<Slot<bool>> {
        let gate = Arc::new(Slot::new(false));
        *self.core.registration.lock().unwrap() = Some(gate.clone());
        gate
    }
    pub fn defer_recovery_delivery(&self) -> Arc<Slot<bool>> {
        let gate = Arc::new(Slot::new(false));
        *self.core.recovery_delivery.lock().unwrap() = Some(gate.clone());
        gate
    }
    pub fn defer(&self) -> Arc<Slot<bool>> {
        let gate = Arc::new(Slot::new(false));
        *self.core.delay.lock().unwrap() = Some(gate.clone());
        gate
    }
    pub fn release(&mut self, gate: Arc<Slot<bool>>) {
        gate.replace(true);
        self.update();
    }
    pub fn value(&self, name: &str) -> Option<String> {
        self.ui
            .accessibility()
            .into_iter()
            .find(|c| c.name == name && matches!(c.role, Role::TextField | Role::ComboBox))
            .unwrap()
            .value
    }
    pub fn main_controls(&self) -> &[Control] {
        &self.presentation.main.body
    }
    pub fn hover_day(&mut self) {
        let day = self
            .ui
            .accessibility()
            .iter()
            .find(|v| v.role == Role::CalendarDay)
            .unwrap()
            .id;
        self.input(Input::Hover(day, true));
        let first = self.ui.calendar_label().unwrap().to_owned();
        assert!(first.contains("-31449600000") && first.contains("overview.activityCount"));
        self.input(Input::Hover(day, false));
        self.input(Input::Press(day));
        self.input(Input::Key(Key::Right));
        assert_ne!(self.ui.calendar_label().unwrap(), first);
    }
    pub fn slide_demo(&mut self, name: &str, fraction: f32) {
        self.input(Input::SeekFraction(
            self.id(name, Some(Role::Slider)),
            fraction,
        ))
    }
    pub fn seek_fraction(&mut self, name: &str, fraction: f32) {
        self.input(Input::SeekFraction(self.id(name, None), fraction))
    }
    pub fn require_scroll(&self) {
        assert!(
            !self.ui.focus_path().is_empty(),
            "focused field needs an ancestor scroll target"
        )
    }
    pub fn last_finish(&self) -> OperationId {
        let calls = self.core.calls.lock().unwrap();
        let operations = self.core.operations.lock().unwrap();
        calls
            .iter()
            .zip(operations.iter())
            .rev()
            .find_map(|(call, id)| {
                matches!(
                    call.command,
                    Command::Providers(ProviderCommand::FinishSignIn(_))
                )
                .then_some(*id)
            })
            .expect("authorization was not completed")
    }
    pub fn last_id(&self) -> OperationId {
        *self.core.operations.lock().unwrap().last().unwrap()
    }
    pub fn host(&mut self, event: HostEvent) {
        if let HostEvent::Tick { uptime, .. } = &event {
            self.core.uptime.replace(*uptime);
        }
        self.desktop.host(event);
        self.update();
    }
    pub fn command_count(&self, f: impl Fn(&Command) -> bool) -> usize {
        self.core
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| f(&c.command))
            .count()
    }
    pub fn submitted(&self, f: impl Fn(&Command) -> bool) -> bool {
        self.core
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| f(&c.command))
    }
    pub fn expect(&self, f: impl Fn(&Command) -> bool) {
        assert!(self.submitted(f), "expected command not received")
    }
    pub fn effects(&mut self) -> Vec<Effect> {
        self.desktop.take_effects()
    }
    pub fn capsule_claims(&self, point: [f32; 2]) -> bool {
        self.presentation.capsule.as_ref().is_some_and(|o| {
            o.input_regions.iter().any(|&[x, y, w, h]| {
                point[0] >= x && point[1] >= y && point[0] < x + w && point[1] < y + h
            })
        })
    }
    pub fn expect_tutorial_stop(&mut self) {
        assert!(matches!(self.effects().last(), Some(Effect::StopTutorial)));
    }
    pub fn meter(&self, value: u16) {
        fn find(body: &[Control], value: u16) -> bool {
            body.iter().any(|c| match &c.kind {
                Kind::Meter(levels) => levels.last() == Some(&value),
                Kind::Group(_, children) => find(children, value),
                _ => false,
            })
        }
        assert!(find(
            &self.presentation.scene(self.surface).unwrap().body,
            value
        ));
    }
}

impl Harness {
    pub fn tutorial_state(&mut self, key: &str, state: openless_desktop_ui_kit::MediaState) -> Id {
        let id = self.id(key, Some(Role::Image));
        self.desktop.input(
            Surface::Main,
            openless_desktop_ui_kit::Intent::Media(id, state),
        );
        self.update();
        id
    }
    pub fn tutorial_seek(&mut self, fraction: f32) {
        let id = self.id("desktopGuide.seek", Some(Role::Slider));
        self.input(Input::SeekFraction(id, fraction));
    }
}

impl Harness {
    pub fn delayed_click(&self, key: &str) -> impl FnOnce(&mut Self) + use<> {
        let id = self.id(key, Some(Role::Button));
        let surface = self.surface;
        move |h| {
            h.desktop.input(surface, Intent::Activate(id));
            h.update()
        }
    }
}

impl Harness {
    pub fn disclosure(&self, key: &str) -> Option<bool> {
        self.ui
            .accessibility()
            .iter()
            .find(|v| v.name == key && v.expanded.is_some())
            .and_then(|v| v.expanded)
    }
}

impl Harness {
    pub fn app_access(&mut self, scoped: bool) {
        self.host(HostEvent::Resources(Arc::new(Labels(scoped))))
    }
    pub fn tooltip(&self, name: &str) -> Option<&str> {
        fn find<'a>(items: &'a [Control], name: &str) -> Option<&'a str> {
            for item in items {
                if item.label == name && item.tooltip.is_some() {
                    return item.tooltip.as_deref();
                }
                if let Kind::Group(_, rows) | Kind::ActionGroup(_, rows) = &item.kind
                    && let Some(hint) = find(rows, name)
                {
                    return Some(hint);
                }
            }
            None
        }
        find(&self.presentation.main.body, name)
    }
}
